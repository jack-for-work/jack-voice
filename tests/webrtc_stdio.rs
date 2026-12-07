use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::UdpSocket;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

const TEST_TIMEOUT: Duration = Duration::from_secs(10);
const OFFER: &str = concat!(
    "v=0\r\n",
    "o=- 1 2 IN IP4 127.0.0.1\r\n",
    "s=-\r\n",
    "t=0 0\r\n",
    "a=group:BUNDLE 0\r\n",
    "m=audio 9 UDP/TLS/RTP/SAVPF 111\r\n",
    "c=IN IP4 0.0.0.0\r\n",
    "a=mid:0\r\n",
    "a=sendrecv\r\n",
    "a=rtcp-mux\r\n",
    "a=ice-ufrag:abcd\r\n",
    "a=ice-pwd:abcdefghijklmnopqrstuvwxyz\r\n",
    "a=setup:actpass\r\n",
    "a=fingerprint:sha-256 00:01:02:03:04:05:06:07:08:09:0A:0B:0C:0D:0E:0F:10:11:12:13:14:15:16:17:18:19:1A:1B:1C:1D:1E:1F\r\n",
    "a=rtpmap:111 opus/48000/2\r\n",
);

struct Engine {
    child: Child,
    responses: Receiver<Value>,
    _cache: tempfile::TempDir,
}

impl Engine {
    fn open(blackhole: &UdpSocket) -> Self {
        let cache = tempfile::tempdir().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_jack-voice"))
            .env_remove("JACK_VOICE_NB_LEXICON")
            .env("JACK_VOICE_MODEL_CACHE", cache.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, responses) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if sender
                    .send(serde_json::from_str(&line.unwrap()).unwrap())
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut engine = Self {
            child,
            responses,
            _cache: cache,
        };
        engine.request(json!({
            "version": 2, "type": "webrtc_open", "id": "session", "sdp": OFFER,
            "ice_servers": [{
                "urls": [format!("turn:{}?transport=udp", blackhole.local_addr().unwrap())],
                "username": "test-user", "credential": "test-secret",
            }],
        }));
        engine
    }

    fn request(&mut self, request: Value) {
        let input = self.child.stdin.as_mut().unwrap();
        writeln!(input, "{request}").unwrap();
        input.flush().unwrap();
    }

    fn receive(&self) -> Value {
        self.responses.recv_timeout(TEST_TIMEOUT).unwrap()
    }

    fn eof(&mut self) {
        drop(self.child.stdin.take().unwrap());
    }

    fn expect_successful_exit(&mut self) {
        assert_eq!(
            self.responses.recv_timeout(TEST_TIMEOUT),
            Err(RecvTimeoutError::Disconnected)
        );
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn reports_turn_unavailable_when_the_server_does_not_answer() {
    let blackhole = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut engine = Engine::open(&blackhole);
    assert_eq!(
        engine.receive(),
        json!({
            "version":2, "type":"webrtc_closed", "id":"session", "code":"turn_unavailable"
        })
    );
    engine.eof();
    engine.expect_successful_exit();
}

#[test]
fn eof_closes_the_session_and_reports_an_incomplete_turn_during_gathering() {
    let blackhole = UdpSocket::bind("127.0.0.1:0").unwrap();
    blackhole.set_read_timeout(Some(TEST_TIMEOUT)).unwrap();
    let mut engine = Engine::open(&blackhole);
    let mut bytes = [0; 1024];
    let (length, _) = blackhole.recv_from(&mut bytes).unwrap();
    assert!(length >= 20);
    assert_eq!(bytes[..2], [0, 3], "expected a TURN Allocate request");
    engine.request(json!({"version":2,"type":"webrtc_begin_turn","id":"session","turn_id":"turn"}));
    engine.eof();
    let diagnostic = engine.receive();
    assert_eq!(diagnostic["type"], "webrtc_diagnostics");
    assert_eq!(diagnostic["turn_id"], "turn");
    assert_eq!(diagnostic["complete"], false);
    assert_eq!(
        engine.receive(),
        json!({
            "version":2, "type":"webrtc_closed", "id":"session", "code":"closed"
        })
    );
    engine.expect_successful_exit();
}
