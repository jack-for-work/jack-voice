# Brainstorm voice shootout

Run the phase 1 CPU comparison from this directory. The published evidence is in
[RESULTS.md](RESULTS.md), [v2 measurements](measurements-v2.json) and
[v1 measurements](measurements.json). Open
[listen/index.html](listen/index.html) from a local clone to compare the MP3s.
The page uses relative audio paths and works offline.

[V1](prompts.json) keeps the 30 software-development prompts byte-for-byte
from the first TTS spike. [V2](prompts-v2.json) contains the 30 invented
everyday-work prompts supplied for the follow-up. The listening page starts
with the Norwegian lexicon comparison, then shows the engine comparison,
male voices, the earlier lexicon, speaking speed, v2 and v1. English ZONOS
uses the same PTQ, KEEP-2 and speaker-encoder files,
Savannah reference codes, seed 42 and portable audio.cpp release. [#4973](https://github.com/jack-for-work/apps/issues/4973)
· [Original prompt fixture and benchmark](https://github.com/jack-for-work/apps/tree/e8d546df3e6ec4d8c4b0d0a06f83a87c2526e1a3/.spike/4869)
· [D1501](https://github.com/jack-for-work/apps/issues/693#issuecomment-7440727150)
· [D1502](https://github.com/jack-for-work/apps/issues/693#issuecomment-7441061712)

## Pins

- [models.json](models.json) records the exact revision, byte count, SHA-256,
  and licence source for every weight, voice, reference clip and companion
  file. The harness verifies bytes before use. The Bokmål reference is row 4
  of the NbAiLab LibriVox dataset at the pinned revision, from L1 narrator
  Kathrine Engan in *De tolv vildænder*. The signed CDN URL changes. The
  harness checks the row ID, revision and file hash. The pinned encoder
  generated the 192-float speaker embedding on cc-jack with SHA-256
  `313af5c441ee323b753d2fde8ea617889742ed48350b2e67a39f6625ca53301c`.
  [NbAiLab dataset and CC0 licence](https://huggingface.co/datasets/NbAiLab/nb-librivox/blob/2b3cbf4e20a393d845ab5234dfc1a6867299aa5c/README.md)
- [Audio.cpp v0.9.7](https://github.com/0xShug0/audio.cpp/releases/tag/v0.9.7),
  commit `b913f2e4cfc731eb97712af5545d80f3dbd68cad`. The Linux asset
  `audio-v0.9.7-bin-ubuntu-x64-cpu-portable.tar.gz` has SHA-256
  `32b0e038296de3ebc4aff83d8b24d8cea4f620c9a7420cfacf1914895d7027f5`.
  The Intel macOS asset `audio-v0.9.7-bin-macos-x64-metal.tar.gz` from the
  prior spike has SHA-256
  `0f9a802e43ac100f62704e50858c2d1373b4e7d4803c0f1f7cbdc3485ae3779c`.
- [Zyphra textnorm v0.3.2](https://github.com/Zyphra/zyphra-textnorm/tree/bc3157c0e213bed7ee608c36c4e102f76994383b),
  commit `bc3157c0e213bed7ee608c36c4e102f76994383b`. Build its checked-in
  `normalize` example with Cargo.lock, Rust 1.100.0 and the three language
  features below. The local executable SHA-256 was
  `5404ce8ae39d86fddc471854a76be3ff70839d2cc328985ab5fc20d012260015`.
  A debug binary checksum can differ with the build path.
- [Python wheel lock for cc-jack](pins/python-linux-x64.txt) includes
  Python bindings for GPL Piper 1.9.0 and Phonon 0.8.1, ONNX Runtime 1.23.2,
  NumPy 2.3.5 and their
  transitive pins. The run used CPython 3.13.5. Piper used the eSpeak NG bridge
  and data bundled in its wheel. The other phoneme front ends used Debian
  eSpeak NG 1.52.0+dfsg-5. Debian FFmpeg 7.1.5-0+deb13u1 encoded mono 64 kb/s MP3.
  [Debian audio package SHA-256](pins/debian-audio.sha256)

## Reproduce on Linux

Use a separate scratch directory for runtime tools, model downloads and logs.
Commands below assume `python3.13`, `uv`, `gh`, `cargo`, and the pinned
FFmpeg and eSpeak NG packages are available. A checkout-local extraction of
the Debian packages also works. In that case point `--ffmpeg` and
`--espeak` at the extracted executables and export `LD_LIBRARY_PATH` for the
extracted dependencies and `ESPEAK_DATA_PATH` for the extracted data directory.

```bash
export run_dir="$(realpath -m ../.scratch/4973)"
mkdir -p "$run_dir/audio"
scope() {
  systemd-run --user --scope -p MemoryMax=3G -p MemorySwapMax=0 \
    -p OOMPolicy=continue sh -c '
      cg=/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)
      timeout -k 5 "$0" "$@"
      rc=$?
      cat "$cg/memory.peak" "$cg/memory.events"
      exit "$rc"
    ' "$@"
}
archive=audio-v0.9.7-bin-ubuntu-x64-cpu-portable.tar.gz
scope 300 gh release download v0.9.7 -R 0xShug0/audio.cpp -p "$archive" -D "$run_dir/audio"
(cd "$run_dir/audio" && printf '%s  %s\n' \
  32b0e038296de3ebc4aff83d8b24d8cea4f620c9a7420cfacf1914895d7027f5 \
  "$archive" | sha256sum -c && scope 120 tar -xf "$archive")
scope 180 git clone --branch v0.3.2 --depth 1 https://github.com/Zyphra/zyphra-textnorm.git "$run_dir/textnorm"
test "$(git -C "$run_dir/textnorm" rev-parse HEAD)" = bc3157c0e213bed7ee608c36c4e102f76994383b
(cd "$run_dir/textnorm" && scope 600 cargo build --locked --jobs 4 \
  --example normalize --no-default-features --features lang-en,lang-nb,lang-pt,prepass)
uv venv --python 3.13 "$run_dir/venv"
scope 600 uv pip install --python "$run_dir/venv/bin/python" --require-hashes \
  -r pins/python-linux-x64.txt
export OPENBLAS_NUM_THREADS=1 MKL_NUM_THREADS=1 OMP_NUM_THREADS=4 PYTHONDONTWRITEBYTECODE=1
scope 1800 "$run_dir/venv/bin/python" run_serial.py --scratch "$run_dir" \
  --audio-bin "$run_dir/audio" --textnorm "$run_dir/textnorm/target/debug/examples/normalize"
python3 publish.py "$run_dir/runs"
```

Run a subset with `--group piper` or `--only piper-vox:nb-NO`. Model files
are removed once their last selected configuration finishes successfully.
The largest concurrently used model bundle in this comparison is about
1.16 GB. Failed runs keep their logs and verified downloads for diagnosis. Pass
`--resume` with the same scratch directory to continue after the last recorded take.
The native HTTP server listens on loopback on an ephemeral port and the
harness only terminates the server PID it started. The Linux RSS code reads
the kernel's high-water mark for that PID. The macOS Intel run needs a macOS
RSS collector before comparing ZONOS memory to this table.

## Measurements

Each row starts a fresh model process or creates a fresh session after the
verified download. File verification can warm the OS page cache. Load is
launch to HTTP ready for audio.cpp and imports plus session and voice
initialization for ONNX runners. Peak RSS is the measured process's high-water
mark through the three prompt-01 repetitions. Audio encoding occurs outside
those measurements. For ZONOS the RSS comes from the server process and the
separately invoked normalizer is outside its peak RSS. The ONNX process peak
includes its Python harness.

Download counts the weights, selected voice assets and model configuration
needed by each row. It excludes engine executables and the downloaded Canora and Supertonic frontend code.
Kitten's download includes each selected locale's full stock voice pack.
ZONOS Bokmål counts the incoming reference MP3. Speaker encoding is a one-time
preparation step before server launch.

TTFA is elapsed from the harness request to the first 16-bit PCM, including
leading silence and front-end work. For Piper, Canora, Kokoro and Kitten the first PCM block contains the first
complete sentence. Supertonic returns the whole request. Phonon streams
native PCM chunks via its Rust binding. RTF divides elapsed to the last PCM
byte by generated audio duration and excludes model load. Localized ZONOS
times include the external debug normalizer's process startup and normalization
per request. The samples record the exact normalized strings to distinguish
that route from the original English baseline. The table reports the median
of three prompt-01 takes. Sample 01 uses take 3, and the remaining prompts
each use one take. Piper inference can vary with ONNX sampling.

## Everyday work and life admin rerun

After the same dependency setup, run the v2 pack with the existing `scope`
wrapper. It writes to `samples-v2/` and `runs-v2/` and keeps the v1 assets and
measurements available for the listening page.

```bash
scope 3600 "$run_dir/venv/bin/python" run_serial.py --prompt-set v2 --resume \
  --scratch "$run_dir" --audio-bin "$run_dir/audio" \
  --textnorm "$run_dir/textnorm/target/debug/examples/normalize"
python3 publish.py --v2-runs "$run_dir/runs-v2"
```

V2 uses a fixture wordlist with longest matches at word boundaries. It sends
names and terms such as Gjensidige, Altinn, BankID, Brukskonto, Tromsø and
Finn to Bokmål when the reply locale differs. It also routes Rio and
Localiza through Brazilian Portuguese and terms such as `quick update`,
`one-pager`, `overview` and `Tesla Model Y` through English. The Bokmål
ending in `teamet` stays Bokmål and the `plan` in `backup-plan` stays Bokmål.
A foreign `BankID` span spells out the Norwegian letter names for ID.
The surrounding numbers and sentences stay in the reply locale. Each
routed take uses one voice for all spans in a sentence. The baseline lets
each engine apply its unmodified front end to the line in the reply locale.

[Measurements v2](measurements-v2.json) records every take’s timing and the
spans actually assigned to foreign-language rules. It also carries the
available pre-synthesis normalizer text or phonemes for comparing number
readings. English ZONOS receives raw text as in v1. The other two ZONOS
locales use Zyphra’s native grammar before text-token synthesis. Supertonic,
Phonon and ZONOS expose text inputs. Their mixed rows have only text baselines.

## Speaking-speed round

Run from `shootout/` with the same pinned environment, four inference
threads, and `scope` wrapper. Use a separate scratch directory for the
speed round. The harness checks that all three graphs shorten speech at
1.45× before rendering. It measures three passes over the three selected
v2 takes per voice at each speed and publishes the third pass as MP3.
The optional second command attaches recognition transcripts from the
pinned Whisper model described below.

```bash
speed_dir="$run_dir/speed"
scope 600 "$run_dir/venv/bin/python" speed_round.py --scratch "$speed_dir"
scope 480 "$run_dir/venv/bin/python" speed_round.py --scratch "$speed_dir" --audit-only
python3 publish.py
```

The round writes [measurements-speed.json](measurements-speed.json) and
[samples-speed/](samples-speed/). For a standalone Kokoro or Canora
benchmark use `benchmark.py --speed 1.15` with its usual arguments. The
default is `1.0`. Other rates get their own run directory and, by default,
their own sample directory.

## NB Uttale pronunciation spike

The audit reads the East Norwegian written-style CSV directly from the
verified [NB Uttale ZIP](nb-uttale-pins.json). It writes the per-term
coverage table, graph-neutral IPA measurements and a scratch-only sorted
map. The audition reads the audit, applies each target word's Norwegian
phones at the same boundaries in both takes, and uses the pinned FP32
voices at D1508 Normal speed. [Coverage audit](nb-uttale-coverage.md)
· [Invented listening sentences](nb-uttale-prompts.json)

Run from `shootout/` with the pinned tools and `scope` wrapper above.

```bash
nb_dir="$run_dir/nb-uttale"
mkdir -p "$nb_dir"
archive="$nb_dir/nb_uttale_leksika.zip"
scope 300 curl -fL -o "$archive" https://www.nb.no/sbfil/uttaleleksikon/nb_uttale_leksika.zip
scope 120 "$run_dir/venv/bin/python" nb_uttale.py --scratch "$nb_dir" --archive "$archive"
scope 600 "$run_dir/venv/bin/python" nb_uttale_round.py --scratch "$nb_dir"
python3 publish.py
```

The measurements preserve published IPA, converted IPA, all matching
spellings and pronunciations, eSpeak output, and the model inputs for
both takes. The controlled listening comparison applies neither the
hand overrides nor a G2P model to the nine target spans.
[NB Uttale measurements](measurements-nb-uttale.json)

## Through the engine

Build PR #1 at `3ad2e9eb260d8310eecce144c8e222069ba78250` in a detached
worktree with its pinned toolchain. The script sends v2 prompts to the
unchanged release binary over the version 1 stdio protocol. The diagnostic
replay uses a second build that logs the normalizer result, phonemes, graph
token IDs and waveform peaks before the limiter. The harness checks that
the replay returns byte-identical PCM. [PR #1](https://github.com/jack-for-work/jack-voice/pull/1)
· [Engine measurements](measurements-engine.json)

Run these commands from `shootout/` with the dependencies and `scope` wrapper above.

```bash
trace_patch="$(realpath engine-trace.patch)"
proof_dir="$(realpath -m ../.scratch/engine-voices)"
engine_tree="$proof_dir/pr1"
engine_head=3ad2e9eb260d8310eecce144c8e222069ba78250
git fetch origin pull/1/head
test "$(git rev-parse FETCH_HEAD)" = "$engine_head"
mkdir -p "$proof_dir"
git worktree add --detach "$engine_tree" "$engine_head"
(
  set -e
  cd "$engine_tree"
  binary=target/x86_64-unknown-linux-gnu/release/jack-voice
  scope 1200 env CARGO_BUILD_JOBS=4 moon run :build
  cp "$binary" "$proof_dir/jack-voice-pr1"
  git apply "$trace_patch"
  trap 'git apply -R "$trace_patch"' EXIT
  scope 600 env CARGO_BUILD_JOBS=4 moon run :build
  cp "$binary" "$proof_dir/jack-voice-trace"
  cp "$proof_dir/jack-voice-pr1" "$binary"
)
scope 600 "$run_dir/venv/bin/python" engine_round.py --scratch "$proof_dir" \
  --engine "$proof_dir/jack-voice-pr1" --trace-engine "$proof_dir/jack-voice-trace"
scope 480 "$run_dir/venv/bin/python" engine_round.py --scratch "$proof_dir" --audit-only
python3 publish.py
```

## Male-voice round

Run from `shootout/` with the pinned environment and `scope` wrapper above.
The harness runs v2 prompts 02, 05 and 08 for each voice on FP32 graphs at
the locale's Normal speed. It enables the lexicon on each prompt and adds
span routing where v2 marks the prompt as mixed. English uses eSpeak
`en-us`, with `en-gb` for `bm_george`. The graph files and individual voice
files are verified against [models.json](models.json).
[D1508](https://github.com/jack-for-work/apps/issues/693#issuecomment-7445472380)

```bash
male_dir="$run_dir/male-voices"
scope 600 "$run_dir/venv/bin/python" male_voice_round.py --scratch "$male_dir"
scope 480 "$run_dir/venv/bin/python" male_voice_round.py --scratch "$male_dir" --audit-only
python3 publish.py
```

The harness renders three passes, saves the third pass as MP3, and checks
the float waveform in all three passes before PCM conversion. The audit
adds a Whisper transcript for each published clip. Use `--resume` with the
same scratch and output paths to reuse completed voices after an interruption.
[Male-voice measurements](measurements-male-voices.json)

## Norwegian pronunciation lexicon

[lexicon-nb.json](lexicon-nb.json) gives hand-written IPA for seven public
Norwegian names and terms. The demo matches them case-insensitively at word
boundaries, including inside a span in the reply locale. Matches go directly
to IPA before the vendor front end or eSpeak handles the surrounding text.
Unknown symbols in a lexicon entry use the first available fallback in
[pronunciation.py](pronunciation.py). The measurements record every
fallback, which entries matched, and the phoneme strings after filtering to
the graph vocabulary. The standard front ends retain their existing behavior.

Run from `shootout/` with the pinned environment and `scope` wrapper above.
The demo renders prompt 02 in each v2 locale and both English controls. It
also extends the nine existing speed comparisons at 1.35× and 1.4×. It
records pre-conversion sample peaks and runs the same recognition spot check
on the new MP3s.

```bash
lexicon_dir="$run_dir/lexicon"
scope 600 "$run_dir/venv/bin/python" lexicon_round.py --scratch "$lexicon_dir"
scope 480 "$run_dir/venv/bin/python" lexicon_round.py --scratch "$lexicon_dir" --audit-only
python3 publish.py
```

[Lexicon measurements](measurements-lexicon.json) · [Speaking speed measurements](measurements-speed.json)

## V1 language spans

The detector in [frontend.py](frontend.py) uses a longest-first fixture
wordlist. It preserves the original sequence and routes English jargon,
initialisms and the English sentence to US English. All other spans use the
reply locale. The same voice receives every span's phones within a sentence.
Sentence boundaries are kept for chunk delivery. The splitter keeps the
Bokmål endings in `requesten`, `commiten` and `VPN-et` and joins them to the
English stems. The unstressed eSpeak `nb` endings follow `testen` and
`huset`. The first block of `HTTPS-forespørselen` is English and the second
block is Bokmål. The hyphen adds no phoneme. In routed spans, eSpeak reads
CI, HTTPS and VPN as explicit English letter names.

| Locale | Prompt | Spans routed to English |
| --- | --- | --- |
| nb-NO | 02 | the CI pipeline, release |
| nb-NO | 03 | pull request, deploy |
| nb-NO | 08 | rebase, merge-commit |
| nb-NO | 09 | We need to rerun the tests |
| nb-NO | 10 | HTTPS, VPN |
| pt-BR | 02 | pull request, deploy |
| pt-BR | 03 | pipeline, CI, release |
| pt-BR | 08 | rebase, commit, merge |
| pt-BR | 09 | We need to rerun the tests |
| pt-BR | 10 | HTTPS, VPN |

The baseline picks one phonemizer locale throughout the reply. The source
punctuation can split sentences and eSpeak may apply its own dictionary
rules. The Canora baseline uses the publisher's pinned normalization and
eSpeak front end. Kokoro and Kitten use the harness eSpeak front end for
both English and Portuguese, including the English comparison. Kitten's
published English front end also has a Misaki G2P route, which was outside
the measured configuration. The logs record resulting phones and symbols
absent from each synthesis vocabulary. A supported ID can still have weak
training coverage in a given locale.

Phonon and Supertonic also accept text tokens through their own front ends.
Supertonic uses 8 denoising steps and speed 1.05 in this run. Its M1 voice is
fixed across English and Portuguese.

ZONOS uses SuperBPE over text and has no input for language-tagged spans or
arbitrary IPA in the pinned runtime. Its non-English takes use the vendor
normalizer and the matched reference with the complete text. The listening
page marks routed takes as unavailable for the text-only models.

## Speech-recognition spot check

The optional diagnostic uses the same multilingual Whisper base checkpoint
as the first spike. Install `faster-whisper==1.2.1` and
`ctranslate2==4.9.2` into the harness environment under the same `scope`
wrapper. Run `scope 280 "$run_dir/venv/bin/python" spot_check.py "$run_dir"`.
The script decodes MP3 with FFmpeg and passes mono 16 kHz PCM to Whisper.
It uses CPU int8, four threads, beam size 1 and the selected reply locale.
The [Whisper pin](pins/whisper.json) records the model and its MIT licence.
The diagnostic checks selected prompts for recognizable words. Native
listeners assess accent, voice quality and acceptance of the five mixed
prompts.

Run the equivalent v2 diagnostic with
`scope 900 "$run_dir/venv/bin/python" spot_check.py "$run_dir" --prompt-set v2`.
It checks numeric prompts for a representative configuration per engine and
locale, and samples mixed takes for the routing shortlist. The recognizer
can normalize digits in its transcript, so use logged text or phonemes for
the difference between a cardinal date and an ordinal, or between digit
spellings that produce the same transcript.
