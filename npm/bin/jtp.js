#!/usr/bin/env node
"use strict";

// Launcher installed as the `jtp` bin. It finds the prebuilt binary in the
// platform package (installed as an optional dependency) and hands off to it.

const { spawn } = require("node:child_process");
const path = require("node:path");

const PKG = "just-texture-packer";

function packageName() {
  const { platform, arch } = process;
  if (platform === "darwin" || platform === "linux" || platform === "win32") {
    // Linux ships as static musl builds, so one package per architecture is enough.
    return `${PKG}-${platform}-${arch}`;
  }
  throw new Error(`${PKG} has no prebuilt binary for ${platform}-${arch}`);
}

function binaryPath() {
  const manifest = require.resolve(`${packageName()}/package.json`, { paths: [__dirname] });
  return path.join(path.dirname(manifest), process.platform === "win32" ? "jtp.exe" : "jtp");
}

let bin;
try {
  bin = binaryPath();
} catch {
  console.error(
    `error: ${PKG} has no binary for ${process.platform}-${process.arch}. ` +
      `If you installed through npm, the platform package was probably skipped — try reinstalling.`,
  );
  process.exit(1);
}

const child = spawn(bin, process.argv.slice(2), { stdio: "inherit" });
child.on("error", (err) => {
  console.error(`error: cannot run ${bin}: ${err.message}`);
  process.exit(1);
});
child.on("close", (code, signal) => {
  process.exit(code !== null && code !== undefined ? code : signal ? 1 : 0);
});

for (const signal of ["SIGINT", "SIGTERM"]) {
  process.on(signal, () => {
    child.kill(signal);
  });
}
