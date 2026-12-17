use serde_json::{Value, json};
use std::process::Command;

const CHILD: &str = "JACK_VOICE_PANIC_HOOK_CHILD";
const PAYLOAD: &str = "caller text that must stay private";

/// Runs in a child copy of this test binary so the hook writes to a stderr we can read.
#[test]
fn panic_hook_child() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    jack_voice_engine::install_panic_hook();
    let worker = std::thread::Builder::new()
        .name("jack-voice-webrtc".into())
        .spawn(|| panic!("{PAYLOAD}"))
        .unwrap();
    assert!(worker.join().is_err());
}

#[test]
fn a_panic_writes_exactly_one_json_line_without_its_payload() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "panic_hook_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!stderr.contains(PAYLOAD), "{stderr}");
    let lines: Vec<_> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "{stderr}");
    let line: Value = serde_json::from_str(lines[0]).unwrap();
    let location = line["location"].as_str().unwrap().to_owned();
    assert!(location.starts_with("tests/panic_hook.rs:"), "{location}");
    assert_eq!(
        line,
        json!({
            "version": 2, "type": "engine_panic",
            "kind": "jack-voice-webrtc", "location": location,
        })
    );
}
