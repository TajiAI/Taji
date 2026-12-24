//! The seam between a compiled-in source and its Python: a [`Worker`], a
//! process speaking `taji-plugin/1` started as `boot.py --worker`, which is
//! sent each module's source once (`load`) and calls its functions by name
//! (`call`), each on its lane: one thread a lane in the worker, its own copy of
//! each module, its calls in order. A task inside [`background`] calls on that
//! lane, any other on `fore`. Three makers: over the kernel's confined process
//! ([`Worker::over`]), a Rust closure for tests with no Python
//! ([`Worker::fake`]) and, feature `direct`, an unconfined child for the
//! sources' own tests and live suites, which run with no kernel.

#![forbid(unsafe_code)]

#[cfg(feature = "direct")]
mod direct;

use std::borrow::Cow;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The first-party lock: yfinance, edgartools and theirs, one carried
/// environment for both workers.
pub const LOCK: &str = include_str!("../requirements.lock");

/// The Python checkers' lock: ruff and ty, from `checkers.in`. Universal, so
/// one carried lock lays on every OS, into the state dir on demand.
pub const CHECKERS: &str = include_str!("../checkers.lock");

tokio::task_local! {
    /// The lane the running task's calls go to.
    pub static BACKGROUND: &'static str;
}

/// `f` with every call it makes on `lane`.
pub async fn background<F: Future>(lane: &'static str, f: F) -> F::Output {
    BACKGROUND.scope(lane, f).await
}

/// A lock's environment's name: its sha256 in hex.
#[must_use]
pub fn env_name(lock: &[u8]) -> String {
    Sha256::digest(lock)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The interpreter in a Python home: `bin/python3.15`, Windows' `python.exe`.
#[must_use]
pub fn interpreter(home: &Path) -> PathBuf {
    if cfg!(windows) {
        home.join("python.exe")
    } else {
        home.join("bin").join("python3.15")
    }
}

/// Whether `home` holds what [`boot`] runs: its interpreter, then
/// `sdk/boot.py`, which a home laid before the SDK lacks.
///
/// # Errors
/// `no Python: <home> holds no <interpreter | sdk/boot.py> (make setup lays one; TAJI_PYTHON names it)`.
pub fn check(home: &Path) -> Result<(), String> {
    let boot = home.join("sdk").join("boot.py");
    for (path, what) in [(interpreter(home), "interpreter"), (boot, "sdk/boot.py")] {
        if !path.is_file() {
            return Err(format!(
                "no Python: {} holds no {what} (make setup lays one; TAJI_PYTHON names it)",
                home.display()
            ));
        }
    }
    Ok(())
}

/// `[interpreter, -I, -u, -B, <home>/sdk/boot.py, <tail>]`: no `PYTHON*`
/// variable, user site or working directory on `sys.path`, unbuffered, and no
/// bytecode written.
#[must_use]
pub fn boot(home: &Path, tail: &str) -> Vec<String> {
    let text = |p: PathBuf| p.to_string_lossy().into_owned();
    vec![
        text(interpreter(home)),
        "-I".into(),
        "-u".into(),
        "-B".into(),
        text(home.join("sdk").join("boot.py")),
        tail.into(),
    ]
}

/// The repo's Python, for the sources' own tests and live suites:
/// `TAJI_PYTHON`, else `make setup`'s `.python`.
#[cfg(feature = "direct")]
#[must_use]
pub fn dev_home() -> PathBuf {
    std::env::var_os("TAJI_PYTHON").map_or_else(
        || Path::new(env!("TAJI_CHECKOUT")).join(".python"),
        PathBuf::from,
    )
}

/// A module a worker loads by `key`: its `file` name and its source.
pub struct Module {
    pub key: &'static str,
    pub file: &'static str,
    pub source: Cow<'static, str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// The function raised an exception whose type is named `RateLimited`.
    RateLimited,
    /// `<Type>: <message>`, or an answer that is not the caller's type.
    Python(String),
    /// Not started, timed out, or exited.
    Worker(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RateLimited => f.write_str("rate limited"),
            Self::Python(why) | Self::Worker(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for CallError {}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A worker's process: `{id, <kind>: body}` answered `ok`, or refused
/// `(status, error, reason)`.
pub trait Run: Send + Sync {
    fn send(
        &self,
        kind: &'static str,
        body: Value,
    ) -> BoxFuture<'_, Result<Value, (u16, String, String)>>;
    /// The worker's writable directory.
    fn data(&self) -> PathBuf;
}

#[derive(Clone)]
pub struct Worker(Arc<dyn Run>);

impl Worker {
    #[must_use]
    pub fn over(run: Arc<dyn Run>) -> Self {
        Self(run)
    }

    /// Each call answered by `f(module, name, args)`; no load is asked.
    #[must_use]
    pub fn fake(
        f: impl Fn(&str, &str, &Value) -> Result<Value, CallError> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Fake(Box::new(f))))
    }

    /// The worker unconfined: `<home>`'s interpreter booted `--worker` with
    /// the carried environment, `env` and `HOME` at `data`.
    ///
    /// # Errors
    /// [`check`]'s, or why it did not start or said no hello.
    #[cfg(feature = "direct")]
    pub fn direct(home: &Path, env: &[(String, String)], data: &Path) -> Result<Self, String> {
        Ok(Self(Arc::new(direct::Direct::start(home, env, data)?)))
    }

    /// `module.name(*args)` on this task's lane, answered within `timeout`
    /// (its lane finishes it if it has begun, and passes it if it is still
    /// queued by then); a worker that has not loaded
    /// `module` (`404 no_module`, a fresh or restarted one) is sent it and
    /// asked again.
    ///
    /// # Errors
    /// [`CallError`].
    pub async fn call<T: DeserializeOwned>(
        &self,
        module: &Module,
        name: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<T, CallError> {
        let lane = BACKGROUND.try_with(|lane| *lane).unwrap_or("fore");
        let call = json!({
            "module": module.key,
            "lane": lane,
            "name": name,
            "args": args,
            "within": timeout.as_secs_f64(),
        });
        let asked = async {
            match self.0.send("call", call.clone()).await {
                Err((404, error, _)) if error == "no_module" => {
                    let load = json!({ "module": module.key, "file": module.file, "source": module.source });
                    self.0.send("load", load).await.map_err(refused)?;
                    self.0.send("call", call).await.map_err(refused)
                }
                answer => answer.map_err(refused),
            }
        };
        let ok = tokio::time::timeout(timeout, asked).await.map_err(|_| {
            CallError::Worker(format!(
                "{}.{name} did not answer in {} s",
                module.key,
                timeout.as_secs_f64()
            ))
        })??;
        serde_json::from_value(ok).map_err(|e| {
            CallError::Python(format!("{}.{name} answered off its type: {e}", module.key))
        })
    }

    #[must_use]
    pub fn data(&self) -> PathBuf {
        self.0.data()
    }
}

fn refused((status, error, reason): (u16, String, String)) -> CallError {
    match (status, error.as_str()) {
        (429, "rate_limited") => CallError::RateLimited,
        (500, "python") => CallError::Python(reason),
        _ => CallError::Worker(reason),
    }
}

type Answer = Box<dyn Fn(&str, &str, &Value) -> Result<Value, CallError> + Send + Sync>;

struct Fake(Answer);

impl Run for Fake {
    fn send(
        &self,
        kind: &'static str,
        body: Value,
    ) -> BoxFuture<'_, Result<Value, (u16, String, String)>> {
        let text = |key: &str| body[key].as_str().unwrap_or_default().to_string();
        let answer = match kind {
            "call" => {
                (self.0)(&text("module"), &text("name"), &body["args"]).map_err(|e| match e {
                    CallError::RateLimited => (429, "rate_limited".into(), e.to_string()),
                    CallError::Python(why) => (500, "python".into(), why),
                    CallError::Worker(why) => (502, "plugin_exited".into(), why),
                })
            }
            _ => Ok(json!({})),
        };
        Box::pin(std::future::ready(answer))
    }

    fn data(&self) -> PathBuf {
        std::env::temp_dir()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ECHO: Module = Module {
        key: "taji_echo",
        file: "echo.py",
        source: Cow::Borrowed(
            "import threading\n\
             class RateLimited(Exception): pass\n\
             def where(x): return [threading.current_thread().name, x]\n\
             def busy(): raise RateLimited('slow down')\n\
             def broken(): raise ValueError('no')\n",
        ),
    };

    const LONG: Duration = Duration::from_secs(60);

    #[tokio::test]
    async fn a_fake_worker_answers_a_call_with_its_lane_unseen() {
        let worker = Worker::fake(|module, name, args| match name {
            "where" => Ok(json!([module, args[0]])),
            "busy" => Err(CallError::RateLimited),
            _ => Err(CallError::Python(format!("ValueError: {name}"))),
        });
        let said: (String, i64) = worker.call(&ECHO, "where", json!([7]), LONG).await.unwrap();
        assert_eq!(said, ("taji_echo".into(), 7));
        let busy = worker.call::<Value>(&ECHO, "busy", json!([]), LONG).await;
        assert_eq!(busy, Err(CallError::RateLimited));
        let typed = worker
            .call::<String>(&ECHO, "where", json!([7]), LONG)
            .await;
        assert!(
            matches!(&typed, Err(CallError::Python(why)) if why.starts_with("taji_echo.where answered off its type")),
            "{typed:?}"
        );
    }

    #[test]
    fn an_environment_is_named_by_its_locks_bytes() {
        assert_eq!(
            env_name(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(env_name(LOCK.as_bytes()).len(), 64);
        assert_ne!(env_name(b"a"), env_name(b"a\n"));
    }

    #[test]
    fn the_checkers_lock_pins_ruff_and_ty_alone_and_hashes_each() {
        let mut pins = Vec::new();
        let mut lines = CHECKERS.lines().peekable();
        while let Some(line) = lines.next() {
            if line.is_empty() || line.starts_with([' ', '#']) {
                continue;
            }
            let pin = line.trim_end_matches(['\\', ' ']);
            let mut hashes = 0;
            while let Some(hash) = lines.next_if(|l| l.trim_start().starts_with("--hash=")) {
                let digest = hash.trim().trim_end_matches(['\\', ' ']);
                let hex = digest.strip_prefix("--hash=sha256:").unwrap_or_default();
                assert!(
                    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
                    "{pin}: {digest}"
                );
                hashes += 1;
            }
            assert!(hashes > 0, "{pin} carries no hash");
            pins.push(pin);
        }
        let names: Vec<&str> = pins
            .iter()
            .map(|p| p.split("==").next().unwrap_or_default())
            .collect();
        assert_eq!(names, ["ruff", "ty"]);
        let wanted: Vec<&str> = include_str!("../checkers.in").lines().collect();
        assert_eq!(pins, wanted, "the lock is checkers.in's");
    }

    /// A stale home: the repo's interpreter, and no SDK.
    #[cfg(all(feature = "direct", unix))]
    #[test]
    fn a_home_without_its_sdk_is_named() {
        let home = tempfile::tempdir().unwrap();
        let python = interpreter(home.path());
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(interpreter(&dev_home()), &python).unwrap();
        let Err(why) = Worker::direct(home.path(), &[], &home.path().join("data")) else {
            panic!("a worker");
        };
        assert_eq!(
            why,
            format!(
                "no Python: {} holds no sdk/boot.py (make setup lays one; TAJI_PYTHON names it)",
                home.path().display()
            )
        );
    }

    #[cfg(feature = "direct")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_direct_worker_loads_a_module_and_calls_it_by_lane() {
        let data = tempfile::tempdir().unwrap();
        let worker = Worker::direct(&dev_home(), &[], data.path()).unwrap();
        let fore: (String, i64) = worker.call(&ECHO, "where", json!([1]), LONG).await.unwrap();
        let behind: (String, i64) =
            background("behind", worker.call(&ECHO, "where", json!([2]), LONG))
                .await
                .unwrap();
        assert_eq!((fore.1, behind.1), (1, 2));
        assert_ne!(fore.0, behind.0, "a lane is its own thread");
        let busy = worker.call::<Value>(&ECHO, "busy", json!([]), LONG).await;
        assert_eq!(busy, Err(CallError::RateLimited));
        let broken = worker.call::<Value>(&ECHO, "broken", json!([]), LONG).await;
        assert_eq!(broken, Err(CallError::Python("ValueError: no".into())));
    }

    /// Windows loads numpy's libraries through the process's stdin handle,
    /// which waits behind a read of it: the worker reads a duplicate.
    #[cfg(feature = "direct")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_lane_imports_an_extension_while_the_worker_waits_for_its_next_line() {
        const NUMPY: Module = Module {
            key: "taji_numpy",
            file: "numpy_version.py",
            source: Cow::Borrowed(
                "def version():\n    import numpy\n    return numpy.__version__\n",
            ),
        };
        let data = tempfile::tempdir().unwrap();
        let worker = Worker::direct(&dev_home(), &[], data.path()).unwrap();
        let version = worker
            .call::<String>(&NUMPY, "version", json!([]), LONG)
            .await;
        assert!(version.is_ok(), "{version:?}");
    }

    /// What the tests below load: a counter kept on `sys`, which every module
    /// and lane of one worker shares.
    #[cfg(feature = "direct")]
    const BOUNDS: Module = Module {
        key: "taji_bounds",
        file: "bounds.py",
        source: Cow::Borrowed(
            "import sys\n\
             def spin():\n    sys.taji_spinning = 1\n    while not getattr(sys, 'taji_go', 0): pass\n    return 2\n\
             def bump(name): setattr(sys, name, getattr(sys, name, 0) + 1); return getattr(sys, name)\n\
             def count(name): return getattr(sys, name, 0)\n\
             def bytecode(): return sys.dont_write_bytecode\n\
             def two(): return 1 + 1\n",
        ),
    };

    #[cfg(feature = "direct")]
    fn direct() -> (Worker, tempfile::TempDir) {
        let data = tempfile::tempdir().unwrap();
        (Worker::direct(&dev_home(), &[], data.path()).unwrap(), data)
    }

    #[cfg(feature = "direct")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_worker_never_writes_bytecode() {
        let (worker, _data) = direct();
        let off = worker
            .call::<bool>(&BOUNDS, "bytecode", json!([]), LONG)
            .await;
        assert_eq!(off, Ok(true));
    }

    #[cfg(feature = "direct")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_call_past_its_timeout_answers_why_and_the_next_is_served() {
        let (worker, _data) = direct();
        let short = Duration::from_millis(200);
        let held =
            tokio::time::timeout(LONG, worker.call::<i64>(&BOUNDS, "spin", json!([]), short))
                .await
                .expect("no answer past the call's timeout");
        assert_eq!(
            held,
            Err(CallError::Worker(
                "taji_bounds.spin did not answer in 0.2 s".into()
            ))
        );
        let go = background(
            "other",
            worker.call::<i64>(&BOUNDS, "bump", json!(["taji_go"]), LONG),
        )
        .await;
        assert_eq!(go, Ok(1));
        let next = worker.call::<i64>(&BOUNDS, "two", json!([]), LONG).await;
        assert_eq!(next, Ok(2));
    }

    /// A call still queued behind another when its caller stops waiting is
    /// never run: its side effect does not happen.
    #[cfg(feature = "direct")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_queued_call_whose_caller_has_gone_is_not_run() {
        let (worker, _data) = direct();
        // Loaded on both lanes, so the calls below are one line each.
        for lane in ["fore", "other"] {
            let loaded =
                background(lane, worker.call::<i64>(&BOUNDS, "two", json!([]), LONG)).await;
            assert_eq!(loaded, Ok(2));
        }
        // Holds the foreground lane until `taji_go`, which is read and set on the other.
        let ahead = {
            let worker = worker.clone();
            tokio::spawn(async move { worker.call::<i64>(&BOUNDS, "spin", json!([]), LONG).await })
        };
        while background(
            "other",
            worker.call::<i64>(&BOUNDS, "count", json!(["taji_spinning"]), LONG),
        )
        .await
            != Ok(1)
        {}
        let short = Duration::from_millis(200);
        let queued = worker
            .call::<i64>(&BOUNDS, "bump", json!(["taji_gone"]), short)
            .await;
        assert_eq!(
            queued,
            Err(CallError::Worker(
                "taji_bounds.bump did not answer in 0.2 s".into()
            ))
        );
        let go = background(
            "other",
            worker.call::<i64>(&BOUNDS, "bump", json!(["taji_go"]), LONG),
        )
        .await;
        assert_eq!(go, Ok(1));
        assert_eq!(ahead.await.unwrap(), Ok(2));
        // Behind the abandoned call on the same lane, so it has been passed.
        let ran = worker
            .call::<i64>(&BOUNDS, "count", json!(["taji_gone"]), LONG)
            .await;
        assert_eq!(ran, Ok(0), "the abandoned call ran");
    }

    /// A module's top-level code runs once a lane; when it raises, that
    /// failure answers every later call of the module and it is not run again.
    #[cfg(feature = "direct")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_module_runs_once_a_lane_and_its_failure_is_kept() {
        const BROKEN: Module = Module {
            key: "taji_broken",
            file: "broken.py",
            source: Cow::Borrowed(
                "import sys\n\
                 sys.taji_broken = getattr(sys, 'taji_broken', 0) + 1\n\
                 raise ImportError('gone')\n",
            ),
        };
        const COUNTED: Module = Module {
            key: "taji_counted",
            file: "counted.py",
            source: Cow::Borrowed(
                "import sys\n\
                 sys.taji_counted = getattr(sys, 'taji_counted', 0) + 1\n\
                 def ok(): return True\n",
            ),
        };
        let (worker, _data) = direct();
        let why = Err(CallError::Python("ImportError: gone".into()));
        for _ in 0..2 {
            let broken = worker.call::<Value>(&BROKEN, "any", json!([]), LONG).await;
            assert_eq!(broken, why);
            let ok = worker.call::<bool>(&COUNTED, "ok", json!([]), LONG).await;
            assert_eq!(ok, Ok(true));
        }
        for name in ["taji_broken", "taji_counted"] {
            let runs = worker
                .call::<i64>(&BOUNDS, "count", json!([name]), LONG)
                .await;
            assert_eq!(runs, Ok(1), "{name}");
        }
    }

    /// A call spinning in pure Python on one lane leaves the interpreter to
    /// the foreground and to another lane: the GIL hands off. The spin holds
    /// until the test lets it go, after both answered.
    #[cfg(feature = "direct")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_spinning_lane_holds_no_other_lane_behind_it() {
        let (worker, _data) = direct();
        for lane in ["spin", "other"] {
            let ready = background(lane, worker.call::<i64>(&BOUNDS, "two", json!([]), LONG)).await;
            assert_eq!(ready, Ok(2));
        }
        let spinning = {
            let worker = worker.clone();
            tokio::spawn(background("spin", async move {
                worker.call::<i64>(&BOUNDS, "spin", json!([]), LONG).await
            }))
        };
        // Each read is answered beside the spin once it has begun.
        while worker
            .call::<i64>(&BOUNDS, "count", json!(["taji_spinning"]), LONG)
            .await
            != Ok(1)
        {}
        let fore = worker.call::<i64>(&BOUNDS, "two", json!([]), LONG).await;
        let other = background("other", worker.call::<i64>(&BOUNDS, "two", json!([]), LONG)).await;
        assert_eq!((fore, other), (Ok(2), Ok(2)));
        assert!(!spinning.is_finished(), "answered while the spin held");
        let go = worker
            .call::<i64>(&BOUNDS, "bump", json!(["taji_go"]), LONG)
            .await;
        assert_eq!(go, Ok(1));
        assert_eq!(spinning.await.unwrap(), Ok(2));
    }
}
