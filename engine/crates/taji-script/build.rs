//! Builds `substrate/taji-indicators-wasm` for wasm32; the lane embeds the module as `ta`.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let target_dir = out.join("ta-wasm-target");
    let krate = "../../../substrate/taji-indicators-wasm";
    println!("cargo:rerun-if-changed={krate}/src");
    println!("cargo:rerun-if-changed={krate}/Cargo.toml");
    println!("cargo:rerun-if-changed={krate}/Cargo.lock");
    println!("cargo:rerun-if-changed=../../../substrate/taji-indicators/src");
    println!("cargo:rerun-if-changed=../../../substrate/taji-indicators/Cargo.toml");
    // The outer build's flags are dropped below, and with them its path remap: the module is embedded in
    // the binary, so it names no builder's checkout or home (as `taji/scripts/stage.sh` does for the host).
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = root.ancestors().nth(3).unwrap();
    let mut flags = vec![
        "-C".to_string(),
        "link-arg=--max-memory=67108864".to_string(),
    ];
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        flags.push(format!(
            "--remap-path-prefix={}=~",
            PathBuf::from(home).display()
        ));
    }
    flags.push(format!("--remap-path-prefix={}=taji", root.display()));
    let status = Command::new(std::env::var("CARGO").unwrap())
        .args([
            "build",
            "--release",
            "--locked",
            "--target",
            "wasm32-unknown-unknown",
        ])
        .arg("--manifest-path")
        .arg(format!("{krate}/Cargo.toml"))
        .arg("--target-dir")
        .arg(&target_dir)
        // The outer build's flags and wrapper (clippy's) are for the host, never the wasm target.
        // The isolate's heap limit does not cover wasm memory, so the module carries its own 64 MiB cap.
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
        .env_remove("RUSTFLAGS")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()
        .unwrap();
    assert!(status.success(), "taji-indicators-wasm build failed");
    let wasm = target_dir.join("wasm32-unknown-unknown/release/taji_indicators_wasm.wasm");
    println!("cargo:rustc-env=TA_WASM={}", wasm.display());
}
