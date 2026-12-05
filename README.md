# jack-voice

jack-voice is the GPL-3.0 Brainstorm speech engine. Jack starts it as a separate Linux x64 process and exchanges JSON requests and PCM frames over stdio. Each reply uses the selected voice throughout, including where the pronunciation changes languages. Models and styles are separate files supplied by the caller.

| Reply locale | Model and voice | Slow | Normal | Fast |
| --- | --- | ---: | ---: | ---: |
| `en` | Kokoro-82M FP32 af_heart | 1.0× | 1.3× | 1.4× |
| `nb-NO` | Canora Norwegian FP32 Ingrid | 1.3× | 1.4× | 1.45× |
| `pt-BR` | Canora Portuguese FP32 Beatriz | 1.15× | 1.35× | 1.5× |

## Build and test on Linux x64

Use [proto 0.63.1](https://moonrepo.dev/docs/proto/install). Put `~/.proto/bin`, `~/.proto/shims`, and `~/.cargo/bin` on your PATH. The root `.prototools` pins Rust 1.100.0, Moon 2.6.4, CMake 3.31.8, and Ninja 1.12.1. Proto installs CMake from Kitware and Ninja from Ninja's upstream release through its [community tool registry](https://moonrepo.dev/docs/proto/plugins#community-plugins). Trust the checkout so proto will apply those community pins.

The native tools come from Debian 13. The build uses GCC and G++ 14.2.0 (Debian `gcc-14` and `g++-14` at `14.2.0-19`), GNU binutils 2.44 (`2.44-3`), and glibc 2.41 from `libc6-dev`. Install the `build-essential`, `ca-certificates`, `curl`, `git`, and `xz-utils` packages as in [Validate Code](.github/workflows/validate.yml).

```sh
proto trust .
proto install
moon run :fmt-check :lint :test :build
```

[Proto's Rust plugin](https://github.com/moonrepo/rust-plugin) delegates installation to rustup and bootstraps rustup if it is missing. The installed Rust binaries live in rustup's toolchains, and cargo and rustc resolve through rustup's shims in `~/.cargo/bin`. This was verified with `rustc --version`, `rustup component list --installed`, and `rustup target list --installed`. The checked-in `rust-toolchain.toml` selects the exact release, includes rustfmt and Clippy, and selects `x86_64-unknown-linux-gnu`. Moon inherits the Rust pin from proto. CI uses the same proto and Moon commands after setup-toolchain installs proto.

The release executable is `target/x86_64-unknown-linux-gnu/release/jack-voice`. The build checks `ldd` and ELF dependencies. The release links ORT's pinned CPU archives through `ort`, the GNU runtime archives, and eSpeak NG statically. Installing the executable requires no eSpeak data package. The build compiles the three dictionaries from eSpeak NG 1.52.0 source, SHA-256 verifies the source archive, and embeds the dictionaries, voice definitions and shared phoneme tables. At runtime eSpeak reads its files from a private temporary directory, which the engine removes when it closes. Embedding the files keeps the executable portable as a single file while using eSpeak's native data loader.

Moon caches check results and can restore the release executable locally. Cargo manages its intermediate `target` state. Moon fingerprints the native tools, keeps cache state per checkout, and excludes model tests from the task cache because the local model cache is external state.

```sh
moon run :test-models
```

The opt-in test uses the same release executable through stdio. It downloads absent model or style files from the pinned URLs in [models.json](tests/fixtures/models.json) and verifies the byte count and SHA-256 of downloads and cache hits. The default cache is `${XDG_CACHE_HOME:-$HOME/.cache}/jack-voice/models`. Set `JACK_VOICE_MODEL_CACHE` to reuse a cache elsewhere. Set `JACK_VOICE_AUDIT_DIR` to save Fast WAVs for the shootout's invented recognition prompts. The test prints size, time to first PCM frame and synthesis real-time factor for the invented prompt 02 in each locale. The reported medians are from three requests after one warm-up per locale. Model loading is outside the timed interval.

## Protocol and front end

See [PROTOCOL.md](PROTOCOL.md) for the versioned `load`, `speak` and `cancel` requests and PCM framing. The engine removes Markdown formatting and omits code blocks, inline code, URLs and tables. It expands numbers, amounts, clock times and dates in the reply locale before applying the whole-word Norwegian pronunciation lexicon. Language routing uses the shootout's word and phrase rules for code switching. The tokenizer folds eSpeak IPA into the selected graph's vocabulary and logs substitutions such as `ʉ → u` on stderr. It uses a 0.98 full-scale peak limiter before converting each chunk to PCM16.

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

The phase 1 choices, pronunciation audit and sources are recorded in [shootout/RESULTS.md](https://github.com/jack-for-work/jack-voice/blob/spike/4973-shootout-v2/shootout/RESULTS.md). macOS, Windows, signing, notarization, release automation and integration into Jack are separate work.
