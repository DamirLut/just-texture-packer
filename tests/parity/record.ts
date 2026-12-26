/**
 * Records the golden parity corpus (tests/parity/cases) with the TypeScript CLI,
 * so the Rust port can be verified against it after `src/` is gone.
 *
 * This file lives only in the `typescript-final` git tag; the recorded corpus is what `cargo test`
 * checks the Rust binary against. Run from the repository root while the TypeScript sources exist:
 *
 *     bun tests/parity/record.ts [case-name ...]
 */
import sharp from "sharp";
import {
  cpSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import { deflateSync } from "node:zlib";
import { DEFAULT_CONFIG } from "#config/schema";
import { sha256, stableStringify } from "#utils/hash";

const REPO = resolve(import.meta.dir, "../..");
const CLI = join(REPO, "src/cli/index.ts");
const CASES = join(REPO, "tests/parity/cases");
const VERSION = /"([\d.]+)"/.exec(readFileSync(join(REPO, "src/core/version.ts"), "utf8"))?.[1] ?? "";

type Content = Buffer | string;
type Rgba = [number, number, number, number];
type Pixel = (x: number, y: number) => Rgba;

interface Step {
  args: string[];
  /** Files written into the root before the step. */
  add?: Record<string, Content>;
  /** Files removed from the root before the step. */
  remove?: string[];
}

interface CaseSpec {
  files: Record<string, Content>;
  steps: Step[];
  /** Max per-channel delta allowed between expected and actual page pixels. */
  pixelTolerance?: number;
  /** Compare only that output files exist, not their bytes. */
  skipOutputContent?: boolean;
}

const only = new Set(process.argv.slice(2));

// ---------------------------------------------------------------------------
// fixtures
// ---------------------------------------------------------------------------

function rgba(width: number, height: number, pixel: Pixel): Buffer {
  const data = Buffer.alloc(width * height * 4);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const [r, g, b, a] = pixel(x, y);
      const offset = (y * width + x) * 4;
      data[offset] = r;
      data[offset + 1] = g;
      data[offset + 2] = b;
      data[offset + 3] = a;
    }
  }
  return data;
}

const opaque = (color: Rgba): Pixel => () => color;

function withRect(base: Rgba, rects: { x: number; y: number; w: number; h: number; color: Rgba }[]): Pixel {
  return (x, y) => {
    const hit = rects.find((r) => x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);
    return hit ? hit.color : base;
  };
}

function raw(data: Buffer, width: number, height: number, pageHeight?: number) {
  return sharp(data, { raw: { width, height, channels: 4, ...(pageHeight ? { pageHeight } : {}) } });
}

const png = async (width: number, height: number, pixel: Pixel): Promise<Buffer> =>
  raw(rgba(width, height, pixel), width, height).png().toBuffer();

const jpg = async (width: number, height: number, pixel: Pixel, options: object = {}): Promise<Buffer> =>
  raw(rgba(width, height, pixel), width, height)
    .flatten({ background: "#303030" })
    .jpeg({ quality: 80, ...options })
    .toBuffer();

const webp = async (width: number, height: number, pixel: Pixel, options: object = {}): Promise<Buffer> =>
  raw(rgba(width, height, pixel), width, height).webp(options).toBuffer();

/** Multi-frame file from per-frame pixel functions, frames stacked vertically. */
async function animation(
  format: "gif" | "webp",
  width: number,
  height: number,
  frames: Pixel[],
  delays: number[],
): Promise<Buffer> {
  const stack = Buffer.concat(frames.map((frame) => rgba(width, height, frame)));
  const image = raw(stack, width, height * frames.length, height);
  return format === "gif"
    ? image.gif({ delay: delays, loop: 0 }).toBuffer()
    : image.webp({ delay: delays, loop: 0 }).toBuffer();
}

function crcChunk(type: string, data: Buffer): Buffer {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0);
  out.write(type, 4, "latin1");
  data.copy(out, 8);
  out.writeUInt32BE(Bun.hash.crc32(Buffer.concat([Buffer.from(type, "latin1"), data])) >>> 0, 8 + data.length);
  return out;
}

/** True 16-bit RGBA PNG (sharp only ever writes 8-bit). */
function png16(width: number, height: number, sample: (x: number, y: number, channel: number) => number): Buffer {
  const rawRows = Buffer.alloc(height * (1 + width * 8));
  for (let y = 0; y < height; y++) {
    const row = y * (1 + width * 8);
    for (let x = 0; x < width; x++) {
      for (let c = 0; c < 4; c++) rawRows.writeUInt16BE(sample(x, y, c) & 0xffff, row + 1 + (x * 4 + c) * 2);
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 16;
  ihdr[9] = 6;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    crcChunk("IHDR", ihdr),
    crcChunk("IDAT", deflateSync(rawRows)),
    crcChunk("IEND", Buffer.alloc(0)),
  ]);
}

interface GifFrame {
  w: number;
  h: number;
  x?: number;
  y?: number;
  /** Palette indices, row by row. */
  pixels: number[];
  palette?: number[];
  transparent?: number;
  /** 1 keep, 2 restore to background, 3 restore to previous. */
  disposal?: number;
  /** Centiseconds. */
  delay?: number;
  interlace?: boolean;
}

/** LZW with a clear code before every symbol: valid, tiny frames only. */
function lzw(indices: number[], minCodeSize: number): Buffer {
  const clear = 1 << minCodeSize;
  const codeSize = minCodeSize + 1;
  const bytes: number[] = [];
  let current = 0;
  let bits = 0;
  const emit = (code: number) => {
    current |= code << bits;
    bits += codeSize;
    while (bits >= 8) {
      bytes.push(current & 0xff);
      current >>= 8;
      bits -= 8;
    }
  };
  for (const index of indices) {
    emit(clear);
    emit(index);
  }
  emit(clear);
  emit(clear + 1);
  if (bits > 0) bytes.push(current & 0xff);
  return Buffer.from(bytes);
}

/** Colour table padded to 2^bits entries, as the GIF header promises. */
function colorTable(palette: number[]): { data: Buffer; bits: number } {
  const bits = Math.max(1, Math.ceil(Math.log2(palette.length / 3)));
  const data = Buffer.alloc(3 * 2 ** bits);
  Buffer.from(palette).copy(data);
  return { data, bits };
}

function gifFile(width: number, height: number, palette: number[], frames: GifFrame[], options: { bg?: number } = {}): Buffer {
  const global = colorTable(palette);
  const descriptor = Buffer.from([
    width & 0xff,
    width >> 8,
    height & 0xff,
    height >> 8,
    0x80 | (global.bits - 1),
    options.bg ?? 0,
    0,
  ]);
  const loop = Buffer.from([0x21, 0xff, 0x0b, ...Buffer.from("NETSCAPE2.0", "latin1"), 3, 1, 0, 0, 0]);

  const parts: Buffer[] = [Buffer.from("GIF89a", "latin1"), descriptor, global.data, loop];
  for (const frame of frames) {
    const local = frame.palette ? colorTable(frame.palette) : null;
    const codeSize = Math.max(2, (local ?? global).bits);
    parts.push(
      Buffer.from([
        0x21,
        0xf9,
        4,
        ((frame.disposal ?? 0) << 2) | (frame.transparent === undefined ? 0 : 1),
        (frame.delay ?? 0) & 0xff,
        ((frame.delay ?? 0) >> 8) & 0xff,
        frame.transparent ?? 0,
        0,
      ]),
    );
    parts.push(
      Buffer.from([
        0x2c,
        (frame.x ?? 0) & 0xff,
        (frame.x ?? 0) >> 8,
        (frame.y ?? 0) & 0xff,
        (frame.y ?? 0) >> 8,
        frame.w & 0xff,
        frame.w >> 8,
        frame.h & 0xff,
        frame.h >> 8,
        (local ? 0x80 | (local.bits - 1) : 0) | (frame.interlace ? 0x40 : 0),
      ]),
    );
    if (local) parts.push(local.data);
    parts.push(Buffer.from([codeSize]));

    const rows: number[][] = [];
    for (let y = 0; y < frame.h; y++) rows.push(frame.pixels.slice(y * frame.w, (y + 1) * frame.w));
    const order: number[][] = frame.interlace
      ? [
          rows.filter((_, y) => y % 8 === 0),
          rows.filter((_, y) => y % 8 === 4),
          rows.filter((_, y) => y % 4 === 2),
          rows.filter((_, y) => y % 2 === 1),
        ].flat()
      : rows;
    const data = lzw(order.flat(), codeSize);
    for (let offset = 0; offset < data.length; offset += 255) {
      const block = data.subarray(offset, offset + 255);
      parts.push(Buffer.from([block.length]), block);
    }
    parts.push(Buffer.from([0]));
  }
  parts.push(Buffer.from([0x3b]));
  return Buffer.concat(parts);
}

function grid(w: number, h: number, pixel: (x: number, y: number) => number): number[] {
  const out: number[] = [];
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) out.push(pixel(x, y));
  return out;
}

const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const YELLOW: Rgba = [255, 255, 0, 255];
const CLEAR: Rgba = [0, 0, 0, 0];

const config = (value: object) => JSON.stringify(value, null, 2);

/** The sprite scene from the pipeline tests: a trimmed sprite, a sequence and a GIF. */
async function scene(assets: Record<string, Content>): Promise<void> {
  Object.assign(assets, {
    "ui/button.png": await png(32, 32, withRect(CLEAR, [{ x: 5, y: 5, w: 20, h: 20, color: RED }])),
    "hero/run_001.png": await png(16, 16, opaque(GREEN)),
    "hero/run_002.png": await png(16, 16, opaque(BLUE)),
    "hero/run_003.png": await png(16, 16, opaque(YELLOW)),
    "hero/idle.gif": await animation("gif", 10, 12, [
      withRect(CLEAR, [{ x: 1, y: 1, w: 6, h: 6, color: [10, 20, 30, 255] }]),
      withRect(CLEAR, [{ x: 2, y: 2, w: 6, h: 6, color: [40, 50, 60, 255] }]),
    ], [80, 80]),
  });
}

async function blocks(assets: Record<string, Content>, from: number, to: number): Promise<void> {
  for (let index = from; index < to; index++) {
    assets[`block_${String(index).padStart(2, "0")}.png`] = await png(32, 32, opaque([(index * 20) % 256, 40, 200 - index * 10, 255]));
  }
}

const GIF_PALETTE = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 255, 255, 255, 0, 255, 255, 255, 0, 255, 255, 255, 60, 60, 60];

const GIFS: Record<string, Buffer> = {
  "accumulate.gif": gifFile(10, 10, GIF_PALETTE, [
    { w: 10, h: 10, pixels: grid(10, 10, () => 3), disposal: 1, delay: 50 },
    { x: 2, y: 2, w: 4, h: 4, pixels: grid(4, 4, () => 1), disposal: 1, delay: 50 },
    { x: 5, y: 5, w: 3, h: 3, pixels: grid(3, 3, () => 2), disposal: 1, delay: 50 },
  ]),
  "restore-bg.gif": gifFile(10, 10, GIF_PALETTE, [
    { w: 10, h: 10, pixels: grid(10, 10, (x, y) => (x === 0 || y === 0 || x === 9 || y === 9 ? 7 : 0)), disposal: 1, delay: 60, transparent: 0 },
    { x: 2, y: 2, w: 4, h: 4, pixels: grid(4, 4, () => 1), disposal: 2, delay: 40, transparent: 0 },
    { x: 6, y: 6, w: 2, h: 3, pixels: grid(2, 3, () => 2), disposal: 2, delay: 10, transparent: 0 },
  ]),
  "restore-prev.gif": gifFile(10, 10, GIF_PALETTE, [
    { w: 10, h: 10, pixels: grid(10, 10, (x) => (x === 4 || x === 5 ? 1 : 0)), disposal: 1, delay: 30, transparent: 0 },
    { x: 1, y: 1, w: 3, h: 3, pixels: grid(3, 3, () => 2), disposal: 3, delay: 30, transparent: 0 },
    { x: 7, y: 7, w: 2, h: 2, pixels: grid(2, 2, () => 3), disposal: 1, delay: 30, transparent: 0 },
  ]),
  "local-palette.gif": gifFile(8, 8, [0, 0, 0, 255, 255, 255], [
    { w: 8, h: 8, pixels: grid(8, 8, () => 0), palette: [255, 0, 0, 0, 0, 255], disposal: 1, delay: 20 },
    { x: 1, y: 1, w: 5, h: 5, pixels: grid(5, 5, () => 1), palette: [255, 255, 0, 0, 255, 255], disposal: 1, delay: 20 },
  ]),
  "delays.gif": gifFile(6, 6, GIF_PALETTE, [
    { w: 6, h: 6, pixels: grid(6, 6, () => 3), delay: 0 },
    { x: 1, y: 1, w: 2, h: 2, pixels: grid(2, 2, () => 1), disposal: 1, delay: 3 },
    { x: 3, y: 2, w: 2, h: 4, pixels: grid(2, 4, () => 2), disposal: 1, delay: 10, interlace: true },
    { x: 0, y: 4, w: 4, h: 2, pixels: grid(4, 2, () => 6), disposal: 1, delay: 100 },
  ]),
  "offset-start.gif": gifFile(12, 8, GIF_PALETTE, [
    { x: 3, y: 1, w: 5, h: 4, pixels: grid(5, 4, (x) => (x < 2 ? 1 : 5)), delay: 25, transparent: 0 },
    { x: 6, y: 3, w: 4, h: 3, pixels: grid(4, 3, () => 2), disposal: 1, delay: 25, transparent: 0 },
  ]),
  "opaque-restore.gif": gifFile(9, 9, GIF_PALETTE, [
    { w: 9, h: 9, pixels: grid(9, 9, (x, y) => ((x + y) % 2 ? 6 : 7)), disposal: 1, delay: 20 },
    { x: 2, y: 2, w: 4, h: 4, pixels: grid(4, 4, () => 2), disposal: 2, delay: 20 },
  ], { bg: 5 }),
  "single.gif": gifFile(5, 5, GIF_PALETTE, [{ w: 5, h: 5, pixels: grid(5, 5, (x, y) => (x + y) % 4), delay: 70 }]),
};

// ---------------------------------------------------------------------------
// cases
// ---------------------------------------------------------------------------

type Build = () => Promise<CaseSpec>;

const CASE_DEFS: Record<string, Build> = {
  "cli-meta": async () => ({
    files: {},
    steps: [
      { args: [] },
      { args: ["help"] },
      { args: ["--version"] },
      { args: ["frobnicate"] },
      { args: ["pack", "--nope"] },
      { args: ["pack", "-z"] },
      { args: ["pack", "--out"] },
      { args: ["pack", "--padding", "abc"] },
      { args: ["pack", "--padding", "-1"] },
      { args: ["pack", "--max-size", "12"] },
      { args: ["pack", "--", "--weird-dir"] },
    ],
  }),

  // The TypeScript CLI writes packer.config.ts by default; `--json` makes it write the JSON file
  // that the Rust port always writes, so the recorded messages match.
  init: async () => ({
    files: {},
    steps: [
      { args: ["init", "game", "--json"] },
      { args: ["init", "game", "--json"] },
      { args: ["init", "game", "--json", "--force"] },
      { args: ["init", "other", "--json"] },
      { args: ["init", "--json"] },
      { args: ["init", "deep/nested/dir", "--json"] },
    ],
    skipOutputContent: true,
  }),

  // The TypeScript CLI cannot pack without an output dir distinct from the input, hence `-o out`.
  "pack-basic": async () => {
    const assets: Record<string, Content> = {};
    await scene(assets);
    const pack = (...flags: string[]): Step => ({ args: ["pack", "assets", "-o", "out", ...flags] });
    return {
      files: Object.fromEntries(Object.entries(assets).map(([rel, content]) => [`assets/${rel}`, content])),
      steps: [
        pack(),
        pack("--json"),
        pack("--check"),
        {
          ...pack("--check"),
          add: { "assets/ui/extra.png": await png(8, 8, withRect(CLEAR, [{ x: 1, y: 1, w: 6, h: 6, color: GREEN }])) },
        },
        pack("--dry-run", "-v"),
        pack("-q", "--json"),
        pack("--dry-run", "--check", "-v"),
      ],
    };
  },

  "pack-config": async () => {
    const assets: Record<string, Content> = {};
    await scene(assets);
    assets["packer.config.json"] = config({
      output: { dir: "../out", name: "sprites" },
      atlas: { powerOfTwo: false, padding: 0, extrude: 0, sort: "name" },
      naming: { template: "{dir}/{name}", frameTemplate: "{name}-f{index:02}" },
      crop: { mode: "none" },
      concurrency: 2,
    });
    return {
      files: Object.fromEntries(Object.entries(assets).map(([rel, content]) => [`assets/${rel}`, content])),
      steps: [
        { args: ["pack", "assets"] },
        { args: ["pack", "assets", "--trim", "--max-size", "48×48", "--padding", "3", "--extrude", "2"] },
        { args: ["pack", "assets", "--no-animations", "--extrude", "0"] },
        { args: ["pack", "assets", "-c", "assets/packer.config.json", "-o", "out3", "--name", "x", "-f", "pixi", "-j", "1"] },
      ],
    };
  },

  "pack-nested-out": async () => ({
    files: {
      "assets/a.png": await png(8, 8, withRect(CLEAR, [{ x: 2, y: 1, w: 4, h: 5, color: RED }])),
      "assets/sub/b.png": await png(6, 10, opaque(BLUE)),
      "assets/.hidden.png": await png(4, 4, opaque(GREEN)),
      "assets/sub/.dot.png": await png(4, 4, opaque(GREEN)),
      "assets/packer.config.json": config({ output: { dir: "sprites", name: "atlas" }, atlas: { powerOfTwo: false } }),
    },
    steps: [{ args: ["pack", "assets"] }, { args: ["pack", "assets"] }, { args: ["pack", "assets", "--check"] }],
  }),

  "pack-multipage-clean": async () => {
    const assets: Record<string, Content> = {};
    await blocks(assets, 0, 12);
    assets["packer.config.json"] = config({
      output: { dir: "../out" },
      atlas: { maxWidth: 64, maxHeight: 64, powerOfTwo: false, padding: 0, extrude: 0 },
      animations: { auto: false },
    });
    const extra: Record<string, Content> = {};
    await blocks(extra, 12, 14);
    return {
      files: Object.fromEntries(Object.entries(assets).map(([rel, content]) => [`assets/${rel}`, content])),
      steps: [
        { args: ["pack", "assets"] },
        {
          args: ["pack", "assets", "--clean"],
          remove: ["assets/block_08.png", "assets/block_09.png", "assets/block_10.png", "assets/block_11.png"],
        },
        { args: ["pack", "assets", "--clean"], add: Object.fromEntries(Object.entries(extra).map(([rel, c]) => [`assets/${rel}`, c])) },
        { args: ["pack", "assets", "--json", "--check"] },
      ],
    };
  },

  "pack-rotation": async () => ({
    files: {
      "assets/wide.png": await png(40, 12, withRect(opaque(RED)(0, 0), [{ x: 4, y: 3, w: 8, h: 6, color: YELLOW }])),
      "assets/tall-a.png": await png(12, 40, withRect(opaque(GREEN)(0, 0), [{ x: 3, y: 30, w: 6, h: 8, color: BLUE }])),
      "assets/tall-b.png": await png(12, 40, opaque([120, 120, 220, 255])),
      "assets/square.png": await png(24, 24, opaque(YELLOW)),
      "assets/portrait.png": await png(8, 24, opaque([200, 40, 140, 255])),
      "assets/packer.config.json": config({
        output: { dir: "../out" },
        atlas: { maxWidth: 48, maxHeight: 48, powerOfTwo: false, padding: 1, extrude: 1, allowRotation: true },
      }),
    },
    steps: [{ args: ["pack", "assets"] }, { args: ["pack", "assets", "--max-size", "48"] }],
  }),

  "pack-crop": async () => ({
    files: {
      "assets/soft.png": await png(24, 16, (x) => [200, 30, 30, x < 4 ? 30 : x > 19 ? 60 : 255]),
      "assets/ghost.png": await png(10, 10, () => [255, 0, 0, 0]),
      "assets/fade.gif": await animation("gif", 12, 12, [
        withRect(CLEAR, [{ x: 0, y: 0, w: 5, h: 5, color: RED }]),
        withRect(CLEAR, [{ x: 7, y: 7, w: 5, h: 5, color: [0, 200, 0, 40] }]),
        withRect(CLEAR, [{ x: 3, y: 3, w: 4, h: 4, color: BLUE }]),
      ], [50, 50, 50]),
      "assets/packer.config.json": config({
        output: { dir: "../out" },
        atlas: { powerOfTwo: false },
        crop: { threshold: 100, animations: "per-frame" },
      }),
    },
    steps: [{ args: ["pack", "assets"] }, { args: ["pack", "assets", "--no-trim"] }],
  }),

  "pack-anim-options": async () => ({
    files: {
      "assets/hero#1.png": await png(6, 6, opaque(RED)),
      "assets/hero#2.png": await png(6, 6, opaque(GREEN)),
      "assets/walk#01.png": await png(7, 9, opaque(BLUE)),
      "assets/walk#02.png": await png(7, 9, opaque(YELLOW)),
      "assets/walk#03.png": await png(7, 9, opaque([90, 90, 90, 255])),
      "assets/idle.gif": await GIFS["accumulate.gif"],
      "assets/packer.config.json": config({
        output: { dir: "../out", name: "sheet" },
        atlas: { powerOfTwo: false },
        animations: {
          animatedFiles: false,
          sequencePattern: "^(?<name>.+)#(?<index>\\d+)$",
          minSequenceLength: 3,
          defaultFrameDuration: 40,
        },
        manifests: [{ format: "pixi", file: "sheet/data.json", version: 7, includeAnimationMeta: false }],
      }),
    },
    steps: [{ args: ["pack", "assets"] }],
  }),

  "pack-anim-off": async () => {
    const assets: Record<string, Content> = {};
    await scene(assets);
    assets["packer.config.json"] = config({ output: { dir: "../out" }, animations: { auto: false } });
    return {
      files: Object.fromEntries(Object.entries(assets).map(([rel, content]) => [`assets/${rel}`, content])),
      steps: [{ args: ["pack", "assets"] }],
    };
  },

  "pack-gif": async () => ({
    files: Object.fromEntries(
      Object.entries(GIFS).map(([name, content]) => [`assets/${name}`, content as Content]),
    ),
    steps: [{ args: ["pack", "assets", "-o", "out", "--json"] }, { args: ["pack", "assets", "-o", "out", "--no-trim"] }],
  }),

  "formats-jpeg": async () => ({
    files: {
      "assets/baseline.jpg": await jpg(40, 30, (x, y) => [x * 6, y * 8, 120, 255]),
      "assets/progressive.jpg": await jpg(24, 24, (x, y) => [x * 10, 200 - y * 8, 60, 255], { progressive: true, quality: 60 }),
      "assets/grey.jpg": await raw(rgba(20, 16, (x, y) => [x * 12, y * 15, 0, 255]), 20, 16).toColourspace("b-w").jpeg().toBuffer(),
      "assets/tinted.png": await png(10, 10, opaque(RED)),
    },
    steps: [{ args: ["pack", "assets", "-o", "out"] }],
  }),

  "formats-webp": async () => ({
    files: {
      "assets/lossy.webp": await webp(32, 24, (x, y) => [x * 8, y * 10, 128, x < 6 ? 0 : 255], { quality: 80 }),
      "assets/lossless.webp": await webp(16, 16, withRect(CLEAR, [{ x: 3, y: 3, w: 9, h: 7, color: [10, 200, 90, 255] }]), { lossless: true }),
      "assets/anim.webp": await animation("webp", 9, 9, [
        withRect(CLEAR, [{ x: 1, y: 1, w: 5, h: 5, color: RED }]),
        withRect(CLEAR, [{ x: 3, y: 3, w: 5, h: 5, color: GREEN }]),
        withRect(CLEAR, [{ x: 2, y: 0, w: 3, h: 6, color: BLUE }]),
      ], [70, 0, 120]),
      "assets/packer.config.json": config({ output: { dir: "../out" }, atlas: { powerOfTwo: false } }),
    },
    steps: [{ args: ["pack", "assets", "--json"] }],
  }),

  "formats-png": async () => {
    const values = [0, 1, 255, 256, 257, 32767, 32768, 40000, 65279, 65280, 65535];
    return {
      files: {
        "assets/true16.png": png16(values.length, 2, (x, _y, c) => (c === 3 ? 65535 : values[(x + c * 3) % values.length])),
        "assets/palette.png": await raw(rgba(12, 8, (x) => [x * 20, 255 - x * 20, 90, x < 3 ? 0 : x < 6 ? 128 : 255]), 12, 8)
          .png({ palette: true, colours: 16, quality: 100, effort: 10, dither: 0 })
          .toBuffer(),
        "assets/ga.png": await raw(rgba(10, 6, (x) => [x * 25, 0, 0, x < 2 ? 0 : x < 5 ? 128 : 255]), 10, 6).toColourspace("b-w").png().toBuffer(),
        "assets/grey.png": await raw(rgba(8, 8, (x, y) => [x * 30, y * 30, 0, 255]), 8, 8).toColourspace("b-w").removeAlpha().png().toBuffer(),
        "assets/interlaced.png": await png(14, 10, (x, y) => (x + y) % 3 ? [0, 120, 240, 255] : CLEAR).then((data) => sharp(data).png({ progressive: true }).toBuffer()),
        "assets/zero.png": await png(6, 6, () => [12, 34, 56, 0]),
        "assets/dot.png": await png(1, 1, opaque([9, 8, 7, 255])),
        "assets/wide.png": await png(300, 100, (x, y) => [x % 256, y % 256, 7, x > 280 ? 0 : 255]),
        "assets/packer.config.json": config({ output: { dir: "../out" }, atlas: { powerOfTwo: false } }),
      },
      steps: [{ args: ["pack", "assets"] }],
    };
  },

  "errors-pack": async () => {
    const assets: Record<string, Content> = {};
    await blocks(assets, 0, 12);
    return {
      files: {
        "assets/big.png": await png(100, 100, opaque(RED)),
        "assets/only.png": await png(8, 8, opaque(RED)),
        "assets/empty/.keep": "",
        "anim/walk_001.png": await png(40, 40, opaque(GREEN)),
        "anim/walk_002.png": await png(40, 40, opaque(BLUE)),
        "anim/walk_003.png": await png(40, 40, opaque(YELLOW)),
        "broken/fake.png": Buffer.from("this is not an image"),
        "cfg/default.json": config({}),
        "cfg/tiny.json": config({ atlas: { maxWidth: 64, maxHeight: 64, powerOfTwo: false, padding: 0, extrude: 0 } }),
        "cfg/one-page.json": config({ atlas: { maxWidth: 64, maxHeight: 64, powerOfTwo: false, padding: 0, extrude: 0, maxPages: 1 }, animations: { auto: false } }),
        "cfg/jpg-only.json": config({ include: ["**/*.jpg"] }),
      },
      steps: [
        { args: ["pack", "nope"] },
        { args: ["pack", "assets/big.png"] },
        { args: ["pack", "broken", "-o", "out"] },
        { args: ["pack", "assets", "-c", "cfg/tiny.json"] },
        { args: ["pack", "anim", "-c", "cfg/tiny.json"] },
        { args: ["pack", "assets", "-c", "cfg/jpg-only.json"] },
        { args: ["pack", "assets/empty", "-o", "out"] },
        {
          args: ["pack", "blocks", "-c", "cfg/one-page.json"],
          add: Object.fromEntries(Object.entries(assets).map(([rel, c]) => [`blocks/${rel}`, c])),
        },
        { args: ["pack", "assets", "-c", "cfg/default.json", "--max-size", "50"] },
      ],
    };
  },

  "errors-config": async () => {
    return {
      files: {
        "assets/a.png": await png(8, 8, opaque(RED)),
        "cfg/bad.json": "{ not json",
        "cfg/not-object.json": "[1, 2]",
        "cfg/wrong-type.json": cfg({ atlas: { maxWidth: "2048" } }),
        "cfg/too-small.json": cfg({ atlas: { maxWidth: 8 } }),
        "cfg/too-big.json": cfg({ atlas: { maxPages: 5000 } }),
        "cfg/bad-enum.json": cfg({ atlas: { sort: "size" } }),
        "cfg/empty-string.json": cfg({ atlas: { pageNaming: "" } }),
        "cfg/empty-array.json": cfg({ include: [] }),
        "cfg/float-int.json": cfg({ atlas: { padding: 2.5 } }),
        "cfg/bad-format.json": cfg({ encode: { format: "webp" } }),
        "cfg/bad-manifest.json": cfg({ manifests: [{ format: "godot" }] }),
        "cfg/bad-manifest-option.json": cfg({ manifests: [{ format: "pixi", version: 3 }] }),
        "cfg/manifest-empty-name.json": cfg({ manifests: [{ format: "" }] }),
        "cfg/bad-pattern.json": cfg({ animations: { sequencePattern: "(" } }),
        "cfg/no-groups.json": cfg({ animations: { sequencePattern: "^\\d+$" } }),
        "cfg/multi.json": cfg({ atlas: { maxWidth: 1, allowRotation: "yes" }, concurrency: 0, output: { name: "" }, crop: { threshold: 999 } }),
      },
      steps: [
        "missing",
        "bad",
        "not-object",
        "wrong-type",
        "too-small",
        "too-big",
        "bad-enum",
        "empty-string",
        "empty-array",
        "float-int",
        "bad-format",
        "bad-manifest",
        "bad-manifest-option",
        "manifest-empty-name",
        "bad-pattern",
        "no-groups",
        "multi",
      ].map((name) => ({ args: ["pack", "assets", "-c", `cfg/${name}.json`] })),
    };
  },

  "name-collision": async () => ({
    files: {
      "assets/a.png": await png(6, 6, opaque(RED)),
      "assets/a.jpg": await jpg(6, 6, opaque(BLUE)),
      "assets/b.png": await png(6, 6, opaque(GREEN)),
      "cfg/no-index.json": cfg({ animations: { sequences: true } }),
    },
    steps: [
      { args: ["pack", "assets", "-o", "out"] },
      {
        args: ["pack", "assets", "-c", "cfg/no-index.json"],
        add: {
          "assets/c_1.png": await png(6, 6, opaque(YELLOW)),
          "assets/c_2.png": await png(6, 6, opaque(BLUE)),
          "cfg/no-index.json": config({ naming: { frameTemplate: "{name}" }, output: { dir: "../out2" } }),
        },
      },
    ],
  }),
};

function cfg(value: object): string {
  return JSON.stringify(value, null, 2);
}

// ---------------------------------------------------------------------------
// recording
// ---------------------------------------------------------------------------

function walk(root: string, dir = root): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walk(root, full));
    else out.push(relative(root, full).split("\\").join("/"));
  }
  return out.sort();
}

function write(root: string, files: Record<string, Content>): void {
  for (const [rel, content] of Object.entries(files)) {
    const target = join(root, rel);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, content);
  }
}

function normalize(text: string, root: string): string {
  return text
    .split(root)
    .join("<ROOT>")
    .replace(/<ROOT>[^\s"']*/g, (token) => token.split("\\").join("/"))
    .replace(/^(✓ )([^\n]*?)(: \d+ pages?\b)/m, (_m, head: string, label: string, tail: string) => `${head}${label.split("\\").join("/")}${tail}`)
    .replace(/^0\.0\.0$/gm, "<VERSION>")
    // AVIF is not decoded by the Rust port, so its default include pattern differs.
    .split("**/*.{jpg,jpeg,webp,gif,avif}")
    .join("<IMAGE_INCLUDE>")
    .replace(/\b[0-9a-f]{64}\b/g, "<HASH>")
    .replace(/\b\d+ ms\b/g, "<MS> ms")
    .replace(/"durationMs": \d+/g, '"durationMs": <MS>')
    .replace(/\b\d+(?:\.\d+)? (?:B|KB|MB|GB)\b/g, "<SIZE>")
    .replace(/[−+]\d+%/g, "<PCT>")
    .replace(/"atlasBytes": \d+/g, '"atlasBytes": <N>')
    .replace(/"bytes": \d+/g, '"bytes": <N>')
    .replace(/• codec  \w+/g, "• codec  <CODEC>")
    .replace(/^(Cannot (?:read|decode|encode) [^\n]*?: ) .*$/gm, "$1<REASON>")
    .replace(/^(Cannot load config [^\n]*?: ) .*$/gm, "$1<REASON>")
    .replace(/^(Invalid animations\.sequencePattern "[^\n]*": ) .*$/gm, "$1<REASON>");
}

async function record(name: string, build: Build): Promise<void> {
  const spec = await build();
  const root = mkdtempSync(join(tmpdir(), "jtp-parity-"));
  const realRoot = realpathSync(root);
  const provided = new Set(Object.keys(spec.files));
  const caseDir = join(CASES, name);
  const steps: unknown[] = [];

  rmSync(caseDir, { recursive: true, force: true });
  mkdirSync(caseDir, { recursive: true });
  write(root, spec.files);

  for (const [index, step] of spec.steps.entries()) {
    if (step.remove) for (const rel of step.remove) rmSync(join(root, rel));
    if (step.add) {
      write(root, step.add);
      write(join(caseDir, "steps", String(index)), step.add);
      for (const rel of Object.keys(step.add)) provided.add(rel);
    }

    const proc = Bun.spawn(["bun", CLI, ...step.args], { cwd: root, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
    const [stdout, stderr, code] = await Promise.all([
      new Response(proc.stdout).text(),
      new Response(proc.stderr).text(),
      proc.exited,
    ]);
    const stepDir = join(caseDir, "expected", `step-${index}`);
    mkdirSync(stepDir, { recursive: true });
    writeFileSync(join(stepDir, "stdout.txt"), normalize(stdout, realRoot));
    writeFileSync(join(stepDir, "stderr.txt"), normalize(stderr, realRoot));
    writeFileSync(join(stepDir, "exit_code"), `${code}\n`);
    steps.push({ args: step.args, ...(step.add ? { add: Object.keys(step.add).sort() } : {}), ...(step.remove ? { remove: step.remove } : {}) });
  }

  write(join(caseDir, "input"), spec.files);
  const tree = walk(root);
  writeFileSync(join(caseDir, "expected", "tree.txt"), `${tree.join("\n")}\n`);
  for (const rel of tree) {
    if (provided.has(rel)) continue;
    const target = join(caseDir, "expected", "output", rel);
    mkdirSync(dirname(target), { recursive: true });
    cpSync(join(root, rel), target);
  }
  writeFileSync(
    join(caseDir, "case.json"),
    `${JSON.stringify(
      { name, steps, pixelTolerance: spec.pixelTolerance ?? 0, skipOutputContent: spec.skipOutputContent ?? false },
      null,
      2,
    )}\n`,
  );
  rmSync(root, { recursive: true, force: true });
  console.log(`recorded ${name} (${spec.steps.length} steps, ${tree.length} files)`);
}

function hashFixtures(): void {
  const custom = JSON.parse(
    config({
      output: { dir: "out", name: "sheet" },
      atlas: { maxWidth: 512, padding: 0, sort: "name", pageNaming: "{name}-{page}.png" },
      crop: { threshold: 7 },
      animations: { defaultFrameDuration: 33.333, minSequenceLength: 4 },
      naming: { template: "{name}", frameTemplate: "{name}.{index}" },
      manifests: [{ format: "pixi", version: 8 }, { format: "pixi", file: "extra.json", includeAnimations: false }],
      concurrency: 3,
    }),
  );
  const parts = ["b/c.png:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef", "a.png:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"].sort();
  const fixtures = [
    { version: "0.0.0", config: DEFAULT_CONFIG, parts },
    { version: "1.2.3", config: custom, parts },
    { version: "0.0.0", config: custom, parts: [] },
  ].map((fixture) => ({ ...fixture, expected: sha256(fixture.version, stableStringify(fixture.config), ...fixture.parts) }));
  writeFileSync(join(REPO, "tests/parity/hash-fixtures.json"), `${JSON.stringify(fixtures, null, 2)}\n`);
  console.log(`recorded hash-fixtures.json (${fixtures.length})`);
}

for (const [name, build] of Object.entries(CASE_DEFS)) {
  if (only.size > 0 && !only.has(name)) continue;
  await record(name, build);
}
if (only.size === 0) hashFixtures();

// The hand-written GIFs must decode as intended before their output is trusted.
for (const [name, data] of Object.entries(GIFS)) {
  const meta = await sharp(data, { animated: true }).metadata();
  console.log(`gif ${name}: ${meta.width}x${meta.pageHeight} pages=${meta.pages} delay=${JSON.stringify(meta.delay)}`);
}
