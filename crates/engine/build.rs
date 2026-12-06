use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::{env, fs, io, path::Path, process::Command};

// eSpeak NG 1.52.0.
const SOURCE_URL: &str = "https://codeload.github.com/espeak-ng/espeak-ng/tar.gz/4870adfa25b1a32b4361592f1be8a40337c58d6c";
const SOURCE_SHA256: &str = "cd83f84c4e495f281ac14e919aecf2834306ec1ea1b498de8ef6000f3a0f90de";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    let out_dir = env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR");
    let out = Path::new(&out_dir);
    let commit = SOURCE_URL.rsplit('/').next().unwrap();
    let source = out.join(format!("espeak-ng-{commit}"));
    let build = out.join("espeak-build");
    let source_ready = out.join("espeak-source-ready");
    if !fs::read_to_string(&source_ready).is_ok_and(|checksum| checksum == SOURCE_SHA256)
        || !source.is_dir()
    {
        for dir in [&source, &build] {
            if dir.exists() {
                fs::remove_dir_all(dir)?;
            }
        }
        let mut response = ureq::get(SOURCE_URL).call()?;
        let archive = response
            .body_mut()
            .with_config()
            .limit(30 * 1024 * 1024)
            .read_to_vec()?;
        if format!("{:x}", Sha256::digest(&archive)) != SOURCE_SHA256 {
            return Err("eSpeak NG source archive SHA-256 mismatch".into());
        }
        tar::Archive::new(GzDecoder::new(&archive[..])).unpack(out)?;

        // Upstream 1.52.0 fetches Sonic even when USE_LIBSONIC is OFF.
        let deps = source.join("cmake/deps.cmake");
        let content = fs::read_to_string(&deps)?;
        let original = "else()\n  FetchContent_Declare(sonic-git";
        assert!(
            content.contains(original),
            "unexpected eSpeak NG CMake source"
        );
        fs::write(
            deps,
            content.replace(
                original,
                "elseif (USE_LIBSONIC)\n  FetchContent_Declare(sonic-git",
            ),
        )?;
        fs::write(source_ready, SOURCE_SHA256)?;
    }

    run(Command::new("cmake")
        .arg("-S")
        .arg(&source)
        .arg("-B")
        .arg(&build)
        .args([
            "-G",
            "Ninja",
            "-DCMAKE_BUILD_TYPE=Release",
            "-DCMAKE_C_COMPILER=gcc",
            // eSpeak defaults to 160 bytes, shorter than nested Cargo output paths.
            "-DCMAKE_C_FLAGS=-DN_PATH_HOME=4096",
            "-DCMAKE_CXX_COMPILER=g++",
            "-DBUILD_SHARED_LIBS=OFF",
            "-DUSE_MBROLA=OFF",
            "-DUSE_LIBSONIC=OFF",
            "-DUSE_LIBPCAUDIO=OFF",
            "-DUSE_ASYNC=OFF",
            "-DUSE_SPEECHPLAYER=OFF",
            "-DUSE_KLATT=OFF",
        ]))?;
    run(Command::new("cmake").arg("--build").arg(&build).args([
        "--parallel",
        "4",
        "--target",
        "espeak-ng-data/en_dict",
        "espeak-ng-data/no_dict",
        "espeak-ng-data/pt_dict",
    ]))?;

    println!(
        "cargo:rustc-link-search=native={}",
        build.join("src/libespeak-ng").display()
    );
    println!(
        "cargo:rustc-link-search=native={}",
        build.join("src/ucd-tools").display()
    );
    println!("cargo:rustc-link-lib=static=espeak-ng");
    println!("cargo:rustc-link-lib=static=ucd");
    println!("cargo:rustc-link-lib=m");
    Ok(())
}

fn run(command: &mut Command) -> io::Result<()> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "{command:?} exited with {}\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(())
}
