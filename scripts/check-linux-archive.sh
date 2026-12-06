#!/usr/bin/env bash
set -euo pipefail

archive=${1:-target/x86_64-unknown-linux-gnu/release/jack-voice-linux-x64.tar.gz}
tar -xzOf "$archive" NOTICE | cmp -- NOTICE -
