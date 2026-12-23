#!/usr/bin/env bash
# Download the prebuilt kicad-pcb tools (kicad-check, kicad-quote, kicad-diff, kicad-batch,
# kicad-build) from a GitHub release into a directory, and print that directory.
#
#   scripts/install.sh [--version v0.1.1|latest] [--dir DIR]
#
# Works on Linux, macOS and Windows (Git Bash). Needs bash, curl, tar and a SHA-256 tool.
# KICAD_PCB_BASE_URL overrides the download location (used by the tests).
set -euo pipefail

version=latest
dir="${HOME:-.}/.kicad-pcb/bin"
while [ $# -gt 0 ]; do
  case "$1" in
    --version) version="$2"; shift 2 ;;
    --dir) dir="$2"; shift 2 ;;
    *) echo "usage: install.sh [--version vX.Y.Z|latest] [--dir DIR]" >&2; exit 2 ;;
  esac
done

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64)  target=x86_64-unknown-linux-musl; ext=tar.gz ;;
  Linux-aarch64) target=aarch64-unknown-linux-musl; ext=tar.gz ;;
  Darwin-arm64)  target=aarch64-apple-darwin; ext=tar.gz ;;
  Darwin-x86_64) target=x86_64-apple-darwin; ext=tar.gz ;;
  MINGW*|MSYS*|CYGWIN*) target=x86_64-pc-windows-msvc; ext=tar.gz ;;
  *) echo "no prebuilt kicad-pcb tools for $(uname -s) $(uname -m); build with cargo instead" >&2; exit 1 ;;
esac

repo=playplisp/kicad-pcb
if [ -n "${KICAD_PCB_BASE_URL:-}" ]; then
  base="$KICAD_PCB_BASE_URL"
elif [ "$version" = latest ]; then
  base="https://github.com/$repo/releases/latest/download"
else
  base="https://github.com/$repo/releases/download/$version"
fi

# Asset names carry the version, so look it up from the manifest that every release has.
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
curl -fsSL --retry 3 -o "$tmp/SHA256SUMS" "$base/SHA256SUMS"
asset="$(awk -v t="-$target.$ext" '{ sub(/^\*/, "", $2) } index($2, t) { print $2 }' "$tmp/SHA256SUMS" | head -n 1)"
if [ -z "$asset" ]; then
  echo "this release has no build for $target" >&2
  exit 1
fi
curl -fsSL --retry 3 -o "$tmp/$asset" "$base/$asset"

want="$(awk -v a="$asset" '{ sub(/^\*/, "", $2) } $2 == a { print $1 }' "$tmp/SHA256SUMS")"
if command -v sha256sum >/dev/null 2>&1; then
  got="$(sha256sum "$tmp/$asset" | awk '{ print $1 }')"
else
  got="$(shasum -a 256 "$tmp/$asset" | awk '{ print $1 }')"
fi
if [ "$want" != "$got" ]; then
  echo "checksum mismatch for $asset" >&2
  exit 1
fi

mkdir -p "$dir"
mkdir -p "$tmp/x"
tar -xzf "$tmp/$asset" -C "$tmp/x"
cp "$tmp"/x/*/kicad-* "$dir"/ 2>/dev/null || cp "$tmp"/x/kicad-* "$dir"/
chmod +x "$dir"/kicad-* 2>/dev/null || true
echo "kicad-pcb tools installed in $dir" >&2
echo "$dir"
