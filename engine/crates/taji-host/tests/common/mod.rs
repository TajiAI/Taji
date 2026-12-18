//! What this crate's `harness = false` test binaries share.

use std::path::{Path, PathBuf};

/// `path` resolved, on Windows without the verbatim prefix, as the runner
/// names a path.
pub fn real(path: &Path) -> PathBuf {
    let real = path.canonicalize().unwrap();
    match real.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(plain) if cfg!(windows) => plain.into(),
        _ => real,
    }
}

pub use taji_plugin::harness::run;

/// A ceiling's memory sentence without the figure it measured:
/// `ceiling: memory 74.7 MiB past 64 MiB` is `ceiling: memory past 64 MiB`.
#[allow(dead_code)]
pub fn unmeasured(said: &str) -> String {
    match (said.find("memory "), said.find(" past ")) {
        (Some(at), Some(past)) if at + 7 < past => {
            format!("{}{}", &said[..at + 7], &said[past + 1..])
        }
        _ => said.to_string(),
    }
}
