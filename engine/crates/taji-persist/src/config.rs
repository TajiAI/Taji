//! The state directory and stateless-mode resolution.

use std::path::PathBuf;

/// `TAJI_STATELESS=1` → boot fresh, persist nothing (dev/test escape hatch,
/// `ZED_STATELESS` precedent).
const ENV_STATELESS: &str = "TAJI_STATELESS";

/// `TAJI_STATE_DIR` overrides the platform-default state directory.
const ENV_STATE_DIR: &str = "TAJI_STATE_DIR";

/// The directory name joined under the platform data root. macOS and Windows
/// carry the display-cased product name their conventions expect; Linux uses
/// the lowercase form the rest of the tree already uses.
#[cfg(any(target_os = "macos", target_os = "windows"))]
const APP_DIR: &str = "Taji";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const APP_DIR: &str = "taji";

/// The app's state root: `TAJI_STATE_DIR` if set and non-empty, else the
/// platform-native per-user data directory. The one resolver: the settings,
/// the wire token, the vault and the halt plane all live under it.
#[must_use]
pub fn state_dir() -> PathBuf {
    if let Ok(dir) = std::env::var(ENV_STATE_DIR)
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }
    default_dir()
}

/// Whether this launch keeps nothing across a relaunch (`TAJI_STATELESS=1`):
/// no Desk directories, no kept active Desk or zone.
#[must_use]
pub fn stateless() -> bool {
    std::env::var(ENV_STATELESS).as_deref() == Ok("1")
}

/// The person's own state dir, whatever `TAJI_STATE_DIR` says: what a
/// test-state aid (`TAJI_DEV_UNLOCK`) must never run against.
#[must_use]
pub fn own_state_dir() -> PathBuf {
    platform_dir()
}

/// A test never resolves the person's state: a per-process temp dir.
fn default_dir() -> PathBuf {
    if cfg!(any(test, feature = "test-support")) {
        std::env::temp_dir().join(format!("taji-test-state-{}", std::process::id()))
    } else {
        platform_dir()
    }
}

/// The platform-native per-user data directory: `~/Library/Application
/// Support/Taji/` on macOS, `~/.local/share/taji/` on Linux (honouring an
/// absolute `$XDG_DATA_HOME`), `%LOCALAPPDATA%\\Taji\\` on Windows.
///
/// `dirs::data_local_dir`, not `data_dir`: the two are the same folder on
/// macOS and Linux, and on Windows the local one keeps large working data
/// (gigabytes) out of the Roaming profile. The agent bridge mirrors this
/// rule in `agent/src/mcp/wire.ts`
/// (`stateDir`) to find the wire token.
///
/// If no home directory can be resolved, this falls back to the current
/// directory so a headless/CI invocation still gets a usable path rather
/// than a panic.
fn platform_dir() -> PathBuf {
    match dirs::data_local_dir() {
        Some(root) => root.join(APP_DIR),
        None => PathBuf::from("."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Serializes the tests that set the two variables, restoring them after.
    static ENV: Mutex<()> = Mutex::new(());

    fn with_env(key: &str, value: &str, body: impl FnOnce()) {
        let _lock = ENV
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let saved = std::env::var_os(key);
        // SAFETY: serialized by `ENV`; nothing else in this binary reads either variable.
        unsafe { std::env::set_var(key, value) };
        body();
        // SAFETY: as above.
        unsafe {
            match saved {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
    }

    #[test]
    fn stateless_is_taji_stateless_1() {
        with_env(ENV_STATELESS, "1", || assert!(stateless()));
        with_env(ENV_STATELESS, "0", || assert!(!stateless()));
    }

    #[test]
    fn state_dir_env_overrides_directory() {
        with_env(ENV_STATE_DIR, "/tmp/taji-test-state-dir", || {
            assert_eq!(state_dir(), PathBuf::from("/tmp/taji-test-state-dir"));
        });
        with_env(ENV_STATE_DIR, "", || assert_eq!(state_dir(), default_dir()));
    }

    /// The default store dir follows the platform it runs on, never a
    /// macOS-shaped path on Linux or Windows.
    #[test]
    fn default_dir_is_platform_native() {
        let dir = platform_dir();

        #[cfg(target_os = "macos")]
        assert!(
            dir.ends_with("Library/Application Support/Taji"),
            "macOS default should sit under Application Support, got {dir:?}"
        );

        #[cfg(target_os = "linux")]
        {
            assert!(
                !dir.to_string_lossy().contains("Library"),
                "Linux default must not use the macOS Library path, got {dir:?}"
            );
            assert!(
                dir.ends_with("taji"),
                "Linux default should end in the lowercase app dir, got {dir:?}"
            );
            // `data_local_dir` is `data_dir` on Linux.
            assert_eq!(dirs::data_dir().map(|d| d.join("taji")), Some(dir.clone()));
        }

        // Local, not Roaming, so the app's gigabytes stay out of a roaming
        // profile.
        #[cfg(target_os = "windows")]
        assert!(
            dir.ends_with(r"AppData\Local\Taji"),
            "Windows default should sit under %LOCALAPPDATA%, got {dir:?}"
        );
    }
}
