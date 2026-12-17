use serde_json::{Value, json};
use std::process::Command;

const CHILD: &str = "JACK_VOICE_PANIC_HOOK_CHILD";
const NESTED_CHILD: &str = "JACK_VOICE_NESTED_PANIC_CHILD";
const PAYLOAD: &str = "caller text that must stay private";

fn run_child(test: &str, mode: &str) -> std::process::Output {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(mode, "1")
        .output()
        .unwrap()
}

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
    let output = run_child("panic_hook_child", CHILD);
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

struct PanicOnDrop;

impl Drop for PanicOnDrop {
    fn drop(&mut self) {
        panic!("{PAYLOAD}");
    }
}

/// Panics again while unwinding, which aborts the child.
#[test]
fn nested_panic_child() {
    if std::env::var_os(NESTED_CHILD).is_none() {
        return;
    }
    jack_voice_engine::install_panic_hook();
    let _guard = PanicOnDrop;
    panic!("{PAYLOAD}");
}

#[test]
fn nested_panics_write_one_json_line() {
    let output = run_child("nested_panic_child", NESTED_CHILD);
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!stderr.contains(PAYLOAD), "{stderr}");
    let reports = stderr
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["type"] == "engine_panic")
        .count();
    assert_eq!(reports, 1, "{stderr}");
}
