#!/usr/bin/env bash
# Package the built tools: scripts/package.sh <tag> <target> <out-dir>
# Expects `cargo build --release -p kicad-demos [--target <target>]` to have run.
set -euo pipefail
tag="$1"; target="$2"; out="$3"
bin=target/release
[ -d "target/$target/release" ] && bin="target/$target/release"
name="kicad-pcb-$tag-$target"
mkdir -p "$out" "$out/$name"
for t in check quote diff batch build; do
  f="$bin/kicad-$t"; [ -f "$f.exe" ] && f="$f.exe"
  cp "$f" "$out/$name/"
done
cp LICENSE README.md "$out/$name/"
tar -czf "$out/$name.tar.gz" -C "$out" "$name"
rm -rf "$out/${name:?}"
