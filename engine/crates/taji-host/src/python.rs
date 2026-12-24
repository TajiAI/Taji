//! Taji's Python: a [`Runtime`] (an interpreter's home holding `sdk/`) and the
//! environment of a lock, a directory named by its bytes ([`env_name`]):
//! carried in the home's `envs/`, else laid once in `<state dir>/python/envs/`
//! by `uv` in a [`registry::run`] on PyPI. A written plugin's lock is
//! [`resolve`]d from its [`packages`] at its write, the same way.

use std::path::{Path, PathBuf};

use taji_plugin::Manifest;
use taji_plugin::vendor::python;
pub use taji_plugin::vendor::python::env_name;

use crate::process::real;
use crate::proxy::Resolve;
use crate::registry::{self, Command, Fail, Index, Runs};
use crate::sandbox::{Backend, Gate};

/// A Python home: its interpreter, the standard library and `sdk/`.
#[derive(Debug, Clone)]
pub struct Runtime {
    pub home: PathBuf,
}

impl Runtime {
    /// The home resolved.
    ///
    /// # Errors
    /// [`python::check`]'s.
    pub fn at(home: PathBuf) -> Result<Self, String> {
        python::check(&home)?;
        let real = real(&home).map_err(|e| format!("{}: {e}", home.display()))?;
        Ok(Self { home: real })
    }

    /// `bin/python3.15`, Windows' `python.exe`.
    #[must_use]
    pub fn interpreter(&self) -> PathBuf {
        python::interpreter(&self.home)
    }

    /// `[interpreter, -I, -u, -B, sdk/boot.py, <tail>]`.
    #[must_use]
    pub fn argv(&self, tail: &str) -> Vec<String> {
        python::boot(&self.home, tail)
    }

    /// What a process on it reads: the home and its SDK, resolved (a dev home's `sdk` links into the repo).
    pub(crate) fn reads(&self) -> Result<Vec<PathBuf>, String> {
        let sdk = self.home.join("sdk");
        let sdk = real(&sdk).map_err(|e| format!("{}: {e}", sdk.display()))?;
        Ok(vec![self.home.clone(), sdk])
    }
}

/// What a written plugin's lock is resolved from: its `[process.python]
/// packages`, and for a source ([`Manifest::reaches`]) `certifi`, whose
/// bundle it checks TLS against (decision 6). Named again when declared: uv
/// merges a name's requirements, so the lock is the same.
#[must_use]
pub fn packages(manifest: &Manifest) -> Vec<String> {
    let declared = (manifest.process.as_ref())
        .and_then(|p| p.python.as_ref())
        .map(|p| p.packages.clone())
        .unwrap_or_default();
    declared
        .into_iter()
        .chain(manifest.reaches().then(|| "certifi".to_string()))
        .collect()
}

/// Where the environment of the lock `bytes` is: carried in `rt`'s home, else
/// `<state_dir>/python/envs/<its name>`, laid or not.
#[must_use]
pub(crate) fn site(rt: &Runtime, bytes: &[u8], state_dir: &Path) -> PathBuf {
    let name = env_name(bytes);
    let carried = rt.home.join("envs").join(&name);
    if carried.is_dir() {
        return carried;
    }
    state_dir.join("python").join("envs").join(name)
}

/// The lock of `packages`: `uv pip compile --universal --generate-hashes
/// --only-binary :all:` through [`registry::run`], in a folder of its own
/// under `scratch`, removed after. It names no path and holds no comment, so
/// the same packages resolved the same day give the same bytes anywhere.
///
/// # Errors
/// [`Fail`]: the run's, or why its folder or files could not be made or read.
pub async fn resolve(
    rt: &Runtime,
    packages: &[String],
    scratch: &Path,
    resolve: Resolve,
    backend: Backend,
    runs: &Runs,
) -> Result<Vec<u8>, Fail> {
    let what = format!("resolving {}", packages.join(", "));
    let command = |work: &Path| compile(rt, packages, work);
    registry::resolved(scratch, command, &what, Index::PyPI, resolve, backend, runs).await
}

/// `uv pip compile` of `packages`, written to `work`'s `requirements.in`, into
/// its `requirements.lock`, in [`uv`]'s `work`.
fn compile(rt: &Runtime, packages: &[String], work: &Path) -> Result<Command, String> {
    let mut command = uv(rt, work)?;
    let (input, lock) = (
        command.cwd.join("requirements.in"),
        command.cwd.join(Index::PyPI.lock()),
    );
    let lines: String = packages.iter().map(|p| format!("{p}\n")).collect();
    std::fs::write(&input, lines).map_err(|e| format!("{}: {e}", input.display()))?;
    command.argv.extend([
        "pip".into(),
        "compile".into(),
        "--universal".into(),
        "--python-version".into(),
        "3.15".into(),
        "--no-header".into(),
        "--no-annotate".into(),
        "--generate-hashes".into(),
        "--only-binary".into(),
        ":all:".into(),
        "--python".into(),
        text(&rt.interpreter()),
        text(&input),
        "-o".into(),
        text(&lock),
    ]);
    Ok(command)
}

/// `uv` [`registry::tool_in`] `work`, reading `rt` too.
fn uv(rt: &Runtime, work: &Path) -> Result<Command, String> {
    let mut command = registry::tool_in(work, "uv")?;
    command.read.extend(rt.reads()?);
    Ok(command)
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The lock's environment, [`site`]: carried, else [`registry::laid`] by
/// `uv pip install --target`, under the backend `gate` answers, the sandbox
/// gate for a process with a proxy, asked only when a lay runs.
///
/// # Errors
/// [`Fail`]: the lay's, `gate`'s, or why its lock or folders could not be read.
pub async fn environment(
    rt: &Runtime,
    lock_file: &Path,
    state_dir: &Path,
    resolve: Resolve,
    gate: impl FnOnce() -> Gate,
    runs: &Runs,
) -> Result<PathBuf, Fail> {
    let bytes = std::fs::read(lock_file)
        .map_err(|e| Fail::Tool(format!("{}: {e}", lock_file.display())))?;
    let at = site(rt, &bytes, state_dir);
    if at.is_dir() {
        return real(&at).map_err(|e| Fail::Tool(format!("{}: {e}", at.display())));
    }
    let (envs, name) = (state_dir.join("python").join("envs"), env_name(&bytes));
    let what = format!("laying {name} off {}", lock_file.display());
    registry::laid(&envs, &name, |tmp| async move {
        let backend = gate().map_err(Fail::Gate)?;
        registry::logged(
            install(rt, lock_file, &tmp),
            &what,
            Index::PyPI,
            resolve,
            backend,
            runs,
        )
        .await
    })
    .await
}

/// `uv pip install` of `lock_file` into `target`, [`uv`]'s `work`.
fn install(rt: &Runtime, lock_file: &Path, target: &Path) -> Result<Command, String> {
    let mut command = uv(rt, target)?;
    let lock_file = real(lock_file).map_err(|e| format!("{}: {e}", lock_file.display()))?;
    command.read.push(lock_file.clone());
    command.argv.extend([
        "pip".into(),
        "install".into(),
        "--target".into(),
        text(&command.cwd),
        "--python".into(),
        text(&rt.interpreter()),
        "--require-hashes".into(),
        "--only-binary".into(),
        ":all:".into(),
        "--compile-bytecode".into(),
        "--no-cache".into(),
        "--no-progress".into(),
        "-r".into(),
        text(&lock_file),
    ]);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_name_is_stable() {
        assert_eq!(
            env_name(b"packaging==26.0\n"),
            "11daf78e68f63772ff835b3f13fb6f7aa2f7fa7a092adfa01c04d8ec7a40b29b"
        );
        assert_eq!(
            env_name(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn a_home_without_its_sdk_is_no_runtime() {
        let home = tempfile::tempdir().unwrap();
        let python = python::interpreter(home.path());
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        std::fs::write(&python, "").unwrap();
        let why = Runtime::at(home.path().to_path_buf()).unwrap_err();
        assert_eq!(
            why,
            format!(
                "no Python: {} holds no sdk/boot.py (make setup lays one; TAJI_PYTHON names it)",
                home.path().display()
            )
        );
    }

    #[test]
    fn argv_is_isolated() {
        let rt = Runtime {
            home: PathBuf::from("/taji/python"),
        };
        let argv = rt.argv("main.py");
        assert_eq!(argv[0], rt.interpreter().to_string_lossy());
        assert_eq!(&argv[1..4], ["-I", "-u", "-B"]);
        assert_eq!(
            Path::new(&argv[4]),
            Path::new("/taji/python/sdk/boot.py"),
            "{argv:?}"
        );
        assert_eq!(argv[5], "main.py");
    }
}
