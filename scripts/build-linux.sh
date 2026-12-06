#!/usr/bin/env bash
set -euo pipefail

cargo build --locked --release
binary=target/x86_64-unknown-linux-gnu/release/jack-voice
ldd "$binary" || true
program_headers=$(readelf -lW "$binary")
dynamic_section=$(readelf -dW "$binary")
if [[ "$program_headers" == *INTERP* || "$dynamic_section" == *NEEDED* ]]; then
  printf '%s\n' 'The Linux release binary must have no interpreter or shared library dependencies.' >&2
  exit 1
fi

release_dir=$(dirname -- "$binary")
archive="$release_dir/jack-voice-linux-x64.tar.gz"
temporary=$(mktemp -- "$release_dir/.jack-voice-linux-x64.XXXXXX")
trap 'if [[ -e "$temporary" ]]; then unlink -- "$temporary"; fi' EXIT
tar --mtime=@0 --owner=0 --group=0 --numeric-owner -cf - \
    -C "$release_dir" jack-voice -C "$PWD" LICENSE NOTICE | gzip -n > "$temporary"
bash scripts/check-linux-archive.sh "$temporary"
chmod 0644 -- "$temporary"
mv -fT -- "$temporary" "$archive"
