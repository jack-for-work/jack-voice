# jack-voice

jack-voice is the GPL-3.0 Brainstorm speech engine. Jack starts it as a separate process and exchanges JSON requests and PCM frames over stdio. Each reply uses the selected voice throughout, including where the pronunciation changes languages. Models and styles are separate files supplied by the caller.

| Reply locale | Model and voice | Slow | Normal | Fast |
| --- | --- | ---: | ---: | ---: |
| `en` | Kokoro-82M FP32 af_heart | 1.0× | 1.3× | 1.35× |
| `nb-NO` | Canora Norwegian FP32 Ingrid | 1.3× | 1.4× | 1.43× |
| `pt-BR` | Canora Portuguese FP32 Beatriz | 1.15× | 1.35× | 1.42× |

jack-voice ships Windows x64, macOS arm64, and Linux x64. D1523 drops Intel macOS builds because Jack’s macOS app ships exclusively for Apple Silicon.

## Build and test

Use [proto 0.63.1](https://moonrepo.dev/docs/proto/install). Put `~/.proto/bin`, `~/.proto/shims`, and `~/.cargo/bin` on your PATH. The root `.prototools` pins Rust 1.100.0, Moon 2.6.4, CMake 3.31.8, and Ninja 1.12.1. Proto installs CMake from Kitware and Ninja from Ninja's upstream release through its [community tool registry](https://moonrepo.dev/docs/proto/plugins#community-plugins). Trust the checkout so proto will apply those community pins. Set `PROTO_BUILTIN_REGISTRY_NAMESPACE` and `MOON_BUILTIN_REGISTRY_NAMESPACE` to `titon`: moonrepo renamed itself, and the plugin address that both tools use by default refuses downloads.

Build on a host matching the target so CMake can run the eSpeak NG data compiler. Install Python 3.11 or newer as `python` and the native tools for your platform.

| Platform | Rust target | Native tools | Archive |
| --- | --- | --- | --- |
| Linux x64 | `x86_64-unknown-linux-gnu` | GCC, G++, glibc development headers and GNU binutils | `jack-voice-linux-x64.tar.gz` |
| macOS (Apple Silicon) | `aarch64-apple-darwin` | Xcode command-line tools, including Apple Clang, `otool` and `codesign`. The deployment target is macOS 13.4. | `jack-voice-macos-arm64.tar.gz` |
| Windows x64 | `x86_64-pc-windows-msvc` | Visual Studio 2026 C++ build tools (MSVC 14.52) and the Windows SDK. Run these commands in the x64 Developer PowerShell. | `jack-voice-windows-x64.zip` |

[Validate Code](.github/workflows/validate.yml) specifies the Debian 13 GCC, binutils and glibc versions. The statically linked glibc patch level changes only when the `libc6-dev` pin changes. When Debian drops the pinned package version, the Linux build fails. Update the pin in Validate and Build native archives to restore the build. The Linux release data installer uses Bash, curl, jq and GNU coreutils.

```sh
proto trust .
proto install
```

On Windows, compile the CPU-only ONNX Runtime archive before running Moon. The script verifies the 1.24.2 source pin and builds ORT and its native dependencies with the static MSVC CRT. The platform workflows cache this library by source, build settings and runner image. The archive bundling follows [Pyke's build recipe at `f267947`](https://github.com/pykeio/ort-artifacts/tree/f267947bba782f315bd667b9b2a607ab51363445/src/static-build).

```powershell
./scripts/build-onnxruntime-windows.ps1
```

Run the same Moon tasks on all platforms.

```sh
moon run :fmt-check :lint :test :build
moon run :check-archive :smoke
```

[Proto's Rust plugin](https://github.com/moonrepo/rust-plugin) delegates installation to rustup. Put rustup's shims on your PATH. Cargo manages intermediate build state and writes the executable and archive to `target/<rust-target>/release/`. The build links eSpeak NG and ONNX Runtime statically. Linux and macOS use Pyke's pinned CPU prebuilts. The build verifies the pinned eSpeak NG 1.52.0 source checksum, then compiles and embeds the dictionaries, voice definitions and shared phoneme tables. It also compiles the pinned ELD-C 0.4.0 language detector with its large database, which adds about 23 MB to the executable. Each process uses a private temporary data directory for the native loader. On Unix it also cleans up stale data directories under a verified per-user root.

The archive check verifies the file list and licence files and inspects the extracted executable's dependencies. Linux has no ELF interpreter or shared dependencies. Because glibc is linked statically, the Linux engine must not load the host's NSS modules, so it resolves TURN host names in Rust from `/etc/hosts` and `/etc/resolv.conf`. Validate runs the engine with a TURN host name in an Ubuntu 26.04 container to catch a mismatch with the host glibc. Windows uses a static C runtime and imports only Windows system DLLs. The executable embeds a UTF-8 process code page manifest so eSpeak NG can open non-ASCII data paths on Windows 10 version 1903 and later.

On macOS, the dependency check allows `/usr/lib/libSystem.B.dylib`, `/usr/lib/libobjc.A.dylib`, `/usr/lib/libc++.1.dylib` when listed by `otool -L`, and libraries inside `/System/Library/Frameworks/*.framework/`. These ship with macOS. Pyke's pinned ONNX Runtime archive includes CoreML support, which uses Apple's Objective-C runtime.

The smoke test loads the checked-in fixture model into the extracted executable and receives PCM. It measures the time from sending `cancel` to receiving `cancelled` in milliseconds and requires a response in under 100 ms.

### Release artifacts

The **Release artifacts** workflow builds one archive per platform and collects them in a single workflow artifact. A push of a `v*` tag publishes the bundle as a GitHub release. A manual run stages the bundle as a workflow artifact for verification.

Each platform archive contains one executable, LICENSE, NOTICE, THIRD_PARTY_NOTICES and RUST_STD_COPYRIGHT.html. The bundle also contains the matching jack-voice source, SHA-256-verified eSpeak NG, ELD-C and ONNX Runtime source archives, standalone notice files, and `SHA256SUMS` covering every other bundle file. Models and styles stay separate downloads.

On macOS the build adds and verifies an ad-hoc signature. The executable is unnotarized. Windows executables are unsigned. Jack verifies the executable's pinned size and SHA-256 before launching it. [The app download integration checks Gatekeeper behavior on macOS](https://github.com/jack-for-work/apps/issues/4870).

### Model tests

```sh
moon run :test-models
```

Run `python scripts/install-models.py` to prefetch the three FP32 models and six styles. The opt-in test exercises af_heart and am_puck in English, Ingrid and Lars in Bokmål, and Beatriz and pm_alex in Brazilian Portuguese.

The opt-in test uses the same release executable through stdio. It prepares the Norwegian lexicon and downloads absent model or style files from the pinned URLs in [models.json](models.json) and verifies the byte count and SHA-256 of downloads and cache hits. The default cache is `${XDG_CACHE_HOME:-$HOME/.cache}/jack-voice/models`. Set `JACK_VOICE_MODEL_CACHE` to reuse a cache elsewhere. Set `JACK_VOICE_AUDIT_DIR` to save Fast WAVs for the shootout's invented recognition prompts. The test prints size, time to first PCM frame and synthesis real-time factor for the invented prompt 02 for each voice. The reported medians are from three requests after one warm-up per voice. Model loading is outside the timed interval.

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

After updating `Cargo.lock`, run `cargo install cargo-about --version 0.9.3 --locked --features cli` and `python scripts/generate-crate-notices.py` to refresh the Rust crate licences in `THIRD_PARTY_NOTICES`. Validate checks the generated text for all three targets.

| Component | Licence and source |
| --- | --- |
| jack-voice | GPL-3.0. [Repository licence](LICENSE) |
| ONNX Runtime 1.24.2 CPU | MIT. Pyke supplies the Linux and macOS archives. Windows builds from the pinned upstream release commit mirrored by Pyke. [ONNX Runtime licence](https://github.com/pykeio/onnxruntime/blob/058787ceead760166e3c50a0a4cba8a833a6f53f/LICENSE), [third-party notices](https://github.com/pykeio/onnxruntime/blob/058787ceead760166e3c50a0a4cba8a833a6f53f/ThirdPartyNotices.txt) |
| eSpeak NG 1.52.0 code and language data | GPL-3.0-or-later, with separate Unicode terms for the UCD data, and upstream notices for portions under other terms. [Source and notices](https://github.com/espeak-ng/espeak-ng/tree/1.52.0), [GPL](https://github.com/espeak-ng/espeak-ng/blob/1.52.0/COPYING), [UCD terms](https://github.com/espeak-ng/espeak-ng/blob/1.52.0/COPYING.UCD) |
| ELD-C 0.4.0 code and large language database | Apache-2.0. [Source](https://github.com/nitotm/eldc/tree/4dbce73777891a96886b4648ffe2bfd5c763688d), [licence](https://github.com/nitotm/eldc/blob/4dbce73777891a96886b4648ffe2bfd5c763688d/LICENSE) |
| Rust standard library | MIT or Apache-2.0, with dependency notices in the bundled [Rust 1.100.0 copyright report](RUST_STD_COPYRIGHT.html) and [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES). |
| GNU glibc, libgcc, libstdc++ | glibc LGPL-2.1-or-later with exceptions for some files. libgcc and libstdc++ GPL-3.0-or-later with the GCC Runtime Library Exception. [glibc notices](https://sourceware.org/git/?p=glibc.git;a=blob;f=LICENSES;hb=refs/tags/glibc-2.41), [GCC exception](https://www.gnu.org/licenses/gcc-exception-3.1.html) |
| Rust engine crates | The generated Rust crate section of [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES) lists the runtime dependencies and their licences for all three targets. |
| Kokoro-82M FP32, af_heart, am_puck, pm_alex and tokenizer vocabulary | Apache-2.0. [Pinned model and voice repository](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/blob/1939ad2a8e416c0acfeecc08a694d14ef25f2231/README.md) |
| Canora Norwegian FP32, Ingrid, Lars and tokenizer vocabulary | Apache-2.0. [Pinned licence](https://huggingface.co/empiriolabsai/canora-norwegian/blob/1beb26bfd5ed3669614e02c874ac1d5209225490/LICENSE) |
| Canora Portuguese FP32, Beatriz and tokenizer vocabulary | Apache-2.0. [Pinned licence](https://huggingface.co/empiriolabsai/canora-portuguese/blob/31b9c7c904c196c84c530df7d3211e64dc8cd4b4/LICENSE) |
| NB Uttale 1.0, Standard East Norwegian written | CC0-1.0, Språkbanken. The archive has no licence file. [Pinned catalogue text](crates/engine/data/nb-uttale-catalogue.txt), [catalogue and download](https://www.nb.no/sprakbanken/ressurskatalog/en/oai-nb-no-sbr-79/) |
| English common words | CC BY-SA 4.0. wordfreq 3.1.1 English word forms. [Attribution and source](NOTICE) |
| Brazilian Portuguese words | CC BY 4.0. IME-USP Brazilian Portuguese word list. [Attribution and pinned licence](NOTICE) |

The phase 1 choices, pronunciation audit and sources are recorded in [shootout/RESULTS.md](https://github.com/jack-for-work/jack-voice/blob/spike/4973-shootout-v2/shootout/RESULTS.md).
