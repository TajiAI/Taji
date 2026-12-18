//! Builds `substrate/taji-sdk` for wasm32 and lays the compiler bundle `<profile>/taji-rustc/` from the pinned
//! toolchain (M7i decision 5): `bin/rustc` (on Windows, `bin`) and its host `bin` linked to the toolchain's, its
//! std-less sysroot, and the SDK's rlibs and `shim.rs` under `taji/`, for every profile, so `Toolchain::find` finds
//! it beside the binary as an install's is found. Builds the SDK for the host too, its rlibs in
//! `<profile>/taji-native/`, which `tests/native.rs` builds each source natively against (M7i decision 14).

use std::path::{Path, PathBuf};
use std::process::Command;

/// The sysroot's crates (M7i decision 3): `std` is absent, so `extern crate std;` is E0463.
const SYSROOT_CRATES: [&str; 4] = [
    "core",
    "alloc",
    "compiler_builtins",
    "rustc_std_workspace_core",
];

const SDK: &str = "../../../substrate/taji-sdk";

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    build_bundle(&out);
    build_native(&out);
}

/// `cargo build --release --locked` of `krate` for `target` into `target_dir`, its JSON messages on stdout.
fn sdk_cargo(krate: &str, target_dir: &Path, target: &str) -> std::process::Output {
    // The outer build's flags are dropped below, and with them its path remap: the rlibs ship and are linked
    // into every module, so none names a builder's checkout, home or cargo home (as
    // `taji/scripts/stage.sh` does for the host).
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = root.ancestors().nth(3).unwrap();
    let mut flags = Vec::new();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        flags.push(format!(
            "--remap-path-prefix={}=~",
            PathBuf::from(home).display()
        ));
    }
    // After HOME's, so it wins where the cargo home lies under the home: rustc applies the last match.
    if let Some(cargo_home) = std::env::var_os("CARGO_HOME") {
        flags.push(format!(
            "--remap-path-prefix={}=~/.cargo",
            PathBuf::from(cargo_home).display()
        ));
    }
    flags.push(format!("--remap-path-prefix={}=taji", root.display()));
    let mut cargo = Command::new(std::env::var("CARGO").unwrap());
    cargo
        .args([
            "build",
            "--release",
            "--locked",
            "--message-format=json-render-diagnostics",
            "--target",
            target,
        ])
        .arg("--manifest-path")
        .arg(format!("{krate}/Cargo.toml"))
        .arg("--target-dir")
        .arg(target_dir)
        // The outer build's flags and wrapper (clippy's) are its own: the host's rlibs are built as the wasm
        // ones are, so a native build runs the same code.
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
        .env_remove("RUSTFLAGS")
        .env_remove("RUSTC_WORKSPACE_WRAPPER");
    let built = cargo.output().unwrap();
    assert!(
        built.status.success(),
        "taji-indicator-sdk build for {target} failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    built
}

/// `dir` laid whole by `fill` through a sibling directory renamed over it.
fn lay(dir: &Path, fill: impl FnOnce(&Path)) {
    let laying = dir.with_extension("laying");
    if laying.exists() {
        std::fs::remove_dir_all(&laying).unwrap();
    }
    std::fs::create_dir_all(&laying).unwrap();
    fill(&laying);
    if dir.exists() {
        std::fs::remove_dir_all(dir).unwrap();
    }
    std::fs::rename(&laying, dir).unwrap();
}

/// Copies every rlib `built`'s messages name into `dir`.
fn copy_rlibs(built: &std::process::Output, dir: &Path) {
    for rlib in rlibs(&String::from_utf8_lossy(&built.stdout)) {
        std::fs::copy(&rlib, dir.join(rlib.file_name().unwrap())).unwrap();
    }
}

/// Lays `<profile>/taji-native/`: the SDK's rlibs for the host.
fn build_native(out: &Path) {
    let built = sdk_cargo(
        SDK,
        &out.join("sdk-target"),
        &std::env::var("HOST").unwrap(),
    );
    lay(&profile_dir(out).join("taji-native"), |dir| {
        copy_rlibs(&built, dir)
    });
}

/// Lays `<profile>/taji-rustc/`.
fn build_bundle(out: &Path) {
    println!("cargo:rerun-if-changed={SDK}/src");
    println!("cargo:rerun-if-changed={SDK}/shim.rs");
    println!("cargo:rerun-if-changed={SDK}/Cargo.toml");
    println!("cargo:rerun-if-changed={SDK}/Cargo.lock");
    println!("cargo:rerun-if-changed=../../../substrate/taji-ta/src");
    println!("cargo:rerun-if-changed=../../../substrate/taji-ta/Cargo.toml");
    println!("cargo:rerun-if-changed=../../../substrate/taji-strategy-abi/src");
    println!("cargo:rerun-if-changed=../../../substrate/taji-strategy-abi/Cargo.toml");
    let built = sdk_cargo(SDK, &out.join("sdk-target"), "wasm32-unknown-unknown");
    let toolchain = toolchain_sysroot();
    let host = std::env::var("HOST").unwrap();
    lay(&profile_dir(out).join("taji-rustc"), |laying| {
        let wasm32 = laying.join("lib/rustlib/wasm32-unknown-unknown/lib");
        std::fs::create_dir_all(&wasm32).unwrap();
        let from = toolchain.join("lib/rustlib/wasm32-unknown-unknown/lib");
        let mut laid = 0;
        for entry in std::fs::read_dir(&from)
            .unwrap_or_else(|e| panic!("{}: {e} (the wasm32 target: make setup)", from.display()))
        {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let sysroot_crate = SYSROOT_CRATES
                .iter()
                .any(|c| name.starts_with(&format!("lib{c}-")));
            if sysroot_crate && (name.ends_with(".rlib") || name.ends_with(".rmeta")) {
                std::fs::copy(from.join(&name), wasm32.join(&name)).unwrap();
                laid += 1;
            }
        }
        assert_eq!(
            laid,
            2 * SYSROOT_CRATES.len(),
            "{} lacks a sysroot crate's .rlib or .rmeta",
            from.display()
        );
        let host_dir = laying.join("lib/rustlib").join(&host);
        std::fs::create_dir_all(&host_dir).unwrap();
        link(
            &toolchain.join("lib/rustlib").join(&host).join("bin"),
            &host_dir.join("bin"),
        );
        let taji = laying.join("taji");
        std::fs::create_dir_all(&taji).unwrap();
        copy_rlibs(&built, &taji);
        std::fs::copy(format!("{SDK}/shim.rs"), taji.join("shim.rs")).unwrap();
        // Found beside a test or kernel binary of any profile, as an install's is: no build has another way to it.
        // Windows loads an exe's DLLs from the directory it was started through, so there `bin` links the
        // toolchain's whole `bin`, where rustc_driver's and std's DLLs lie beside rustc.exe.
        #[cfg(windows)]
        link(&toolchain.join("bin"), &laying.join("bin"));
        #[cfg(not(windows))]
        {
            std::fs::create_dir_all(laying.join("bin")).unwrap();
            link(&toolchain.join("bin/rustc"), &laying.join("bin/rustc"));
        }
    });
}

/// The sysroot of the `rustc` cargo builds with, the pinned toolchain's: its `bin/rustc` is the real
/// compiler, not rustup's proxy.
fn toolchain_sysroot() -> PathBuf {
    let rustc = std::env::var("RUSTC").unwrap();
    let printed = Command::new(&rustc)
        .args(["--print", "sysroot"])
        .output()
        .unwrap();
    assert!(printed.status.success(), "{rustc} --print sysroot failed");
    PathBuf::from(String::from_utf8(printed.stdout).unwrap().trim())
}

/// Every library rlib cargo's JSON names: the SDK's and its dependencies', not a build script.
fn rlibs(messages: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for line in messages.lines() {
        let message: serde_json::Value = serde_json::from_str(line).unwrap();
        if message["reason"] != "compiler-artifact" {
            continue;
        }
        let files = message["filenames"].as_array().unwrap();
        found.extend(
            files
                .iter()
                .map(|f| PathBuf::from(f.as_str().unwrap()))
                .filter(|f| f.extension().is_some_and(|e| e == "rlib")),
        );
    }
    found
}

#[cfg(unix)]
fn link(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[cfg(windows)]
fn link(target: &Path, link: &Path) {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link).unwrap();
    } else {
        std::os::windows::fs::symlink_file(target, link).unwrap();
    }
}

/// `OUT_DIR` is `<target>/<profile>/build/<pkg>-<hash>/out` or `.../<pkg>/<hash>/out`.
fn profile_dir(out: &Path) -> &Path {
    out.ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(|b| b.parent())
        .unwrap()
}
