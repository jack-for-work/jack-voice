use crate::{
    Cancellation, Locale, Speed, Synthesizer, audio::SAMPLE_RATE, espeak::Espeak, frontend,
    nb_uttale::NbUttale,
};
use anyhow::{Context, Result, ensure};
use ort::session::{Session, builder::GraphOptimizationLevel};
use ort::value::{Tensor, TensorElementType, TensorRef};
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
};

const STYLE_WIDTH: usize = 256;
// Kokoro's 512 positions include two padding tokens.
const MAX_PHONES: usize = 510;
const EARLY_CONTINUATION_BYTES: usize = 14;
const CONTINUATION_GROWTH_BYTES: usize = 12;
const MAX_CONTINUATION_BYTES: usize = 96;
const JOIN_MARGIN: usize = SAMPLE_RATE as usize * 12 / 1000;
const QUIET: f32 = 0.01; // -40 dBFS

struct Voice {
    session: Session,
    style: Vec<f32>,
}

#[derive(Default)]
pub struct Engine {
    voices: HashMap<Locale, Voice>,
    espeak: Option<Espeak>,
    nb: NbUttale,
    nb_loading: Option<JoinHandle<NbUttale>>,
    debug_routing: bool,
}

impl Engine {
    pub fn new() -> Result<Self> {
        let mut nb = NbUttale::default();
        let mut nb_loading = None;
        if let Some(path) = env::var_os("JACK_VOICE_NB_LEXICON") {
            nb = NbUttale::load(Path::new(&path))?;
        } else if let Some(path) = installed_nb_map() {
            nb_loading = match thread::Builder::new()
                .name("nb-uttale".into())
                .spawn(move || {
                    match path.try_exists() {
                        Ok(false) => return NbUttale::default(),
                        Ok(true) => {}
                        Err(error) => {
                            eprintln!(
                                "jack-voice: warning: cannot find NB Uttale map {path:?}: {error}"
                            );
                            return NbUttale::default();
                        }
                    }
                    NbUttale::load_pinned(&path).unwrap_or_else(|error| {
                        eprintln!("jack-voice: warning: {error:#}; using eSpeak fallback");
                        NbUttale::default()
                    })
                }) {
                Ok(thread) => Some(thread),
                Err(error) => {
                    eprintln!("jack-voice: warning: could not start NB Uttale loader: {error}");
                    None
                }
            };
        }
        Ok(Self {
            espeak: Some(Espeak::new()?),
            nb,
            nb_loading,
            debug_routing: env::var("JACK_VOICE_LOG").is_ok_and(|level| level == "debug"),
            ..Self::default()
        })
    }
}

impl Synthesizer for Engine {
    fn load(&mut self, locale: Locale, model: &Path, voice: &Path) -> Result<()> {
        let bytes = fs::read(voice).with_context(|| format!("read voice {voice:?}"))?;
        ensure!(
            !bytes.is_empty() && bytes.len().is_multiple_of(STYLE_WIDTH * size_of::<f32>()),
            "voice must contain complete 256-element FP32 little-endian style vectors"
        );
        let style: Vec<_> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes))
            .collect();
        ensure!(
            style.iter().all(|value| value.is_finite()),
            "voice contains non-finite values"
        );

        let session = Session::builder()?
            .with_intra_threads(4)
            .map_err(ort::Error::<()>::from)?
            .with_inter_threads(1)
            .map_err(ort::Error::<()>::from)?
            .with_optimization_level(GraphOptimizationLevel::All)
            .map_err(ort::Error::<()>::from)?
            .commit_from_file(model)
            .with_context(|| format!("load ONNX model {model:?}"))?;
        let inputs = session.inputs();
        ensure!(
            inputs.len() == 3
                && [
                    ("input_ids", TensorElementType::Int64),
                    ("style", TensorElementType::Float32),
                    ("speed", TensorElementType::Float32)
                ]
                .iter()
                .all(|(name, element)| inputs.iter().any(|input| {
                    input.name() == *name && input.dtype().tensor_type() == Some(*element)
                }))
                && session.outputs().first().is_some_and(|output| {
                    output.dtype().tensor_type() == Some(TensorElementType::Float32)
                }),
            "model must have Kokoro input_ids, style and speed tensors and an FP32 waveform"
        );
        if self.espeak.is_none() {
            self.espeak = Some(Espeak::new()?);
        }
        self.voices.insert(locale, Voice { session, style });
        Ok(())
    }

    fn speak(
        &mut self,
        locale: Locale,
        text: &str,
        speed: Speed,
        cancellation: &Cancellation,
        emit: &mut dyn FnMut(&[f32]) -> bool,
    ) -> Result<()> {
        let logging = if self.debug_routing {
            frontend::PhonemeLogging::Routing
        } else {
            frontend::PhonemeLogging::Substitutions
        };
        self.speak_with_logging(locale, text, speed, cancellation, emit, logging)
    }

    fn speak_for_webrtc(
        &mut self,
        locale: Locale,
        text: &str,
        speed: Speed,
        cancellation: &Cancellation,
        emit: &mut dyn FnMut(&[f32]) -> bool,
    ) -> Result<()> {
        self.speak_with_logging(
            locale,
            text,
            speed,
            cancellation,
            emit,
            frontend::PhonemeLogging::Silent,
        )
    }
}

impl Engine {
    fn speak_with_logging(
        &mut self,
        locale: Locale,
        text: &str,
        speed: Speed,
        cancellation: &Cancellation,
        emit: &mut dyn FnMut(&[f32]) -> bool,
        logging: frontend::PhonemeLogging,
    ) -> Result<()> {
        let voice = self
            .voices
            .get_mut(&locale)
            .context("load this reply locale before speaking")?;
        let espeak = self
            .espeak
            .as_ref()
            .expect("a loaded voice has a phonemizer");
        let text = frontend::speech_ready(text, locale);
        let mut first = true;
        let mut continuation_limit = EARLY_CONTINUATION_BYTES;
        'sentences: for mut remaining in frontend::chunks(&text, locale) {
            if cancellation.is_cancelled() {
                break;
            }
            if let Some(loading) = self.nb_loading.take() {
                self.nb = loading.join().unwrap_or_else(|_| {
                    eprintln!("jack-voice: warning: NB Uttale loader exited unexpectedly");
                    NbUttale::default()
                });
                if cancellation.is_cancelled() {
                    break;
                }
            }
            let mut starts_sentence = true;
            while !remaining.is_empty() {
                if cancellation.is_cancelled() {
                    break 'sentences;
                }
                let end = if first {
                    frontend::first_chunk_end(remaining, locale)
                } else {
                    frontend::continuation_end(remaining, locale, continuation_limit)
                };
                let (span, tail) = remaining.split_at(end.unwrap_or(remaining.len()));
                remaining = tail.trim_start();
                let phones =
                    frontend::phonemize(espeak, &self.nb, span, locale, logging, starts_sentence)?
                        .ids;
                let parts = if phones.len() <= MAX_PHONES {
                    vec![phones]
                } else {
                    split_oversized(span, cancellation, |text, initial| {
                        frontend::phonemize(
                            espeak,
                            &self.nb,
                            text,
                            locale,
                            frontend::PhonemeLogging::Silent,
                            starts_sentence && initial,
                        )
                        .map(|phones| phones.ids)
                    })?
                };
                let part_count = parts.len();
                for (index, phones) in parts.into_iter().enumerate() {
                    if cancellation.is_cancelled() {
                        break 'sentences;
                    }
                    if phones.is_empty() {
                        continue;
                    }
                    let result = voice.synthesize(phones, locale.multiplier(speed), cancellation);
                    if cancellation.is_cancelled()
                        || !emit(trim_join(
                            &result?,
                            !starts_sentence || index > 0,
                            !remaining.is_empty() || index + 1 < part_count,
                        ))
                    {
                        break 'sentences;
                    }
                    // Start the next inference while the audio already emitted can play.
                    if first {
                        first = false;
                    } else {
                        let growth = (span.len() / 2).min(CONTINUATION_GROWTH_BYTES);
                        continuation_limit =
                            (continuation_limit + growth).min(MAX_CONTINUATION_BYTES);
                    }
                }
                starts_sentence = false;
            }
        }
        Ok(())
    }
}

impl Voice {
    fn synthesize(
        &mut self,
        phones: Vec<i64>,
        speed: f32,
        cancellation: &Cancellation,
    ) -> Result<Vec<f32>> {
        cancellation.infer(|options| {
            let row = (phones.len() - 1).min(self.style.len() / STYLE_WIDTH - 1);
            let mut ids = Vec::with_capacity(phones.len() + 2);
            ids.push(0);
            ids.extend(phones);
            ids.push(0);
            let style = &self.style[row * STYLE_WIDTH..(row + 1) * STYLE_WIDTH];
            let inputs = ort::inputs! {
                "input_ids" => Tensor::from_array(([1, ids.len()], ids))?,
                "style" => TensorRef::from_array_view(([1, STYLE_WIDTH], style))?,
                "speed" => Tensor::from_array(([1], vec![speed]))?,
            };
            let outputs = self.session.run_with_options(inputs, options)?;
            let (_, samples) = outputs[0].try_extract_tensor::<f32>()?;
            Ok(samples.to_vec())
        })
    }
}

fn split_oversized(
    sentence: &str,
    cancellation: &Cancellation,
    mut phonemize: impl FnMut(&str, bool) -> Result<Vec<i64>>,
) -> Result<Vec<Vec<i64>>> {
    let boundaries: Vec<_> = frontend::split_points(sentence).collect();
    let mut remaining = boundaries.as_slice();
    let mut parts = Vec::new();
    let mut start = 0;
    while !remaining.is_empty() && !cancellation.is_cancelled() {
        let mut encode_prefix = |offset| {
            if cancellation.is_cancelled() {
                Ok(Vec::new())
            } else {
                phonemize(sentence[start..offset].trim_start(), start == 0)
            }
        };
        // Bound the search window so very long unpunctuated replies remain linear in input size.
        let (mut low, mut high) = (0, remaining.len().min(MAX_PHONES + 1));
        let mut fit = None;
        while low < high {
            let middle = (low + high) / 2;
            let phones = encode_prefix(remaining[middle].0)?;
            if phones.len() <= MAX_PHONES {
                fit = Some((middle, phones));
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        let (mut index, mut phones) = match fit {
            Some(fit) => fit,
            None => (0, encode_prefix(remaining[0].0)?),
        };
        if remaining[index].0 != sentence.len() {
            // Prefer a clause, then a word outside a quotation. Verify the actual token count
            // because phonemization can change with the context at either side of the cut.
            'preferred: for preferred in [frontend::Break::Clause, frontend::Break::Word] {
                for (candidate, &(offset, kind)) in remaining[..=index].iter().enumerate().rev() {
                    if kind != preferred {
                        continue;
                    }
                    if candidate == index {
                        break 'preferred;
                    }
                    let candidate_phones = encode_prefix(offset)?;
                    if !candidate_phones.is_empty() && candidate_phones.len() <= MAX_PHONES {
                        index = candidate;
                        phones = candidate_phones;
                        break 'preferred;
                    }
                }
            }
        }
        match phones.len() {
            0 => {}
            1..=MAX_PHONES => parts.push(phones),
            // A single unbroken word can exceed the model window too.
            _ => parts.extend(phones.chunks(MAX_PHONES).map(<[i64]>::to_vec)),
        }
        start = remaining[index].0;
        remaining = &remaining[index + 1..];
    }
    Ok(parts)
}

fn trim_join(samples: &[f32], trim_start: bool, trim_end: bool) -> &[f32] {
    let start = if trim_start {
        samples
            .iter()
            .position(|sample| sample.abs() >= QUIET)
            .map_or(samples.len(), |start| start.saturating_sub(JOIN_MARGIN))
    } else {
        0
    };
    let end = if trim_end {
        samples
            .iter()
            .rposition(|sample| sample.abs() >= QUIET)
            .map_or(start, |end| (end + 1 + JOIN_MARGIN).min(samples.len()))
    } else {
        samples.len()
    };
    &samples[start..end]
}

fn installed_nb_map() -> Option<PathBuf> {
    let cache = env::var_os("JACK_VOICE_MODEL_CACHE")
        .map(PathBuf::from)
        .or_else(|| {
            let base = env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
            Some(base.join("jack-voice/models"))
        })?;
    Some(cache.join("nb-uttale/east-written.tsv.gz"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn synthesis_keeps_function_words_with_their_phrases() {
        let directory = tempfile::tempdir().unwrap();
        let model = directory.path().join("input-ids.onnx");
        let voice = directory.path().join("style.bin");
        // The test graph casts input_ids into its waveform output, exposing what each inference saw.
        fs::write(
            &model,
            include_bytes!("../../../tests/fixtures/input-ids-as-waveform.onnx"),
        )
        .unwrap();
        fs::write(&voice, [0_u8; STYLE_WIDTH * size_of::<f32>()]).unwrap();
        let mut engine = Engine::default();
        engine.load(Locale::En, &model, &voice).unwrap();

        for (text, phrase) in [
            (
                "Let me check which cameras you have in the setup first.",
                "in the setup",
            ),
            (
                "I'll fetch the token directly with the system Python instead.",
                "with the system Python",
            ),
            (
                "Look for the app named \"Tapo: Cameras Control\" in settings.",
                "\"Tapo: Cameras Control\"",
            ),
            (
                "The new camera is ready to connect and you can open the settings from your phone to change the recording schedule before you leave for the weekend, and I can walk you through each step if you want.",
                "each step",
            ),
        ] {
            let mut inputs = Vec::new();
            engine
                .speak(
                    Locale::En,
                    text,
                    Speed::Normal,
                    &Cancellation::default(),
                    &mut |samples| {
                        assert_eq!(samples.first(), Some(&0.0));
                        assert_eq!(samples.last(), Some(&0.0));
                        inputs.push(
                            samples[1..samples.len() - 1]
                                .iter()
                                .map(|&sample| sample as i64)
                                .collect::<Vec<_>>(),
                        );
                        true
                    },
                )
                .unwrap();

            let spoken = frontend::speech_ready(text, Locale::En);
            let mut remaining = spoken.as_str();
            let mut spans = Vec::new();
            for (index, ids) in inputs.iter().enumerate() {
                let end = remaining
                    .match_indices(' ')
                    .map(|(offset, _)| offset)
                    .chain(std::iter::once(remaining.len()))
                    .find(|&offset| {
                        frontend::phonemize(
                            engine.espeak.as_ref().unwrap(),
                            &engine.nb,
                            &remaining[..offset],
                            Locale::En,
                            frontend::PhonemeLogging::Silent,
                            index == 0,
                        )
                        .unwrap()
                        .ids == *ids
                    })
                    .unwrap_or_else(|| panic!("unexpected model input {ids:?} in {remaining:?}"));
                spans.push(&remaining[..end]);
                remaining = remaining[end..].trim_start();
            }
            assert!(remaining.is_empty(), "{spans:?} left {remaining:?}");
            assert!(spans.iter().any(|span| span.contains(phrase)), "{spans:?}");
            for span in &spans[..spans.len() - 1] {
                let last = span.split_whitespace().next_back().unwrap();
                assert!(
                    !matches!(
                        last,
                        "a" | "the" | "with" | "in" | "to" | "of" | "can" | "each"
                    ),
                    "{spans:?}"
                );
            }
        }
    }

    #[test]
    fn long_opening_uses_bounded_chunks_that_grow_after_startup() {
        let directory = tempfile::tempdir().unwrap();
        let model = directory.path().join("style.onnx");
        let voice = directory.path().join("style.bin");
        fs::write(
            &model,
            include_bytes!("../../../tests/fixtures/style-as-waveform.onnx"),
        )
        .unwrap();
        // The fixture emits the style row as PCM, exposing each inference's phoneme count.
        let style: Vec<_> = (1..=MAX_PHONES)
            .flat_map(|count| {
                std::iter::repeat_n(((64 + count) as f32 / 2048.0).to_le_bytes(), STYLE_WIDTH)
            })
            .flatten()
            .collect();
        fs::write(&voice, style).unwrap();
        let mut engine = Engine::default();
        engine.load(Locale::En, &model, &voice).unwrap();

        let opening = "The new camera is ready to connect and you can open the settings from your phone to change the recording schedule before you leave for the weekend, and I can walk you through each step if you want.";
        for prefix in ["", "Sure. "] {
            let mut counts = Vec::new();
            engine
                .speak(
                    Locale::En,
                    &format!("{prefix}{opening} Just tell me when."),
                    Speed::Normal,
                    &Cancellation::default(),
                    &mut |samples| {
                        counts.push((samples[0] * 2048.0) as usize - 64);
                        true
                    },
                )
                .unwrap();
            assert!(
                counts[1] <= 40,
                "early chunk exceeds playback budget: {counts:?}"
            );
            assert!(counts.len() >= 5, "long opening was not split: {counts:?}");
            assert!(counts[2..].iter().all(|&count| count <= 100), "{counts:?}");
            assert!(
                counts[1..counts.len() - 1]
                    .windows(2)
                    .any(|pair| pair[1] > pair[0]),
                "{counts:?}"
            );
        }
    }

    #[test]
    fn oversized_sentence_prefers_a_clause_outside_the_quoted_name() {
        let prefix = "Let's check the camera settings,";
        let name = "\"Tapo: Cameras Control\"";
        let sentence = format!("{prefix} then find {name} and {}it.", "open ".repeat(134));
        let espeak = Espeak::new().unwrap();
        let nb = NbUttale::default();
        let phonemize = |text: &str, initial| {
            frontend::phonemize(
                &espeak,
                &nb,
                text,
                Locale::En,
                frontend::PhonemeLogging::Silent,
                initial,
            )
            .map(|phones| phones.ids)
        };
        assert!(phonemize(&sentence, true).unwrap().len() > MAX_PHONES);
        let parts = split_oversized(&sentence, &Cancellation::default(), phonemize).unwrap();
        assert_eq!(parts[0], phonemize(prefix, true).unwrap());
        let name_phones = phonemize(name, false).unwrap();
        assert!(
            parts[1]
                .windows(name_phones.len())
                .any(|part| part == name_phones)
        );
        assert!(
            parts
                .iter()
                .all(|part| (1..=MAX_PHONES).contains(&part.len()))
        );
    }

    #[test]
    fn oversized_sentence_falls_back_to_words_without_losing_tokens() {
        // Each word needs four positions, so a whole-word cut falls short of the limit.
        let word_count = 400;
        let cancellation = Cancellation::default();
        let parts = split_oversized(&"camera ".repeat(word_count), &cancellation, |text, _| {
            Ok(text.split_whitespace().flat_map(|_| [1, 2, 3, 4]).collect())
        })
        .unwrap();
        assert_eq!(parts[0].len(), 508);
        assert_eq!(parts.concat(), [1, 2, 3, 4].repeat(word_count));
        assert!(parts.iter().all(|part| part.len() <= MAX_PHONES));

        let word = "a".repeat(MAX_PHONES + 1);
        let parts =
            split_oversized(&word, &cancellation, |text, _| Ok(vec![1; text.len()])).unwrap();
        assert_eq!(parts, [vec![1; MAX_PHONES], vec![1]]);
    }

    #[test]
    fn word_fallback_keeps_a_quoted_name_together_when_it_fits() {
        let sentence = format!("{}\"Tapo: Cameras Control\" works.", "camera ".repeat(126));
        let parts = split_oversized(&sentence, &Cancellation::default(), |text, _| {
            Ok(text.split_whitespace().flat_map(|_| [1, 2, 3, 4]).collect())
        })
        .unwrap();
        assert_eq!(parts.iter().map(Vec::len).collect::<Vec<_>>(), [504, 16]);
    }

    #[test]
    fn trims_only_the_silence_at_an_internal_join() {
        let edge = SAMPLE_RATE as usize / 3;
        let mut samples = vec![0.0; 2 * edge + 2];
        samples[edge..edge + 2].copy_from_slice(&[0.1, -0.1]);
        let before_join = trim_join(&samples, false, true);
        let after_join = trim_join(&samples, true, false);
        assert_eq!(before_join, &samples[..edge + 2 + JOIN_MARGIN]);
        assert_eq!(after_join, &samples[edge - JOIN_MARGIN..]);
        assert_eq!(trim_join(&samples, false, false), samples);
        assert!(trim_join(&[0.0; 3], true, true).is_empty());
    }

    #[test]
    fn voice_ready_does_not_wait_for_the_default_lexicon() {
        let ready = tempfile::tempdir().unwrap();
        let model = ready.path().join("style.onnx");
        let voice = ready.path().join("style.bin");
        fs::write(
            &model,
            include_bytes!("../../../tests/fixtures/style-as-waveform.onnx"),
        )
        .unwrap();
        fs::write(&voice, [0_u8; STYLE_WIDTH * size_of::<f32>()]).unwrap();
        let (tx, rx) = mpsc::channel();
        let pending = thread::spawn(move || {
            let _ = rx.recv_timeout(Duration::from_secs(5));
            NbUttale::default()
        });
        let mut engine = Engine {
            nb_loading: Some(pending),
            ..Engine::default()
        };
        engine.load(Locale::Nb, &model, &voice).unwrap();
        let pending = engine.nb_loading.take().unwrap();
        assert!(!pending.is_finished(), "voice load waited for the map");
        tx.send(()).unwrap();
        pending.join().unwrap();
    }
}
