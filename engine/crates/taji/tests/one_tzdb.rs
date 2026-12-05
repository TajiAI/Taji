//! One time-zone database per process: the OS's, through `jiff`. `chrono-tz` compiles its own
//! tzdata in, so a manifest naming it puts a second, older database beside `jiff`'s.

use std::path::{Path, PathBuf};

const ROOTS: &[&str] = &["Cargo.toml", "engine", "plugins", "substrate"];
const SKIPPED_DIRS: &[&str] = &["node_modules", "target", "dist", ".git"];

fn manifests(at: &Path, found: &mut Vec<PathBuf>) {
    if at.is_file() {
        found.push(at.to_path_buf());
        return;
    }
    for entry in std::fs::read_dir(at)
        .expect("a readable directory")
        .flatten()
    {
        let path = entry.path();
        let name = entry.file_name();
        if path.is_dir() && !SKIPPED_DIRS.iter().any(|skip| name == *skip) {
            manifests(&path, found);
        } else if name == "Cargo.toml" {
            found.push(path);
        }
    }
}

#[test]
fn no_manifest_names_chrono_tz() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut found = Vec::new();
    for dir in ROOTS {
        manifests(&root.join(dir), &mut found);
    }
    assert!(found.len() > 20, "the scan found {} manifests", found.len());
    let named: Vec<_> = found
        .iter()
        .filter(|path| {
            std::fs::read_to_string(path)
                .expect("a readable manifest")
                .lines()
                .any(|line| line.trim_start().starts_with("chrono-tz"))
        })
        .collect();
    assert!(named.is_empty(), "chrono-tz is named by {named:?}");
}
