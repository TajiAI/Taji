//! One durable atomic write for every state file.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

/// How many times a rename the platform refused for a moment is tried again.
const RETRIES: u32 = 8;

/// `body` at `target`, whole or not at all, and on disk when this returns:
/// `<target>.tmp` written and synced, renamed onto `target`, then the
/// directory synced so the rename itself survives a power loss. Creates the
/// directory. A Windows sharing violation (a scanner or indexer holding
/// `target` open) is retried a few times, as the rename is refused only for as
/// long as the other process holds the file.
///
/// # Errors
/// Whatever the filesystem answered; `target` is then as it was.
pub fn write_atomic(target: &Path, body: &[u8]) -> io::Result<()> {
    write(target, body, false)
}

/// [`write_atomic`], the file readable and writable by its owner alone.
///
/// # Errors
/// Whatever the filesystem answered; `target` is then as it was.
pub fn write_owner_only(target: &Path, body: &[u8]) -> io::Result<()> {
    write(target, body, true)
}

/// `dir` made if absent and set to 0700 either way, so a root an earlier
/// build made 0755 is closed at the next boot; its parents keep the default
/// mode. Elsewhere than Unix, `create_dir_all`: the profile's ACL is the
/// guard.
///
/// # Errors
/// Whatever the filesystem answered.
pub fn private_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        if let Some(parent) = dir.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    fs::create_dir_all(dir)
}

fn write(target: &Path, body: &[u8], owner_only: bool) -> io::Result<()> {
    let dir = target.parent().filter(|dir| !dir.as_os_str().is_empty());
    if let Some(dir) = dir {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(".tmp");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if owner_only {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let mut file = options.open(&tmp)?;
    // `mode` only applies to a file it creates; a temp a crash left may be looser.
    #[cfg(unix)]
    if owner_only {
        file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    }
    // Windows: the state directory's ACL is what keeps others out.
    #[cfg(not(unix))]
    let _ = owner_only;
    file.write_all(body)?;
    file.sync_all()?;
    drop(file);
    retry(|| fs::rename(&tmp, target), sharing)?;
    sync_dir(dir.unwrap_or(Path::new(".")))
}

/// Windows' ACCESS_DENIED, SHARING_VIOLATION and LOCK_VIOLATION: what a rename
/// onto a file another process has open answers.
fn sharing(e: &io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33))
}

fn retry(
    mut op: impl FnMut() -> io::Result<()>,
    transient: impl Fn(&io::Error) -> bool,
) -> io::Result<()> {
    let mut wait = Duration::from_millis(5);
    for _ in 1..RETRIES {
        match op() {
            Err(e) if transient(&e) => {
                std::thread::sleep(wait);
                wait *= 2;
            }
            done => return done,
        }
    }
    op()
}

/// Windows cannot open a directory as a file; its rename is already flushed.
fn sync_dir(dir: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_replaces_the_file_whole_and_leaves_no_temp() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let target = dir.path().join("deep/er/state.json");
        write_atomic(&target, b"one").expect("creates its directory");
        write_atomic(&target, b"two").expect("replaces");
        assert_eq!(fs::read(&target).unwrap(), b"two");
        assert!(!target.with_extension("json.tmp").exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_owner_only_write_is_owner_only_even_over_a_looser_temp() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("a temp dir");
        let target = dir.path().join("state.json");
        let tmp = dir.path().join("state.json.tmp");
        fs::write(&tmp, "left by a crash").unwrap();
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644)).unwrap();
        write_owner_only(&target, b"x").expect("writes");
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_target_that_cannot_be_replaced_is_left_as_it_was() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let target = dir.path().join("state.json");
        fs::create_dir(&target).unwrap();
        assert!(write_atomic(&target, b"x").is_err());
        assert!(target.is_dir());
    }

    #[test]
    fn a_transient_refusal_is_retried_and_another_is_not() {
        let mut left = 3;
        let flaky = || {
            left -= 1;
            if left > 0 {
                Err(io::Error::other("busy"))
            } else {
                Ok(())
            }
        };
        assert!(retry(flaky, |_| true).is_ok());
        assert_eq!(left, 0);

        let mut tries = 0;
        let broken = || {
            tries += 1;
            Err(io::Error::other("gone"))
        };
        assert!(retry(broken, |_| false).is_err());
        assert_eq!(tries, 1);

        let mut tries = 0;
        let stuck = || {
            tries += 1;
            Err(io::Error::other("busy"))
        };
        assert!(retry(stuck, |_| true).is_err());
        assert_eq!(tries, RETRIES);
    }
}
