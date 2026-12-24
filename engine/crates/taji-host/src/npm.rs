//! A written TypeScript plugin's packages (decision 5): its `dependencies`
//! [`resolve`]d at its write into a `bun.lock`, and that lock's
//! [`environment`]: carried in the package's `bun/envs/` (the checkers', laid
//! flat by `stage.sh`), else laid once in `<state dir>/bun/envs/<its sha256>`
//! with Bun's isolated linker, so only what was declared sits at its top. Each is
//! `bun install` in a [`registry::run`] on npm, in a working folder holding
//! only the kernel's `package.json` and the lock. A version reaches its
//! environment through the `node_modules` [`link`] beside its script, which
//! Bun and `tsc` both resolve through (P8).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::process::real;
use crate::proxy::Resolve;
use crate::python::env_name;
use crate::registry::{self, Command, Fail, Index, Runs};
use crate::sandbox::{Backend, Gate};

/// Bun's config file argument: none read, here or in its working folder.
#[cfg(not(windows))]
const NO_CONFIG: &str = "--config=/dev/null";
#[cfg(windows)]
const NO_CONFIG: &str = r"--config=\\.\NUL";

/// The `bun.lock` of `dependencies` (each a registry name and its range):
/// `bun install --lockfile-only` over the kernel's own `package.json`, which
/// names nothing else, so the same dependencies give the same lock for any
/// plugin. In a folder of its own under `scratch`, removed after.
///
/// # Errors
/// [`Fail`]: the run's, or why its folder or files could not be made or read.
pub async fn resolve(
    dependencies: &BTreeMap<String, String>,
    scratch: &Path,
    resolve: Resolve,
    backend: Backend,
    runs: &Runs,
) -> Result<Vec<u8>, Fail> {
    backend.runs_bun().map_err(Fail::Gate)?;
    let names: Vec<&str> = dependencies.keys().map(String::as_str).collect();
    let what = format!("resolving {}", names.join(", "));
    let command = |work: &Path| {
        bun(work, &json!(dependencies), None).map(|mut command| {
            command.argv.push("--lockfile-only".into());
            command
        })
    };
    registry::resolved(scratch, command, &what, Index::Npm, resolve, backend, runs).await
}

/// The lock's environment, [`site`]: carried, else [`registry::laid`]:
/// the kernel's `package.json` written again from the lock beside a copy of
/// it, since a frozen install will not run without one, then `bun install
/// --frozen-lockfile --linker isolated`, which takes this machine's packages,
/// under the backend `gate` answers, the sandbox gate for a process with a
/// proxy, asked only when a lay runs.
///
/// # Errors
/// [`Fail`]: the lay's, `gate`'s, or why its lock or folders could not be read.
pub async fn environment(
    lock_file: &Path,
    state_dir: &Path,
    resolve: Resolve,
    gate: impl FnOnce() -> Gate,
    runs: &Runs,
) -> Result<PathBuf, Fail> {
    let bytes = std::fs::read(lock_file)
        .map_err(|e| Fail::Tool(format!("{}: {e}", lock_file.display())))?;
    let name = env_name(&bytes);
    let carried = (taji_bun::exe().parent().and_then(Path::parent))
        .map(|package| package.join("bun").join("envs"));
    let at = site(carried.as_deref(), state_dir, &name);
    if at.is_dir() {
        return real(&at).map_err(|e| Fail::Tool(format!("{}: {e}", at.display())));
    }
    let envs = state_dir.join("bun").join("envs");
    let what = format!("laying {name} off {}", lock_file.display());
    registry::laid(&envs, &name, |tmp| async move {
        let backend = gate()
            .and_then(|b| b.runs_bun().map(|()| b))
            .map_err(Fail::Gate)?;
        let command = dependencies(&bytes)
            .and_then(|declared| bun(&tmp, &declared, Some(&bytes)))
            .map(|mut command| {
                command.argv.extend(
                    ["--frozen-lockfile", "--linker", "isolated", "--no-cache"].map(String::from),
                );
                command
            });
        registry::logged(command, &what, Index::Npm, resolve, backend, runs).await
    })
    .await
}

/// Where the environment `name` is: carried in `carried`, the package's
/// `bun/envs/` beside the kernel's `bin/`, else `<state_dir>/bun/envs/<name>`,
/// laid or not.
fn site(carried: Option<&Path>, state_dir: &Path, name: &str) -> PathBuf {
    if let Some(carried) = carried.map(|envs| envs.join(name))
        && carried.is_dir()
    {
        return carried;
    }
    state_dir.join("bun").join("envs").join(name)
}

/// `dir/node_modules` naming `env/node_modules`, a junction on Windows, where
/// a directory symlink needs Developer Mode; one naming another path is
/// replaced. The one entry of a version the kernel rewrites.
///
/// # Errors
/// Why the old link could not be removed or the new one made.
pub fn link(dir: &Path, env: &Path) -> std::io::Result<()> {
    let (at, target) = (dir.join("node_modules"), env.join("node_modules"));
    if let Ok(meta) = std::fs::symlink_metadata(&at) {
        // Resolved both sides: a junction reads back with Windows' verbatim prefix.
        let named = real(&at).ok();
        if meta.file_type().is_symlink() && named.is_some() && named == real(&target).ok() {
            return Ok(());
        }
        unlink(&at)?;
    }
    made(&target, &at)
}

#[cfg(unix)]
fn unlink(at: &Path) -> std::io::Result<()> {
    std::fs::remove_file(at)
}

#[cfg(windows)]
fn unlink(at: &Path) -> std::io::Result<()> {
    std::fs::remove_dir(at)
}

#[cfg(unix)]
fn made(target: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(windows)]
fn made(target: &Path, at: &Path) -> std::io::Result<()> {
    junction::create(target, at)
}

/// The dependencies a `bun.lock` was resolved from: its root workspace's.
/// A `bun.lock` is JSON with trailing commas.
fn dependencies(lock: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(lock).map_err(|e| format!("bun.lock: {e}"))?;
    let lock: Value = serde_json::from_str(&without_trailing_commas(text))
        .map_err(|e| format!("bun.lock: {e}"))?;
    match &lock["workspaces"][""]["dependencies"] {
        Value::Null => Ok(json!({})),
        declared @ Value::Object(_) => Ok(declared.clone()),
        _ => Err("bun.lock: its root workspace's dependencies are not an object".into()),
    }
}

/// `text` with each comma that closes nothing but whitespace before a `}` or `]` dropped.
fn without_trailing_commas(text: &str) -> String {
    let (mut out, mut quoted, mut escaped) = (String::with_capacity(text.len()), false, false);
    for (i, c) in text.char_indices() {
        if quoted {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => quoted = false,
                _ => {}
            }
        } else if c == '"' {
            quoted = true;
        } else if c == ',' {
            let next = text[i + 1..].trim_start().chars().next();
            if matches!(next, Some('}' | ']')) {
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// `bun install` [`registry::tool_in`] `work`, which holds only the kernel's
/// `package.json` of `dependencies` and, given, the lock. The caller adds its arguments.
fn bun(work: &Path, dependencies: &Value, lock: Option<&[u8]>) -> Result<Command, String> {
    let mut command = registry::tool_in(work, "bun")?;
    let write = |name: &str, bytes: &[u8]| {
        let at = command.cwd.join(name);
        std::fs::write(&at, bytes).map_err(|e| format!("{}: {e}", at.display()))
    };
    write(
        "package.json",
        json!({ "dependencies": dependencies })
            .to_string()
            .as_bytes(),
    )?;
    if let Some(lock) = lock {
        write(Index::Npm.lock(), lock)?;
    }
    command
        .argv
        .extend(["install", NO_CONFIG, "--ignore-scripts"].map(String::from));
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bun writes a comma after a list's or an object's last entry: outside a string each is dropped.
    #[test]
    fn a_bun_lock_reads_as_json_and_its_dependencies_are_its_root_workspaces() {
        let text = "{\"a\": [\"x,]\", \"y\\\",}\",\n],\n\"b\": {},\n}";
        let kept = "{\"a\": [\"x,]\", \"y\\\",}\"\n],\n\"b\": {}\n}";
        assert_eq!(without_trailing_commas(text), kept);
        let checkers = Path::new(env!("TAJI_CHECKOUT")).join("engine/crates/taji-host/checkers");
        let read = |name: &str| std::fs::read(checkers.join(name)).unwrap();
        let declared: Value = serde_json::from_slice(&read("package.json")).unwrap();
        assert_eq!(
            dependencies(&read("bun.lock")),
            Ok(declared["dependencies"].clone())
        );
    }

    #[test]
    fn a_carried_environment_is_preferred_and_the_state_dirs_is_the_fallback() {
        let (package, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let carried = package.path().join("bun").join("envs");
        let laid = state.path().join("bun").join("envs").join("abc");
        assert_eq!(site(Some(&carried), state.path(), "abc"), laid);
        assert_eq!(site(None, state.path(), "abc"), laid);
        std::fs::create_dir_all(carried.join("abc")).unwrap();
        assert_eq!(
            site(Some(&carried), state.path(), "abc"),
            carried.join("abc")
        );
        assert_eq!(
            site(Some(&carried), state.path(), "abd"),
            state.path().join("bun/envs/abd")
        );
    }

    #[test]
    fn a_link_naming_another_path_is_replaced() {
        let (dir, env, other) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        for made in [&env, &other] {
            std::fs::create_dir(made.path().join("node_modules")).unwrap();
        }
        let at = dir.path().join("node_modules");
        let names = || real(&at).unwrap();
        link(dir.path(), other.path()).unwrap();
        assert_eq!(names(), real(&other.path().join("node_modules")).unwrap());
        for _ in 0..2 {
            link(dir.path(), env.path()).unwrap();
            assert_eq!(names(), real(&env.path().join("node_modules")).unwrap());
        }
    }
}
