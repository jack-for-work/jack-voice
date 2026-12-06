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
