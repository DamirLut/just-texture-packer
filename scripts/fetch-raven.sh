#!/usr/bin/env sh
# Puts the Raven GUI library into target/raven/ for gui/ (jtp-gui) to link statically.
# gui/Cargo.toml names the version; this script only fetches the prebuilt package of the host.
#
#   scripts/fetch-raven.sh            first build, and after a Raven upgrade
#
# With RAVEN_LIB_DIR set (a Raven built from source, another target) there is nothing to do.

set -eu

repo=$(cd "$(dirname "$0")/.." && pwd)
manifest="$repo/gui/Cargo.toml"

if [ -n "${RAVEN_LIB_DIR:-}" ]; then
  echo "RAVEN_LIB_DIR is set, using $RAVEN_LIB_DIR"
  exit 0
fi

tag=$(sed -n 's/.*tag = "\(v[0-9][0-9.]*\)".*/\1/p' "$manifest")
if [ -z "$tag" ]; then
  echo "cannot find the Raven tag in $manifest" >&2
  exit 1
fi
version=${tag#v}

host=$(rustc -vV | sed -n 's/^host: //p')
case "$host" in
  aarch64-apple-darwin* | x86_64-apple-darwin*) asset=raven-macos-universal-static.tar.gz ;;
  x86_64-unknown-linux-gnu) asset=raven-linux-x64-static.tar.gz ;;
  x86_64-pc-windows-msvc) asset=raven-windows-msvc-x64-static.zip ;;
  x86_64-pc-windows-gnu) asset=raven-windows-mingw-x64-static.zip ;;
  *)
    echo "no prebuilt Raven for $host: build Raven from source and set RAVEN_LIB_DIR to its lib folder" >&2
    exit 1
    ;;
esac

dest="$repo/target/raven"
stamp="$dest/.fetched"
if [ -f "$stamp" ] && [ "$(cat "$stamp")" = "$asset $tag" ] && { [ -f "$dest/lib/libraven.a" ] || [ -f "$dest/lib/raven.lib" ]; }; then
  echo "Raven $version is already in $dest"
  exit 0
fi

base="https://github.com/oscar-soirey/Raven/releases/download/$tag"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo "downloading Raven $version ($asset)"
curl -fsSL -o "$work/$asset" "$base/$asset"
curl -fsSL -o "$work/SHA256SUMS.txt" "$base/SHA256SUMS.txt"

expected=$(grep " $asset\$" "$work/SHA256SUMS.txt" | cut -d' ' -f1)
if [ -z "$expected" ]; then
  echo "no checksum for $asset in SHA256SUMS.txt" >&2
  exit 1
fi
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$work/$asset" | cut -d' ' -f1)
else
  actual=$(shasum -a 256 "$work/$asset" | cut -d' ' -f1)
fi
if [ "$actual" != "$expected" ]; then
  echo "checksum mismatch for $asset: expected $expected, got $actual" >&2
  exit 1
fi

mkdir -p "$work/unpack"
case "$asset" in
  *.zip)
    # Git Bash has tar that cannot read a zip, and not always unzip: 7-Zip is
    # the fallback of the Windows runners.
    if command -v unzip >/dev/null 2>&1; then
      unzip -q "$work/$asset" -d "$work/unpack"
    elif command -v 7z >/dev/null 2>&1; then
      7z x -y -o"$work/unpack" "$work/$asset" >/dev/null
    else
      tar -xf "$work/$asset" -C "$work/unpack"
    fi
    ;;
  *) tar -xzf "$work/$asset" -C "$work/unpack" ;;
esac
root=$(find "$work/unpack" -mindepth 1 -maxdepth 1 -type d)
if [ ! -f "$root/lib/libraven.a" ] && [ ! -f "$root/lib/raven.lib" ]; then
  echo "$asset does not hold the library of Raven" >&2
  exit 1
fi

rm -rf "$dest"
mkdir -p "$dest"
cp -R "$root/." "$dest/"
echo "$asset $tag" > "$stamp"
echo "Raven $version is in $dest"
