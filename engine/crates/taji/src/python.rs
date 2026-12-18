//! The kernel's Python: the [`runtime`] a `[process] python` plugin and a
//! source's worker run on, and the [`Workers`], one confined process a
//! provider, kept so quit stops each and `taji_host::reap` finds its pid.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use taji_host::{Gate, Process, Runtime, Spec};
use taji_plugin::vendor::WorkerAsk;
use taji_plugin::vendor::python::{self, Worker};

/// A worker's call waits this long before its owner's own timeout decides.
const CALL_TIMEOUT: Duration = Duration::from_secs(600);

/// `TAJI_PYTHON`, else the package's `python/` beside the kernel's `bin/`,
/// else a debug build's `<repo>/.python`.
///
/// # Errors
/// `no Python: <path> holds no interpreter (…)` or `… no sdk/boot.py (…)`,
/// naming the last place looked.
pub fn runtime() -> Result<Runtime, String> {
    if let Some(home) = std::env::var_os("TAJI_PYTHON") {
        return Runtime::at(home.into());
    }
    let packaged = crate::paths::packaged("python").unwrap_or_default();
    #[cfg(debug_assertions)]
    if !packaged.is_dir() {
        return Runtime::at(PathBuf::from(env!("TAJI_CHECKOUT")).join(".python"));
    }
    Runtime::at(packaged)
}

/// Each provider's worker: `boot.py --worker` on the runtime with the
/// first-party lock's carried environment, home `<state dir>/plugins/<id>`,
/// behind a proxy admitting its ask's hosts.
pub struct Workers {
    runtime: Result<Runtime, String>,
    state_dir: PathBuf,
    gate: Arc<dyn Fn(bool) -> Gate + Send + Sync>,
    held: Mutex<Vec<(String, Process)>>,
}

impl Workers {
    #[must_use]
    pub fn new(
        runtime: Result<Runtime, String>,
        state_dir: PathBuf,
        gate: impl Fn(bool) -> Gate + Send + Sync + 'static,
    ) -> Self {
        Self {
            runtime,
            state_dir,
            gate: Arc::new(gate),
            held: Mutex::default(),
        }
    }

    /// `id`'s worker, made at its first ask.
    ///
    /// # Errors
    /// Why none is made: no Python ([`runtime`]'s sentence), or no lock file.
    pub fn worker(&self, id: &str, ask: WorkerAsk) -> Result<Worker, String> {
        let rt = match &self.runtime {
            Ok(rt) => rt.clone(),
            Err(why) => {
                log::warn!("{id}: no worker: {why}");
                return Err(why.clone());
            }
        };
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, process)) = held.iter().find(|(held, _)| held == id) {
            return Ok(Worker::over(Arc::new(process.clone())));
        }
        let lock = match self.lock_file() {
            Ok(lock) => lock,
            Err(why) => {
                log::warn!("{id}: no worker: {why}");
                return Err(why);
            }
        };
        let spec = Spec {
            id: id.into(),
            argv: rt.argv("--worker"),
            code: rt.home.clone(),
            home: self.state_dir.join("plugins").join(id),
            state: self.state_dir.to_path_buf(),
            call_timeout: CALL_TIMEOUT,
            hosts: ask.hosts.iter().map(ToString::to_string).collect(),
            installed: false,
            relay: None,
            read: Vec::new(),
            env: ask.env,
            python: Some((rt, Some(lock))),
            bun: None,
            ceiling: None,
            resolve: taji_host::proxy::system,
        };
        let process = Process::gated(spec, self.gate.clone());
        held.push((id.into(), process.clone()));
        Ok(Worker::over(Arc::new(process)))
    }

    /// `id`'s worker's status, as a process plugin's row reads its own:
    /// `Err` the sandbox's refusal (or why it stopped); `Ok` with none made.
    pub fn status(&self, id: &str) -> Result<(), String> {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let process = held
            .iter()
            .find(|(held, _)| held == id)
            .map(|(_, p)| p.clone());
        // Unlocked first: a status may run the sandbox's canary.
        drop(held);
        process.map_or(Ok(()), |process| process.status())
    }

    /// The first-party lock as a file, which names its carried environment.
    fn lock_file(&self) -> Result<PathBuf, String> {
        let lock = python::LOCK.as_bytes();
        let file = (self.state_dir.join("python")).join(format!("{}.lock", python::env_name(lock)));
        if !file.is_file() {
            let dir = file.parent().unwrap_or(&self.state_dir);
            std::fs::create_dir_all(dir)
                .and_then(|()| std::fs::write(&file, lock))
                .map_err(|e| format!("{}: {e}", file.display()))?;
        }
        Ok(file)
    }

    /// Stops every worker: the loop's quit.
    pub async fn stop(&self) {
        let held: Vec<Process> = (self.held.lock().unwrap_or_else(PoisonError::into_inner))
            .iter()
            .map(|(_, process)| process.clone())
            .collect();
        for process in held {
            process.stop().await;
        }
    }
}
