#!/bin/sh
# Installs the jtp binary from GitHub releases into ~/.local/bin (or $JTP_INSTALL).
#
#   curl -fsSL https://raw.githubusercontent.com/DamirLut/just-texture-packer/main/install.sh | sh
#   sh install.sh v0.1.0
set -eu

REPO="${JTP_REPO:-DamirLut/just-texture-packer}"
INSTALL_DIR="${JTP_INSTALL:-$HOME/.local/bin}"
VERSION="${1:-latest}"

case "$(uname -s)/$(uname -m)" in
  Darwin/arm64) target="aarch64-apple-darwin" ;;
  Darwin/x86_64) target="x86_64-apple-darwin" ;;
  Linux/x86_64) target="x86_64-unknown-linux-musl" ;;
  Linux/aarch64|Linux/arm64) target="aarch64-unknown-linux-musl" ;;
  *)
    echo "error: no prebuilt binary for $(uname -s)/$(uname -m)." >&2
    echo "       see https://github.com/$REPO#install for the other ways to install." >&2
    exit 1
    ;;
esac

archive="jtp-$target.tar.gz"
base="https://github.com/$REPO/releases"
if [ "$VERSION" = "latest" ]; then
  archive_url="$base/latest/download/$archive"
  sha_url="$base/latest/download/$archive.sha256"
else
  archive_url="$base/download/$VERSION/$archive"
  sha_url="$base/download/$VERSION/$archive.sha256"
fi

fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$2" "$1"
  else
    echo "error: need curl or wget to download $1" >&2
    exit 1
  fi
}

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "downloading $archive_url"
fetch "$archive_url" "$tmp/$archive"

if command -v sha256sum >/dev/null 2>&1 || command -v shasum >/dev/null 2>&1; then
  fetch "$sha_url" "$tmp/$archive.sha256"
  expected="$(cut -d' ' -f1 "$tmp/$archive.sha256")"
  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$tmp/$archive" | cut -d' ' -f1)"
  else
    actual="$(shasum -a 256 "$tmp/$archive" | cut -d' ' -f1)"
  fi
  if [ "$actual" != "$expected" ]; then
    echo "error: checksum mismatch for $archive (expected $expected, got $actual)" >&2
    exit 1
  fi
  echo "checksum ok"
else
  echo "warning: no sha256 tool found, skipping checksum verification" >&2
fi

tar xzf "$tmp/$archive" -C "$tmp"
mkdir -p "$INSTALL_DIR"
mv "$tmp/jtp" "$INSTALL_DIR/jtp"
chmod +x "$INSTALL_DIR/jtp"

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *)
    echo
    echo "note: $INSTALL_DIR is not on your PATH. Add it, for example:"
    echo "      echo 'export PATH=\"$INSTALL_DIR:\$PATH\"' >> ~/.zshrc   # or ~/.bashrc"
    ;;
esac

echo
"$INSTALL_DIR/jtp" --version
echo "installed to $INSTALL_DIR/jtp"
