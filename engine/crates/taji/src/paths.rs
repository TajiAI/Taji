//! Where the package lays a directory beside the kernel ([`packaged`]), and a
//! directory copy that carries each file's mtime, for Windows, where there is no `cp`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The package's `<name>` beside the `bin/` holding the running kernel, where
/// `stage.sh` lays `python/` and `plugins/` on every OS.
#[must_use]
pub fn packaged(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // A link to the kernel (the .deb's /usr/bin/taji) names its real place;
    // Windows' answer is real already, and canonical there is a `\\?\` path,
    // which finds the same directory but is what an error sentence would say.
    #[cfg(not(windows))]
    let exe = exe.canonicalize().ok()?;
    beside(&exe, name)
}

fn beside(exe: &Path, name: &str) -> Option<PathBuf> {
    Some(exe.parent()?.parent()?.join(name))
}

/// Copies `src` (a file or a directory) to `dst`, recursively, each file
/// written through and then stamped with its source's modification time,
/// because cargo's fingerprints compare mtimes and a copy stamped "now"
/// is a rebuild of the whole base. A symlink anywhere in `src` is refused:
/// following one could loop or copy outside the tree, and neither the base's
/// `target/` nor the dataset cache holds one on the host that calls this.
///
/// # Errors
/// A symlink met, or the filesystem's.
pub fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.is_symlink() {
        return Err(io::Error::other(format!(
            "{} is a symlink, which the copy does not follow",
            src.display()
        )));
    }
    if meta.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_tree(&entry.path(), &dst.join(entry.file_name()))?;
        }
        return Ok(());
    }
    // Written through a handle of our own rather than `fs::copy`, so the
    // mtime is set before a read-only source's permissions land on the copy.
    let mut from = fs::File::open(src)?;
    let mut to = fs::File::create(dst)?;
    io::copy(&mut from, &mut to)?;
    to.set_modified(meta.modified()?)?;
    drop(to);
    fs::set_permissions(dst, meta.permissions())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn a_packaged_kernel_finds_python_beside_its_bin() {
        for (exe, home) in [
            (
                "/Applications/Taji.app/Contents/Resources/bin/taji",
                "/Applications/Taji.app/Contents/Resources/python",
            ),
            ("/opt/taji/resources/bin/taji", "/opt/taji/resources/python"),
            ("/home/user/taji/bin/taji", "/home/user/taji/python"),
            (
                r"C:\Program Files\Taji\resources\bin\taji.exe",
                r"C:\Program Files\Taji\resources\python",
            ),
        ] {
            // The last pair is one component on Unix, where `\` separates nothing.
            if cfg!(not(windows)) && exe.contains('\\') {
                continue;
            }
            assert_eq!(
                beside(Path::new(exe), "python").as_deref(),
                Some(Path::new(home))
            );
        }
    }

    #[test]
    fn the_copy_carries_bytes_and_mtimes_through_nested_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("target");
        fs::create_dir_all(src.join("release").join("deps")).unwrap();
        fs::write(src.join("CACHEDIR.TAG"), "sig").unwrap();
        fs::write(src.join("release").join("cache"), b"\x7fELF bin").unwrap();
        fs::write(src.join("release").join("deps").join("a.rlib"), "rlib").unwrap();
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        let files = ["CACHEDIR.TAG", "release/cache", "release/deps/a.rlib"];
        for f in files {
            fs::File::options()
                .write(true)
                .open(src.join(f))
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
        let dst = tmp.path().join("ws").join("target");
        copy_tree(&src, &dst).unwrap();
        for f in files {
            assert_eq!(
                fs::read(src.join(f)).unwrap(),
                fs::read(dst.join(f)).unwrap()
            );
            assert_eq!(
                fs::metadata(dst.join(f)).unwrap().modified().unwrap(),
                old,
                "{f}"
            );
        }
        let lock = tmp.path().join("Cargo.lock");
        fs::write(&lock, "# lock").unwrap();
        copy_tree(&lock, &tmp.path().join("ws").join("Cargo.lock")).unwrap();
        assert_eq!(
            fs::read_to_string(tmp.path().join("ws").join("Cargo.lock")).unwrap(),
            "# lock"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_in_the_tree_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("t");
        fs::create_dir_all(&src).unwrap();
        fs::write(tmp.path().join("outside"), "x").unwrap();
        std::os::unix::fs::symlink(tmp.path().join("outside"), src.join("in")).unwrap();
        let e = copy_tree(&src, &tmp.path().join("d")).unwrap_err();
        assert!(e.to_string().contains("symlink"), "{e}");
    }
}
