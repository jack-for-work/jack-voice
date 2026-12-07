use super::*;
use serde_json::json;

fn connection() -> Connection<Vec<u8>> {
    Connection {
        writer: Mutex::new(ResponseWriter { output: Vec::new() }),
        active: Mutex::new(HashMap::new()),
    }
}

fn dispatch<'scope>(
    connection: &'scope Connection<Vec<u8>>,
    scope: &'scope Scope<'scope, '_>,
    session: &mut Option<Session<'scope>>,
    queue: &mpsc::Sender<Work>,
    request: Value,
) -> Option<Value> {
    let id = request["id"]
        .as_str()
        .filter(|id| valid_id(id))
        .map(str::to_owned);
    handle_webrtc(
        connection,
        scope,
        session,
        queue,
        request,
        id.as_deref(),
        vec![123],
    )
    .unwrap();
    let reply = std::mem::take(&mut lock(&connection.writer).output);
    if reply.is_empty() {
        return None;
    }
    let reply: Value = serde_json::from_slice(&reply).unwrap();
    assert_eq!(reply["version"], WEBRTC_VERSION);
    assert_eq!(reply["id"].as_str(), id.as_deref());
    Some(reply)
}

fn assert_rejected(response: Option<Value>, code: &str) {
    let response = response.unwrap_or_else(|| panic!("expected {code}"));
    assert_eq!(response["type"], "webrtc_rejected");
    assert_eq!(response["code"], code);
}

fn ice(candidate: &str) -> Value {
    json!({"type":"webrtc_ice","id":"session","candidate":candidate})
}

fn begin(turn_id: &str) -> Value {
    json!({"type":"webrtc_begin_turn","id":"session","turn_id":turn_id})
}

fn end(turn_id: &str) -> Value {
    json!({"type":"webrtc_end_turn","id":"session","turn_id":turn_id})
}

fn pcm(turn_id: &str) -> Value {
    json!({"type":"webrtc_reply_pcm","id":"session","turn_id":turn_id})
}

fn open() -> Value {
    json!({"type":"webrtc_open","id":"session","sdp":"","ice_servers":[]})
}

const RELAY: &str = "candidate:1 1 udp 1677734911 192.0.2.1 5000 typ relay";
const HOST: &str = "candidate:1 1 udp 2130706431 192.0.2.1 5000 typ host";

#[test]
fn rejects_malformed_and_out_of_session_requests() {
    let connection = connection();
    std::thread::scope(|scope| {
        let (queue, _) = mpsc::channel();
        let mut session = None;
        for (request, code) in [
            (json!({"type":"webrtc_close"}), "invalid_id"),
            (
                json!({"type":"webrtc_close","id":"é".repeat(65)}),
                "invalid_id",
            ),
            (
                json!({"type":"future_message","id":"session"}),
                "invalid_request",
            ),
            (
                json!({"type":"webrtc_ice","id":"session"}),
                "invalid_request",
            ),
            (begin(""), "invalid_id"),
            (open(), "invalid_offer"),
            (begin("turn"), "unknown_session"),
            (ice(RELAY), "unknown_session"),
            (end("turn"), "unknown_session"),
            (pcm("turn"), "unknown_session"),
            (
                json!({"type":"webrtc_close","id":"session"}),
                "unknown_session",
            ),
            (json!({"type":"webrtc_cancel","id":"missing"}), "unknown_id"),
        ] {
            assert_rejected(
                dispatch(&connection, scope, &mut session, &queue, request),
                code,
            );
        }
    });
}

#[test]
fn enforces_session_and_turn_state_and_preserves_it_after_backpressure() {
    let connection = connection();
    std::thread::scope(|scope| {
        let (queue, _) = mpsc::channel();
        let (active, mut commands) = Session::for_test(scope, true, 2);
        let mut session = Some(active);
        let mut send = |request| dispatch(&connection, scope, &mut session, &queue, request);
        assert_rejected(send(open()), "session_active");
        assert_rejected(send(ice(HOST)), "invalid_candidate");
        assert_rejected(send(end("turn")), "unknown_turn");
        assert_rejected(send(pcm("turn")), "unknown_turn");
        assert!(send(begin("turn")).is_none());
        assert_rejected(send(begin("another-turn")), "turn_active");
        assert!(send(ice(RELAY)).is_none());
        assert_rejected(send(ice(RELAY)), "transport_busy");
        assert_rejected(send(pcm("turn")), "playback_queue_full");
        assert_rejected(send(end("turn")), "transport_busy");
        assert!(matches!(commands.try_recv().unwrap(), Command::Begin(id) if id == "turn"));
        assert!(matches!(commands.try_recv().unwrap(), Command::Ice(_)));
        assert!(send(pcm("turn")).is_none());
        assert!(matches!(commands.try_recv().unwrap(), Command::Pcm(_)));
        assert!(send(end("turn")).is_none());
        assert!(matches!(commands.try_recv().unwrap(), Command::End(id, _) if id == "turn"));
        assert_rejected(send(pcm("turn")), "unknown_turn");
        assert!(send(begin("next")).is_none());
        assert!(send(json!({"type":"webrtc_close","id":"session"})).is_none());
        assert_rejected(send(begin("again")), "unknown_session");
    });
}

#[test]
fn rejects_playback_in_receive_only_sessions() {
    let connection = connection();
    std::thread::scope(|scope| {
        let (active, _commands) = Session::for_test(scope, false, 4);
        let mut session = Some(active);
        let (queue, _) = mpsc::channel();
        let mut send = |request| dispatch(&connection, scope, &mut session, &queue, request);
        assert!(send(begin("turn")).is_none());
        assert_rejected(send(pcm("turn")), "playback_disabled");
        assert!(send(json!({"type":"webrtc_close","id":"session"})).is_none());
    });
}

#[test]
fn rejects_duplicate_speech_ids_and_reuses_them_after_cancellation() {
    let connection = connection();
    std::thread::scope(|scope| {
        let (active, _commands) = Session::for_test(scope, true, 4);
        let mut session = Some(active);
        let (queue, jobs) = mpsc::channel();
        let mut send = |request| dispatch(&connection, scope, &mut session, &queue, request);
        assert!(send(begin("turn")).is_none());
        let speak = json!({
            "type":"webrtc_speak","id":"speech","session_id":"session","turn_id":"turn",
            "text":"Hello","locale":"en","speed":"normal"
        });
        assert!(send(speak.clone()).is_none());
        let Work::Speak { token, .. } = jobs.try_recv().unwrap() else {
            panic!("expected speech")
        };
        assert_rejected(send(speak.clone()), "duplicate_id");
        let cancel = json!({"type":"webrtc_cancel","id":"speech"});
        assert_eq!(send(cancel.clone()).unwrap()["type"], "cancelled");
        assert!(token.is_cancelled());
        assert_rejected(send(cancel), "unknown_id");
        assert!(send(speak).is_none());
        assert!(send(json!({"type":"webrtc_close","id":"session"})).is_none());
    });
}

#[test]
fn validates_pcm_length_and_little_endian_samples() {
    const MAX_BYTES: u32 = (webrtc::MAX_FRAME * 2) as u32;
    for length in [2, MAX_BYTES] {
        let mut input = length.to_le_bytes().to_vec();
        input.extend([0x00, 0x80].repeat(length as usize / 2));
        assert_eq!(
            read_pcm(&mut input.as_slice()).unwrap(),
            vec![i16::MIN; length as usize / 2]
        );
    }
    for length in [0, 1, 3, MAX_BYTES + 1, MAX_BYTES + 2, u32::MAX] {
        assert_eq!(
            read_pcm(&mut length.to_le_bytes().as_slice())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }
    for mut bytes in [&[2, 0][..], &[2, 0, 0, 0, 0][..]] {
        assert_eq!(
            read_pcm(&mut bytes).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}

#[test]
fn invalid_pcm_is_a_terminal_v2_rejection() {
    let connection = connection();
    std::thread::scope(|scope| {
        let mut input = b"{\"version\":2,\"type\":\"webrtc_reply_pcm\",\"id\":\"session\",\"turn_id\":\"turn\"}\n\0\0\0\0".as_slice();
        let (queue, _) = mpsc::channel();
        let mut session = None;
        let error =
            read_requests(&mut input, &connection, &queue, scope, &mut session).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    });
    let reply = serde_json::from_slice(&lock(&connection.writer).output).unwrap();
    assert_rejected(Some(reply), "invalid_pcm_frame");
}
