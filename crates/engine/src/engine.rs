use crate::{
    Cancellation, Locale, Speed, Synthesizer, espeak::Espeak, frontend, nb_uttale::NbUttale,
};
use anyhow::{Context, Result, ensure};
use ort::session::{Session, builder::GraphOptimizationLevel};
use ort::value::{Tensor, TensorElementType, TensorRef};
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
};

const STYLE_WIDTH: usize = 256;

struct Voice {
    session: Session,
    style: Vec<f32>,
}

#[derive(Default)]
pub struct Engine {
    voices: HashMap<Locale, Voice>,
    espeak: Option<Espeak>,
    nb: NbUttale,
    debug_routing: bool,
}

impl Engine {
    pub fn new() -> Result<Self> {
        let nb = if let Some(path) = env::var_os("JACK_VOICE_NB_LEXICON") {
            NbUttale::load(Path::new(&path))?
        } else if let Some(path) = installed_nb_map().filter(|path| path.is_file()) {
            NbUttale::load(&path)?
        } else {
            NbUttale::default()
        };
        Ok(Self {
            espeak: Some(Espeak::new()?),
            nb,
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
        let voice = self
            .voices
            .get_mut(&locale)
            .context("load this reply locale before speaking")?;
        let espeak = self
            .espeak
            .as_ref()
            .expect("a loaded voice has a phonemizer");
        let text = frontend::speech_ready(text, locale);
        for chunk in frontend::chunks(&text, locale) {
            if cancellation.is_cancelled() {
                break;
            }
            let phones = frontend::phonemize(espeak, &self.nb, chunk, locale, self.debug_routing)?;
            if phones.ids.is_empty() {
                continue;
            }
            let result = cancellation.infer(|options| {
                let row = (phones.ids.len() - 1).min(voice.style.len() / STYLE_WIDTH - 1);
                let mut ids = Vec::with_capacity(phones.ids.len() + 2);
                ids.push(0);
                ids.extend(phones.ids);
                ids.push(0);
                let style = &voice.style[row * STYLE_WIDTH..(row + 1) * STYLE_WIDTH];
                let inputs = ort::inputs! {
                    "input_ids" => Tensor::from_array(([1, ids.len()], ids))?,
                    "style" => TensorRef::from_array_view(([1, STYLE_WIDTH], style))?,
                    "speed" => Tensor::from_array(([1], vec![locale.multiplier(speed)]))?,
                };
                let outputs = voice.session.run_with_options(inputs, options)?;
                let (_, samples) = outputs[0].try_extract_tensor::<f32>()?;
                Ok(samples.to_vec())
            });
            if cancellation.is_cancelled() {
                break;
            }
            if !emit(&result?) {
                break;
            }
        }
        Ok(())
    }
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
