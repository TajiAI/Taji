// `tests/headless` boots `examples/headless`, which `cargo test --test heavy_headless` never rebuilds. Both are stamped
// with a hash of the kernel's sources so the suite can name a stale example: file times can't, since a nextest
// archive runs in a fresh checkout where every source is newer than the binaries it carries.
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

fn hash(dir: &Path, hasher: &mut DefaultHasher) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            hash(&path, hasher);
        } else {
            path.hash(hasher);
            std::fs::read(&path).expect("a source").hash(hasher);
        }
    }
}

fn main() {
    let root = Path::new("../../..");
    let mut dirs = vec![Path::new("examples").to_path_buf()];
    for top in ["engine/crates", "plugins"] {
        let mut crates: Vec<_> = std::fs::read_dir(root.join(top))
            .into_iter()
            .flatten()
            .flatten()
            .map(|krate| krate.path().join("src"))
            .filter(|src| src.is_dir())
            .collect();
        crates.sort();
        dirs.extend(crates);
    }
    let mut hasher = DefaultHasher::new();
    for dir in &dirs {
        println!("cargo:rerun-if-changed={}", dir.display());
        hash(dir, &mut hasher);
    }
    println!("cargo:rustc-env=TAJI_SOURCES={:016x}", hasher.finish());
}
