#!/usr/bin/env bash
set -euo pipefail

python3 -B -m unittest discover -s scripts -p 'test_prepare_language_data.py'
JACK_VOICE_NB_LEXICON="$(python3 -B scripts/prepare_language_data.py)"
export JACK_VOICE_NB_LEXICON
cargo test --locked --release -p jack-voice-engine nb_names -- --ignored --nocapture
