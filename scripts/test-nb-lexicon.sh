#!/usr/bin/env bash
set -euo pipefail

python3 -B -m unittest discover -s scripts -p 'test_prepare_language_data.py'
JACK_VOICE_NB_LEXICON="$(bash scripts/install-nb-lexicon.sh)"
export JACK_VOICE_NB_LEXICON
python3 scripts/platform-build.py cargo test --locked --release -p jack-voice-engine nb_names -- --ignored --nocapture --test-threads=1
