//! Panic reporting on stderr.

/// Replaces the panic hook with one that writes a single `engine_panic` line.
pub fn install_panic_hook() {}

#[cfg(test)]
fn panic_line(thread: Option<&str>, file: &str, line: u32) -> String {
    let _ = (thread, file, line);
    String::new()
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
