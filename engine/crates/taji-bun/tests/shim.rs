#![cfg(unix)]

use std::path::PathBuf;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_shims_sentence_reaches_programs_caller() {
    let tmp = TempDir(std::env::temp_dir().join(format!("taji-bun-shim-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&tmp.0);
    let shims = tmp.0.join("shims");
    std::fs::create_dir_all(&shims).expect("shims");
    let manager = tmp.0.join("mise");
    std::fs::write(&manager, "#!/bin/sh\n").expect("mise");
    let shim = shims.join("bun");
    std::os::unix::fs::symlink(&manager, &shim).expect("shim");

    // SAFETY: Single-test binary; mutating process env here has no concurrent readers.
    unsafe {
        std::env::set_var("PATH", &shims);
    }

    let why = taji_bun::program("taji-mcp", "agent/src/mcp/stdio.ts").expect_err("no bun");
    assert_eq!(
        why,
        format!(
            "`bun` on PATH is {}, which resolves to {}, not bun",
            shim.display(),
            manager.canonicalize().expect("real").display()
        )
    );
}
