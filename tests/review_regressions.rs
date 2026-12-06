#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::{
    fs,
    fs::File,
    io::{BufRead, Cursor, Read, Write},
    process::{Command, Output, Stdio},
};

#[cfg(unix)]
#[test]
fn cleans_stale_espeak_data_at_startup_without_touching_a_running_instance() {
    let temporary = tempfile::tempdir().unwrap();
    let owner = temporary.path().metadata().unwrap().uid();
    let root = temporary.path().join(format!("jack-voice-espeak-{owner}"));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let stale = root.join("data-stale");
    fs::create_dir(&stale).unwrap();
    fs::write(stale.join("marker"), b"stale").unwrap();
    let live = root.join("data-live");
    fs::create_dir(&live).unwrap();
    let lease = File::open(&live).unwrap();
    lease.lock().unwrap();
    let other = root.join("unrelated");
    fs::create_dir(&other).unwrap();

    let status = Command::new(env!("CARGO_BIN_EXE_jack-voice"))
        .env("TMPDIR", temporary.path())
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(!stale.exists());
    assert!(live.is_dir());
    assert!(other.is_dir());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
}

#[test]
fn pins_espeak_source_to_a_commit_and_verifies_it() {
    let build = include_str!("../crates/engine/build.rs");
    assert!(build.contains("/tar.gz/4870adfa25b1a32b4361592f1be8a40337c58d6c"));
    assert!(build.contains("cd83f84c4e495f281ac14e919aecf2834306ec1ea1b498de8ef6000f3a0f90de"));
    assert!(build.contains("Sha256::digest"));
}

#[test]
fn validate_keys_the_cargo_cache_on_the_lockfile() {
    let workflow = include_str!("../.github/workflows/validate.yml");
    assert!(workflow.contains("uses: actions/cache@"));
    assert!(workflow.contains("~/.cargo/registry"));
    assert!(workflow.contains("hashFiles('Cargo.lock')"));
}

#[cfg(unix)]
#[test]
fn falls_back_when_the_shared_espeak_directory_is_unsafe() {
    let temporary = tempfile::tempdir().unwrap();
    let owner = temporary.path().metadata().unwrap().uid();
    let shared = temporary.path().join(format!("jack-voice-espeak-{owner}"));
    fs::write(&shared, "leave this file alone").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_jack-voice"))
        .env("TMPDIR", temporary.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("private temporary directory"), "{stderr}");
    assert_eq!(fs::read_to_string(shared).unwrap(), "leave this file alone");
    assert_eq!(fs::read_dir(temporary.path()).unwrap().count(), 1);
}

#[test]
fn cancellation_documents_the_final_frame_boundary() {
    let protocol = include_str!("../PROTOCOL.md");
    assert!(protocol.contains("No frames for the cancelled request follow `cancelled`."));
}

#[test]
fn explicit_missing_or_invalid_nb_map_fails_at_startup() {
    let temporary = tempfile::tempdir().unwrap();
    let invalid = temporary.path().join("east-written.tsv.gz");
    for exists in [false, true] {
        if exists {
            fs::write(&invalid, "not a gzip").unwrap();
        }
        let output = Command::new(env!("CARGO_BIN_EXE_jack-voice"))
            .env("JACK_VOICE_NB_LEXICON", &invalid)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("NB Uttale map"));
    }
}

#[test]
fn corrupt_default_nb_map_warns_and_synthesizes_with_espeak() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path().join("nb-uttale");
    fs::create_dir(&dir).unwrap();
    for invalid in [&b"bad map"[..], &b"\x1f\x8b\x08\x00"[..]] {
        fs::write(dir.join("east-written.tsv.gz"), invalid).unwrap();
        let output = synthesize_with_style_fixture(temporary.path(), None);
        assert!(output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("warning") && stderr.contains("NB Uttale"),
            "{stderr}"
        );
        assert_ne!(first_sample(&output), 0);
    }
}

#[test]
fn style_row_counts_encoded_phones_after_vocabulary_folding() {
    use flate2::{Compression, write::GzEncoder};

    let temporary = tempfile::tempdir().unwrap();
    let lexicon = temporary.path().join("tiny.tsv.gz");
    let mut compressed = GzEncoder::new(File::create(&lexicon).unwrap(), Compression::default());
    // The selected graph drops the star, leaving one model token before boundaries.
    compressed.write_all("provetest\t★k\n".as_bytes()).unwrap();
    compressed.finish().unwrap();
    let output = synthesize_with_style_fixture(temporary.path(), Some(&lexicon));
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(first_sample(&output), (0.125 * 32767.0_f32).round() as i16);
}

// This test graph wires the style input directly to the waveform output.
fn synthesize_with_style_fixture(dir: &std::path::Path, map: Option<&std::path::Path>) -> Output {
    let model = dir.join("style.onnx");
    let voice = dir.join("style.bin");
    fs::write(&model, include_bytes!("fixtures/style-as-waveform.onnx")).unwrap();
    let rows: Vec<_> = [0.125_f32, 0.25, 0.375]
        .into_iter()
        .flat_map(|sample| std::iter::repeat_n(sample.to_le_bytes(), 256).flatten())
        .collect();
    fs::write(&voice, rows).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_jack-voice"));
    command
        .env("JACK_VOICE_MODEL_CACHE", dir)
        .env_remove("JACK_VOICE_NB_LEXICON");
    if let Some(map) = map {
        command.env("JACK_VOICE_NB_LEXICON", map);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for request in [
        serde_json::json!({"version": 1, "type": "load", "locale": "nb-NO",
            "model_path": model, "voice_path": voice}),
        serde_json::json!({"version": 1, "type": "speak", "locale": "nb-NO",
            "id": "style", "text": "provetest", "speed": "normal"}),
    ] {
        writeln!(input, "{request}").unwrap();
    }
    drop(input);
    child.wait_with_output().unwrap()
}

fn first_sample(output: &Output) -> i16 {
    let mut bytes = Cursor::new(&output.stdout);
    let mut line = String::new();
    for expected in ["ready", "audio"] {
        line.clear();
        bytes.read_line(&mut line).unwrap();
        let packet: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(packet["type"], expected, "{line}");
    }
    let mut length = [0; 4];
    bytes.read_exact(&mut length).unwrap();
    assert!(u32::from_le_bytes(length) >= 2);
    let mut sample = [0; 2];
    bytes.read_exact(&mut sample).unwrap();
    i16::from_le_bytes(sample)
}
