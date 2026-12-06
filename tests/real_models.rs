use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Manifest {
    voices: Vec<Model>,
}

#[derive(Deserialize)]
struct Model {
    locale: String,
    model: Asset,
    voice: Asset,
}

#[derive(Deserialize)]
struct Asset {
    path: PathBuf,
    url: String,
    sha256: String,
    bytes: u64,
}

fn verify(path: &Path, asset: &Asset) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)
        .is_ok_and(|bytes| bytes == asset.bytes && format!("{:x}", hash.finalize()) == asset.sha256)
}

fn get_asset(cache: &Path, asset: &Asset) -> PathBuf {
    let path = cache.join(&asset.path);
    if !verify(&path, asset) {
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir).unwrap();
        let mut temporary = tempfile::NamedTempFile::new_in(dir).unwrap();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(300)))
            .build()
            .new_agent();
        let mut response = agent
            .get(&asset.url)
            .call()
            .unwrap_or_else(|error| panic!("failed to download {}: {error}", asset.url));
        let mut body = response.body_mut().as_reader().take(asset.bytes + 1);
        io::copy(&mut body, temporary.as_file_mut()).unwrap();
        assert!(
            verify(temporary.path(), asset),
            "{} failed size or SHA-256 verification",
            asset.url
        );
        temporary.persist(&path).unwrap();
    }
    path
}

fn cache_dir() -> PathBuf {
    if let Some(path) = env::var_os("JACK_VOICE_MODEL_CACHE") {
        return path.into();
    }
    env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("HOME").expect("HOME or a cache dir")).join(".cache")
        })
        .join("jack-voice/models")
}

struct Client {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

struct Speech {
    ttfa: Duration,
    elapsed: Duration,
    pcm: Vec<i16>,
}

impl Speech {
    fn audio_seconds(&self) -> f64 {
        self.pcm.len() as f64 / 24_000.0
    }

    fn rtf(&self) -> f64 {
        self.elapsed.as_secs_f64() / self.audio_seconds()
    }
}

impl Client {
    fn start(cache: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_jack-voice"))
            .env("JACK_VOICE_MODEL_CACHE", cache)
            .env_remove("JACK_VOICE_NB_LEXICON")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
        }
    }

    fn send(&mut self, request: Value) {
        writeln!(self.input.as_mut().unwrap(), "{request}").unwrap();
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        assert_ne!(
            self.output.read_line(&mut line).unwrap(),
            0,
            "unexpected engine EOF"
        );
        let control: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(control["version"], 1);
        assert_ne!(control["type"], "error", "{control}");
        control
    }

    fn load(&mut self, model: &Model, cache: &Path) {
        self.send(json!({
            "version": 1, "type": "load", "locale": model.locale,
            "model_path": get_asset(cache, &model.model),
            "voice_path": get_asset(cache, &model.voice)
        }));
        assert_eq!(
            self.read(),
            json!({"version": 1, "type": "ready", "locale": model.locale})
        );
    }

    fn read_pcm(&mut self, pcm: &mut Vec<i16>) {
        let mut length = [0; 4];
        self.output.read_exact(&mut length).unwrap();
        let length = u32::from_le_bytes(length) as usize;
        assert!((2..=1920).contains(&length) && length.is_multiple_of(2));
        let mut frame = [0; 1920];
        self.output.read_exact(&mut frame[..length]).unwrap();
        pcm.extend(
            frame[..length]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| i16::from_le_bytes(*pair)),
        );
    }

    fn cancel_in_flight(&mut self, locale: &str, text: &str) {
        self.send(json!({
            "version": 1, "type": "speak", "id": "interrupt", "text": text,
            "locale": locale, "speed": "normal"
        }));
        // Let the warm session enter its first inference. A faster host can have frames in flight.
        std::thread::sleep(Duration::from_millis(60));
        let start = Instant::now();
        self.send(json!({"version": 1, "type": "cancel", "id": "interrupt"}));
        loop {
            let response = self.read();
            assert_eq!(response["id"], "interrupt");
            match response["type"].as_str() {
                Some("audio") => self.read_pcm(&mut Vec::new()),
                Some("cancelled") => break,
                _ => panic!("expected cancellation, received {response}"),
            }
        }
        assert!(
            start.elapsed() < Duration::from_millis(100),
            "{locale}: {:?}",
            start.elapsed()
        );
    }

    fn speak(&mut self, locale: &str, text: &str, speed: &str) -> Speech {
        let start = Instant::now();
        self.send(json!({
            "version": 1, "type": "speak", "id": "test", "text": text, "locale": locale, "speed": speed
        }));
        let mut first = None;
        let mut seq = 0;
        let mut pcm = Vec::new();
        loop {
            let response = self.read();
            assert_eq!(response["id"], "test");
            match response["type"].as_str() {
                Some("audio") => {
                    assert_eq!(response["seq"], seq);
                    assert_eq!(response["sample_rate"], 24_000);
                    seq += 1;
                    self.read_pcm(&mut pcm);
                    first.get_or_insert_with(|| start.elapsed());
                }
                Some("done") => break,
                _ => panic!("unexpected response {response}"),
            }
        }
        let elapsed = start.elapsed();
        assert!(
            pcm.iter().any(|&sample| sample != 0),
            "silent {locale} {speed}"
        );
        assert!(
            pcm.iter().all(|sample| sample.unsigned_abs() <= 32112),
            "clipped {locale} {speed}"
        );
        Speech {
            ttfa: first.unwrap(),
            elapsed,
            pcm,
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.input.take();
        // Close a failed test without leaving an inference process behind.
        if std::thread::panicking() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

fn median(mut values: [f64; 3]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[1]
}

fn write_wave(path: &Path, pcm: &[i16]) {
    let data_len = u32::try_from(pcm.len() * 2).unwrap();
    let mut file = io::BufWriter::new(File::create(path).unwrap());
    file.write_all(b"RIFF").unwrap();
    file.write_all(&(data_len + 36).to_le_bytes()).unwrap();
    file.write_all(b"WAVEfmt \x10\0\0\0\x01\0\x01\0").unwrap();
    file.write_all(&24_000u32.to_le_bytes()).unwrap();
    file.write_all(&48_000u32.to_le_bytes()).unwrap();
    file.write_all(b"\x02\0\x10\0data").unwrap();
    file.write_all(&data_len.to_le_bytes()).unwrap();
    for sample in pcm {
        file.write_all(&sample.to_le_bytes()).unwrap();
    }
    file.flush().unwrap();
}

fn prepare_nb_map(cache: &Path) {
    let prepared = Command::new("bash")
        .arg("scripts/install-nb-lexicon.sh")
        .env("JACK_VOICE_MODEL_CACHE", cache)
        .output()
        .unwrap();
    assert!(
        prepared.status.success(),
        "{}",
        String::from_utf8_lossy(&prepared.stderr)
    );
}

#[test]
#[ignore = "runs the pinned Bokmål model; run moon run :test-models"]
fn bokmal_normal_audio_length_matches_main() {
    // Normal speed, all ten invented Bokmål prompts, main at da2d423.
    const MAIN_SAMPLES: usize = 1_047_000;
    let manifest: Manifest = serde_json::from_str(include_str!("../models.json")).unwrap();
    let prompts: HashMap<String, Vec<String>> =
        serde_json::from_str(include_str!("fixtures/prompts-v2.json")).unwrap();
    let cache = cache_dir();
    prepare_nb_map(&cache);
    let model = manifest
        .voices
        .iter()
        .find(|model| model.locale == "nb-NO")
        .unwrap();
    let mut client = Client::start(&cache);
    client.load(model, &cache);
    let samples: usize = prompts["nb-NO"]
        .iter()
        .map(|text| client.speak("nb-NO", text, "normal").pcm.len())
        .sum();
    println!("Bokmål duration, {samples} samples versus {MAIN_SAMPLES} on main");
    assert!(
        samples.abs_diff(MAIN_SAMPLES) * 100 <= MAIN_SAMPLES * 5,
        "Bokmål Normal audio differed by more than 5% from main ({samples} vs {MAIN_SAMPLES} samples)"
    );
}

#[test]
#[ignore = "downloads and verifies the three FP32 models on demand; run moon run :test-models"]
fn release_streams_the_pinned_voices() {
    let manifest: Manifest = serde_json::from_str(include_str!("../models.json")).unwrap();
    let prompts: HashMap<String, Vec<String>> =
        serde_json::from_str(include_str!("fixtures/prompts-v2.json")).unwrap();
    let cache = cache_dir();
    prepare_nb_map(&cache);
    let audit_dir = env::var_os("JACK_VOICE_AUDIT_DIR").map(PathBuf::from);
    println!(
        "Binary bytes: {}",
        fs::metadata(env!("CARGO_BIN_EXE_jack-voice"))
            .unwrap()
            .len()
    );
    let mut audited_locales = HashSet::new();
    for model in manifest.voices {
        let voice = model.voice.path.file_stem().unwrap().to_str().unwrap();
        let audit_name = if audited_locales.insert(model.locale.clone()) {
            model.locale.clone()
        } else {
            format!("{}-{voice}", model.locale)
        };
        let mut client = Client::start(&cache);
        client.load(&model, &cache);
        let cases = &prompts[&model.locale];
        let cold = client.speak(&model.locale, &cases[1], "normal");
        let normal: [Speech; 3] =
            std::array::from_fn(|_| client.speak(&model.locale, &cases[1], "normal"));
        println!(
            "{} {voice} prompt 02 Normal: TTFA {:.3} s, RTF {:.3}, audio {:.3} s (cold TTFA {:.3} s)",
            model.locale,
            median(normal.each_ref().map(|run| run.ttfa.as_secs_f64())),
            median(normal.each_ref().map(Speech::rtf)),
            median(normal.each_ref().map(Speech::audio_seconds)),
            cold.ttfa.as_secs_f64(),
        );
        let idle_median = median(normal.each_ref().map(|run| run.ttfa.as_secs_f64()));
        let idle_ceiling = Duration::from_secs_f64(idle_median * 1.5);
        client.cancel_in_flight(&model.locale, &cases[0]);
        let after_cancel = client.speak(&model.locale, &cases[1], "normal");
        assert!(
            after_cancel.ttfa <= idle_ceiling,
            "{} TTFA after cancellation {:?} exceeded 1.5× the median idle baseline ({:?})",
            model.locale,
            after_cancel.ttfa,
            idle_ceiling,
        );
        let slow = client.speak(&model.locale, &cases[1], "slow");
        let fast = client.speak(&model.locale, &cases[1], "fast");
        assert!(
            fast.audio_seconds() < slow.audio_seconds() * 0.98,
            "{} Fast did not shorten prompt 02",
            model.locale
        );

        // Phase 1 speed-round prompts. The optional WAVs feed the same recognition spot check.
        let indices = if model.locale == "en" {
            [1, 4, 6]
        } else {
            [1, 4, 7]
        };
        for index in indices {
            let fast_audio;
            let speech = if index == 1 {
                &fast
            } else {
                fast_audio = client.speak(&model.locale, &cases[index], "fast");
                &fast_audio
            };
            if let Some(dir) = &audit_dir {
                fs::create_dir_all(dir).unwrap();
                write_wave(
                    &dir.join(format!("{audit_name}-{:02}.wav", index + 1)),
                    &speech.pcm,
                );
            }
        }
    }
}
