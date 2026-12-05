//! Repo-wide hygiene gate for the substrate: it never depends on a crate outside
//! `substrate/`, so it builds without a consumer tree.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("stadium/ always has a parent -- the repo root")
        .to_path_buf()
}

/// Every path dependency of every workspace member resolves under `substrate/`.
/// Consumers path-dep the substrate; an edge back out would make the substrate
/// unbuildable without a consumer tree.
#[test]
fn no_path_dependency_leaves_the_substrate() {
    let root = repo_root()
        .canonicalize()
        .expect("canonicalize the substrate root");
    let out = std::process::Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--manifest-path",
        ])
        .arg(root.join("Cargo.toml"))
        .output()
        .expect("run cargo metadata");
    assert!(
        out.status.success(),
        "cargo metadata failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("parse cargo metadata");

    let mut leaks = Vec::new();
    for pkg in meta["packages"].as_array().expect("packages array") {
        for dep in pkg["dependencies"].as_array().expect("dependencies array") {
            // Canonical like `root`: on Windows that is a `\\?\` path, which cargo's are not.
            if let Some(path) = dep["path"].as_str()
                && !Path::new(path)
                    .canonicalize()
                    .expect("canonicalize a path dependency")
                    .starts_with(&root)
            {
                leaks.push(format!(
                    "{} -> {} at {path}",
                    pkg["name"].as_str().unwrap_or("?"),
                    dep["name"].as_str().unwrap_or("?")
                ));
            }
        }
    }
    assert!(
        leaks.is_empty(),
        "substrate members path-depend on crates outside {}:\n{}",
        root.display(),
        leaks.join("\n")
    );
}
