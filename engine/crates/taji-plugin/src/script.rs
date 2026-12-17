//! A test's executable script.

use std::{path::Path, process::Command};

/// A child `/bin/sh` writes it, so this process never holds the file open for writing: a parallel
/// test forking meanwhile would keep that descriptor, and on Linux the spawn would fail with ETXTBSY.
pub fn write_script(path: &Path, body: &str) {
    let wrote = Command::new("/bin/sh")
        .args(["-c", r#"printf '%s' "$1" > "$0" && chmod 755 "$0""#])
        .arg(path)
        .arg(body)
        .status();
    assert!(
        matches!(&wrote, Ok(status) if status.success()),
        "writing the script {}: {wrote:?}",
        path.display()
    );
}
