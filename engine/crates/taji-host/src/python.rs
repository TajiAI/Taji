//! Taji's Python: a [`Runtime`] (an interpreter's home holding `sdk/`) and the
//! environment of a lock, a directory named by its bytes ([`env_name`]):
//! carried in the home's `envs/`, else laid once in `<state dir>/python/envs/`
//! by `uv` under the sandbox, behind a proxy admitting PyPI alone.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use taji_plugin::vendor::python;
pub use taji_plugin::vendor::python::env_name;

use crate::process::{Log, lock, private_dir, real};
use crate::proxy::{self, Hosts};
use crate::sandbox::{self, Backend, Policy};

const PYPI: [&str; 2] = ["pypi.org", "files.pythonhosted.org"];
const LAY_WAIT: Duration = Duration::from_secs(600);

/// One lay per environment name at a time.
static LAYS: Mutex<Vec<(String, Arc<tokio::sync::Mutex<()>>)>> = Mutex::new(Vec::new());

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

/// The lock's environment: carried, else laid once (one lay per name at a time).
///
/// # Errors
/// `its environment was not laid: <uv's last line>; see <log>`.
pub(crate) async fn environment(
    rt: &Runtime,
    lock_file: &Path,
    state_dir: &Path,
    backend: Backend,
    log: &Arc<Log>,
) -> Result<PathBuf, String> {
    let bytes = std::fs::read(lock_file).map_err(|e| format!("{}: {e}", lock_file.display()))?;
    let name = env_name(&bytes);
    let carried = rt.home.join("envs").join(&name);
    if carried.is_dir() {
        return Ok(carried);
    }
    let envs = state_dir.join("python").join("envs");
    let laid = envs.join(&name);
    let one = {
        let mut lays = lock(&LAYS);
        if let Some((_, one)) = lays.iter().find(|(n, _)| *n == name) {
            one.clone()
        } else {
            let one = Arc::new(tokio::sync::Mutex::new(()));
            lays.push((name.clone(), one.clone()));
            one
        }
    };
    let _one = one.lock().await;
    if !laid.is_dir() {
        lay(rt, lock_file, &envs, &name, backend, log)
            .await
            .map_err(|why| {
                format!(
                    "its environment was not laid: {why}; see {}",
                    log.path.display()
                )
            })?;
    }
    real(&laid).map_err(|e| format!("{}: {e}", laid.display()))
}

/// `uv pip install --target <name>.tmp` of `lock_file`, confined, renamed `<name>` once whole.
async fn lay(
    rt: &Runtime,
    lock_file: &Path,
    envs: &Path,
    name: &str,
    backend: Backend,
    log: &Arc<Log>,
) -> Result<(), String> {
    let (tmp, scratch) = (envs.join(format!("{name}.tmp")), envs.join("tmp"));
    let _ = std::fs::remove_dir_all(&tmp);
    for dir in [&tmp, &scratch] {
        private_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let resolved = |p: &Path| real(p).map_err(|e| format!("{}: {e}", p.display()));
    let (tmp, scratch, lock_file, uv) = (
        resolved(&tmp)?,
        resolved(&scratch)?,
        resolved(lock_file)?,
        resolved(&uv()?)?,
    );
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let proxy = proxy::listen(
        format!("{name} lay").into(),
        Hosts::parse(&PYPI.map(String::from))?,
        None,
        log.clone(),
    )
    .await
    .map_err(|e| format!("its proxy: {e}"))?;
    let mut read = rt.reads()?;
    read.extend([uv.clone(), lock_file.clone()]);
    let policy = Policy {
        read,
        write: vec![tmp.clone(), scratch.clone()],
        env: vec![
            ("HOME".into(), text(&scratch)),
            ("TMPDIR".into(), text(&scratch)),
            ("UV_NO_CONFIG".into(), "1".into()),
            ("UV_PYTHON_DOWNLOADS".into(), "never".into()),
            ("UV_LINK_MODE".into(), "copy".into()),
        ],
        proxy: Some(proxy.addr),
    };
    let argv: Vec<String> = [
        text(&uv),
        "pip".into(),
        "install".into(),
        "--target".into(),
        text(&tmp),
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
    ]
    .into();
    log.line(&format!("laying {name} off {}", lock_file.display()));
    let child = sandbox::spawn(backend, &argv, &scratch, &policy)?;
    drop(child.stdin);
    let drain = |mut from: Box<dyn Read + Send>| {
        tokio::task::spawn_blocking(move || {
            let mut said = Vec::new();
            let _ = from.read_to_end(&mut said);
            said
        })
    };
    let (out, err) = (drain(child.stdout), drain(child.stderr));
    let mut proc = child.proc;
    let deadline = tokio::time::Instant::now() + LAY_WAIT;
    let exit = loop {
        match proc.try_wait() {
            Ok(Some(exit)) => break exit,
            Ok(None) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Ok(None) => {
                proc.end();
                break format!("no exit in {} s", LAY_WAIT.as_secs());
            }
            Err(e) => break e.to_string(),
        }
    };
    let (out, err) = (out.await.unwrap_or_default(), err.await.unwrap_or_default());
    log.write(&out);
    log.write(&err);
    let err = String::from_utf8_lossy(&err);
    let last = err.lines().rfind(|l| !l.trim().is_empty()).unwrap_or(&exit);
    if exit != "exit code 0" {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(crate::process::clip(last.trim()));
    }
    std::fs::rename(&tmp, envs.join(name)).map_err(|e| format!("{}: {e}", tmp.display()))
}

/// The `uv` beside the kernel's binary, else on `PATH`.
fn uv() -> Result<PathBuf, String> {
    let exe = if cfg!(windows) { "uv.exe" } else { "uv" };
    let beside = std::env::current_exe()
        .ok()
        .and_then(|kernel| Some(kernel.parent()?.join(exe)))
        .filter(|uv| uv.is_file());
    let on_path = || {
        std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(exe))
                .find(|uv| uv.is_file())
        })
    };
    beside
        .or_else(on_path)
        .ok_or_else(|| format!("no `{exe}` beside the kernel or on PATH"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_name_is_stable() {
        assert_eq!(
            env_name(b"packaging==26.0\n"),
            env_name(b"packaging==26.0\n")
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
