use std::path::Path;
use std::process::Command;

#[test]
fn checkout_root_and_no_manifest_dir_in_rust_sources() {
    let root = Path::new(env!("TAJI_CHECKOUT"));
    assert!(
        root.join("engine/crates/taji-bun/Cargo.toml").is_file(),
        "TAJI_CHECKOUT ({}) should contain engine/crates/taji-bun/Cargo.toml",
        root.display()
    );

    let needle = concat!("env!(\"", "CARGO_MANIFEST_DIR", "\")");
    let output = Command::new("git")
        .args(["grep", "-n", needle, "--", "*.rs"])
        .current_dir(root)
        .output()
        .expect("run git grep");
    let matches = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.stdout.is_empty(),
        "found {needle} in Rust sources:\n{matches}"
    );
    assert!(
        output.stderr.is_empty(),
        "git grep stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
