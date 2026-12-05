use crate::audio::{FRAME_SAMPLES, SAMPLE_RATE, limit_to_pcm};
use crate::{Locale, Speed};
use anyhow::{Result, ensure};
use ort::session::RunOptions;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};

const VERSION: u32 = 1;
const MAX_LINE_BYTES: u64 = 256 * 1024;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    Load {
        locale: Locale,
        model_path: PathBuf,
        voice_path: PathBuf,
    },
    Speak {
        id: String,
        text: String,
        locale: Locale,
        speed: Speed,
    },
    Cancel {
        id: String,
    },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Response<'a> {
    Ready {
        locale: Locale,
    },
    Audio {
        id: &'a str,
        seq: u32,
        sample_rate: u32,
    },
    Done {
        id: &'a str,
    },
    Cancelled {
        id: &'a str,
    },
    Error {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<&'a str>,
        code: &'static str,
        message: &'a str,
    },
}

#[derive(Serialize)]
struct Envelope<'a> {
    version: u32,
    #[serde(flatten)]
    response: Response<'a>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[derive(Default)]
pub struct Cancellation {
    cancelled: AtomicBool,
    run: Mutex<Option<Arc<RunOptions>>>,
}

impl Cancellation {
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(run) = lock(&self.run).as_ref()
            && let Err(error) = run.terminate()
        {
            eprintln!("jack-voice: could not terminate inference: {error}");
        }
    }

    pub(crate) fn infer<T>(&self, inference: impl FnOnce(&RunOptions) -> Result<T>) -> Result<T> {
        let options = Arc::new(RunOptions::new()?);
        {
            let mut active = lock(&self.run);
            ensure!(!self.is_cancelled(), "cancelled");
            *active = Some(Arc::clone(&options));
        }
        let result = inference(&options);
        lock(&self.run).take();
        result
    }
}

pub trait Synthesizer: Send {
    fn load(&mut self, locale: Locale, model: &Path, voice: &Path) -> Result<()>;

    /// Emit each waveform when it is available. Return early when the token is cancelled
    /// or when emit returns false.
    fn speak(
        &mut self,
        locale: Locale,
        text: &str,
        speed: Speed,
        cancellation: &Cancellation,
        emit: &mut dyn FnMut(&[f32]) -> bool,
    ) -> Result<()>;
}

struct Connection<W> {
    output: W,
    active: HashMap<String, Arc<Cancellation>>,
}

impl<W: Write> Connection<W> {
    fn respond(&mut self, response: Response<'_>, pcm: &[i16]) -> io::Result<()> {
        serde_json::to_writer(
            &mut self.output,
            &Envelope {
                version: VERSION,
                response,
            },
        )?;
        self.output.write_all(b"\n")?;
        if !pcm.is_empty() {
            let byte_len = (pcm.len() * 2) as u32;
            self.output.write_all(&byte_len.to_le_bytes())?;
            let mut bytes = [0u8; FRAME_SAMPLES * 2];
            for (dest, sample) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(pcm) {
                dest.copy_from_slice(&sample.to_le_bytes());
            }
            self.output.write_all(&bytes[..byte_len as usize])?;
        }
        self.output.flush()
    }

    fn error(&mut self, id: Option<&str>, code: &'static str, message: &str) -> io::Result<()> {
        self.respond(Response::Error { id, code, message }, &[])
    }

    fn owns(&self, id: &str, token: &Arc<Cancellation>) -> bool {
        self.active
            .get(id)
            .is_some_and(|current| Arc::ptr_eq(current, token))
    }

    fn cancel(&mut self, id: &str) -> io::Result<()> {
        if let Some(token) = self.active.remove(id) {
            token.cancel();
            self.respond(Response::Cancelled { id }, &[])
        } else {
            self.error(
                Some(id),
                "unknown_id",
                "no active speech request with this id",
            )
        }
    }
}

enum Work {
    Load {
        locale: Locale,
        model_path: PathBuf,
        voice_path: PathBuf,
    },
    Speak {
        id: String,
        text: String,
        locale: Locale,
        speed: Speed,
        token: Arc<Cancellation>,
    },
}

pub fn serve(
    mut input: impl BufRead,
    output: impl Write + Send,
    mut synthesizer: impl Synthesizer,
) -> io::Result<()> {
    let connection = Mutex::new(Connection {
        output,
        active: HashMap::new(),
    });
    std::thread::scope(|scope| {
        let (queue, pending) = mpsc::channel();
        let worker = scope.spawn(|| work(&connection, pending, &mut synthesizer));
        let result = read_requests(&mut input, &connection, &queue);
        drop(queue);
        let worker_result = worker
            .join()
            .map_err(|_| io::Error::other("synthesis worker panicked"))?;
        result.and(worker_result)
    })
}

fn read_requests(
    input: &mut impl BufRead,
    connection: &Mutex<Connection<impl Write>>,
    queue: &mpsc::Sender<Work>,
) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut *input)
            .take(MAX_LINE_BYTES + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok(());
        }
        if line.len() as u64 > MAX_LINE_BYTES {
            lock(connection).error(None, "request_too_large", "control line exceeds 256 KiB")?;
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&line) else {
            lock(connection).error(None, "invalid_json", "expected a UTF-8 JSON request")?;
            continue;
        };
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| valid_id(id));
        if value.get("version").and_then(Value::as_u64) != Some(u64::from(VERSION)) {
            lock(connection).error(id, "unsupported_version", "expected protocol version 1")?;
            continue;
        }
        if !matches!(
            value.get("type").and_then(Value::as_str),
            Some("load" | "speak" | "cancel")
        ) {
            lock(connection).error(id, "unknown_request", "unknown request type")?;
            continue;
        }
        let request = match serde_json::from_value::<Request>(value.clone()) {
            Ok(request) => request,
            Err(error) => {
                lock(connection).error(id, "invalid_request", &error.to_string())?;
                continue;
            }
        };
        let job = match request {
            Request::Load {
                locale,
                model_path,
                voice_path,
            } => Work::Load {
                locale,
                model_path,
                voice_path,
            },
            Request::Speak {
                id,
                text,
                locale,
                speed,
            } if valid_id(&id) => {
                let token = Arc::new(Cancellation::default());
                let mut connection = lock(connection);
                if connection.active.contains_key(&id) {
                    connection.error(
                        Some(&id),
                        "duplicate_id",
                        "speech request id already active",
                    )?;
                    continue;
                }
                connection.active.insert(id.clone(), Arc::clone(&token));
                Work::Speak {
                    id,
                    text,
                    locale,
                    speed,
                    token,
                }
            }
            Request::Cancel { id } if valid_id(&id) => {
                lock(connection).cancel(&id)?;
                continue;
            }
            _ => {
                lock(connection).error(
                    None,
                    "invalid_id",
                    "id must contain 1 to 128 UTF-8 bytes",
                )?;
                continue;
            }
        };
        queue
            .send(job)
            .map_err(|_| io::Error::other("synthesis worker stopped"))?;
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128
}

fn work(
    connection: &Mutex<Connection<impl Write>>,
    pending: mpsc::Receiver<Work>,
    synth: &mut impl Synthesizer,
) -> io::Result<()> {
    for job in pending {
        match job {
            Work::Load {
                locale,
                model_path,
                voice_path,
            } => {
                let result = synth.load(locale, &model_path, &voice_path);
                let mut connection = lock(connection);
                match result {
                    Ok(()) => connection.respond(Response::Ready { locale }, &[])?,
                    Err(error) => connection.error(None, "load_failed", &format!("{error:#}"))?,
                }
            }
            Work::Speak {
                id,
                text,
                locale,
                speed,
                token,
            } => {
                if token.is_cancelled() {
                    continue;
                }
                let mut seq = 0;
                let mut write_error = Ok(());
                let result = synth.speak(locale, &text, speed, &token, &mut |waveform| {
                    if token.is_cancelled() || write_error.is_err() {
                        return false;
                    }
                    for pcm in limit_to_pcm(waveform).chunks(FRAME_SAMPLES) {
                        let mut connection = lock(connection);
                        if !connection.owns(&id, &token) {
                            return false;
                        }
                        write_error = connection.respond(
                            Response::Audio {
                                id: &id,
                                seq,
                                sample_rate: SAMPLE_RATE,
                            },
                            pcm,
                        );
                        if write_error.is_err() {
                            return false;
                        }
                        seq += 1;
                    }
                    true
                });
                write_error?;
                let mut connection = lock(connection);
                if connection.owns(&id, &token) {
                    connection.active.remove(&id);
                    match result {
                        Ok(()) => connection.respond(Response::Done { id: &id }, &[])?,
                        Err(error) => connection.error(
                            Some(&id),
                            "synthesis_failed",
                            &format!("{error:#}"),
                        )?,
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::BufReader;
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};

    struct Fake {
        started: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    }

    impl Synthesizer for Fake {
        fn load(&mut self, _locale: Locale, _model: &Path, _voice: &Path) -> Result<()> {
            Ok(())
        }

        fn speak(
            &mut self,
            _locale: Locale,
            _text: &str,
            speed: Speed,
            _cancellation: &Cancellation,
            emit: &mut dyn FnMut(&[f32]) -> bool,
        ) -> Result<()> {
            if matches!(speed, Speed::Slow) {
                self.started.send(())?;
                // Simulate a kernel that keeps running after cancellation.
                self.release.recv_timeout(Duration::from_secs(2))?;
            }
            emit(&[0.5, -0.5]);
            if !matches!(speed, Speed::Slow) {
                emit(&[0.25, -0.25]);
            }
            Ok(())
        }
    }

    fn send(writer: &mut impl Write, value: Value) {
        writeln!(writer, "{value}").unwrap();
        writer.flush().unwrap();
    }

    fn control(reader: &mut impl BufRead) -> Value {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        let value: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["version"], VERSION);
        value
    }

    fn audio(reader: &mut impl BufRead, id: &str, seq: u32, samples: [i16; 2]) {
        let header = control(reader);
        assert_eq!(
            header,
            json!({
                "version": 1, "type": "audio", "id": id, "seq": seq, "sample_rate": 24000
            })
        );
        let mut frame = [0; 8];
        reader.read_exact(&mut frame).unwrap();
        assert_eq!(frame[..4], [4, 0, 0, 0]);
        assert_eq!(frame[4..6], samples[0].to_le_bytes());
        assert_eq!(frame[6..], samples[1].to_le_bytes());
    }

    #[test]
    fn writes_pcm_frames_in_order_and_cancels_during_inference() {
        let (mut client, server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let (started, started_rx) = mpsc::channel();
        let (release_tx, release) = mpsc::channel();
        let input = BufReader::new(server.try_clone().unwrap());
        let worker = std::thread::spawn(move || serve(input, server, Fake { started, release }));

        send(
            &mut client,
            json!({"version": 1, "type": "load", "locale": "en",
            "model_path": "model.onnx", "voice_path": "voice.bin"}),
        );
        assert_eq!(
            control(&mut reader),
            json!({"version": 1, "type": "ready", "locale": "en"})
        );

        let speak = |speed| {
            json!({"version": 1, "type": "speak", "locale": "en",
            "id": "reply", "text": "Give me a moment, I'm reading the contract.", "speed": speed})
        };
        send(&mut client, speak("slow"));
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let sent = Instant::now();
        send(
            &mut client,
            json!({"version": 1, "type": "cancel", "id": "reply"}),
        );
        assert_eq!(
            control(&mut reader),
            json!({"version": 1, "type": "cancelled", "id": "reply"})
        );
        assert!(
            sent.elapsed() < Duration::from_millis(100),
            "{:?}",
            sent.elapsed()
        );

        // Reusing the id must not expose the old inference result or its terminal event.
        send(&mut client, speak("normal"));
        release_tx.send(()).unwrap();
        audio(&mut reader, "reply", 0, [16384, -16384]);
        audio(&mut reader, "reply", 1, [8192, -8192]);
        assert_eq!(
            control(&mut reader),
            json!({"version": 1, "type": "done", "id": "reply"})
        );
        client.shutdown(Shutdown::Write).unwrap();
        worker.join().unwrap().unwrap();
    }

    #[test]
    fn validates_version_and_rejects_unknown_requests() {
        let input = concat!(
            "{\"version\":1,\"type\":\"transcribe\",\"id\":\"a\"}\n",
            "{\"version\":2,\"type\":\"cancel\",\"id\":\"b\"}\n",
            "{\"version\":1,\"type\":\"cancel\",\"id\":\"c\"}\n",
            "{\"version\":1,\"type\":\"speak\",\"id\":\"d\",\"speed\":\"faster\"}\n",
            "invalid JSON\n"
        );
        let (started, _) = mpsc::channel();
        let (_, release) = mpsc::channel();
        let mut output = Vec::new();
        serve(input.as_bytes(), &mut output, Fake { started, release }).unwrap();
        let mut reader = output.as_slice();
        for (id, code) in [
            ("a", "unknown_request"),
            ("b", "unsupported_version"),
            ("c", "unknown_id"),
            ("d", "invalid_request"),
        ] {
            let value = control(&mut reader);
            assert_eq!(value["id"], id);
            assert_eq!(value["code"], code);
        }
        let error = control(&mut reader);
        assert!(error.get("id").is_none());
        assert_eq!(error["code"], "invalid_json");
        assert!(reader.is_empty());
    }
}
