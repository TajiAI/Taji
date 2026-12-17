//! The only code in Taji that starts Bun, and the one lookup of a tool beside
//! the kernel's binary, else on `PATH`. Resolves which `bun` binary and script
//! path to run, and applies guard flags so user `.env`, `bunfig.toml`,
//! auto-install, and `BUN_OPTIONS` cannot interfere.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Bun's flags before any script: no `.env`, no `bunfig.toml`, no auto-install.
pub const GUARDS: [&str; 3] = [
    "--no-env-file",
    #[cfg(not(windows))]
    "--config=/dev/null",
    #[cfg(windows)]
    r"--config=\\.\NUL",
    "--no-install",
];

/// The running executable: canonical on Unix (macOS `current_exe` is not; the tarball's `bin/taji` is a symlink),
/// as given on Windows, where canonical is a `\\?\` path that Electron and agent configs are handed.
pub fn exe() -> PathBuf {
    let exe = std::env::current_exe().expect("current_exe");
    #[cfg(unix)]
    let exe = exe.canonicalize().expect("canonicalize current_exe");
    exe
}

fn dir() -> PathBuf {
    let exe = exe();
    let dir = exe.parent().expect("exe parent");
    let resolved = match dir.file_name().and_then(|n| n.to_str()) {
        Some("deps" | "examples") => dir.parent().unwrap_or(dir),
        Some("out") => dir
            .ancestors()
            .take(5)
            .find(|p| p.file_name().is_some_and(|n| n == "build"))
            .and_then(|b| b.parent())
            .unwrap_or(dir),
        _ => dir,
    };
    resolved.to_path_buf()
}

/// The file `name` beside the kernel's binary, if one is there.
pub fn beside(name: &str) -> Option<PathBuf> {
    Some(dir().join(name)).filter(|file| file.is_file())
}

/// The executable `name` ("uv") beside the kernel's binary, else on `PATH`.
///
/// # Errors
/// Neither holds it, or the one on `PATH` is another program under its name (a version manager's shim).
pub fn tool(name: &str) -> Result<PathBuf, String> {
    tool_in(name, std::env::var_os("PATH").as_deref())
}

/// [`tool`], searching `path` in place of the process's `PATH`.
///
/// # Errors
/// [`tool`]'s.
pub fn tool_in(name: &str, path: Option<&OsStr>) -> Result<PathBuf, String> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    beside(&file).map_or_else(|| on_path(name, &file, path), Ok)
}

fn on_path(name: &str, file: &str, path: Option<&OsStr>) -> Result<PathBuf, String> {
    let found = path
        .iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join(file))
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| {
            format!(
                "no `{file}` beside the kernel ({}) or on PATH",
                dir().display()
            )
        })?;
    let real = found
        .canonicalize()
        .map_err(|e| format!("{}: {e}", found.display()))?;
    if real.file_stem() != Some(OsStr::new(name)) {
        return Err(format!(
            "`{file}` on PATH is {}, which resolves to {}, not {name}",
            found.display(),
            real.display()
        ));
    }
    Ok(found)
}

/// `bun GUARDS… script`, `BUN_OPTIONS` removed from its environment.
///
/// # Errors
/// [`tool`]'s, when no Bun is beside the kernel or on `PATH`.
pub fn run(script: &Path) -> Result<Command, String> {
    let mut cmd = Command::new(tool("bun")?);
    cmd.args(GUARDS).arg(script).env_remove("BUN_OPTIONS");
    Ok(cmd)
}

/// The script of Taji's program `name` ("taji-mcp"): `<name>.js` beside the kernel, else, in a debug build,
/// its checkout source `source` ("agent/src/mcp/stdio.ts").
pub fn script(name: &str, source: &str) -> PathBuf {
    let bundled = format!("{name}.js");
    beside(&bundled).unwrap_or_else(|| absent(&bundled, source))
}

/// `run` of Taji's program `name`'s [`script`].
///
/// # Errors
/// [`run`]'s.
pub fn program(name: &str, source: &str) -> Result<Command, String> {
    run(&script(name, source))
}

#[cfg(debug_assertions)]
fn absent(_bundled: &str, source: &str) -> PathBuf {
    Path::new(env!("TAJI_CHECKOUT")).join(source)
}

#[cfg(not(debug_assertions))]
fn absent(bundled: &str, _source: &str) -> PathBuf {
    dir().join(bundled)
}

/// Whether `taji-mcp.js` lies beside this executable: a package, not a checkout.
pub fn packaged() -> bool {
    beside("taji-mcp.js").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn exe_is_not_a_verbatim_path() {
        assert!(
            !exe().to_string_lossy().starts_with(r"\\?\"),
            "{}",
            exe().display()
        );
    }
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("taji-bun-{label}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("scratch dir");
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_tool_is_the_first_on_path_and_none_names_both_places() {
        let scratch = Scratch::new("path");
        let (empty, holds) = (scratch.0.join("empty"), scratch.0.join("holds"));
        for dir in [&empty, &holds] {
            std::fs::create_dir_all(dir).expect("dir");
        }
        std::fs::write(holds.join("uv"), "").expect("uv");
        let path = std::env::join_paths([&empty, &holds]).expect("PATH");
        assert_eq!(on_path("uv", "uv", Some(&path)), Ok(holds.join("uv")));
        assert_eq!(
            on_path("uv", "uv", Some(empty.as_os_str())),
            Err(format!(
                "no `uv` beside the kernel ({}) or on PATH",
                dir().display()
            ))
        );
        assert_eq!(beside("taji-bun-no-such-file"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_version_managers_shim_on_path_is_not_the_tool() {
        let scratch = Scratch::new("shim");
        let (manager, shims) = (scratch.0.join("mise"), scratch.0.join("shims"));
        std::fs::write(&manager, "#!/bin/sh\n").expect("mise");
        std::fs::create_dir_all(&shims).expect("shims");
        let shim = shims.join("bun");
        std::os::unix::fs::symlink(&manager, &shim).expect("shim");
        let why = on_path("bun", "bun", Some(shims.as_os_str())).unwrap_err();
        let real = manager.canonicalize().expect("real");
        assert_eq!(
            why,
            format!(
                "`bun` on PATH is {}, which resolves to {}, not bun",
                shim.display(),
                real.display()
            )
        );
    }

    #[test]
    fn program_uses_checkout_source_and_guards_in_test_binary() {
        assert!(!packaged());
        let cmd = program("taji-mcp", "agent/src/mcp/stdio.ts").expect("bun");
        let args: Vec<&OsStr> = cmd.get_args().collect();
        let expected_guards: Vec<&OsStr> = GUARDS.iter().map(OsStr::new).collect();
        assert!(args.starts_with(&expected_guards));
        let script = Path::new(args.last().expect("script argument"));
        assert!(script.is_file(), "missing script: {}", script.display());
        assert!(script.ends_with("agent/src/mcp/stdio.ts"));
    }
}
