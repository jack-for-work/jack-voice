use std::{env, path::Path};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let root = env::var_os("CARGO_MANIFEST_DIR").expect("Cargo sets CARGO_MANIFEST_DIR");
        let manifest = Path::new(&root).join("windows.manifest");
        println!("cargo::rerun-if-changed=windows.manifest");
        println!("cargo::rustc-link-arg-bin=jack-voice=/MANIFEST:EMBED");
        println!(
            "cargo::rustc-link-arg-bin=jack-voice=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}
