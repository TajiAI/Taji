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
