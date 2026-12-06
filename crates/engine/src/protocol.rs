use crate::audio::{FRAME_SAMPLES, Limiter, SAMPLE_RATE};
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
        id: Option<String>,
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
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<&'a str>,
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
        #[serde(skip_serializing_if = "Option::is_none")]
        locale: Option<Locale>,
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

struct ResponseWriter<W> {
    output: W,
}

impl<W: Write> ResponseWriter<W> {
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
        self.respond(
            Response::Error {
                id,
                locale: None,
                code,
                message,
            },
            &[],
        )
    }
}

struct Connection<W> {
    writer: Mutex<ResponseWriter<W>>,
    active: Mutex<HashMap<String, Arc<Cancellation>>>,
}

impl<W: Write> Connection<W> {
    fn cancel(&self, id: &str) -> io::Result<()> {
        let token = lock(&self.active).remove(id);
        if let Some(token) = token {
            token.cancel();
            lock(&self.writer).respond(Response::Cancelled { id }, &[])
        } else {
            lock(&self.writer).error(
                Some(id),
                "unknown_id",
                "no active speech request with this id",
            )
        }
    }

    fn finish(&self, id: &str, token: &Arc<Cancellation>, result: Result<()>) -> io::Result<()> {
        let mut writer = lock(&self.writer);
        {
            let mut active = lock(&self.active);
            if !active
                .get(id)
                .is_some_and(|current| Arc::ptr_eq(current, token))
            {
                return Ok(());
            }
            active.remove(id);
        }
        match result {
            Ok(()) => writer.respond(Response::Done { id }, &[]),
            Err(error) => writer.error(Some(id), "synthesis_failed", &format!("{error:#}")),
        }
    }
}

enum Work {
    Load {
        id: Option<String>,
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
    let connection = Connection {
        writer: Mutex::new(ResponseWriter { output }),
        active: Mutex::new(HashMap::new()),
    };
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
    connection: &Connection<impl Write>,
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
            lock(&connection.writer).error(
                None,
                "request_too_large",
                "control line exceeds 256 KiB",
            )?;
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            continue;
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&line) else {
            lock(&connection.writer).error(
                None,
                "invalid_json",
                "expected a UTF-8 JSON request",
            )?;
            continue;
        };
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| valid_id(id))
            .map(str::to_owned);
        if value.get("version").and_then(Value::as_u64) != Some(u64::from(VERSION)) {
            lock(&connection.writer).error(
                id.as_deref(),
                "unsupported_version",
                "expected protocol version 1",
            )?;
            continue;
        }
        if !matches!(
            value.get("type").and_then(Value::as_str),
            Some("load" | "speak" | "cancel")
        ) {
            lock(&connection.writer).error(
                id.as_deref(),
                "unknown_request",
                "unknown request type",
            )?;
            continue;
        }
        let request = match serde_json::from_value::<Request>(value) {
            Ok(request) => request,
            Err(error) => {
                lock(&connection.writer).error(
                    id.as_deref(),
                    "invalid_request",
                    &error.to_string(),
                )?;
                continue;
            }
        };
        let job = match request {
            Request::Load {
                id,
                locale,
                model_path,
                voice_path,
            } if id.as_deref().is_none_or(valid_id) => Work::Load {
                id,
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
                let inserted = match lock(&connection.active).entry(id.clone()) {
                    std::collections::hash_map::Entry::Occupied(_) => false,
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(Arc::clone(&token));
                        true
                    }
                };
                if !inserted {
                    lock(&connection.writer).error(
                        Some(&id),
                        "duplicate_id",
                        "speech request id already active",
                    )?;
                    continue;
                }
                Work::Speak {
                    id,
                    text,
                    locale,
                    speed,
                    token,
                }
            }
            Request::Cancel { id } if valid_id(&id) => {
                connection.cancel(&id)?;
                continue;
            }
            _ => {
                lock(&connection.writer).error(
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
    connection: &Connection<impl Write>,
    pending: mpsc::Receiver<Work>,
    synth: &mut impl Synthesizer,
) -> io::Result<()> {
    for job in pending {
        match job {
            Work::Load {
                id,
                locale,
                model_path,
                voice_path,
            } => {
                let result = synth.load(locale, &model_path, &voice_path);
                let mut writer = lock(&connection.writer);
                let id = id.as_deref();
                match result {
                    Ok(()) => writer.respond(Response::Ready { id, locale }, &[])?,
                    Err(error) => writer.respond(
                        Response::Error {
                            id,
                            locale: Some(locale),
                            code: "load_failed",
                            message: &format!("{error:#}"),
                        },
                        &[],
                    )?,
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
                let mut limiter = Limiter::default();
                let mut write_pcm = |samples: &[i16]| -> io::Result<bool> {
                    for pcm in samples.chunks(FRAME_SAMPLES) {
                        if token.is_cancelled() {
                            return Ok(false);
                        }
                        let mut writer = lock(&connection.writer);
                        if token.is_cancelled() {
                            return Ok(false);
                        }
                        writer.respond(
                            Response::Audio {
                                id: &id,
                                seq,
                                sample_rate: SAMPLE_RATE,
                            },
                            pcm,
                        )?;
                        seq += 1;
                    }
                    Ok(true)
                };
                let mut writing = Ok(true);
                let result = synth.speak(locale, &text, speed, &token, &mut |waveform| {
                    if token.is_cancelled() || !matches!(writing, Ok(true)) {
                        return false;
                    }
                    writing = write_pcm(&limiter.process(waveform));
                    matches!(writing, Ok(true))
                });
                if writing? && result.is_ok() && !token.is_cancelled() {
                    write_pcm(&limiter.finish())?;
                }
                connection.finish(&id, &token, result)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
fn test_stream_pair() -> (std::net::TcpStream, std::net::TcpStream) {
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();
    client.set_nodelay(true).unwrap();
    server.set_nodelay(true).unwrap();
    (client, server)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::BufReader;
    use std::net::Shutdown;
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

    fn audio(reader: &mut impl BufRead, id: &str, seq: u32, samples: &[i16]) {
        let header = control(reader);
        assert_eq!(
            header,
            json!({
                "version": 1, "type": "audio", "id": id, "seq": seq, "sample_rate": 24000
            })
        );
        let mut length = [0; 4];
        reader.read_exact(&mut length).unwrap();
        assert_eq!(u32::from_le_bytes(length) as usize, samples.len() * 2);
        for sample in samples {
            let mut bytes = [0; 2];
            reader.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, sample.to_le_bytes());
        }
    }

    #[test]
    fn writes_pcm_frames_in_order_and_cancels_during_inference() {
        let (mut client, server) = test_stream_pair();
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
        audio(&mut reader, "reply", 0, &[16384, -16384, 8192, -8192]);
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

#[cfg(test)]
mod review_tests {
    use super::*;
    use serde_json::json;
    use std::io::BufReader;
    use std::net::Shutdown;
    use std::time::{Duration, Instant};

    struct HeldSynth {
        started: mpsc::Sender<()>,
        proceed: mpsc::Receiver<()>,
    }

    impl Synthesizer for HeldSynth {
        fn load(&mut self, _locale: Locale, _model: &Path, _voice: &Path) -> Result<()> {
            anyhow::bail!("missing model")
        }

        fn speak(
            &mut self,
            _: Locale,
            _: &str,
            speed: Speed,
            _: &Cancellation,
            emit: &mut dyn FnMut(&[f32]) -> bool,
        ) -> Result<()> {
            if matches!(speed, Speed::Slow) {
                self.started.send(())?;
                self.proceed.recv_timeout(Duration::from_secs(2))?;
            }
            emit(&[0.125; 960]);
            Ok(())
        }
    }

    fn held() -> (HeldSynth, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (started, entered) = mpsc::channel();
        let (release, proceed) = mpsc::channel();
        (HeldSynth { started, proceed }, entered, release)
    }

    fn speak(id: &str, speed: &str) -> Value {
        json!({"version": 1, "type": "speak", "id": id, "speed": speed,
            "locale": "en", "text": "Give me a moment, I'm reading the contract."})
    }

    fn send(io: &mut impl Write, request: &Value) {
        writeln!(io, "{request}").unwrap();
        io.flush().unwrap();
    }

    fn packet(reader: &mut impl BufRead) -> Value {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        let packet: Value = serde_json::from_str(&line).unwrap();
        if packet["type"] == "audio" {
            let mut len = [0; 4];
            reader.read_exact(&mut len).unwrap();
            let mut pcm = vec![0; u32::from_le_bytes(len) as usize];
            reader.read_exact(&mut pcm).unwrap();
        }
        packet
    }

    #[test]
    fn two_live_ids_and_a_queued_cancellation_stay_independent() {
        let (mut client, server) = test_stream_pair();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let input = BufReader::new(server.try_clone().unwrap());
        let (synth, entered, release) = held();
        let worker = std::thread::spawn(move || serve(input, server, synth));
        send(&mut client, &speak("active", "slow"));
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        send(&mut client, &speak("keep", "normal"));
        send(&mut client, &speak("discard", "normal"));
        send(
            &mut client,
            &json!({"version": 1, "type": "cancel", "id": "discard"}),
        );
        assert_eq!(
            packet(&mut reader),
            json!({"version": 1, "type": "cancelled", "id": "discard"})
        );
        release.send(()).unwrap();
        client.shutdown(Shutdown::Write).unwrap();
        for id in ["active", "keep"] {
            let mut seq = 0;
            loop {
                let response = packet(&mut reader);
                assert_eq!(response["id"], id);
                if response["type"] == "done" {
                    break;
                }
                assert_eq!(response["type"], "audio");
                assert_eq!(response["seq"], seq);
                seq += 1;
            }
            assert!(seq > 0);
        }
        worker.join().unwrap().unwrap();
    }

    #[test]
    fn load_failure_echoes_locale_and_optional_id() {
        let (synth, _, _) = held();
        let input = concat!(
            "{\"version\":1,\"type\":\"load\",\"id\":\"load-1\",\"locale\":\"nb-NO\",\"model_path\":\"missing\",\"voice_path\":\"missing\"}\n",
            "{\"version\":1,\"type\":\"load\",\"locale\":\"pt-BR\",\"model_path\":\"missing\",\"voice_path\":\"missing\"}\n"
        );
        let mut output = Vec::new();
        serve(input.as_bytes(), &mut output, synth).unwrap();
        let mut reader = output.as_slice();
        for (locale, id) in [("nb-NO", Some("load-1")), ("pt-BR", None)] {
            let response = packet(&mut reader);
            assert_eq!(response["code"], "load_failed");
            assert_eq!(response["locale"], locale);
            assert_eq!(response.get("id").and_then(Value::as_str), id);
        }
    }

    #[test]
    fn skips_blanks_and_recovers_after_malformed_input() {
        let (synth, _, _) = held();
        let mut input = b"\n  \r\n\t\n\xff\n".to_vec();
        input.extend(std::iter::repeat_n(b'X', MAX_LINE_BYTES as usize + 2));
        input.extend_from_slice(concat!(
            "\n{\"version\":1,\"type\":\"speak\",\"id\":\"bad\",\"locale\":\"fr\",\"text\":\"\",\"speed\":\"normal\"}\n",
            "{\"version\":1,\"type\":\"load\",\"id\":17,\"locale\":\"en\",\"model_path\":\"missing\",\"voice_path\":\"missing\"}\n",
            "{\"version\":1,\"type\":\"cancel\",\"id\":\"\"}\n",
            "{\"version\":1,\"type\":\"cancel\",\"id\":\"missing\"}\n"
        ).as_bytes());
        let mut output = Vec::new();
        serve(input.as_slice(), &mut output, synth).unwrap();
        let mut reader = output.as_slice();
        for code in [
            "invalid_json",
            "request_too_large",
            "invalid_request",
            "invalid_request",
            "invalid_id",
            "unknown_id",
        ] {
            assert_eq!(packet(&mut reader)["code"], code);
        }
        assert!(reader.is_empty());
    }

    struct OutputGate<W> {
        inner: W,
        blocked: mpsc::Sender<()>,
        resume: mpsc::Receiver<()>,
    }

    impl<W: Write> Write for OutputGate<W> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.inner.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.blocked.send(()).ok();
            self.resume.recv_timeout(Duration::from_secs(2)).ok();
            self.inner.flush()
        }
    }

    struct ObservedSynth {
        watch: mpsc::Receiver<()>,
        observed: mpsc::Sender<bool>,
    }

    impl Synthesizer for ObservedSynth {
        fn load(&mut self, _: Locale, _: &Path, _: &Path) -> Result<()> {
            Ok(())
        }

        fn speak(
            &mut self,
            _: Locale,
            _: &str,
            _: Speed,
            cancellation: &Cancellation,
            emit: &mut dyn FnMut(&[f32]) -> bool,
        ) -> Result<()> {
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    self.watch.recv_timeout(Duration::from_secs(2)).unwrap();
                    let start = Instant::now();
                    while !cancellation.is_cancelled()
                        && start.elapsed() < Duration::from_millis(250)
                    {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    self.observed.send(cancellation.is_cancelled()).ok();
                });
                emit(&[0.125; 960]);
            });
            Ok(())
        }
    }

    #[test]
    fn cancellation_reaches_the_synthesizer_while_output_is_blocked() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let input = BufReader::new(server.try_clone().unwrap());
        let (blocked, blocked_rx) = mpsc::channel();
        let (resume_tx, resume) = mpsc::channel();
        let (watch_tx, watch) = mpsc::channel();
        let (observed, observed_rx) = mpsc::channel();
        let output = OutputGate {
            inner: server,
            blocked,
            resume,
        };
        let worker =
            std::thread::spawn(move || serve(input, output, ObservedSynth { watch, observed }));
        send(&mut client, &speak("blocked", "normal"));
        blocked_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        send(
            &mut client,
            &json!({"version": 1, "type": "cancel", "id": "blocked"}),
        );
        watch_tx.send(()).unwrap();
        let observed = observed_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        drop(resume_tx);
        client.shutdown(Shutdown::Write).unwrap();
        worker.join().unwrap().unwrap();
        assert!(observed, "cancel token waited for the output lock");
    }
}
