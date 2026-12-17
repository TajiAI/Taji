//! Builds and runs the fixture plugin crate under `tests/fixture/`, exercising
//! `taji_sdk::build::products()` and `taji_sdk::products!()` end to end.

use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
fn generated_rows_and_words_end_to_end() {
    let manifest_dir = Path::new(env!("TAJI_CHECKOUT")).join("packages/taji-rs");
    let fixture_manifest = manifest_dir.join("tests/fixture/Cargo.toml");
    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(|d| PathBuf::from(d).join("fixture"))
        .unwrap_or_else(|| std::env::temp_dir().join("taji-sdk-fixture-target"));

    let out = Command::new(env!("CARGO"))
        .arg("run")
        .arg("--offline")
        .arg("--manifest-path")
        .arg(&fixture_manifest)
        .arg("--target-dir")
        .arg(&target_dir)
        .env("CARGO_INCREMENTAL", "0")
        .output()
        .expect("spawn cargo run for fixture plugin");

    assert!(
        out.status.success(),
        "fixture plugin failed ({}):\n--- stdout ---\n{}\n--- stderr ---\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}
