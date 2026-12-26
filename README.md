# just-texture-packer

Rust CLI that takes a folder of images, packs them into an optimized texture atlas and writes
engine manifests next to it (PixiJS 8 first). One static binary, no runtime dependencies.

- 🔍 scans a folder recursively, config lives in the folder root
- ✂️ crops transparent borders (`crop`), replicates edges (`extrude`), pads sprites
- 🎞️ turns GIFs / animated WebP and `name_001.png` sequences into **animations** automatically
- 🧩 MaxRects packing, multi-page atlases, power-of-two pages — deterministic output
- 🖼️ PNG pages, lossless truecolor
- 📄 format-neutral core: PixiJS spritesheets today, other engines next
- ✅ `--check` for CI, `--dry-run`, `--clean`
- 🖥️ `jtp-gui`, a desktop app: folder tree, live atlas preview, config editor — see [GUI](#gui)

A single `jtp` binary is about 1.7 MB. The predecessor was a Bun CLI built around `sharp`; its
`bun build --compile` output was 140 MB and could not load `sharp` at all. This port keeps the
same command line, the same reports and the same layout byte for byte — see
[Differences from the TypeScript version](#differences-from-the-typescript-version).

## Requirements

- Nothing at runtime: static binaries for macOS (Apple Silicon), Linux (x86_64 & arm64,
  musl) and Windows (x86_64 & arm64) are attached to every GitHub release.
- To build from source: Rust 1.88+ (`cargo build --release`). The GUI also needs the
  Raven library: [Building the GUI](#building-the-gui).

## Install

macOS & Linux — one command, installs to `~/.local/bin`:

```bash
curl -fsSL https://raw.githubusercontent.com/DamirLut/just-texture-packer/main/install.sh | sh
```

Windows — PowerShell, downloads the binary and adds it to the user PATH:

```powershell
irm https://raw.githubusercontent.com/DamirLut/just-texture-packer/main/install.ps1 | iex
```

Through a package manager (global install, like `bun i -g` was for the old CLI):

```bash
npm i -g just-texture-packer      # or: bun i -g just-texture-packer
cargo install just-texture-packer
```

Or grab an archive from
[Releases](https://github.com/DamirLut/just-texture-packer/releases): each one is a single
static binary (`jtp` / `jtp.exe`), with a `.sha256` checksum next to every asset.

```bash
tar xzf jtp-aarch64-apple-darwin.tar.gz && ./jtp --help
```

## Quick start

```bash
# 1. starter config in the assets folder root
jtp init ./assets

# 2. pack
jtp pack ./assets

# assets/packer.config.json -> ./atlas/{atlas.png,atlas.json}
```

```
input  /game/assets
output /game/assets/atlas
✓ packed 16 frames · 2 animations · 1 page → atlas
  atlas.png  32×1024 · 1.3 KB  (16 frames)
  atlas.json
  source 8.7 KB → atlas 1.3 KB (−85%) · 16 ms
  wrote 2 files
```

Output is colored in a terminal and plain when piped. `--clean` reports what it removed,
`--check` reports stale artifacts with the reason (sources or config changed since the last pack):

```
  ✗ artifacts are stale — sources or config changed since the last pack:
    atlas.png: differs
    atlas.json: differs
  wrote 1 file, removed 2 stale files: atlas-3.png, atlas-3.json
```

## CLI

```
jtp pack [dir] [options]     scan <dir>, pack, write atlas + manifests
jtp init [dir] [--force]     write a starter config (packer.config.json)
jtp help | jtp --version

  -c, --config <file>   config path (default: auto-discovered in <dir>)
  -o, --out <dir>       output directory (overrides config)
      --name <base>     atlas base name, e.g. atlas -> atlas.png / atlas.json
  -f, --format <ids>    manifest formats, comma separated (available: pixi)
      --max-size <WxH>  max page size, e.g. 2048x2048
      --padding <n>     transparent gap between sprites
      --extrude <n>     edge replication around sprites
      --no-trim         keep transparent borders (disable cropping)
      --no-animations   disable animation auto-detection
  -j, --jobs <n>        parallel decode/encode jobs
      --dry-run         compute everything, write nothing
      --check           exit code 3 when generated files are stale
      --clean           delete pages left over from a previous run
      --json            print the machine-readable report to stdout
  -v, --verbose / -q, --quiet
```

Exit codes: `0` ok, `1` config error, `2` image/pack error, `3` stale artifacts (`--check`).

### CI

```bash
jtp pack ./assets --check   # fails when the checked-in atlas is out of date
```

`--check` recomputes everything in memory and compares bytes against the files on disk.
The manifest also carries `meta.hash` (sources + config + packer version).

## Config

Auto-discovered in the input folder root, first match wins:
`packer.config.json` → `jtp.config.json` → `.jtp.json`.

```json
{
  "include": ["**/*.png", "**/*.{jpg,jpeg,webp,gif}"],
  "exclude": ["**/.*/**"],
  "inputs": [], // more folders and files, packed next to this one

  // resolved relative to the config file (absolute paths allowed)
  "output": { "dir": "../client/public/sprites", "name": "atlas" },

  "atlas": {
    "maxWidth": 2048,
    "maxHeight": 2048,
    "powerOfTwo": true,
    "padding": 2, // transparent gap between sprites
    "extrude": 1, // replicated edge pixels (anti-bleeding)
    "allowRotation": false, // 90° CW rotation when it saves space
    "sort": "area-desc", // area-desc | height-desc | width-desc | name
    "maxPages": 32,
    "pageNaming": "{name}{page}.png" // atlas.png, atlas-2.png, …
  },

  "crop": {
    "mode": "auto", // auto = trim transparent borders, none = keep as-is
    "threshold": 1, // alpha <= threshold is transparent
    "animations": "union" // union | per-frame (crop rect for animation frames)
  },

  "encode": {
    "format": "png",
    "png": { "compressionLevel": 9 } // 0–9; 0 = stored, 7–9 = smallest
  },

  "naming": {
    "template": "{path}", // ui/button.png -> ui/button
    "frameTemplate": "{name}_{index:03}" // hero/run -> hero/run_000
  },

  "animations": {
    "auto": true,
    "animatedFiles": true, // GIF / animated WebP -> animation
    "sequences": true, // name_001.png, name-002.png -> animation
    "sequencePattern": "^(?<name>.+?)[-_ .]?(?<index>\\d+)$",
    "minSequenceLength": 2,
    "defaultFrameDuration": 100 // ms, used for numbered sequences
  },

  "manifests": [{ "format": "pixi", "file": "atlas.json", "version": 8 }],

  "concurrency": 8
}
```

The file above is plain JSON with comments shown for readability — comment syntax itself is not
accepted; use `"//"`-free JSON (or keep notes in the repo README). Unknown keys are rejected:
a config that still carries `encode.png.palette` from the TypeScript days fails with
`Unrecognized key "palette"`.

Precedence: **CLI flags > config file > defaults**. Nested objects are deep-merged, arrays replaced.

### Inputs

`inputs` lists folders and files that are packed next to the folder of the config: sprites
a second project shares, a few files from somewhere else. Paths are relative to the config
file. A sprite keeps the path it has inside its own folder, so two inputs holding the same
path fail with both files named.

```json
"inputs": ["../shared", "../../art/hero.png"]
```

### Templates

| Placeholder             | Value                                                     |
| ----------------------- | --------------------------------------------------------- |
| `{path}`                | relative path without extension (`ui/button`)             |
| `{name}`                | file name without extension (`button`), or animation name |
| `{dir}`                 | parent folder (`ui`)                                      |
| `{ext}`                 | source extension (`png`)                                  |
| `{index}`, `{index:03}` | animation frame index, optional zero padding              |

Frame names must be unique; the packer fails with a hint if a template collides.

### Animations

| Source                         | Result                                                                      |
| ------------------------------ | --------------------------------------------------------------------------- |
| `hero/idle.gif` (8 frames)     | animation `hero/idle`, frames `hero/idle_000…007`, duration from GIF delays |
| `hero/run_001.png…003.png`     | animation `hero/run`, frames `hero/run_000…002`, 100 ms per frame           |
| `ui/button.png`                | sprite `ui/button`                                                          |
| multi-frame PNGs are not split | one sprite per file                                                         |

Animation frames are packed as a unit: an animation never spans two atlas pages.
If it cannot fit on one page you get a clear `PackError` hint instead of a broken spritesheet.

### Crop

`crop.mode: "auto"` finds the alpha bounding box of each frame:

- sprites are cropped per frame (`spriteSourceSize` records the offset),
- animation frames share one crop rect (`crop.animations: "union"`) so frames stay aligned;
  use `"per-frame"` for tighter (but individually offset) frames.

## Output

```
sprites/
  atlas.png      # page 1
  atlas-2.png    # page 2, when the sprites do not fit
  atlas.json     # PixiJS 8 spritesheet
  atlas-2.json   # pages 2+ manifest, linked via meta.related_multi_packs
```

Pixi manifest (abridged):

```json
{
  "frames": {
    "ui/button": {
      "frame": { "x": 0, "y": 0, "w": 20, "h": 20 },
      "rotated": false,
      "trimmed": true,
      "spriteSourceSize": { "x": 5, "y": 5, "w": 20, "h": 20 },
      "sourceSize": { "w": 32, "h": 32 }
    }
  },
  "animations": { "hero/idle": ["hero/idle_000", "hero/idle_001"] },
  "meta": {
    "app": "just-texture-packer",
    "version": "8",
    "image": "atlas.png",
    "format": "RGBA8888",
    "size": { "w": 32, "h": 1024 },
    "scale": "1",
    "animations": {
      "hero/idle": { "frames": 2, "duration": 160, "fps": 12.5 }
    },
    "generated": ["atlas.png", "atlas.json"],
    "hash": "…"
  }
}
```

## Differences from the TypeScript version

The port was verified against a golden corpus recorded from the TypeScript CLI
(17 cases: CLI parsing, init, packing, crop, rotation, multi-page, `--check`/`--clean`/`--json`,
every error path, JPEG/WebP/GIF/16-bit-PNG sources). Layout, manifests, reports and exit codes
match byte for byte, page pixels match exactly. The deliberate differences:

| Area                  | TypeScript                                       | Rust                                                  |
| --------------------- | ------------------------------------------------ | ----------------------------------------------------- |
| Binary                | Bun + sharp, 140 MB compiled                     | one static ~1.7 MB binary                             |
| PNG page bytes        | libpng (libvips)                                 | pure-Rust encoder; pixels identical, bytes differ     |
| JPEG / lossy WebP     | libjpeg-turbo / libwebp                          | pure-Rust decoders (this corpus decodes identically)  |
| 16-bit PNG            | libvips (high byte)                              | high byte, pixels identical                           |
| ICC / gamma profiles  | applied via lcms                                 | ignored, everything is treated as sRGB                |
| AVIF input            | decoded                                          | not supported; dropped from the default `include`     |
| `encode.png.palette`  | imagequant quantisation (+quality/effort/dither) | removed; pages are lossless truecolor                 |
| Unknown config keys   | silently dropped                                 | validation error `unknown key "palette"`              |
| Error texts           | zod / libvips / Bun wording                      | Rust-native messages (validation, decode, JSON parse) |
| Config formats        | `.ts` / `.js` / `.json`                          | JSON only (`packer.config.json`)                      |
| `init`                | `.ts` by default, `--json` for JSON              | always `packer.config.json`                           |
| `sequencePattern`     | JavaScript regex                                 | Rust `regex` syntax (no lookaround/backreferences)    |
| Pack without a config | failed with "No images found"                    | fixed: packs into the input folder                    |
| `--verbose`           | `• codec  sharp`                                 | `• codec  image`                                      |

A one-time `jtp pack` (or `--check` failing with `differs`) is expected on atlases generated by
the TypeScript version: `meta.hash` includes the packer version, and PNG bytes differ.

## GUI

`jtp-gui` is a desktop app around the same packer: the preview is what `jtp pack` writes.
The window has three panes: the folder on the left, the atlas in the middle, the config on
the right.

- **Open a folder** with `⌘O` / `Ctrl+O`, or drop one anywhere on the window. Its config is
  the `packer.config.json` in its root, created when the config is first saved.
- **Sources**: the folder as a tree, then every extra input as a second root. Files the pack
  uses are bright, the others are dimmed. Click a file to outline its frames on the page.
- **Preview**: the page exactly as it is written, every frame outlined; `‹ ›` walk through
  the pages. Scroll to pan, a mouse wheel or `−` / `+` to zoom, double click or `Fit` to
  fit. Hover a sprite for its name, its place and size on the page, what the trimming took
  away, and the frame drawn inside its source image.
- **Config**: every option of the config file with what it does and the TexturePacker setting
  it answers to. A change packs the preview again; what does not validate is marked under
  its field.
- **Drop a folder or image files** on the open window to pack them next to the open folder:
  they join the tree and the preview at once, and go into `inputs` when the config is saved.
- **Pack** (`⌘↩` / `Ctrl+Enter`) saves the config and writes the atlas, **Save config**
  (`⌘S` / `Ctrl+S`) only saves. The title ends with `•` while there are unsaved changes.

### Building the GUI

`gui/` is a workspace of its own: the CLI never depends on a GUI library. It is built on
[Raven](https://github.com/oscar-soirey/Raven); its native library is downloaded once from
the project's releases into `target/raven` and linked statically:

```bash
scripts/fetch-raven.sh
cargo build --release --manifest-path gui/Cargo.toml
gui/target/release/jtp-gui ./assets
```

Libraries are published for macOS (Apple Silicon), Linux (x86_64) and Windows (x64); on
Linux the X11 development package has to be installed (`libx11-dev` on Debian and Ubuntu).
So far the app has been built and run on macOS only.

## Development

```bash
cargo test          # unit tests + the golden parity corpus (tests/parity/cases)
cargo fmt
cargo clippy --all-targets

cargo test --manifest-path gui/Cargo.toml   # drives the GUI window: drops, hover, Pack
cargo fmt --manifest-path gui/Cargo.toml
cargo clippy --manifest-path gui/Cargo.toml --all-targets
```

`gui/tests/window.rs` needs a display; where there is none it says so and passes.

The parity corpus was recorded from the TypeScript CLI, which is preserved in the
`typescript-final` git tag together with the recorder (`tests/parity/record.ts` in that tag).
The harness (`tests/parity.rs`) rebuilds every case workspace, runs the binary and compares
stdout, stderr, exit codes, the output tree, manifest bytes and page pixels. Values that vary
by design (durations, file sizes, hashes, versions, decoder messages) are normalized on both sides.

## Limitations

- AVIF sources are rejected; PNG, JPEG, GIF, WebP (lossless, lossy, animated) are decoded.
- Pages are PNG only; WebP/AVIF pages and `@2x` scale variants are on the roadmap.
