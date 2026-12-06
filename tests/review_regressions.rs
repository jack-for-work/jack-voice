use std::{
    fs,
    fs::File,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    process::{Command, Stdio},
};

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
fn corrupt_default_nb_map_warns_and_preserves_startup() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path().join("nb-uttale");
    fs::create_dir(&dir).unwrap();
    for invalid in [&b"bad map"[..], &b"\x1f\x8b\x08\x00"[..]] {
        fs::write(dir.join("east-written.tsv.gz"), invalid).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_jack-voice"))
            .env_remove("JACK_VOICE_NB_LEXICON")
            .env("JACK_VOICE_MODEL_CACHE", temporary.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert!(
            stderr.contains("warning") && stderr.contains("NB Uttale"),
            "{stderr}"
        );
    }
}
