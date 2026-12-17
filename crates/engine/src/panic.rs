//! Panic reporting on stderr.
//!
//! The default hook prints the panic message, which can carry request text or
//! paths. This hook replaces it with one JSON line that names only the panicking
//! thread and the source location, so the desktop app can recognise an engine
//! panic without reading anything a caller supplied.

use std::io::Write;
use std::panic::{self, PanicHookInfo};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_KIND: usize = 64;
const MAX_LOCATION: usize = 128;

/// Replaces the panic hook with one that writes a single `engine_panic` line.
pub fn install_panic_hook() {
    panic::set_hook(Box::new(report));
}

static REPORTED: AtomicBool = AtomicBool::new(false);

fn report(info: &PanicHookInfo<'_>) {
    // The first panic is the one to report; later ones, such as a panic while
    // unwinding, would only add lines.
    if REPORTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let thread = std::thread::current();
    let location = info.location();
    let line = panic_line(
        thread.name(),
        location.map_or("unknown", |location| location.file()),
        location.map_or(0, |location| location.line()),
    );
    // One write keeps the line whole when several threads panic together.
    let _ = std::io::stderr().lock().write_all(line.as_bytes());
}

fn panic_line(thread: Option<&str>, file: &str, line: u32) -> String {
    let mut kind: String = thread
        .unwrap_or_default()
        .chars()
        .take(MAX_KIND)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if kind.is_empty() {
        kind.push_str("unnamed");
    }
    let location = format!("{}:{line}", source_path(file))
        .chars()
        .map(|c| if c.is_ascii_graphic() { c } else { '?' })
        .collect::<String>();
    // Keep the end of an overlong path: the file name and line matter most.
    let location = &location[location.len().saturating_sub(MAX_LOCATION)..];
    // Written by hand so the fields keep the documented order.
    format!(
        "{{\"version\":2,\"type\":\"engine_panic\",\"kind\":{},\"location\":{}}}\n",
        serde_json::Value::from(kind),
        serde_json::Value::from(location),
    )
}

/// Drops the build machine's directories from a source path.
fn source_path(file: &str) -> String {
    let file = file.replace('\\', "/");
    let absolute = file.starts_with('/') || file.get(1..3) == Some(":/");
    if !absolute {
        return file;
    }
    // Dependencies: <cargo home>/registry/src/<index>/<crate-version>/...
    // and <cargo home>/git/checkouts/<repo>/<revision>/...; the standard
    // library: /rustc/<commit>/library/...
    for (marker, skip) in [
        ("/registry/src/", 1),
        ("/git/checkouts/", 2),
        ("/rustc/", 1),
    ] {
        if let Some(index) = file.rfind(marker) {
            let rest = &file[index + marker.len()..];
            if let Some(path) = rest.splitn(skip + 1, '/').nth(skip) {
                return path.to_owned();
            }
        }
    }
    file.rsplit('/').next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn parse(line: &str) -> Value {
        assert!(line.ends_with('\n'), "{line:?}");
        assert_eq!(line.matches('\n').count(), 1, "{line:?}");
        serde_json::from_str(line).unwrap()
    }

    #[test]
    fn writes_one_versioned_json_line() {
        assert_eq!(
            panic_line(
                Some("jack-voice-webrtc"),
                "crates/engine/src/webrtc/mod.rs",
                213
            ),
            "{\"version\":2,\"type\":\"engine_panic\",\"kind\":\"jack-voice-webrtc\",\
             \"location\":\"crates/engine/src/webrtc/mod.rs:213\"}\n"
        );
        assert_eq!(
            parse(&panic_line(None, "src/main.rs", 7)),
            json!({
                "version": 2, "type": "engine_panic",
                "kind": "unnamed", "location": "src/main.rs:7",
            })
        );
    }

    #[test]
    fn caps_and_sanitises_kind_and_location() {
        let long_name = format!("{}é\"\n", "t".repeat(70));
        let long_path = format!("crates/{}/naïve\n\"file.rs", "d/".repeat(80));
        let line = parse(&panic_line(Some(&long_name), &long_path, 42));
        let kind = line["kind"].as_str().unwrap();
        let location = line["location"].as_str().unwrap();
        assert_eq!(kind, "t".repeat(64));
        assert_eq!(location.len(), 128);
        assert!(location.ends_with("/na?ve?\"file.rs:42"), "{location}");
        assert!(location.bytes().all(|byte| byte.is_ascii_graphic()));
        let line = parse(&panic_line(Some("a b/c\u{0}"), "x.rs", 1));
        assert_eq!(line["kind"], "a_b_c_");
    }

    #[test]
    fn drops_build_machine_directories() {
        for (file, expected) in [
            (
                "/home/builder/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/rand-0.10.4/src/rngs/thread.rs",
                "rand-0.10.4/src/rngs/thread.rs",
            ),
            (
                "C:\\Users\\builder\\.cargo\\registry\\src\\index.crates.io-1949cf8c6b5b557f\\tokio-1.0.0\\src\\lib.rs",
                "tokio-1.0.0/src/lib.rs",
            ),
            (
                "/home/builder/.cargo/git/checkouts/str0m-abc/1234567/src/lib.rs",
                "src/lib.rs",
            ),
            (
                "/rustc/0123456789abcdef/library/core/src/option.rs",
                "library/core/src/option.rs",
            ),
            ("/home/builder/jack-voice/build/out.rs", "out.rs"),
            ("crates/engine/src/lib.rs", "crates/engine/src/lib.rs"),
        ] {
            assert_eq!(
                parse(&panic_line(Some("main"), file, 3))["location"],
                format!("{expected}:3"),
                "{file}"
            );
        }
    }
}
