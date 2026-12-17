use std::path::PathBuf;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_guards_hold_in_a_hostile_directory() {
    let tmp = TempDir(std::env::temp_dir().join(format!("taji-bun-guards-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&tmp.0);
    std::fs::create_dir_all(&tmp.0).expect("create temp dir");

    std::fs::write(tmp.0.join("bunfig.toml"), "preload = [\"./mark.ts\"]\n").expect("bunfig.toml");
    std::fs::write(
        tmp.0.join("mark.ts"),
        "await Bun.write(\"marker-bunfig\", \"1\");\n",
    )
    .expect("mark.ts");
    std::fs::write(tmp.0.join(".env"), "TAJI_BUN_PROBE=1\n").expect(".env");

    let opts = tmp.0.join("opts.ts");
    std::fs::write(&opts, "await Bun.write(\"marker-options\", \"1\");\n").expect("opts.ts");

    let probe = tmp.0.join("probe.ts");
    std::fs::write(
        &probe,
        "console.log(process.env.TAJI_BUN_PROBE ?? \"unset\");\n",
    )
    .expect("probe.ts");

    // SAFETY: Single-test binary; mutating process env here has no concurrent readers.
    unsafe {
        std::env::set_var("BUN_OPTIONS", format!("--preload {}", opts.display()));
    }

    let output = taji_bun::run(&probe)
        .expect("bun")
        .current_dir(&tmp.0)
        .output()
        .expect("spawn bun");

    assert!(
        output.status.success(),
        "bun failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "unset");
    assert!(!tmp.0.join("marker-bunfig").exists());
    assert!(!tmp.0.join("marker-options").exists());
}
