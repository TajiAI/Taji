//! A plugin's records for each Desk, `<state>/plugins/<id>/data/desks/<desk>/`,
//! which the kernel alone makes and removes (S1): made for each Desk with a
//! directory while a plugin declaring `desk_records` is seated, removed only
//! when a Desk's delete is recorded. The plugin writes its `data/` while the
//! kernel acts, so every step runs inside a `cap_std` [`Dir`] opened on the
//! plugin's folder, whose lookups never leave it: a link the plugin plants or
//! swaps in at `data`, `desks` or `desks/<desk>` is refused when it leads out,
//! never followed there, and a sweep follows none at all.

use cap_std::ambient_authority;
use cap_std::fs::Dir;
use std::io;
use std::path::{Path, PathBuf};

/// `data/desks/<desk>` made inside plugin `id`'s folder `<state>/plugins/<id>`,
/// with any folder above it, each owner-only as the host makes a process's
/// `data/`. A link on the way leading out is refused and logged, and nothing
/// is made.
pub(crate) fn make(state: &Path, id: &str, desk: &str) {
    let home = state.join("plugins").join(id);
    let mut private = cap_std::fs::DirBuilder::new();
    private.recursive(true);
    #[cfg(unix)]
    cap_std::fs::DirBuilderExt::mode(&mut private, 0o700);
    let made = taji_persist::private_dir(&home)
        .and_then(|()| Dir::open_ambient_dir(&home, ambient_authority()))
        .and_then(|home| home.create_dir_with(desks().join(desk), &private));
    if let Err(e) = made {
        log::warn!("plugin {id}: no records folder for desk {desk} ({e})");
    }
}

/// `data/desks/<desk>` removed inside every plugin's folder under
/// `<state>/plugins`, seated or not: the disk is read, not the registry.
/// Each failure is logged.
pub(crate) fn sweep(state: &Path, desk: &str) {
    for (id, home) in homes(state) {
        if let Err(e) = swept(&home, desk) {
            log::warn!("plugin {id}: desk {desk}'s records not removed ({e})");
        }
    }
}

/// `data/desks`, beneath a plugin's folder.
fn desks() -> PathBuf {
    Path::new("data").join("desks")
}

/// Each folder under `<state>/plugins`, opened, with its name; a link there
/// is skipped.
fn homes(state: &Path) -> Vec<(String, Dir)> {
    let plugins = match Dir::open_ambient_dir(state.join("plugins"), ambient_authority()) {
        Ok(plugins) => plugins,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            log::warn!("plugins: records not swept ({e})");
            return Vec::new();
        }
    };
    let entries = (plugins.entries().into_iter().flatten().flatten())
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    let opened = entries.map(|entry| {
        let name = entry.file_name();
        (name.to_string_lossy().into_owned(), plugins.open_dir(&name))
    });
    (opened.filter_map(|(id, home)| match home {
        Ok(home) => Some((id, home)),
        Err(e) => {
            log::warn!("plugin {id}: records not swept ({e})");
            None
        }
    }))
    .collect()
}

/// `data/desks/<desk>` removed inside `home`. On Unix, `data`, `data/desks`
/// and each directory in the Desk's folder are first given their owner's rwx
/// through handles opened one name at a time without following a link, as
/// uninstall does ([`crate::install::writable`]), so a folder the plugin
/// locked from inside its sandbox still goes and a link at `data` or
/// `data/desks` is refused, even one staying inside its folder. Absent,
/// nothing is done.
fn swept(home: &Dir, desk: &str) -> io::Result<()> {
    let absent = |e: io::Error| match e.kind() {
        io::ErrorKind::NotFound => Ok(()),
        _ => Err(e),
    };
    #[cfg(unix)]
    {
        let desks = match crate::install::owned(home, "data")
            .and_then(|data| crate::install::owned(&data, "desks"))
        {
            Ok(desks) => Dir::from_std_file(desks.into()),
            Err(e) => return absent(e),
        };
        match desks.symlink_metadata(desk) {
            Ok(held) if held.is_dir() => crate::install::writable(&desks, desk)?,
            Ok(_) => {}
            Err(e) => return absent(e),
        }
        desks.remove_dir_all(desk).or_else(absent)
    }
    #[cfg(not(unix))]
    home.remove_dir_all(desks().join(desk)).or_else(absent)
}

#[cfg(all(test, unix))]
mod tests {
    use super::{homes, make, sweep, swept};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::{Path, PathBuf};

    /// `<at>/<desk>/x` written, and its path.
    fn kept(at: &Path, desk: &str) -> PathBuf {
        std::fs::create_dir_all(at.join(desk)).expect("a desk folder");
        let x = at.join(desk).join("x");
        std::fs::write(&x, "x").expect("a record");
        x
    }

    /// Plugin `p`'s `data/` under `state`.
    fn data(state: &Path) -> PathBuf {
        let data = state.join("plugins").join("p").join("data");
        std::fs::create_dir_all(&data).expect("its data folder");
        data
    }

    /// A link the plugin planted at `data/desks`, to a folder outside its
    /// own, is never followed: a sweep and a make leave that folder as it was.
    /// Nor is one to a folder of its own beyond its write grant: the sweep
    /// changes no mode there and removes nothing.
    #[test]
    fn a_symlinked_desks_folder_is_left() {
        let (state, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let x = kept(outside.path(), "d1");
        symlink(outside.path(), data(state.path()).join("desks")).expect("a link out");
        sweep(state.path(), "d1");
        assert!(x.exists(), "the sweep followed the link out");
        make(state.path(), "p", "d2");
        assert!(
            !outside.path().join("d2").exists(),
            "the make followed the link out"
        );

        let state = tempfile::tempdir().unwrap();
        let package = state.path().join("plugins").join("p").join("package-1");
        let f = kept(&package, "d1");
        std::fs::set_permissions(&package, std::fs::Permissions::from_mode(0o555)).unwrap();
        symlink("../package-1", data(state.path()).join("desks")).expect("a link in");
        sweep(state.path(), "d1");
        let mode = std::fs::metadata(&package).unwrap().permissions().mode() & 0o777;
        let left = f.exists();
        std::fs::set_permissions(&package, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(mode, 0o555, "the sweep chmodded through the link in");
        assert!(left, "the sweep removed through the link in");
    }

    /// A plugin's folder checked and opened, then its `data/desks` swapped for
    /// a link out: the removal is refused rather than reaching outside.
    #[test]
    fn a_desks_link_swapped_in_after_the_check_is_not_followed() {
        let (state, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let data = data(state.path());
        kept(&data.join("desks"), "d1");
        let x = kept(outside.path(), "d1");
        let homes = homes(state.path());
        assert_eq!(homes.len(), 1, "p's folder");
        std::fs::rename(data.join("desks"), data.join("was")).expect("moved away");
        symlink(outside.path(), data.join("desks")).expect("a link out");
        for (_, home) in &homes {
            assert!(swept(home, "d1").is_err(), "refused");
        }
        assert!(x.exists(), "the sweep followed the link swapped in");
    }

    /// A Desk's folder, a folder in it, `data/desks` and `data`, each locked
    /// by the plugin from inside its sandbox (read-only, unsearchable or
    /// unreadable), still go at the sweep.
    #[test]
    fn a_desk_folder_its_plugin_made_read_only_is_still_swept() {
        let state = tempfile::tempdir().unwrap();
        let data = data(state.path());
        let desks = data.join("desks");
        kept(&desks.join("d1"), "inner");
        std::fs::write(desks.join("d1").join("x"), "x").expect("a record");
        let mode = |at: &Path, mode| std::fs::set_permissions(at, PermissionsExt::from_mode(mode));
        let locked = [
            (desks.join("d1").join("inner"), 0o000),
            (desks.join("d1"), 0o500),
            (desks.clone(), 0o400),
            (data.clone(), 0o600),
        ];
        for (at, locked) in &locked {
            mode(at, *locked).expect("chmod");
        }
        sweep(state.path(), "d1");
        // Unlocked again for the temporary folder's removal; a swept one is gone.
        for (at, _) in locked.iter().rev() {
            let _ = mode(at, 0o700);
        }
        assert!(!desks.join("d1").exists(), "a locked Desk folder was left");
    }
}
