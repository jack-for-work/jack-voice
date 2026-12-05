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
