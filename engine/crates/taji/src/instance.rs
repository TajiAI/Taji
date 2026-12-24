//! One Taji per state dir. A kernel holds an exclusive lock on
//! `<state dir>/taji.lock` for its life; a second one on the same dir finds it
//! held and exits, so the bridges and a `taji ui` window that race to boot Taji make
//! one kernel between them. The OS drops the lock with the process, however it
//! dies, so there is no stale lock.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::sync::OnceLock;

/// When this process took the lock, RFC3339 UTC.
static BOOTED_AT: OnceLock<String> = OnceLock::new();

/// When this process took `taji.lock`, `None` before it has. Held here rather
/// than in the file: Windows refuses a read of a range another handle locked.
pub fn booted_at() -> Option<&'static str> {
    BOOTED_AT.get().map(String::as_str)
}

/// Take `<dir>/taji.lock`: `Some` holds it for as long as the `File` lives, so
/// `main` binds it to a local that outlives the kernel loop; `None` is another
/// Taji's.
pub fn acquire(dir: &Path) -> std::io::Result<Option<File>> {
    taji_persist::private_dir(dir)?;
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("taji.lock"))?;
    match file.try_lock() {
        Ok(()) => {
            BOOTED_AT.get_or_init(|| {
                chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
            });
            Ok(Some(file))
        }
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// Whether a Taji holds `<dir>/taji.lock` now.
pub fn held(dir: &Path) -> bool {
    File::open(dir.join("taji.lock"))
        .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_holder_on_one_dir_is_refused_until_the_first_drops() {
        // The lock belongs to the open file, so two opens in one process
        // contend exactly as two processes do.
        let dir = tempfile::tempdir().unwrap();
        assert!(!held(dir.path()), "no lock file yet");
        let first = acquire(dir.path()).unwrap();
        assert!(first.is_some());
        assert!(acquire(dir.path()).unwrap().is_none());
        assert!(held(dir.path()));
        drop(first);
        assert!(!held(dir.path()));
        assert!(acquire(dir.path()).unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn the_state_dir_is_the_users_alone_made_or_found() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |dir: &Path| std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
        let tmp = tempfile::tempdir().unwrap();
        let made = tmp.path().join("made");
        let _first = acquire(&made).unwrap();
        assert_eq!(mode(&made), 0o700);
        let found = tmp.path().join("found");
        std::fs::create_dir(&found).unwrap();
        std::fs::set_permissions(&found, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _second = acquire(&found).unwrap();
        assert_eq!(mode(&found), 0o700);
    }
}
