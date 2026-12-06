# jack-voice

jack-voice is the GPL-3.0 Brainstorm speech engine. Jack starts it as a separate Linux x64 process and exchanges JSON requests and PCM frames over stdio. Each reply uses the selected voice throughout, including where the pronunciation changes languages. Models and styles are separate files supplied by the caller.

| Reply locale | Model and voice | Slow | Normal | Fast |
| --- | --- | ---: | ---: | ---: |
| `en` | Kokoro-82M FP32 af_heart | 1.0× | 1.3× | 1.4× |
| `nb-NO` | Canora Norwegian FP32 Ingrid | 1.3× | 1.4× | 1.45× |
| `pt-BR` | Canora Portuguese FP32 Beatriz | 1.15× | 1.35× | 1.5× |

## Build and test on Linux x64

Use [proto 0.63.1](https://moonrepo.dev/docs/proto/install). Put `~/.proto/bin`, `~/.proto/shims`, and `~/.cargo/bin` on your PATH. The root `.prototools` pins Rust 1.100.0, Moon 2.6.4, CMake 3.31.8, and Ninja 1.12.1. Proto installs CMake from Kitware and Ninja from Ninja's upstream release through its [community tool registry](https://moonrepo.dev/docs/proto/plugins#community-plugins). Trust the checkout so proto will apply those community pins.

The native tools come from Debian 13. The release data installer uses Bash, curl, jq and the GNU coreutils. Python 3 builds the release data and runs the converter tests. The build uses GCC and G++ 14.2.0 (Debian `gcc-14` and `g++-14` at `14.2.0-19`), GNU binutils 2.44 (`2.44-3`), and glibc 2.41 from `libc6-dev`. Install the `build-essential`, `ca-certificates`, `curl`, `git`, `jq`, `python3` and `xz-utils` packages as in [Validate Code](.github/workflows/validate.yml).

```sh
proto trust .
proto install
moon run :fmt-check :lint :test :build
```

[Proto's Rust plugin](https://github.com/moonrepo/rust-plugin) delegates installation to rustup and bootstraps rustup if it is missing. The installed Rust binaries live in rustup's toolchains, and cargo and rustc resolve through rustup's shims in `~/.cargo/bin`. This was verified with `rustc --version`, `rustup component list --installed`, and `rustup target list --installed`. The checked-in `rust-toolchain.toml` selects the exact release, includes rustfmt and Clippy, and selects `x86_64-unknown-linux-gnu`. Moon inherits the Rust pin from proto. CI uses the same proto and Moon commands after setup-toolchain installs proto.

The release executable is `target/x86_64-unknown-linux-gnu/release/jack-voice`. The build checks `ldd` and ELF dependencies. It also produces `target/x86_64-unknown-linux-gnu/release/jack-voice-linux-x64.tar.gz` with the executable, LICENSE, and NOTICE. The release links ORT's pinned CPU archives through `ort`, the GNU runtime archives, and eSpeak NG statically. The build verifies the SHA-256 of the pinned eSpeak NG 1.52.0 commit archive, then compiles and embeds the dictionaries, voice definitions and shared phoneme tables. Each process creates a private temporary data directory for eSpeak's native loader. It removes its directory on exit and cleans up prior engine directories whose processes no longer hold a lease. If the shared parent fails the ownership or permissions check, the engine logs a warning and uses a private random directory.

Moon caches check results and can restore the release executable locally. Cargo manages its intermediate `target` state. Moon fingerprints the native tools, keeps cache state per checkout, and excludes model tests from the task cache because the local model cache is external state.

```sh
moon run :test-models
```

The opt-in test uses the same release executable through stdio. It prepares the Norwegian lexicon and downloads absent model or style files from the pinned URLs in [models.json](models.json) and verifies the byte count and SHA-256 of downloads and cache hits. The default cache is `${XDG_CACHE_HOME:-$HOME/.cache}/jack-voice/models`. Set `JACK_VOICE_MODEL_CACHE` to reuse a cache elsewhere. Set `JACK_VOICE_AUDIT_DIR` to save Fast WAVs for the shootout's invented recognition prompts. The test prints size, time to first PCM frame and synthesis real-time factor for the invented prompt 02 in each locale. The reported medians are from three requests after one warm-up per locale. Model loading is outside the timed interval.

## Protocol and front end

See [PROTOCOL.md](PROTOCOL.md) for the versioned requests and PCM framing. The engine omits code, URLs, emails, network addresses, tables, struck text, footnotes and math. The bare brand domain `finn.no` is pronounced as FINN. The engine expands numbers, amounts, clocks and dates in the reply locale. A sample-level limiter uses 5 ms of look-ahead, a 75 ms release and a 0.98 full-scale ceiling across the entire request.

Bare lowercase hostnames must end in a delegated top-level domain. A path, query, fragment or port also lets the engine recognize a mixed-case host. The engine preserves common filename extensions and expands supported abbreviations. Domain checks use a checked-in [IANA TLD snapshot](crates/engine/data/iana-tlds.txt).

### Norwegian pronunciation and routing

Install the prebuilt map from the [NB Uttale data release](https://github.com/jack-for-work/jack-voice/releases/tag/data-nb-uttale-1.0) alongside the voice models. The release retains its original asset alongside the revised map. The installer uses the current asset URL, byte count and SHA-256 in [models.json](models.json) to verify the download before replacing the cached map with a mode-0644 file.

```sh
bash scripts/install-nb-lexicon.sh
moon run :test-nb-lexicon
```

Anonymous downloads work once the repository is public. The installer supports authenticated downloads while the repository is private. Set `JACK_VOICE_GITHUB_TOKEN` to a token with read access to repository contents. Python and the source ZIP are build inputs for maintainers who regenerate the release, alongside the pins in [models.json](models.json). Run `python3 scripts/prepare_language_data.py` for the source conversion.

The engine checks the compressed asset's SHA-256 when it opens the default map at `nb-uttale/east-written.tsv.gz` in `JACK_VOICE_MODEL_CACHE`, which defaults to `${XDG_CACHE_HOME:-$HOME/.cache}/jack-voice/models`. It computes 32-bit row offsets once in a background thread. Building the offsets from the verified map avoids a second file that would need to match the installed asset. The `ready` response is independent of indexing. The first speech request waits for the map if indexing is still in progress. A bad default map logs a warning and speech uses hand overrides and eSpeak. An explicit `JACK_VOICE_NB_LEXICON` path is checked for valid gzip and sorted rows at startup, and invalid or missing files fail startup. The loaded assets work offline during synthesis.

Norwegian lookup uses hand overrides, then exact or case-folded NB Uttale matches, then compounds, and then eSpeak NG. The released UTF-8 TSV groups case-folded keys, preserves spellings and alternate readings, and ranks function words first, then verbs, adjectives and adverbs ahead of nouns. It prefers more-attested variants within each group and resolves ties by CSV order. Abbreviation expansions are removed. Compounds use parts of at least three letters, may use linking `s` or `e`, and prefer fewer parts then the longest leftmost part. A later part's first primary stress becomes secondary stress. For Bokmål synthesis, dictionary stress moves to the vowel in the position used by eSpeak, and common grammar words lose stress within a phrase. Vowel length and stress on isolated or phrase-final words are preserved. A phrase-final grammar word whose preferred entry is unstressed uses a stressed alternate when available. The engine also applies vocabulary-dependent substitutions such as `ʉ → u`, `ʏ → y`, `ɭ → l`, `l̩ → əl` and `n̩ → ən`.

English and Portuguese replies protect words from their language lists. Norwegian letters, hand overrides and capitalized mid-sentence names in the Norwegian name fixture take precedence. At sentence start, a capitalized word can use an exact NB Uttale entry or a listed Norwegian name reading if the reply language has no match. In Portuguese replies, a word on the English list switches to English if it is absent from the Brazilian Portuguese dictionary and is lowercase or capitalized mid-sentence. An uncommon lowercase dictionary word can route to Norwegian at six or more letters. A compound supplies Norwegian routing evidence if it contains æ, ø or å, has a linking letter, or contains an uncommon part in the reply locale. A split into common English words stays in the reply language. In Bokmål the engine checks short English phrases before individual words and routes hyphenated parts independently, while retaining hand overrides such as `BankID-en`. Set `JACK_VOICE_LOG=debug` to log each word or phrase with its routing reason on stderr.

The opt-in model test also checks that all ten invented Bokmål prompts together stay within five percent of their Normal-speed audio length on main. Validate Code runs the downloaded lexicon regression and caches the verified release map. Set `JACK_VOICE_BENCH=1` for lookup timings. Run `python3 scripts/prepare_language_data.py --frequency-lists` to regenerate the checked-in word lists. Their source licences and attributions are in [NOTICE](NOTICE).

## Licences

| Component | Licence and source |
| --- | --- |
| jack-voice | GPL-3.0. [Repository licence](LICENSE) |
| ONNX Runtime 1.24.2 CPU | MIT. The pinned `ort-sys` archive is from Pyke. [ONNX Runtime licence](https://github.com/microsoft/onnxruntime/blob/v1.24.2/LICENSE), [third-party notices](https://github.com/microsoft/onnxruntime/blob/v1.24.2/ThirdPartyNotices.txt) |
| eSpeak NG 1.52.0 code and language data | GPL-3.0-or-later, with separate Unicode terms for the UCD data, and upstream notices for portions under other terms. [Source and notices](https://github.com/espeak-ng/espeak-ng/tree/1.52.0), [GPL](https://github.com/espeak-ng/espeak-ng/blob/1.52.0/COPYING), [UCD terms](https://github.com/espeak-ng/espeak-ng/blob/1.52.0/COPYING.UCD) |
| Rust standard library | MIT or Apache-2.0, with [Rust third-party notices](https://github.com/rust-lang/rust/blob/1.100.0/COPYRIGHT). |
| GNU glibc, libgcc, libstdc++ | glibc LGPL-2.1-or-later with exceptions for some files. libgcc and libstdc++ GPL-3.0-or-later with the GCC Runtime Library Exception. [glibc notices](https://sourceware.org/git/?p=glibc.git;a=blob;f=LICENSES;hb=refs/tags/glibc-2.41), [GCC exception](https://www.gnu.org/licenses/gcc-exception-3.1.html) |
| Rust engine crates | See `cargo metadata --locked` for the package-level licences pinned by [Cargo.lock](Cargo.lock). `ort` and `ort-sys` are MIT or Apache-2.0. Markdown parsing (`pulldown-cmark`) and number spelling (`n2words`) are MIT. Other linked crates use MIT or Apache-2.0, with also available Unlicense, Zlib and LLVM-exception terms and Unicode-3.0 for Unicode data. |
| Kokoro-82M FP32, af_heart and tokenizer vocabulary | Apache-2.0. [Pinned model and voice repository](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/blob/1939ad2a8e416c0acfeecc08a694d14ef25f2231/README.md) |
| Canora Norwegian FP32, Ingrid and tokenizer vocabulary | Apache-2.0. [Pinned licence](https://huggingface.co/empiriolabsai/canora-norwegian/blob/1beb26bfd5ed3669614e02c874ac1d5209225490/LICENSE) |
| Canora Portuguese FP32, Beatriz and tokenizer vocabulary | Apache-2.0. [Pinned licence](https://huggingface.co/empiriolabsai/canora-portuguese/blob/31b9c7c904c196c84c530df7d3211e64dc8cd4b4/LICENSE) |
| NB Uttale 1.0, Standard East Norwegian written | CC0-1.0, Språkbanken. The archive has no licence file. [Pinned catalogue text](crates/engine/data/nb-uttale-catalogue.txt), [catalogue and download](https://www.nb.no/sprakbanken/ressurskatalog/en/oai-nb-no-sbr-79/) |
| English common words | CC BY-SA 4.0. wordfreq 3.1.1 English word forms. [Attribution and source](NOTICE) |
| Brazilian Portuguese words | CC BY 4.0. IME-USP Brazilian Portuguese word list. [Attribution and pinned licence](NOTICE) |

The phase 1 choices, pronunciation audit and sources are recorded in [shootout/RESULTS.md](https://github.com/jack-for-work/jack-voice/blob/spike/4973-shootout-v2/shootout/RESULTS.md). macOS, Windows, signing, notarization, release automation and integration into Jack are separate work.
