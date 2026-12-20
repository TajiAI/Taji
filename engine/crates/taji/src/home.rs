//! Where Taji's per-user files live (`~/.taji`), and the one flag every child
//! process takes.

use std::path::PathBuf;
use std::process::Command;

/// `$TAJI_HOME`, else `.taji` under the user's home (`std::env::home_dir`:
/// `$HOME` on Unix, the profile folder on Windows, where `HOME` is unset).
///
/// # Errors
/// No `TAJI_HOME` and no home directory: refused rather than a cwd-relative
/// `.taji`, which would write Taji's files wherever the process started.
pub fn taji_home() -> Result<PathBuf, String> {
    let taji_home = std::env::var_os("TAJI_HOME")
        .filter(|dir| !dir.is_empty())
        .or_else(fallback_home);
    taji_home_from(taji_home, std::env::home_dir())
}

/// A test never resolves the person's `~/.taji`: a per-process temp dir.
fn fallback_home() -> Option<std::ffi::OsString> {
    cfg!(any(test, feature = "test-support")).then(|| {
        std::env::temp_dir()
            .join(format!("taji-test-home-{}", std::process::id()))
            .into()
    })
}

/// [`taji_home`]'s decision with the environment passed in.
fn taji_home_from(
    taji_home: Option<std::ffi::OsString>,
    home: Option<PathBuf>,
) -> Result<PathBuf, String> {
    match (taji_home, home) {
        (Some(dir), _) if !dir.is_empty() => Ok(PathBuf::from(dir)),
        (_, Some(home)) if !home.as_os_str().is_empty() => Ok(home.join(".taji")),
        _ => Err("no home directory is known: set TAJI_HOME to an absolute path".to_string()),
    }
}

/// The folders a run sets to stay off the person's Taji.
const OVERRIDES: [&str; 3] = ["TAJI_STATE_DIR", "TAJI_STORE_DIR", "TAJI_HOME"];

/// Whether this process runs on throwaway folders, any of [`OVERRIDES`] set:
/// it then leaves alone what lives outside them in the person's home, their
/// agents' configs and the Start Menu shortcut.
pub fn throwaway() -> bool {
    throwaway_from(|name| std::env::var_os(name))
}

/// [`throwaway`] with the environment passed in.
pub(crate) fn throwaway_from(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    OVERRIDES
        .iter()
        .any(|name| var(name).is_some_and(|value| !value.is_empty()))
}

/// No console window for a child on Windows, the flag `subcommands::up`
/// gives the kernel itself; nothing elsewhere. `wire::agents` gives it
/// `taji-register`, [`crate::agent`] every child it starts but a terminal sign-in.
pub fn no_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        command,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `taji_home` read `$HOME`, unset on Windows, so it fell back to a
    /// cwd-relative `.taji`. The home comes from `std::env::home_dir` now, and no
    /// home at all is refused.
    #[test]
    fn taji_home_is_the_override_else_the_home_dir_and_never_relative() {
        let home = Some(PathBuf::from("/home/user"));
        assert_eq!(
            taji_home_from(Some("/opt/taji".into()), home.clone()),
            Ok(PathBuf::from("/opt/taji"))
        );
        assert_eq!(
            taji_home_from(Some("".into()), home.clone()),
            Ok(PathBuf::from("/home/user/.taji"))
        );
        assert_eq!(
            taji_home_from(None, home),
            Ok(PathBuf::from("/home/user/.taji"))
        );
        let refused = taji_home_from(None, None).expect_err("no home is refused");
        assert!(refused.contains("TAJI_HOME"), "{refused}");
        assert!(taji_home_from(None, Some(PathBuf::new())).is_err());
    }
}
