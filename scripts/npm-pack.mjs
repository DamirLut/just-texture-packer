#!/usr/bin/env node
// Builds the npm distribution out of the release archives: one wrapper package
// plus one package per platform binary, then (with --publish) publishes them.
//
//   node scripts/npm-pack.mjs --dist dist --version 0.1.0 [--out npm-dist] [--publish]
//
// Without --publish it also smoke-tests the wrapper against the extracted binaries.

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const PKG = "just-texture-packer";
const REPO_URL = "https://github.com/DamirLut/just-texture-packer";

// release archive -> npm platform package. Linux ships static musl builds,
// so there is no gnu/musl split on npm.
const TARGETS = {
  "aarch64-apple-darwin": { pkg: `${PKG}-darwin-arm64`, os: ["darwin"], cpu: ["arm64"] },
  "x86_64-unknown-linux-musl": { pkg: `${PKG}-linux-x64`, os: ["linux"], cpu: ["x64"] },
  "aarch64-unknown-linux-musl": { pkg: `${PKG}-linux-arm64`, os: ["linux"], cpu: ["arm64"] },
  "x86_64-pc-windows-msvc": { pkg: `${PKG}-win32-x64`, os: ["win32"], cpu: ["x64"] },
  "aarch64-pc-windows-msvc": { pkg: `${PKG}-win32-arm64`, os: ["win32"], cpu: ["arm64"] },
};

const DESCRIPTION = "Pack a folder of images into an optimized texture atlas plus engine manifests (PixiJS first).";

function parseArgs(argv) {
  const args = {};
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--publish") args.publish = true;
    else args[argv[i]] = argv[++i];
  }
  for (const key of ["--dist", "--version", "--out"]) {
    if (!args[key]) throw new Error(`missing required argument ${key}`);
  }
  return {
    dist: path.resolve(args["--dist"]),
    version: args["--version"].replace(/^v/, ""),
    out: path.resolve(args["--out"]),
    publish: !!args.publish,
  };
}

function run(command, args, env) {
  const result = spawnSync(command, args, { stdio: "inherit", env: { ...process.env, ...env } });
  if (result.status !== 0) {
    throw new Error(`${command} ${args.join(" ")} failed with code ${result.status}`);
  }
}

function extractArchive(archive, dir) {
  fs.mkdirSync(dir, { recursive: true });
  if (archive.endsWith(".tar.gz")) {
    run("tar", ["xzf", archive, "-C", dir]);
  } else {
    run("unzip", ["-o", archive, "-d", dir]);
  }
}

function writeJson(file, value) {
  fs.writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
}

function buildPlatformPackages({ dist, version, out }) {
  const built = [];
  for (const [target, spec] of Object.entries(TARGETS)) {
    const archive = ["tar.gz", "zip"]
      .map((extension) => path.join(dist, `jtp-${target}.${extension}`))
      .find((file) => fs.existsSync(file));
    if (!archive) {
      console.error(`warning: no jtp-${target} archive in ${dist}, skipping ${spec.pkg}`);
      continue;
    }
    const dir = path.join(out, spec.pkg);
    extractArchive(archive, dir);
    const binary = path.join(dir, spec.os[0] === "win32" ? "jtp.exe" : "jtp");
    if (!fs.existsSync(binary)) throw new Error(`${archive} does not contain the jtp binary`);
    fs.chmodSync(binary, 0o755);
    writeJson(path.join(dir, "package.json"), {
      name: spec.pkg,
      version,
      description: `The jtp binary for ${target}.`,
      license: "MIT",
      repository: { type: "git", url: `git+${REPO_URL}.git` },
      os: spec.os,
      cpu: spec.cpu,
    });
    built.push({ target, spec, dir });
  }
  if (built.length === 0) throw new Error(`no jtp-*.tar.gz archives found in ${dist}`);
  return built;
}

function buildWrapperPackage({ version, out }, platforms) {
  const dir = path.join(out, PKG);
  fs.mkdirSync(path.join(dir, "bin"), { recursive: true });
  fs.copyFileSync(path.resolve(import.meta.dirname, "../npm/bin/jtp.js"), path.join(dir, "bin", "jtp.js"));
  const optionalDependencies = {};
  for (const { spec } of platforms) optionalDependencies[spec.pkg] = version;
  writeJson(path.join(dir, "package.json"), {
    name: PKG,
    version,
    description: DESCRIPTION,
    license: "MIT",
    repository: { type: "git", url: `git+${REPO_URL}.git` },
    homepage: REPO_URL,
    bin: { jtp: "bin/jtp.js" },
    files: ["bin"],
    engines: { node: ">=18" },
    optionalDependencies,
  });
  return dir;
}

function smokeTest({ out }, wrapperDir, platforms) {
  const smoke = path.join(out, "smoke");
  fs.rmSync(smoke, { recursive: true, force: true });
  fs.cpSync(wrapperDir, path.join(smoke, PKG), { recursive: true });
  fs.mkdirSync(path.join(smoke, "node_modules"));
  for (const { spec, dir } of platforms) {
    fs.symlinkSync(dir, path.join(smoke, "node_modules", spec.pkg), "dir");
  }
  const result = spawnSync(process.execPath, [path.join(smoke, PKG, "bin", "jtp.js"), "--version"], {
    encoding: "utf8",
  });
  if (result.status !== 0 || !result.stdout.includes(process.env.PACK_VERSION)) {
    throw new Error(`smoke test failed: ${result.stderr || result.stdout}`);
  }
  console.log(`smoke test ok: ${result.stdout.trim()}`);
}

const options = parseArgs(process.argv.slice(2));
process.env.PACK_VERSION = options.version;
fs.rmSync(options.out, { recursive: true, force: true });
fs.mkdirSync(options.out, { recursive: true });

const platforms = buildPlatformPackages(options);
const wrapperDir = buildWrapperPackage(options, platforms);

if (!options.publish) {
  smokeTest(options, wrapperDir, platforms);
}

console.log(`npm packages in ${options.out}:`);
for (const { spec } of platforms) console.log(`  ${spec.pkg}`);
console.log(`  ${PKG}`);

if (options.publish) {
  if (!process.env.NODE_AUTH_TOKEN) throw new Error("NODE_AUTH_TOKEN is not set");
  const packages = [...platforms.map(({ spec, dir }) => ({ name: spec.pkg, dir })), { name: PKG, dir: wrapperDir }];
  for (const { name, dir } of packages) {
    const published = spawnSync("npm", ["view", `${name}@${options.version}`, "version"], { encoding: "utf8" });
    if (published.status === 0) {
      console.log(`${name}@${options.version} is already published, skipping`);
      continue;
    }
    run("npm", ["publish", dir, "--access", "public", "--provenance"]);
  }
  console.log("published to npm");
}
