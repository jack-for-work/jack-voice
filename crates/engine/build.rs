use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::{env, fs, io, path::Path, process::Command};

// eSpeak NG 1.52.0.
const SOURCE_URL: &str = "https://codeload.github.com/espeak-ng/espeak-ng/tar.gz/4870adfa25b1a32b4361592f1be8a40337c58d6c";
const SOURCE_SHA256: &str = "cd83f84c4e495f281ac14e919aecf2834306ec1ea1b498de8ef6000f3a0f90de";

// ELD-C 0.4.0. The language data in this release is the large database.
const ELD_URL: &str =
    "https://codeload.github.com/nitotm/eldc/tar.gz/4dbce73777891a96886b4648ffe2bfd5c763688d";
const ELD_SHA256: &str = "8cc9104755077f549e0ab477c41770086a88f1a45964d2f874ff65263337928a";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    let target = env::var("TARGET")?;
    if target != env::var("HOST")? {
        return Err("build on the target host so CMake can run the eSpeak data compiler".into());
    }
    let out_dir = env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR");
    let out = Path::new(&out_dir);
    let commit = SOURCE_URL.rsplit('/').next().unwrap();
    let source = out.join(format!("espeak-ng-{commit}"));
    let build = out.join("espeak-build");
    let windows = target.ends_with("-windows-msvc");
    let source_revision = if windows {
        format!("{SOURCE_SHA256}\nmsvc-compat")
    } else {
        SOURCE_SHA256.to_owned()
    };
    let source_ready = out.join("espeak-source-ready");
    if !fs::read_to_string(&source_ready).is_ok_and(|revision| revision == source_revision)
        || !source.is_dir()
    {
        for dir in [&source, &build] {
            if dir.exists() {
                fs::remove_dir_all(dir)?;
            }
        }
        unpack(SOURCE_URL, SOURCE_SHA256, out)?;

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
        if windows {
            // MSVC has no #include_next. Use the existing compatibility implementations.
            for name in ["endian.h", "getopt.h", "unistd.h"] {
                let header = source.join("src/include/compat").join(name);
                let content = fs::read_to_string(&header)?;
                let probe = format!("#if __has_include_next(<{name}>)");
                assert!(
                    content.contains(&probe),
                    "unexpected eSpeak NG header: {name}"
                );
                fs::write(header, content.replace(&probe, "#if 0"))?;
            }
        }
        fs::write(source_ready, source_revision)?;
    }

    let cmake = proto_bin("cmake")?;
    let ninja = proto_bin("ninja")?;
    let mut configure = Command::new(&cmake);
    configure
        .arg("-S")
        .arg(&source)
        .arg("-B")
        .arg(&build)
        .args([
            "-G",
            "Ninja",
            "-DCMAKE_BUILD_TYPE=Release",
            "-DBUILD_SHARED_LIBS=OFF",
            "-DBUILD_TESTING=OFF",
            "-DUSE_MBROLA=OFF",
            "-DUSE_LIBSONIC=OFF",
            "-DUSE_LIBPCAUDIO=OFF",
            "-DUSE_ASYNC=OFF",
            "-DUSE_SPEECHPLAYER=OFF",
            "-DUSE_KLATT=OFF",
        ])
        .arg(format!("-DCMAKE_MAKE_PROGRAM={ninja}"));
    // eSpeak defaults to 160 bytes, shorter than nested Cargo output paths.
    let unix_flags = format!(
        "-DCMAKE_C_FLAGS=-DN_PATH_HOME=4096 \"-ffile-prefix-map={}=/espeak-ng\"",
        source.display()
    );
    match target.as_str() {
        "x86_64-unknown-linux-gnu" => configure.args([
            "-DCMAKE_C_COMPILER=gcc",
            "-DCMAKE_CXX_COMPILER=g++",
            &unix_flags,
        ]),
        "aarch64-apple-darwin" => configure
            .args([
                "-DCMAKE_C_COMPILER=clang",
                "-DCMAKE_CXX_COMPILER=clang++",
                &unix_flags,
                "-DCMAKE_OSX_ARCHITECTURES=arm64",
            ])
            .arg(format!(
                "-DCMAKE_OSX_DEPLOYMENT_TARGET={}",
                env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "13.4".into())
            )),
        "x86_64-pc-windows-msvc" => configure
            .args([
                "-DCMAKE_C_COMPILER=cl",
                "-DCMAKE_CXX_COMPILER=cl",
                "-DCMAKE_POLICY_DEFAULT_CMP0091=NEW",
                "-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded",
            ])
            .arg(format!(
                "-DCMAKE_C_FLAGS=/DN_PATH_HOME=4096 /utf-8 /d1trimfile:\"{}\"",
                source.display()
            )),
        _ => return Err(format!("unsupported target: {target}").into()),
    };
    run(&mut configure)?;
    run(Command::new(cmake).arg("--build").arg(&build).args([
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
    if target.ends_with("-linux-gnu") {
        println!("cargo:rustc-link-lib=m");
    } else if windows {
        println!("cargo:rustc-link-lib=advapi32");
    }
    build_eld(out)
}

fn build_eld(out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let commit = ELD_URL.rsplit('/').next().unwrap();
    let source = out.join(format!("eldc-{commit}"));
    let ready = out.join("eldc-source-ready");
    if !fs::read_to_string(&ready).is_ok_and(|digest| digest == ELD_SHA256) || !source.is_dir() {
        if source.exists() {
            fs::remove_dir_all(&source)?;
        }
        unpack(ELD_URL, ELD_SHA256, out)?;
        fs::write(ready, ELD_SHA256)?;
    }
    cc::Build::new()
        .file(source.join("src/eldc/eldc_lib.c"))
        // The header imports from a DLL on Windows unless the library is being built.
        .define("ELD_BUILD_DLL", None)
        .opt_level(3)
        .debug(false)
        .warnings(false)
        .try_compile("eldc")?;
    Ok(())
}

fn unpack(url: &str, digest: &str, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut response = ureq::get(url).call()?;
    let archive = response
        .body_mut()
        .with_config()
        .limit(30 * 1024 * 1024)
        .read_to_vec()?;
    if format!("{:x}", Sha256::digest(&archive)) != digest {
        return Err(format!("source archive SHA-256 mismatch: {url}").into());
    }
    tar::Archive::new(GzDecoder::new(&archive[..])).unpack(out)?;
    Ok(())
}

fn proto_bin(tool: &str) -> io::Result<String> {
    let output = run(Command::new("proto").args(["bin", tool, "--reporter", "text"]))?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn run(command: &mut Command) -> io::Result<std::process::Output> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "{command:?} exited with {}\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(output)
}
