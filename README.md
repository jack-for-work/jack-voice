# jack-voice

jack-voice is the GPL-3.0 Brainstorm speech engine. Jack starts it as a separate Linux x64 process and exchanges JSON requests and PCM frames over stdio. Each reply uses the selected voice throughout, including where the pronunciation changes languages. Models and styles are separate files supplied by the caller.

| Reply locale | Model and voice | Slow | Normal | Fast |
| --- | --- | ---: | ---: | ---: |
| `en` | Kokoro-82M FP32 af_heart | 1.0× | 1.3× | 1.4× |
| `nb-NO` | Canora Norwegian FP32 Ingrid | 1.3× | 1.4× | 1.45× |
| `pt-BR` | Canora Portuguese FP32 Beatriz | 1.15× | 1.35× | 1.5× |

## Build and test on Linux x64

Use [proto 0.63.1](https://moonrepo.dev/docs/proto/install). Put `~/.proto/bin`, `~/.proto/shims`, and `~/.cargo/bin` on your PATH. The root `.prototools` pins Rust 1.100.0, Moon 2.6.4, CMake 3.31.8, and Ninja 1.12.1. Proto installs CMake from Kitware and Ninja from Ninja's upstream release through its [community tool registry](https://moonrepo.dev/docs/proto/plugins#community-plugins). Trust the checkout so proto will apply those community pins.

The native tools come from Debian 13. Python 3 and curl prepare the language data at install and test time. The build uses GCC and G++ 14.2.0 (Debian `gcc-14` and `g++-14` at `14.2.0-19`), GNU binutils 2.44 (`2.44-3`), and glibc 2.41 from `libc6-dev`. Install the `build-essential`, `ca-certificates`, `curl`, `git`, and `xz-utils` packages as in [Validate Code](.github/workflows/validate.yml).

```sh
proto trust .
proto install
moon run :fmt-check :lint :test :build
```

[Proto's Rust plugin](https://github.com/moonrepo/rust-plugin) delegates installation to rustup and bootstraps rustup if it is missing. The installed Rust binaries live in rustup's toolchains, and cargo and rustc resolve through rustup's shims in `~/.cargo/bin`. This was verified with `rustc --version`, `rustup component list --installed`, and `rustup target list --installed`. The checked-in `rust-toolchain.toml` selects the exact release, includes rustfmt and Clippy, and selects `x86_64-unknown-linux-gnu`. Moon inherits the Rust pin from proto. CI uses the same proto and Moon commands after setup-toolchain installs proto.

The release executable is `target/x86_64-unknown-linux-gnu/release/jack-voice`. The build checks `ldd` and ELF dependencies. The release links ORT's pinned CPU archives through `ort`, the GNU runtime archives, and eSpeak NG statically. The build verifies the SHA-256 of the pinned eSpeak NG 1.52.0 commit archive, then compiles and embeds the dictionaries, voice definitions and shared phoneme tables. Each process creates a private temporary data directory for eSpeak's native loader. It removes its directory on exit and cleans up prior engine directories whose processes no longer hold a lease. If the shared parent fails the ownership or permissions check, the engine logs a warning and uses a private random directory.

Moon caches check results and can restore the release executable locally. Cargo manages its intermediate `target` state. Moon fingerprints the native tools, keeps cache state per checkout, and excludes model tests from the task cache because the local model cache is external state.

```sh
moon run :test-models
```

The opt-in test uses the same release executable through stdio. It prepares the Norwegian lexicon and downloads absent model or style files from the pinned URLs in [models.json](models.json) and verifies the byte count and SHA-256 of downloads and cache hits. The default cache is `${XDG_CACHE_HOME:-$HOME/.cache}/jack-voice/models`. Set `JACK_VOICE_MODEL_CACHE` to reuse a cache elsewhere. Set `JACK_VOICE_AUDIT_DIR` to save Fast WAVs for the shootout's invented recognition prompts. The test prints size, time to first PCM frame and synthesis real-time factor for the invented prompt 02 in each locale. The reported medians are from three requests after one warm-up per locale. Model loading is outside the timed interval.

## Protocol and front end

See [PROTOCOL.md](PROTOCOL.md) for the versioned requests and PCM framing. The engine omits code, URLs, emails, network addresses, tables, struck text, footnotes and math. The bare brand domain `finn.no` is pronounced as FINN. The engine expands numbers, amounts, clocks and dates in the reply locale. A sample-level limiter uses 5 ms of look-ahead, a 75 ms release and a 0.98 full-scale ceiling across the entire request.

Bare lowercase hostnames must end in a delegated top-level domain. A path, query, fragment or port also lets the engine recognize a mixed-case host. The engine preserves common filename extensions and expands supported abbreviations. Domain checks use a checked-in [IANA TLD snapshot](crates/engine/data/iana-tlds.txt).

### Norwegian pronunciation and routing

Prepare the separate Norwegian data asset alongside the voice models. The installer verifies the source ZIP, converts the Standard East Norwegian written CSV, and verifies the result against [models.json](models.json). It retains distinct IPA readings per spelling in a reproducible gzip of a UTF-8 TSV, sorted by Unicode case-folded key and then original spelling.

```sh
python3 scripts/prepare_language_data.py
moon run :test-nb-lexicon
```

The engine loads the map once at startup and builds 32-bit row offsets in memory. It uses `nb-uttale/east-written.tsv.gz` in `JACK_VOICE_MODEL_CACHE`, which defaults to `${XDG_CACHE_HOME:-$HOME/.cache}/jack-voice/models`. Set `JACK_VOICE_NB_LEXICON` to an explicit path for packaged data. An explicit path that is missing or invalid fails at startup. With an absent default map, the engine can still use hand overrides and eSpeak. During speech, eSpeak and the loaded assets operate offline.

For a Norwegian word the engine tries the hand overrides, then exact and case-folded NB Uttale matches, then known compounds, and finally eSpeak NG. A spelling with multiple readings uses the first IPA variant in sorted order. Compound parts have at least three letters and may be joined by `s` or `e`. The engine prefers the fewest parts and then the longest leftmost part, keeping stress in the first part. It folds phones as needed for the target graph, including `ʉ → u`, `ʏ → y`, `ɭ → l`, and syllabic `l̩ → əl` and `n̩ → ən`.

English and Portuguese replies retain their common words. Other words can route to Norwegian if a lexicon match has an initial capital or contains æ, ø or å, or if the word splits into known Norwegian parts. In Bokmål, Norwegian dictionary and compound matches take priority over the English frequency list. Portuguese replies also use the English list for English words absent from the Portuguese list that have no Norwegian routing evidence. The top 20,000 source rows per locale form the common-word lists. Set `JACK_VOICE_LOG=debug` to include each word and the reason for its language and pronunciation on stderr.

The downloaded lexicon regression runs under Validate Code. GitHub Actions caches the prepared map by its manifest and converter. Set `JACK_VOICE_BENCH=1` for lookup timings from the release test. Use `python3 scripts/prepare_language_data.py --frequency-lists` to regenerate the checked-in frequency lists from their pinned sources.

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
| English common words | CC BY 3.0. Extracted words from the first 20,000 frequency-ranked entries in hackerb9's gwordlist, based on Google Books Ngram Viewer. The words were case-folded, deduplicated and sorted. [Source and terms](https://github.com/hackerb9/gwordlist/blob/5e9902468ab09802474884c3df00d77463e5cb24/README.md#what-can-this-data-be-used-for), [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/), [Google Books Ngram Viewer](https://books.google.com/ngrams) |
| Brazilian Portuguese common words | CC BY 4.0. Extracted words from the first 20,000 frequency-ranked entries in palavras-ptbr by Gerson Locci, with data from Leipzig Corpora Collection. The words were case-folded, deduplicated and sorted. [Source and credits](https://github.com/gelocci/palavras-ptbr/blob/2e47282acf77fce64da939a401e51698a32f4a22/CREDITOS.md), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |

The phase 1 choices, pronunciation audit and sources are recorded in [shootout/RESULTS.md](https://github.com/jack-for-work/jack-voice/blob/spike/4973-shootout-v2/shootout/RESULTS.md). macOS, Windows, signing, notarization, release automation and integration into Jack are separate work.
