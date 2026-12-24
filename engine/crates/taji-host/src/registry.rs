//! One confined run of a package tool against a registry ([`Index`]): under
//! the sandbox, behind a proxy admitting that registry's hosts alone, with a
//! scratch `HOME` and `TMPDIR` of its own beside its working folder, removed
//! after. The proxy notes the first admitted host it could not reach, and the
//! run ends the tool there rather than wait out its retries ([`Fail::Unreached`]).
//! An environment such a run lays is [`laid`] once per name. Each run, and
//! each of the write's checkers ([`crate::lint`]), starts on the supervisor
//! core where its [`Runs`] keep it.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::ceiling::Ceiling;
use crate::process::{Scratch, clip, lock, private_dir, real};
use crate::proxy::{self, Hosts, Resolve};
use crate::sandbox::{Backend, Policy, Status};
use crate::supervise::{Budget, Confine, Held, Log, NotStarted, Running, Slot, Start};

/// A registry a run reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Index {
    PyPI,
    Npm,
}

impl Index {
    fn hosts(self) -> &'static [&'static str] {
        match self {
            Self::PyPI => &["pypi.org", "files.pythonhosted.org"],
            Self::Npm => &["registry.npmjs.org"],
        }
    }

    /// The lock its tool's resolve writes in its working folder.
    pub(crate) fn lock(self) -> &'static str {
        match self {
            Self::PyPI => "requirements.lock",
            Self::Npm => "bun.lock",
        }
    }

    /// Its tool's environment beyond `HOME` and `TMPDIR`, under `scratch`.
    /// uv's cache named, as Windows' container hands the tool its own
    /// `LOCALAPPDATA`, where uv cannot rename a file into its cache.
    /// Its roots are uv's own where the sandbox names no `SSL_CERT_FILE`: none grants the system's store.
    fn env(self, scratch: &Path) -> Vec<(String, String)> {
        let under = |name: &str| scratch.join(name).to_string_lossy().into_owned();
        let pairs = match self {
            Self::PyPI => vec![
                ("UV_NO_CONFIG", "1".into()),
                ("UV_PYTHON_DOWNLOADS", "never".into()),
                ("UV_LINK_MODE", "copy".into()),
                ("UV_TLS_CA_STORE", "bundled".into()),
                ("UV_CACHE_DIR", under("cache")),
            ],
            Self::Npm => vec![
                ("BUN_INSTALL_CACHE_DIR", under("cache")),
                ("XDG_CONFIG_HOME", under("config")),
            ],
        };
        pairs.into_iter().map(|(k, v)| (k.into(), v)).collect()
    }
}

/// Why a run failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// The registry's `host` was not reached, `why` in its proxy's words; the
    /// tool was ended there.
    Unreached { host: String, why: String },
    /// The tool's last line, the seconds it outlasted its wait, or why it did not start.
    Tool(String),
    /// The sandbox gate for a process with a proxy refused, in its words: nothing ran.
    Gate(String),
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreached { why, .. } => f.write_str(why),
            Self::Tool(why) | Self::Gate(why) => f.write_str(why),
        }
    }
}

/// What a run starts, where, and what it may touch beside its scratch.
pub(crate) struct Command {
    pub argv: Vec<String>,
    /// Its working folder, granted in `read` or `write`.
    pub cwd: PathBuf,
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
}

/// Where runs are told and kept: `log`, its caller's, told what each run
/// is and what its proxy refused, and `dir`, a plugin's `<home>/run` for
/// what is laid, resolved or checked for it, the kernel's `<state>/run` for
/// the checkers' environments. In `dir` each run's program logs to
/// `<program>.log`, its stderr as it comes and, unless [`Fed`] says not, its stdout at its end, and
/// keeps its pid file while it runs, where the boot reap reads it
/// ([`crate::reap`]). Each run starts on a [`Slot`] of its own
/// ([`Budget::Once`]), the leader of its group, under [`Ceiling::TOOL`].
#[derive(Clone)]
pub struct Runs {
    log: Arc<Log>,
    dir: PathBuf,
    /// [`Ceiling::TOOL`], which a test sets small.
    pub(crate) ceiling: Ceiling,
}

/// What a run left: its exit, whether its owner asked for its end, its
/// ceiling's sentence where a breach ended it, its stdout and its stderr's last lines.
pub(crate) struct Ran {
    pub status: Status,
    pub asked: bool,
    pub breach: Option<String>,
    pub out: Vec<u8>,
    pub last: String,
}

impl Ran {
    /// Whether its owner's ask ended it: an exit of its own that came
    /// first, its code read once the kill waited it, is its own.
    pub(crate) fn cut(&self) -> bool {
        self.asked && self.status.code.is_none()
    }
}

/// What a run reads on its stdin, closed after, and whether its stdout is logged.
pub(crate) struct Fed {
    pub stdin: Vec<u8>,
    pub logged: bool,
}

impl Fed {
    /// Its stdin closed at its start, its stdout logged.
    pub(crate) const CLOSED: Self = Self {
        stdin: Vec::new(),
        logged: true,
    };
}

/// Runs this kernel started, so no two share a pid file.
static RUNS: AtomicU64 = AtomicU64::new(0);

/// How often a run's owner is asked whether to end it.
const POLL: Duration = Duration::from_millis(100);

impl Runs {
    #[must_use]
    pub fn new(log: Arc<Log>, dir: PathBuf) -> Self {
        Self {
            log,
            dir,
            ceiling: Ceiling::TOOL,
        }
    }

    /// An empty directory of the kernel's own among its pid files, removed when dropped.
    ///
    /// # Errors
    /// Why it could not be made, naming it.
    pub(crate) fn scratch(&self, prefix: &str) -> Result<Scratch, String> {
        private_dir(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        Scratch::beside(&self.dir.join(prefix), prefix)
    }

    /// The log its runs reach.
    #[must_use]
    pub fn log(&self) -> &Arc<Log> {
        &self.log
    }

    /// Where the program `argv[0]` names logs: `<dir>/<its file stem>.log`.
    pub(crate) fn log_of(&self, argv: &[String]) -> PathBuf {
        (self.dir).join(format!("{}.log", stem(argv)))
    }

    /// `argv` run in `cwd` under `confine`, fed `fed`'s stdin, logged at
    /// [`Self::log_of`] (its stdout only where `fed` says), its pid file
    /// `<dir>/<program>-<pid>-<n>.pid`; ended, asked, past `wait` or once
    /// `over` answers true.
    ///
    /// # Errors
    /// Why it did not start.
    pub(crate) async fn ran(
        &self,
        argv: Vec<String>,
        cwd: &Path,
        confine: Confine,
        wait: Duration,
        over: impl Fn() -> bool,
        fed: Fed,
    ) -> Result<Ran, String> {
        private_dir(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let log = Arc::new(Log::new(self.log_of(&argv)));
        let n = RUNS.fetch_add(1, Ordering::Relaxed);
        let pid = (self.dir).join(format!("{}-{}-{n}.pid", stem(&argv), std::process::id()));
        let start = Start {
            argv,
            cwd: cwd.to_path_buf(),
            confine,
            ceiling: Some(self.ceiling),
            low: false,
        };
        let Running {
            stdin,
            mut stdout,
            mut exit,
            end,
            last_said,
            ..
        } = (Slot::logged(log.clone(), pid, Budget::Once).start(start)).map_err(
            |not| match not {
                NotStarted::Spawn(why) | NotStarted::Held(Held::Off(why)) => why,
                NotStarted::Held(Held::Owed(_)) => "a delay is owed".into(),
            },
        )?;
        let Fed {
            stdin: input,
            logged,
        } = fed;
        // Beside the stdout's read, so neither waits on the other's pipe; an early exit's broken pipe is its status's to tell.
        let fed = if input.is_empty() {
            drop(stdin);
            None
        } else {
            Some(tokio::task::spawn_blocking(move || {
                let mut stdin = stdin;
                let _ = stdin.write_all(&input);
            }))
        };
        let out = tokio::task::spawn_blocking(move || {
            let mut said = Vec::new();
            let _ = stdout.read_to_end(&mut said);
            said
        });
        let deadline = tokio::time::Instant::now() + wait;
        let exited = loop {
            tokio::select! {
                exited = &mut exit => break Some(exited),
                () = tokio::time::sleep(POLL) => {
                    if over() || tokio::time::Instant::now() >= deadline {
                        break None;
                    }
                }
            }
        };
        let asked = exited.is_none();
        let exited = match exited {
            Some(exited) => exited,
            None => {
                end.ask();
                end.kill();
                exit.await
            }
        };
        let out = out.await.unwrap_or_default();
        if let Some(fed) = fed {
            let _ = fed.await;
        }
        if logged {
            log.write(&out);
        }
        Ok(Ran {
            status: exited.map_or_else(|_| Status::failed("its watcher stopped"), |e| e.status),
            asked,
            breach: end.breach(),
            last: last_said.await.unwrap_or_default(),
            out,
        })
    }
}

/// The file stem of the program `argv[0]` names.
pub(crate) fn stem(argv: &[String]) -> String {
    let program = Path::new(argv.first().map_or("", String::as_str));
    program
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// How long a resolve or a lay may run.
const LAY_WAIT: Duration = Duration::from_secs(600);

/// One lay per environment name at a time.
static LAYS: Mutex<Vec<(String, Arc<tokio::sync::Mutex<()>>)>> = Mutex::new(Vec::new());

/// `<envs>/<name>`, resolved: unless it is there, `lay` fills
/// `<envs>/<name>.tmp`, renamed `<name>` once whole and removed when the lay
/// fails. One lay per name at a time, so two callers of one lock wait on one lay.
///
/// # Errors
/// `lay`'s [`Fail`], or why the folder could not be renamed or resolved.
pub(crate) async fn laid<F, Lay>(envs: &Path, name: &str, lay: F) -> Result<PathBuf, Fail>
where
    F: FnOnce(PathBuf) -> Lay,
    Lay: Future<Output = Result<(), Fail>>,
{
    let at = envs.join(name);
    if !at.is_dir() {
        let one = {
            let mut lays = lock(&LAYS);
            if let Some((_, one)) = lays.iter().find(|(n, _)| n == name) {
                one.clone()
            } else {
                let one = Arc::new(tokio::sync::Mutex::new(()));
                lays.push((name.to_string(), one.clone()));
                one
            }
        };
        let _one = one.lock().await;
        if !at.is_dir() {
            let tmp = envs.join(format!("{name}.tmp"));
            if let Err(fail) = lay(tmp.clone()).await {
                let _ = std::fs::remove_dir_all(&tmp);
                return Err(fail);
            }
            std::fs::rename(&tmp, &at)
                .map_err(|e| Fail::Tool(format!("{}: {e}", tmp.display())))?;
        }
    }
    real(&at).map_err(|e| Fail::Tool(format!("{}: {e}", at.display())))
}

/// `command`, or why it could not be made, [`run`] past [`LAY_WAIT`], `what` logged first.
///
/// # Errors
/// [`Fail`]: `run`'s, or the `Err` as [`Fail::Tool`].
pub(crate) async fn logged(
    command: Result<Command, String>,
    what: &str,
    index: Index,
    resolve: Resolve,
    backend: Backend,
    runs: &Runs,
) -> Result<(), Fail> {
    let command = command.map_err(Fail::Tool)?;
    let at = runs.log_of(&command.argv);
    runs.log
        .line(&format!("{what}, logged in {}", at.display()));
    run(command, index, resolve, LAY_WAIT, backend, runs).await
}

/// The tool `name` confined to `work`, made fresh: its working folder and the
/// one folder it writes, by its real path. It reads itself; the caller adds
/// its arguments, reads and files.
pub(crate) fn tool_in(work: &Path, name: &str) -> Result<Command, String> {
    let resolved = |p: &Path| real(p).map_err(|e| format!("{}: {e}", p.display()));
    let _ = std::fs::remove_dir_all(work);
    private_dir(work).map_err(|e| format!("{}: {e}", work.display()))?;
    let (work, tool) = (resolved(work)?, resolved(&taji_bun::tool(name)?)?);
    Ok(Command {
        argv: vec![tool.to_string_lossy().into_owned()],
        cwd: work.clone(),
        read: vec![tool],
        write: vec![work],
    })
}

/// `index`'s [`Index::lock`] of the `command` made in `<scratch>/resolve`,
/// [`logged`] as `what`; the folder is removed after, whatever the run answered.
///
/// # Errors
/// [`Fail`]: the run's, or why its command could not be made or its lock read.
pub(crate) async fn resolved(
    scratch: &Path,
    command: impl FnOnce(&Path) -> Result<Command, String>,
    what: &str,
    index: Index,
    resolve: Resolve,
    backend: Backend,
    runs: &Runs,
) -> Result<Vec<u8>, Fail> {
    let work = scratch.join("resolve");
    let ran = logged(command(&work), what, index, resolve, backend, runs).await;
    let lock = work.join(index.lock());
    let read = ran.and_then(|()| {
        std::fs::read(&lock).map_err(|e| Fail::Tool(format!("{}: {e}", lock.display())))
    });
    let _ = std::fs::remove_dir_all(&work);
    read
}

/// `command` under `backend` in `runs`, behind `index`'s proxy on `resolve`, ended past `wait`.
///
/// # Errors
/// [`Fail`].
pub(crate) async fn run(
    command: Command,
    index: Index,
    resolve: Resolve,
    wait: Duration,
    backend: Backend,
    runs: &Runs,
) -> Result<(), Fail> {
    let scratch = Scratch::beside(&command.cwd, "run").map_err(Fail::Tool)?;
    confined(command, scratch.path(), index, resolve, wait, backend, runs).await
}

async fn confined(
    command: Command,
    scratch: &Path,
    index: Index,
    resolve: Resolve,
    wait: Duration,
    backend: Backend,
    runs: &Runs,
) -> Result<(), Fail> {
    let scratch = real(scratch).map_err(|e| Fail::Tool(format!("{}: {e}", scratch.display())))?;
    let name = stem(&command.argv);
    let hosts: Vec<String> = index.hosts().iter().map(|h| (*h).to_string()).collect();
    let hosts = Hosts::parse(&hosts).map_err(Fail::Tool)?;
    let proxy = proxy::bind(name.into(), hosts, None, runs.log.clone(), resolve)
        .await
        .map_err(|e| Fail::Tool(format!("its proxy: {e}")))?;
    let text = scratch.to_string_lossy().into_owned();
    let policy = Policy {
        read: command.read,
        write: command.write.into_iter().chain([scratch.clone()]).collect(),
        env: [("HOME".into(), text.clone()), ("TMPDIR".into(), text)]
            .into_iter()
            .chain(index.env(&scratch))
            .collect(),
        proxy: Some(proxy.addr),
    };
    let confine = Confine::sandboxed(backend, policy);
    // Ended at the proxy's first unreached host.
    let unreached = || proxy.unreached().is_some();
    let ran = (runs
        .ran(
            command.argv,
            &command.cwd,
            confine,
            wait,
            unreached,
            Fed::CLOSED,
        )
        .await)
        .map_err(Fail::Tool)?;
    answered(ran, proxy.unreached(), wait)
}

/// What a run of `ran` answers: an exit 0 stands, whatever host it could not
/// reach; else its ceiling's breach, then the host, then its own words.
fn answered(ran: Ran, unreached: Option<(String, String)>, wait: Duration) -> Result<(), Fail> {
    if ran.status.code == Some(0) {
        return Ok(());
    }
    if let Some(breach) = ran.breach {
        return Err(Fail::Tool(breach));
    }
    if let Some((host, why)) = unreached {
        return Err(Fail::Unreached { host, why });
    }
    if ran.cut() {
        return Err(Fail::Tool(format!("no exit in {} s", wait.as_secs())));
    }
    let last = ran.last.lines().last().unwrap_or_default();
    let last = if last.trim().is_empty() {
        &ran.status.said
    } else {
        last
    };
    Err(Fail::Tool(clip(last.trim())))
}

#[cfg(all(test, unix))]
#[allow(dead_code)]
#[path = "../tests/common/alive.rs"]
mod alive;

#[cfg(test)]
mod tests {
    use std::io;
    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    use super::*;
    use crate::python::{self, Runtime};

    fn runtime() -> Runtime {
        let home = std::env::var_os("TAJI_PYTHON").map_or_else(
            || PathBuf::from(env!("TAJI_CHECKOUT")).join(".python"),
            PathBuf::from,
        );
        Runtime::at(home).unwrap()
    }

    fn backend() -> Backend {
        crate::sandbox::probe(true).unwrap()
    }

    /// Ends a test that would otherwise hang.
    fn guarded<T>(test: impl Future<Output = T>) -> T {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(60), test)
                .await
                .expect("no answer in 60 s")
        })
    }

    /// `six`, the one package of P11's lay, as `uv pip compile --generate-hashes` writes it.
    const SIX: &str = "six==1.17.0 \\\n    --hash=sha256:4721f391ed90541fddacab5acf947aa0d3dc7d27b2e1e8eda2be8970586c3274 \\\n    --hash=sha256:ff70335d468e7eb6ec65b95b99d3a2836546063f63acc5171de367e834932a81\n";

    /// A lay of [`SIX`] in a fresh state dir on `resolve`: its answer, the seconds it took, and the `.tmp` it left.
    fn lay(resolve: Resolve) -> (Result<PathBuf, Fail>, f64, bool) {
        let state = tempfile::tempdir().unwrap();
        let lock = state.path().join("requirements.lock");
        std::fs::write(&lock, SIX).unwrap();
        let runs = Runs::new(
            Arc::new(Log::new(state.path().join("log"))),
            state.path().join("run"),
        );
        let rt = runtime();
        let started = Instant::now();
        let laid = guarded(python::environment(
            &rt,
            &lock,
            state.path(),
            resolve,
            || Ok(backend()),
            &runs,
        ));
        let seconds = started.elapsed().as_secs_f64();
        let envs = state.path().join("python").join("envs");
        let tmp = std::fs::read_dir(&envs).is_ok_and(|mut d| {
            d.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().ends_with(".tmp")))
        });
        (laid, seconds, tmp)
    }

    static OFFLINE: AtomicUsize = AtomicUsize::new(0);

    fn offline(_: &str, _: u16) -> io::Result<Vec<SocketAddr>> {
        OFFLINE.fetch_add(1, Ordering::SeqCst);
        Err(io::Error::other("no network"))
    }

    fn sinkholed(_: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        Ok(vec![SocketAddr::from(([0, 0, 0, 0], port))])
    }

    #[test]
    #[ignore = "runs Python: python_gate.sh"]
    fn a_lay_that_cannot_reach_pypi_is_ended_unreached_and_leaves_no_tmp() {
        let (laid, seconds, tmp) = lay(offline);
        println!("unresolved: ended after {seconds:.2} s");
        assert_eq!(
            laid,
            Err(Fail::Unreached {
                host: "pypi.org".into(),
                why: "\"pypi.org\" did not resolve: no network".into(),
            })
        );
        assert_eq!(OFFLINE.load(Ordering::SeqCst), 1, "one CONNECT, then ended");
        assert!(!tmp, "its .tmp is removed");

        let (laid, seconds, tmp) = lay(sinkholed);
        println!("resolved to no public address: ended after {seconds:.2} s");
        let Err(Fail::Unreached { host, why }) = laid else {
            panic!("resolved to no public address: {laid:?}");
        };
        assert_eq!(host, "pypi.org");
        assert!(why.starts_with("\"pypi.org\" resolved to 0.0.0.0"), "{why}");
        assert!(!tmp, "resolved to no public address: its .tmp is removed");
    }

    /// Taji's Python running `script` in a `work` folder under `dir`.
    fn python_c(dir: &Path, script: &str) -> Command {
        let cwd = real(dir).unwrap().join("work");
        std::fs::create_dir(&cwd).unwrap();
        let rt = runtime();
        Command {
            argv: vec![
                rt.interpreter().to_string_lossy().into(),
                "-c".into(),
                script.into(),
            ],
            cwd: cwd.clone(),
            read: rt.reads().unwrap(),
            write: vec![cwd],
        }
    }

    #[test]
    fn a_tool_that_exits_0_after_an_unreached_host_answers_ok() {
        let answered = |code, asked| {
            let ran = Ran {
                status: Status::exited(code),
                asked,
                breach: None,
                out: Vec::new(),
                last: String::new(),
            };
            let host = ("pypi.org".to_string(), "no answer".to_string());
            super::answered(ran, Some(host), LAY_WAIT)
        };
        // Its own exit, whether or not the ask came while it was exiting.
        assert_eq!(answered(Some(0), false), Ok(()));
        assert_eq!(answered(Some(0), true), Ok(()));
        for ended in [answered(Some(1), false), answered(None, true)] {
            let host = "pypi.org".into();
            assert_eq!(
                ended,
                Err(Fail::Unreached {
                    host,
                    why: "no answer".into()
                })
            );
        }
    }

    #[test]
    #[ignore = "runs Python: python_gate.sh"]
    fn a_tool_past_its_wait_is_ended_and_answers_the_seconds() {
        let dir = tempfile::tempdir().unwrap();
        let script =
            "import sys, time; print('still going', file=sys.stderr, flush=True); time.sleep(60)";
        let command = python_c(dir.path(), script);
        let runs = Runs::new(
            Arc::new(Log::new(dir.path().join("log"))),
            dir.path().join("run"),
        );
        let started = Instant::now();
        let ran = guarded(run(
            command,
            Index::PyPI,
            proxy::tests::asked,
            Duration::from_secs(2),
            backend(),
            &runs,
        ));
        println!("ended after {:.2} s", started.elapsed().as_secs_f64());
        assert_eq!(ran, Err(Fail::Tool("no exit in 2 s".into())));
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !left.iter().any(|name| name.starts_with("run-")),
            "its scratch is removed: {left:?}"
        );
    }

    /// A run whose tree passes its ceiling is ended there, answering the ceiling's sentence.
    #[cfg(unix)]
    #[test]
    fn heavy_a_registry_run_past_its_ceiling_is_ended_with_the_sentence() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = real(dir.path()).unwrap().join("work");
        std::fs::create_dir(&cwd).unwrap();
        let command = Command {
            argv: vec!["/bin/sleep".into(), "600".into()],
            cwd: cwd.clone(),
            read: Vec::new(),
            write: vec![cwd],
        };
        let mut runs = Runs::new(
            Arc::new(Log::new(dir.path().join("log"))),
            dir.path().join("run"),
        );
        runs.ceiling = Ceiling {
            footprint: 1024,
            cpu: None,
        };
        let ran = guarded(run(
            command,
            Index::PyPI,
            proxy::tests::asked,
            Duration::from_secs(600),
            Backend::Unsandboxed,
            &runs,
        ));
        let Err(Fail::Tool(said)) = ran else {
            panic!("{ran:?}");
        };
        assert!(
            said.starts_with("ceiling: memory ") && said.ends_with(" past 1024 bytes"),
            "{said}"
        );
    }

    /// Names the state dir of [`a_kernel_holding_a_registry_run`].
    #[cfg(unix)]
    const DEAD_KERNEL: &str = "TAJI_REGISTRY_DEAD_KERNEL";

    /// Reached only by re-exec from [`heavy_a_registry_run_left_by_a_dead_kernel_is_reaped`];
    /// bare, it does nothing. A kernel holding a run, unconfined under
    /// `Backend::Unsandboxed`, whose program writes its own pid and its
    /// child's to the pipe `<state>/pids`, then waits on that child.
    #[cfg(unix)]
    #[test]
    #[ignore = "spawned by heavy_a_registry_run_left_by_a_dead_kernel_is_reaped"]
    fn a_kernel_holding_a_registry_run() {
        let Ok(state) = std::env::var(DEAD_KERNEL) else {
            return;
        };
        let state = PathBuf::from(state);
        let cwd = state.join("work");
        std::fs::create_dir(&cwd).unwrap();
        let pids = state.join("pids").to_string_lossy().into_owned();
        let script = format!("/bin/sleep 600 & echo $$ $! > {pids}; wait");
        let command = Command {
            argv: vec!["/bin/sh".into(), "-c".into(), script],
            cwd: cwd.clone(),
            read: Vec::new(),
            write: vec![cwd],
        };
        let runs = Runs::new(
            Arc::new(Log::new(state.join("log"))),
            state.join("plugins/p/run"),
        );
        let _ = guarded(run(
            command,
            Index::PyPI,
            proxy::tests::asked,
            Duration::from_secs(600),
            Backend::Unsandboxed,
            &runs,
        ));
    }

    /// A kernel SIGKILLed while it held a registry run: the run, unconfined
    /// in its own group, and its child outlive it, and the next boot's reap
    /// kills both. Unconfined, since on Linux a sandboxed run dies with its kernel.
    #[cfg(unix)]
    #[test]
    fn heavy_a_registry_run_left_by_a_dead_kernel_is_reaped() {
        const HANG: Duration = Duration::from_secs(60);
        let alive = |pid: u32| {
            // SAFETY: kill(2) with no signal only asks whether `pid` runs.
            i32::try_from(pid).is_ok_and(|pid| unsafe { libc::kill(pid, 0) } == 0)
        };
        let state = tempfile::tempdir().unwrap();
        let state = real(state.path()).unwrap();
        let pipe = state.join("pids");
        let fifo = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(pipe.as_os_str()))
            .unwrap();
        // SAFETY: mkfifo(2) on a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let (read, said) = std::sync::mpsc::channel();
        std::thread::spawn(move || read.send(std::fs::read_to_string(pipe).unwrap()));
        let mut kernel = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "registry::tests::a_kernel_holding_a_registry_run",
                "--exact",
                "--ignored",
            ])
            .env(DEAD_KERNEL, &state)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let Ok(text) = said.recv_timeout(HANG) else {
            let _ = kernel.kill();
            panic!("no pids within the hang guard");
        };
        let pids: Vec<u32> = text
            .split_whitespace()
            .map(|p| p.parse().unwrap())
            .collect();
        assert_eq!(pids.len(), 2, "{pids:?}");
        // The shell may say its pids before its kernel writes the run's pid file.
        let run = state.join("plugins/p/run");
        taji_types::testing::until("the run's pid file", || {
            (std::fs::read_dir(&run).into_iter().flatten().flatten()).any(|entry| {
                entry.path().extension().is_some_and(|e| e == "pid")
                    && std::fs::read_to_string(entry.path())
                        .is_ok_and(|line| line.split_whitespace().count() >= 2)
            })
        });
        kernel.kill().unwrap();
        kernel.wait().unwrap();
        assert!(
            pids.iter().all(|&pid| alive(pid)),
            "an unconfined run outlives its kernel: {pids:?}"
        );
        crate::supervise::reap(&state);
        let left: Vec<u32> = (pids.iter().copied())
            .filter(|&pid| !alive::exits_within(pid, HANG))
            .collect();
        for &pid in &left {
            // SAFETY: kill(2) on a pid this test's run started, so none is left behind.
            unsafe {
                libc::kill(i32::try_from(pid).unwrap(), libc::SIGKILL);
            }
        }
        assert_eq!(
            left,
            Vec::<u32>::new(),
            "the boot reap left the run running"
        );
    }
}
