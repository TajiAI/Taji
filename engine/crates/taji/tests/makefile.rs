//! The Makefile's Windows branch (`OS=Windows_NT`), driven from any host: where `make reset`
//! aims, what the sidecars are called, and which tools stop Taji. Nothing here deletes: `reset`
//! runs without `YES=1`, which only lists, and `down` runs under `-n`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("TAJI_CHECKOUT"))
}

/// `make` as a Windows machine sees it: `OS`, a fake profile, no `TAJI_*` overrides, no `YES`.
fn make(profile: &Path, args: &[&str]) -> Output {
    Command::new("make")
        .arg("-C")
        .arg(root())
        .args(args)
        .env("OS", "Windows_NT")
        .env("LOCALAPPDATA", profile.join("Local"))
        .env("USERPROFILE", profile)
        .env_remove("TAJI_STATE_DIR")
        .env_remove("TAJI_STORE_DIR")
        .env_remove("TAJI_HOME")
        .env_remove("YES")
        .output()
        .expect("make runs")
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn make_on_windows_uses_windows_paths_exe_sidecars_and_taskkill() {
    let profile = std::env::temp_dir().join(format!("taji-makefile-{}", std::process::id()));
    std::fs::create_dir_all(profile.join("Local")).unwrap();
    // make reads forward slashes on Windows; the profile is spelled as the Makefile spells it.
    let fwd = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
    let local = fwd(profile.join("Local"));

    let reset = text(&make(&profile, &["reset"]));
    for want in [
        format!("absent  {local}/Taji\n"),
        format!("absent  {local}/Taji/store\n"),
        format!("absent  {}/.taji\n", fwd(profile.clone())),
        "rerun with YES=1".to_string(),
    ] {
        assert!(reset.contains(&want), "missing {want:?} in:\n{reset}");
    }

    let sidecar = text(&make(&profile, &["-n", "sidecar", "OUT=x"]));
    assert!(sidecar.contains("x/taji-tailscale.exe"), "{sidecar}");
    assert!(sidecar.contains("-p taji-robinhood-window"), "{sidecar}");

    let down = text(&make(&profile, &["-n", "down"]));
    assert!(
        down.contains("taskkill") && down.contains("tasklist"),
        "{down}"
    );
    assert!(!down.contains("pgrep") && !down.contains("pkill"), "{down}");

    std::fs::remove_dir_all(&profile).unwrap();
}
