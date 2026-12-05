//! The resources an install carries beside its binary — the `taji` skill and
//! any tree `stage.sh` adds beside it — laid into the Taji
//! home at a headless boot. `stage.sh` writes the tree and its `digest`; a boot that
//! finds the digest the home already holds writes nothing. The same boot
//! removes what an install set aside in the package's `old/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The file naming what a resources tree holds, in the bundle and in the home.
const DIGEST: &str = "digest";

/// The first of `<exe dir>/..` (`Taji.app`'s `Contents/Resources`, whose `bin/`
/// holds the kernel), `<exe dir>/../Resources` and `<exe dir>/../resources` (an
/// unpacked tarball, `/opt/taji`, the Windows install) that holds a `digest`;
/// `None` for a dev launch, whose binary sits in cargo's target dir.
#[must_use]
pub fn bundled() -> Option<PathBuf> {
    beside(&std::env::current_exe().ok()?)
}

fn beside(exe: &Path) -> Option<PathBuf> {
    let root = exe.parent()?.parent()?;
    ["", "Resources", "resources"]
        .into_iter()
        .map(|name| root.join(name))
        .find(|dir| dir.join(DIGEST).is_file())
}

/// The sha256, lowercase hex, over every regular file under `dir` but its own
/// `digest`, in byte order of the path relative to `dir` (forward slashes; the
/// order of `LC_ALL=C sort`, not of a walk, so `a-b/x` comes before `a/y`),
/// feeding each file's path, a NUL, then its bytes: `stage.sh`'s definition.
///
/// # Errors
/// The filesystem's.
pub fn digest(dir: &Path) -> io::Result<String> {
    let mut files = Vec::new();
    regular_files(dir, "", &mut files)?;
    files.sort();
    let mut hash = Sha256::new();
    for relative in files.iter().filter(|path| *path != DIGEST) {
        hash.update(relative.as_bytes());
        hash.update([0]);
        hash.update(fs::read(dir.join(relative))?);
    }
    Ok(crate::tree::hex64(&hash.finalize()))
}

/// Every regular file under `dir`, as its path relative to the tree's root.
/// A symlink is neither followed nor listed, as `find -type f` does.
fn regular_files(dir: &Path, prefix: &str, files: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let kind = entry.file_type()?;
        if kind.is_dir() {
            regular_files(&entry.path(), &relative, files)?;
        } else if kind.is_file() {
            files.push(relative);
        }
    }
    Ok(())
}

/// Lays each of `bundle`'s top-level directories into `home` when the bundle's
/// digest is not the one `home` holds: each replaced whole, file times kept, the
/// digest written last. `true` when it laid. A bundle with no digest is no staged tree
/// (a dev bundle's `Resources` holds the icon alone) and lays nothing. The
/// home is made or set 0700 first, so a boot closes one an earlier build left
/// open.
///
/// # Errors
/// The filesystem's. The home's digest is gone before anything is replaced,
/// so a lay cut short is laid again at the next boot.
pub fn lay(bundle: &Path, home: &Path) -> io::Result<bool> {
    let want = match fs::read(bundle.join(DIGEST)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    taji_persist::private_dir(home)?;
    let held = home.join(DIGEST);
    if fs::read(&held).is_ok_and(|bytes| bytes == want) {
        return Ok(false);
    }
    absent(fs::remove_file(&held))?;
    for entry in fs::read_dir(bundle)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let to = home.join(entry.file_name());
        absent(fs::remove_dir_all(&to))?;
        crate::paths::copy_tree(&entry.path(), &to)?;
    }
    fs::write(&held, want)?;
    Ok(true)
}

/// Each plugin's skill fragments ([`taji_plugin::Manifest::skill`]) laid
/// beside the laid `taji` skill (`<home>/skills/taji`), and
/// `references/plugins.md`, the routes this build's plugins add
/// ([`crate::plugin::Registry::references`]). A `SKILL.md` fragment is one
/// section between `<!-- plugin:<id> -->` and `<!-- /plugin:<id> -->`,
/// replaced in place when it changed and appended when absent, so a boot
/// after the bundle re-laid the skill whole puts it back, and removed once
/// its plugin is not seated; any other path is
/// written whole when its bytes differ. Nothing where the home holds no laid
/// skill (a dev launch, whose agents read the repo's). Answers the files
/// written.
pub fn lay_plugins(registry: &crate::plugin::Registry) -> Vec<PathBuf> {
    let Ok(home) = crate::home::taji_home() else {
        return Vec::new();
    };
    lay_plugins_into(&home.join("skills").join("taji"), registry)
}

fn lay_plugins_into(skill: &Path, registry: &crate::plugin::Registry) -> Vec<PathBuf> {
    let mut written = Vec::new();
    if !registry.any() || !skill.join("SKILL.md").is_file() {
        return written;
    }
    let mut writes: Vec<(PathBuf, String)> = Vec::new();
    let fragments = registry.skill();
    let main = skill.join("SKILL.md");
    let held = fs::read_to_string(&main).unwrap_or_default();
    let mut next = held.clone();
    for id in sections(&held) {
        if !(fragments.iter()).any(|(plugin, path, _)| *plugin == id && path == "SKILL.md") {
            next = without_section(&next, &id);
        }
    }
    for (id, path, body) in fragments {
        let at = skill.join(&path);
        if path == "SKILL.md" {
            next = with_section(&next, &id, &body);
        } else if fs::read_to_string(&at).ok().as_deref() != Some(&*body) {
            writes.push((at, body.into_owned()));
        }
    }
    if next != held {
        writes.push((main, next));
    }
    let references = skill.join("references").join("plugins.md");
    let text = registry.references();
    if fs::read_to_string(&references).ok().as_deref() != Some(text.as_str()) {
        writes.push((references, text));
    }
    for (at, text) in writes {
        let wrote = at
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&at, text));
        match wrote {
            Ok(()) => written.push(at),
            Err(e) => log::warn!("plugins: {} not laid ({e})", at.display()),
        }
    }
    written
}

/// Plugin `id`'s section's opening and closing markers.
fn markers(id: &str) -> (String, String) {
    (
        format!("<!-- plugin:{id} -->\n"),
        format!("<!-- /plugin:{id} -->\n"),
    )
}

/// The id of each plugin section `held` holds.
fn sections(held: &str) -> Vec<String> {
    (held.split("<!-- plugin:").skip(1))
        .filter_map(|rest| Some(rest.split_once(" -->\n")?.0.to_string()))
        .collect()
}

/// `held` without plugin `id`'s section and the blank line [`with_section`]
/// put before it.
fn without_section(held: &str, id: &str) -> String {
    let (open, close) = markers(id);
    let Some(start) = held.find(&open) else {
        return held.to_string();
    };
    let Some(len) = held[start..].find(&close) else {
        return held.to_string();
    };
    let before = &held[..start];
    let before = (before.strip_suffix('\n'))
        .filter(|b| b.ends_with('\n'))
        .unwrap_or(before);
    format!("{before}{}", &held[start + len + close.len()..])
}

/// `held` with plugin `id`'s section holding `body`: replaced where its
/// markers stand, appended at the end otherwise.
fn with_section(held: &str, id: &str, body: &str) -> String {
    let (open, close) = markers(id);
    let section = format!(
        "{open}{body}{}{close}",
        if body.ends_with('\n') { "" } else { "\n" }
    );
    if let Some(start) = held.find(&open)
        && let Some(len) = held[start..].find(&close)
    {
        return format!(
            "{}{section}{}",
            &held[..start],
            &held[start + len + close.len()..]
        );
    }
    format!(
        "{held}{}{section}",
        if held.is_empty() || held.ends_with("\n\n") {
            ""
        } else if held.ends_with('\n') {
            "\n"
        } else {
            "\n\n"
        }
    )
}

/// A removal of something already gone is no failure.
fn absent(removed: io::Result<()>) -> io::Result<()> {
    match removed {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// The boot's call: what an install set aside, removed. The Windows installer
/// moves a file a running process still holds (an agent
/// session's `taji-mcp.exe`) into `<package root>/old/` before it writes the
/// new one, since Windows lets a running image be renamed and not overwritten
/// (unmeasured); the process that held it may still run, so this
/// is best effort, one log line per file. A dev launch, with no bundle beside
/// it, sweeps nothing; elsewhere `old/` is absent.
pub fn sweep_set_aside() {
    let Some(old) = bundled().and_then(|bundle| bundle.parent().map(|root| root.join("old")))
    else {
        return;
    };
    for (path, removed) in sweep(&old) {
        match removed {
            Ok(()) => log::info!(
                "resources: removed {}, set aside by an install",
                path.display()
            ),
            Err(e) => log::warn!("resources: {} not removed ({e})", path.display()),
        }
    }
}

/// Each regular file in `old`, removed, with what its removal answered; then
/// `old` itself, which fails harmlessly while a file is still held.
fn sweep(old: &Path) -> Vec<(PathBuf, io::Result<()>)> {
    let Ok(entries) = fs::read_dir(old) else {
        return Vec::new();
    };
    let swept = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| {
            let path = entry.path();
            let removed = fs::remove_file(&path);
            (path, removed)
        })
        .collect();
    let _ = fs::remove_dir(old);
    swept
}

/// The boot's call: the bundle beside this binary, if any, laid into the Taji
/// home; `true` when it laid, so the boot re-copies the skill to the agents
/// it is connected to (`wire::agents::skill_resync`). A failure is one line
/// and the boot goes on.
pub fn lay_bundled() -> bool {
    let Some(bundle) = bundled() else {
        return false;
    };
    let home = match crate::home::taji_home() {
        Ok(home) => home,
        Err(e) => {
            log::warn!("resources: {} not laid ({e})", bundle.display());
            return false;
        }
    };
    match lay(&bundle, &home) {
        Ok(true) => {
            log::info!(
                "resources: laid {} into {}",
                bundle.display(),
                home.display()
            );
            true
        }
        Ok(false) => false,
        Err(e) => {
            log::warn!(
                "resources: {} not laid into {} ({e})",
                bundle.display(),
                home.display()
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    /// `stage.sh digest` over [`fixture`]'s tree, run when this test was written.
    const FIXTURE_DIGEST: &str = "48a78b937d41c0e9c5aafb4a2a2d8e4cb220438c368d488e53fec062797c6745";

    /// A tree with known bytes: a top-level `digest` (left out) and a nested
    /// one (hashed), an empty file, bytes that are no UTF-8, and `a-b` beside
    /// `a`, where a sorted walk and a sorted path list disagree.
    fn fixture(root: &Path) {
        let files: [(&str, &[u8]); 7] = [
            ("digest", b"not hashed\n"),
            ("sdk/a/Cargo.toml", b"[package]\nname = \"a\"\n"),
            ("sdk/a/digest", b"hashed: not the top level's\n"),
            ("sdk/a/empty", b""),
            ("sdk/a-b/lib.rs", b"pub fn b() {}\n"),
            ("skills/taji/SKILL.md", b"# taji\n"),
            ("skills/taji/bytes.bin", b"\x00\xff\n\r"),
        ];
        for (path, bytes) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
    }

    /// A staged tree: `digest` holding `digest`, and one file each in `extra`
    /// and `skills`, stamped at `at`.
    fn bundle(root: &Path, digest: &str, at: SystemTime) {
        for (path, text) in [
            ("extra/one/Cargo.toml", "[package]\nname = \"one\"\n"),
            ("skills/taji/SKILL.md", "# taji\n"),
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(at)
                .unwrap();
        }
        fs::write(root.join(DIGEST), format!("{digest}\n")).unwrap();
    }

    #[test]
    fn the_digest_is_the_scripts() {
        let tmp = tempfile::tempdir().unwrap();
        fixture(tmp.path());
        assert_eq!(digest(tmp.path()).unwrap(), FIXTURE_DIGEST);
        #[cfg(unix)]
        {
            let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/stage.sh");
            let out = std::process::Command::new("bash")
                .arg(script)
                .arg("digest")
                .arg(tmp.path())
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            assert_eq!(
                String::from_utf8(out.stdout).unwrap().trim(),
                FIXTURE_DIGEST
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_home_is_the_users_alone_laid_or_found() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |dir: &Path| fs::metadata(dir).unwrap().permissions().mode() & 0o777;
        let tmp = tempfile::tempdir().unwrap();
        let from = tmp.path().join("resources");
        bundle(&from, "d1", SystemTime::now());
        let laid = tmp.path().join("laid");
        assert!(lay(&from, &laid).unwrap());
        assert_eq!(mode(&laid), 0o700);
        let found = tmp.path().join("found");
        fs::create_dir(&found).unwrap();
        fs::write(found.join(DIGEST), "d1\n").unwrap();
        fs::set_permissions(&found, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!lay(&from, &found).unwrap());
        assert_eq!(mode(&found), 0o700);
    }

    #[test]
    fn an_equal_digest_writes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, home) = (tmp.path().join("resources"), tmp.path().join("home"));
        bundle(&from, "d1", SystemTime::now());
        fs::create_dir_all(home.join("extra")).unwrap();
        fs::write(home.join("extra").join("held"), "held").unwrap();
        fs::write(home.join(DIGEST), "d1\n").unwrap();
        assert!(!lay(&from, &home).unwrap());
        assert!(home.join("extra").join("held").exists());
        assert!(!home.join("extra").join("one").exists());
        assert!(!home.join("skills").exists());
    }

    #[test]
    fn a_differing_digest_replaces_each_laid_tree_and_writes_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, home) = (tmp.path().join("resources"), tmp.path().join("home"));
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        bundle(&from, "d2", at);
        for dir in ["extra/old", "skills/old", "kept/cargo"] {
            fs::create_dir_all(home.join(dir)).unwrap();
            fs::write(home.join(dir).join("file"), "old").unwrap();
        }
        fs::write(home.join(DIGEST), "d1\n").unwrap();
        assert!(lay(&from, &home).unwrap());
        assert!(!home.join("extra/old").exists() && !home.join("skills/old").exists());
        for path in ["extra/one/Cargo.toml", "skills/taji/SKILL.md"] {
            assert_eq!(
                fs::read(home.join(path)).unwrap(),
                fs::read(from.join(path)).unwrap()
            );
            assert_eq!(
                fs::metadata(home.join(path)).unwrap().modified().unwrap(),
                at,
                "{path}"
            );
        }
        assert_eq!(fs::read_to_string(home.join(DIGEST)).unwrap(), "d2\n");
        // A directory the bundle does not carry is not its to touch.
        assert!(home.join("kept/cargo/file").exists());
    }

    #[test]
    fn a_home_that_never_held_one_is_laid() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, home) = (tmp.path().join("resources"), tmp.path().join(".taji"));
        bundle(&from, "d1", SystemTime::now());
        assert!(lay(&from, &home).unwrap());
        assert!(home.join("extra/one/Cargo.toml").exists());
        assert_eq!(fs::read_to_string(home.join(DIGEST)).unwrap(), "d1\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_lay_cut_short_leaves_no_digest_so_the_next_boot_lays_again() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, home) = (tmp.path().join("resources"), tmp.path().join("home"));
        bundle(&from, "d2", SystemTime::now());
        std::os::unix::fs::symlink("/", from.join("skills/link")).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join(DIGEST), "d1\n").unwrap();
        assert!(lay(&from, &home).is_err());
        assert!(!home.join(DIGEST).exists());
    }

    #[test]
    fn no_bundle_leaves_the_home_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("bin").join("taji");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        // A dev launch: nothing beside the binary's directory.
        assert_eq!(beside(&exe), None);
        // A dev bundle: `Resources` holds the icon and no digest.
        let resources = tmp.path().join("Resources");
        fs::create_dir_all(&resources).unwrap();
        fs::write(resources.join("taji.icns"), "icon").unwrap();
        let home = tmp.path().join("home");
        fs::create_dir_all(home.join("extra")).unwrap();
        assert!(!lay(&resources, &home).unwrap());
        assert!(home.join("extra").exists());
        assert!(!home.join(DIGEST).exists() && !home.join("skills").exists());
    }

    #[test]
    fn the_sweep_empties_the_packages_old_and_removes_it() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("old");
        fs::create_dir(&old).unwrap();
        for name in ["taji-mcp.exe.1", "taji-mcp.exe.2", "Taji.exe.1"] {
            fs::write(old.join(name), name).unwrap();
        }
        fs::write(tmp.path().join("Taji.exe"), "new").unwrap();
        let mut swept: Vec<String> = sweep(&old)
            .into_iter()
            .map(|(path, removed)| {
                assert!(removed.is_ok(), "{}: {removed:?}", path.display());
                path.file_name().unwrap().to_string_lossy().into_owned()
            })
            .collect();
        swept.sort();
        assert_eq!(swept, ["Taji.exe.1", "taji-mcp.exe.1", "taji-mcp.exe.2"]);
        assert!(!old.exists());
        assert!(tmp.path().join("Taji.exe").is_file());
        assert!(sweep(&old).is_empty());
    }

    #[test]
    fn the_bundle_is_the_resources_beside_the_binarys_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("bin").join("taji");
        fs::create_dir_all(tmp.path().join("resources")).unwrap();
        // No digest, no bundle.
        assert_eq!(beside(&exe), None);
        fs::write(tmp.path().join("resources").join(DIGEST), "d\n").unwrap();
        let found = beside(&exe).unwrap();
        // `Resources` on a Mac's case-insensitive disk names the same directory.
        assert!(found == tmp.path().join("resources") || found == tmp.path().join("Resources"));
    }

    #[test]
    fn the_app_bundle_is_the_directory_above_its_bin() {
        let tmp = tempfile::tempdir().unwrap();
        let resources = tmp.path().join("Taji.app/Contents/Resources");
        let exe = resources.join("bin").join("taji");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(resources.join(DIGEST), "d\n").unwrap();
        assert_eq!(beside(&exe), Some(resources));
    }
}

#[cfg(test)]
mod plugin_tests {
    use std::sync::Arc;

    use super::*;
    use taji_plugin::{Build, Manifest, Plugin};

    use crate::plugin::Registry;

    struct Hello;
    impl Plugin for Hello {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                r#"
id = "hello"
name = "Hello"
version = "0.1.0"
skill = ["SKILL.md", "references/hello.md"]

[[kernel.nodes]]
path = "hello"
description = "waves"
"#,
            )
        }
        fn build(&self, k: &mut Build) {
            k.node("hello", |_| None);
            k.skill("SKILL.md", "## Hello\n\nWave.\n");
            k.skill("references/hello.md", "# Hello\n");
        }
    }

    fn registry() -> Registry {
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(Arc::new(Hello), &wake, None);
        registry
    }

    #[test]
    fn fragments_are_laid_beside_a_laid_skill_and_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let skill = dir.path().join("skills/taji");
        assert!(
            lay_plugins_into(&skill, &registry()).is_empty(),
            "no laid skill, nothing laid"
        );
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join("SKILL.md"), "# taji\n\nThe skill.\n").unwrap();
        let written = lay_plugins_into(&skill, &registry());
        assert_eq!(written.len(), 3, "{written:?}");
        let text = fs::read_to_string(skill.join("SKILL.md")).unwrap();
        assert_eq!(
            text,
            "# taji\n\nThe skill.\n\n<!-- plugin:hello -->\n## Hello\n\nWave.\n<!-- /plugin:hello -->\n"
        );
        assert_eq!(
            fs::read_to_string(skill.join("references/hello.md")).unwrap(),
            "# Hello\n"
        );
        assert!(
            fs::read_to_string(skill.join("references/plugins.md"))
                .unwrap()
                .contains("`GET /read/hello`")
        );
        assert!(
            lay_plugins_into(&skill, &registry()).is_empty(),
            "laid again, nothing written"
        );
        // The section is replaced in place, never appended twice.
        let changed = with_section(&text, "hello", "## Hello\n\nWave twice.\n");
        assert_eq!(changed.matches("<!-- plugin:hello -->").count(), 1);
        assert!(changed.contains("Wave twice."));
        assert!(!changed.contains("Wave.\n<!--"));
    }

    struct Other;
    impl Plugin for Other {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                "id = \"other\"\nname = \"Other\"\nversion = \"0.1.0\"\nskill = [\"SKILL.md\"]\n",
            )
        }
        fn build(&self, k: &mut Build) {
            k.skill("SKILL.md", "## Other\n");
        }
    }

    #[test]
    fn a_section_whose_plugin_is_not_seated_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let skill = dir.path().join("skills/taji");
        fs::create_dir_all(&skill).unwrap();
        let held = with_section("# taji\n", "gone", "## Gone\n");
        fs::write(skill.join("SKILL.md"), &held).unwrap();
        let mut registry = registry();
        let (wake, _) = crate::data::wake_lanes();
        registry.add(Arc::new(Other), &wake, None);
        lay_plugins_into(&skill, &registry);
        let text = fs::read_to_string(skill.join("SKILL.md")).unwrap();
        assert_eq!(
            text,
            "# taji\n\n<!-- plugin:hello -->\n## Hello\n\nWave.\n<!-- /plugin:hello -->\n\n<!-- plugin:other -->\n## Other\n<!-- /plugin:other -->\n",
            "both laid in one lay, the gone one's section removed"
        );
    }
}
