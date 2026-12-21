//! A plugin's `[[sidecars]]` rows, each a [`Slot`] of the supervisor core
//! under [`Budget::Counted`], its log and pid file at
//! `<state>/plugins/<id>/run/sidecar-<name>.{log,pid}`, its tree held to
//! [`Ceiling::SIDECAR`], a breach its exit's sentence.
//!
//! A compiled-in plugin's ([`compiled`]) run unconfined from their own
//! directory, `run/sidecar-<name>/`, on its exact environment: `run[0]` is
//! a program beside the kernel's binary or, `runtime = "bun"`, a script
//! beside it that the Bun beside it runs; only a debug build falls back to
//! the row's checkout `source` and to a Bun on `PATH`. Its plugin starts
//! each through [`Launch`]. A start waits out the delay its slot owes; one
//! off answers [`Refused::Off`] until [`Launch::anew`]. A start of a row
//! already running first ends that run as an asked end: its stdin closed,
//! [`GRACE`], then its group killed; a row's starts run one at a time, each
//! ending the run the last one started. An end asked once the program's
//! stdout has ended is the program's own, counted where it exits within
//! that wait.
//!
//! A process plugin's ([`sandboxed`]), whatever its source, run in its
//! sandbox under its own process's policy, behind a proxy of their own to
//! its hosts with no relay, from `<home>/data/sidecars/<name>/` inside its
//! write grant, never through a link its plugin left there:
//! `run[0]` lies inside its package, a `runtime = "bun"` row's script run
//! as a `[process.bun]` row's is ([`taji_bun::run`]): by the Bun beside the
//! kernel, else, in any build, one on `PATH`, which runs sandboxed. Each
//! starts after its process's hello and is ended with it
//! ([`Sidecars::follow`]), asked as above, and its stdout is a part of its
//! log. An exit it did not ask for restarts it once the delay it owes has
//! passed, its process still the same run; its fifth in 10 minutes turns it
//! off until Taji restarts or the plugin is loaded again. Its exits are its
//! own slot's, never its process's.
//!
//! Each row tells its log's lines, a start that failed, each exit counted
//! or past its ceiling and its turn off as `sidecar:<name>`
//! ([`Told::Program`]): a process plugin's to its process's health, a
//! compiled-in plugin's to [`Sidecars::on_health`].

use std::collections::BTreeMap;
use std::future::Future;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use taji_plugin::launch::{Ended, Launch, Refused, Run};
use taji_plugin::{BoxFuture, Manifest, SidecarDecl, SidecarRuntime};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::runtime::Handle;
use tokio::sync::oneshot::error::TryRecvError;
use tokio::sync::{oneshot, watch};

use crate::ceiling::Ceiling;
use crate::process::{self, Life, Process, Spec, Teller, Told, lock};
use crate::proxy::Proxy;
use crate::sandbox::Gate;
use crate::supervise::{Budget, Confine, Held, Log, NotStarted, Running, Slot, Start, pump_log};

/// What turns a compiled-in row off after its fifth exit on again.
const ANEW: &str = "until you start it again";
/// What turns a process plugin's row off after its fifth exit on again.
const RELOAD: &str = "until Taji restarts or the plugin is loaded again";

/// How long an asked end waits for a sidecar, or a child, to end itself.
pub const GRACE: Duration = Duration::from_secs(10);

/// What each of a run's pipes buffers between its program and its plugin.
const PIPE: usize = 64 * 1024;

/// One plugin's `[[sidecars]]` rows, by name.
pub struct Sidecars {
    id: String,
    rows: BTreeMap<String, Arc<Row>>,
    /// A process plugin's: its helpers run in its sandbox, so none starts here.
    process: bool,
    /// A process plugin's rows, kept with its process.
    kept: Option<Arc<Kept>>,
    /// Where each row's log, failed start, counted exit and turn off are
    /// told, as [`Told::Program`] `sidecar:<name>`.
    teller: Teller,
}

/// A process plugin's rows and what each start of one runs under.
struct Kept {
    rows: Vec<Arc<Boxed>>,
    /// Its process's, with no relay.
    spec: Spec,
    gate: Arc<dyn Fn(bool) -> Gate + Send + Sync>,
    ceiling: Ceiling,
    /// Moved at each start and end of its process: a row runs while the
    /// number its start was made at holds.
    epoch: watch::Sender<u64>,
}

/// One row of a process plugin's.
struct Boxed {
    /// Its program, inside its package, or Taji's Bun and its script, then the rest of `run`.
    argv: Vec<String>,
    /// What it reads beside its plugin's: a `runtime = "bun"` row's Bun.
    reads: Vec<PathBuf>,
    /// Its name, its working directory's under `<home>/data/sidecars`.
    name: String,
    log: Arc<Log>,
    slot: Slot,
    /// Held by the task keeping it, so a run of its process's next start
    /// waits for the last one's end.
    turn: tokio::sync::Mutex<()>,
}

struct Row {
    decl: SidecarDecl,
    log: Arc<Log>,
    /// The kernel's directory, where `run[0]` lies.
    beside: PathBuf,
    /// `<state>/plugins/<id>/run/sidecar-<name>`, its working directory.
    dir: PathBuf,
    slot: Slot,
    /// Held by one start at a time, from ending the run it names until the
    /// next run is in it.
    live: tokio::sync::Mutex<Option<Live>>,
}

/// The run a row's next start ends first.
struct Live {
    /// Taken by the start that ends it.
    over: Option<oneshot::Sender<()>>,
    /// Closed once the run's end is booked.
    done: oneshot::Receiver<()>,
}

/// A compiled-in plugin's launcher: each row of `m` under
/// `<state_dir>/plugins/<id>/run/`, its program beside `beside`, told to
/// [`Sidecars::on_health`]. A manifest holding `[process]` starts no row.
#[must_use]
pub fn compiled(m: &Manifest, state_dir: &Path, beside: &Path) -> Arc<Sidecars> {
    let run = state_dir.join("plugins").join(&m.id).join("run");
    let process = m.process.is_some();
    let teller = Teller::default();
    let rows = (m.sidecars.iter())
        .filter(|_| !process)
        .map(|decl| {
            let name = format!("sidecar-{}", decl.name);
            let told = teller.program(format!("sidecar:{}", decl.name));
            let log = Arc::new(Log::telling(run.join(format!("{name}.log")), told));
            let slot = Slot::telling(
                log.clone(),
                run.join(format!("{name}.pid")),
                Budget::Counted,
                Some(ANEW),
            );
            let row = Row {
                decl: decl.clone(),
                log,
                beside: beside.to_path_buf(),
                dir: run.join(name),
                slot,
                live: tokio::sync::Mutex::new(None),
            };
            (decl.name.clone(), Arc::new(row))
        })
        .collect();
    Arc::new(Sidecars {
        id: m.id.clone(),
        rows,
        process,
        kept: None,
        teller,
    })
}

/// A process plugin's rows, `spec` its process's: each under `spec`'s
/// policy, by `gate`'s backend for its hosts, its tree held to `ceiling`.
/// None runs until [`Sidecars::follow`].
///
/// # Errors
/// A row's `run[0]` outside `spec.code`, or no Bun for a `runtime = "bun"` row.
pub fn sandboxed(
    m: &Manifest,
    spec: &Spec,
    gate: Arc<dyn Fn(bool) -> Gate + Send + Sync>,
    ceiling: Ceiling,
) -> Result<Arc<Sidecars>, String> {
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let teller = Teller::default();
    let rows = (m.sidecars.iter())
        .map(|decl| {
            let named = format!("[[sidecars]] {} `run[0]`", decl.name);
            let program = crate::packaged(&spec.code, &decl.run[0], &named)?;
            let (mut argv, reads) = match decl.runtime {
                None => (vec![text(&program)], Vec::new()),
                Some(SidecarRuntime::Bun) => {
                    let cmd = taji_bun::run(&program)?;
                    let bun = Path::new(cmd.get_program());
                    let bun = process::real(bun).map_err(|e| format!("{}: {e}", bun.display()))?;
                    let argv = std::iter::once(text(&bun))
                        .chain(cmd.get_args().map(|a| a.to_string_lossy().into_owned()))
                        .collect();
                    (argv, vec![bun])
                }
            };
            argv.extend(decl.run[1..].iter().cloned());
            let file = spec.home.join("run").join(format!("sidecar-{}", decl.name));
            let told = teller.program(format!("sidecar:{}", decl.name));
            let log = Arc::new(Log::telling(file.with_extension("log"), told));
            Ok(Arc::new(Boxed {
                argv,
                reads,
                name: decl.name.clone(),
                slot: Slot::telling(
                    log.clone(),
                    file.with_extension("pid"),
                    Budget::Counted,
                    Some(RELOAD),
                ),
                log,
                turn: tokio::sync::Mutex::new(()),
            }))
        })
        .collect::<Result<_, String>>()?;
    Ok(Arc::new(Sidecars {
        id: m.id.clone(),
        rows: BTreeMap::new(),
        process: true,
        kept: Some(Arc::new(Kept {
            rows,
            spec: Spec {
                relay: None,
                ..spec.clone()
            },
            gate,
            ceiling,
            epoch: watch::Sender::new(0),
        })),
        teller,
    }))
}

impl Sidecars {
    /// A process plugin's rows started at each hello of `process` and ended
    /// at each of its ends, what each tells told to `process`'s health.
    pub fn follow(self: &Arc<Self>, process: &Process) {
        let Some(kept) = self.kept.clone() else {
            return;
        };
        let health = process.teller();
        self.teller.hear(move |told| health.tell(told));
        let rows = kept.rows.clone();
        process.on_stop(move || {
            let rows = rows.clone();
            Box::pin(async move {
                for row in &rows {
                    // Held by the task keeping it until its run has ended.
                    drop(row.turn.lock().await);
                }
            })
        });
        process.on_life(move |life| {
            let mut at = 0;
            kept.epoch.send_modify(|n| {
                *n += 1;
                at = *n;
            });
            if *life == Life::Started {
                for row in &kept.rows {
                    let epoch = kept.epoch.subscribe();
                    tokio::spawn(keep(kept.clone(), row.clone(), epoch, at));
                }
            }
        });
    }

    /// Ends each compiled-in row's live run, asked, with its grace, and waits
    /// for it to have ended: the kernel's quit.
    pub async fn stop(&self) {
        for row in self.rows.values() {
            let mut live = row.live.lock().await;
            if let Some(Live { over, done }) = live.as_mut() {
                if let Some(over) = over.take() {
                    let _ = over.send(());
                }
                let _ = done.await;
            }
            *live = None;
        }
    }

    /// `f(told)` for what each row tells ([`Told::Program`]): its log's
    /// lines, a start that failed, each exit counted or past its ceiling,
    /// its turn off. One hearer; a process plugin's are its process's
    /// ([`Self::follow`]).
    pub fn on_health(&self, f: impl Fn(Told) + Send + Sync + 'static) {
        self.teller.hear(f);
    }
}

/// `row` run while `epoch` reads `at`: started once its last run has ended,
/// started again after an exit it did not ask for once the delay it owes
/// has passed, and ended, asked, when `epoch` moves.
async fn keep(kept: Arc<Kept>, row: Arc<Boxed>, mut epoch: watch::Receiver<u64>, at: u64) {
    let _turn = row.turn.lock().await;
    while *epoch.borrow() == at {
        let held = match kept.start(&row).await {
            Err(why) => {
                row.log.line(&format!("not started: {why}"));
                row.log.tell(Told::Unstarted { why, unlaid: None });
                return;
            }
            Ok((start, _proxy)) => match row.slot.start(start) {
                Ok(mut running) => {
                    let stdout = std::mem::replace(&mut running.stdout, Box::new(std::io::empty()));
                    pump_log(stdout, row.log.clone());
                    let ended = tokio::select! {
                        ended = running.ended() => Some(ended),
                        _ = epoch.changed() => None,
                    };
                    let Some(ended) = ended else {
                        running.stop(GRACE).await;
                        return;
                    };
                    let why = ended.breach.unwrap_or(ended.status.said);
                    row.log.line(&format!("exited ({why})"));
                    ended.held
                }
                Err(NotStarted::Held(held)) => Some(held),
                Err(NotStarted::Spawn(why)) => {
                    row.log.line(&format!("not started: {why}"));
                    return;
                }
            },
        };
        match held {
            Some(Held::Owed(until)) => tokio::select! {
                () = tokio::time::sleep_until(until) => {}
                _ = epoch.changed() => return,
            },
            Some(Held::Off(why)) => {
                row.log.line(&format!("off after {why}, {RELOAD}"));
                return;
            }
            // Its watcher stopped: nothing is left to keep.
            None => return,
        }
    }
}

impl Kept {
    /// A start of `row`, and the proxy it runs behind.
    async fn start(&self, row: &Boxed) -> Result<(Start, Option<Proxy>), String> {
        let spec = &self.spec;
        let backend = (self.gate)(!spec.hosts.is_empty())?;
        // Only a `runtime = "bun"` row reads beside its plugin's.
        if !row.reads.is_empty() {
            backend.runs_bun()?;
        }
        process::made(&spec.home.join("run"))?;
        let cwd = working(
            &process::made(&spec.home.join("data"))?,
            &["sidecars", &row.name],
        )?;
        let proxy = process::proxied(spec, None, &row.log).await?;
        let mut policy = process::policy(spec, proxy.as_ref())?;
        policy.read.extend(row.reads.iter().cloned());
        let start = Start {
            argv: row.argv.clone(),
            cwd,
            confine: Confine::sandboxed(backend, policy),
            ceiling: Some(self.ceiling),
            low: false,
        };
        Ok((start, proxy))
    }
}

/// `<root>/<parts>`, a sidecar's `sidecars/<name>` under its plugin's
/// `data` or a child's `children/<k>` under its home, `root` resolved: each
/// part made by the kernel one level at a time, private to the user, and
/// refused where it is a link or no directory, so a link a plugin left in
/// its `data` steers neither the kernel's own `mkdir` nor where a program
/// starts; one swapped in since is refused where it resolves outside
/// `root`. That holds as the check is made: a sidecar's directory is no
/// grant, so one swapped for a link after it moves the sidecar's start
/// within its sandbox alone, and a child's lies where no sandboxed program
/// writes.
///
/// # Errors
/// A part that is a link or no directory, or not made, naming it.
pub(crate) fn working(root: &Path, parts: &[&str]) -> Result<PathBuf, String> {
    let dir = parts
        .iter()
        .fold(root.to_path_buf(), |dir, part| dir.join(part));
    own_dirs(root, parts)?;
    let real = process::real(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !real.starts_with(root) {
        return Err(format!("{} is outside {}", real.display(), root.display()));
    }
    Ok(real)
}

/// Each of `parts` under `root` made where absent, one level at a time,
/// each opened without following a link (`openat`, `O_NOFOLLOW`), so no
/// link swapped in between steers the next.
#[cfg(unix)]
fn own_dirs(root: &Path, parts: &[&str]) -> Result<(), String> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| {
        CString::new(p.as_os_str().as_bytes()).map_err(|e| format!("{}: {e}", p.display()))
    };
    let open = |at: libc::c_int, name: &CString| {
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: `name` is NUL-terminated and outlives the call; `at` is
        // `AT_FDCWD` or a descriptor held open by the caller.
        let fd = unsafe { libc::openat(at, name.as_ptr(), flags) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `fd` was just opened here and nothing else owns it.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    };
    let mut path = root.to_path_buf();
    let mut at = open(libc::AT_FDCWD, &c(root)?).map_err(|e| format!("{}: {e}", root.display()))?;
    for part in parts {
        path.push(part);
        let name = c(Path::new(part))?;
        // SAFETY: as `open`'s: `name` outlives the call, `at` is held open.
        if unsafe { libc::mkdirat(at.as_raw_fd(), name.as_ptr(), 0o700) } != 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(format!("{}: {e}", path.display()));
            }
        }
        // A link is `ELOOP` or, under `O_DIRECTORY` on Linux, `ENOTDIR`.
        let link = || std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
        at = open(at.as_raw_fd(), &name).map_err(|e| {
            if link() {
                format!("{} is a link, not a directory", path.display())
            } else {
                format!("{}: {e}", path.display())
            }
        })?;
    }
    Ok(())
}

/// Each of `parts` under `root` made where absent, one level at a time,
/// each refused where it is a link; [`working`]'s check after holds a link
/// swapped in between to `root`.
#[cfg(not(unix))]
fn own_dirs(root: &Path, parts: &[&str]) -> Result<(), String> {
    let mut path = root.to_path_buf();
    for part in parts {
        path.push(part);
        match std::fs::create_dir(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(format!("{}: {e}", path.display()));
            }
            _ => {}
        }
        let meta =
            std::fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!("{} is a link, not a directory", path.display()));
        }
        if !meta.is_dir() {
            return Err(format!("{} is not a directory", path.display()));
        }
    }
    Ok(())
}

impl Launch for Sidecars {
    fn start(&self, sidecar: &str, args: Vec<String>) -> BoxFuture<'static, Result<Run, Refused>> {
        let row = self.rows.get(sidecar).cloned();
        let why = if self.process {
            format!(
                "{} is a process plugin: its sidecars run in its sandbox, never beside the kernel",
                self.id
            )
        } else {
            format!("{} declares no [[sidecars]] row `{sidecar}`", self.id)
        };
        Box::pin(async move {
            match row {
                Some(row) => row.start(args).await,
                None => Err(Refused::Missing(why)),
            }
        })
    }

    fn anew(&self, sidecar: &str) {
        if let Some(row) = self.rows.get(sidecar) {
            row.slot.anew();
        }
    }

    fn bar_port(&self, port: u16) {
        crate::proxy::never(port);
    }
}

impl Row {
    /// Its run started with `args`, once the run it holds has ended and
    /// the delay its slot owes has passed. One start runs at a time, so a
    /// start never finds the row empty while another is ending its run;
    /// one dropped mid-wait leaves that run for the next to wait on.
    async fn start(&self, args: Vec<String>) -> Result<Run, Refused> {
        let mut live = self.live.lock().await;
        if let Some(Live { over, done }) = live.as_mut() {
            if let Some(over) = over.take() {
                let _ = over.send(());
            }
            let _ = done.await;
        }
        *live = None;
        loop {
            let start = self.run(args.clone()).map_err(|why| {
                self.log.tell(Told::Unstarted {
                    why: why.clone(),
                    unlaid: None,
                });
                Refused::Missing(why)
            })?;
            match self.slot.start(start) {
                Ok(running) => {
                    let (run, next) = supervised(running);
                    *live = Some(next);
                    return Ok(run);
                }
                Err(NotStarted::Held(Held::Owed(until))) => tokio::time::sleep_until(until).await,
                Err(NotStarted::Held(Held::Off(why))) => {
                    return Err(Refused::Off(format!(
                        "{} is off after {why}, {ANEW}",
                        self.decl.name
                    )));
                }
                Err(NotStarted::Spawn(why)) => return Err(Refused::Missing(why)),
            }
        }
    }

    /// Its start with `args`: unconfined in its own directory, under
    /// [`Ceiling::SIDECAR`].
    fn run(&self, args: Vec<String>) -> Result<Start, String> {
        Ok(Start {
            argv: self.argv(args)?,
            cwd: self.dir.clone(),
            confine: Confine::unconfined(&self.dir),
            ceiling: Some(Ceiling::SIDECAR),
            low: false,
        })
    }

    /// Its argv: the program beside the kernel, or the Bun beside it and
    /// `run[0]`'s script, then the rest of `run` and `args`. `run[0]` is a
    /// file name, so it names nothing outside the kernel's directory.
    fn argv(&self, args: Vec<String>) -> Result<Vec<String>, String> {
        let run0 = &self.decl.run[0];
        let beside = &self.beside;
        let mut parts = Path::new(run0).components();
        if !matches!(
            (parts.next(), parts.next()),
            (Some(Component::Normal(_)), None)
        ) {
            return Err(format!(
                "{run0} is not a file name beside {}",
                beside.display()
            ));
        }
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let mut argv = match self.decl.runtime {
            None => {
                let program = beside.join(format!("{run0}{}", std::env::consts::EXE_SUFFIX));
                if !program.is_file() {
                    return Err(format!(
                        "{run0} is not beside {}; build it with make sidecar",
                        beside.display()
                    ));
                }
                vec![text(&program)]
            }
            Some(SidecarRuntime::Bun) => {
                let script = Some(beside.join(run0))
                    .filter(|s| s.is_file())
                    .or_else(|| checkout(self.decl.source.as_deref()))
                    .ok_or_else(|| format!("{run0} is not beside {}", beside.display()))?;
                let mut argv = vec![text(&bun(beside)?)];
                argv.extend(taji_bun::GUARDS.map(String::from));
                argv.push(text(&script));
                argv
            }
        };
        argv.extend(self.decl.run[1..].iter().cloned());
        argv.extend(args);
        Ok(argv)
    }
}

/// A debug build's checkout file `source`, where it is one.
#[cfg(debug_assertions)]
fn checkout(source: Option<&str>) -> Option<PathBuf> {
    source
        .map(|source| Path::new(env!("TAJI_CHECKOUT")).join(source))
        .filter(|file| file.is_file())
}

#[cfg(not(debug_assertions))]
fn checkout(_source: Option<&str>) -> Option<PathBuf> {
    None
}

/// The Bun beside `beside`; a debug build's falls back to the one beside the
/// running binary, else on `PATH`.
fn bun(beside: &Path) -> Result<PathBuf, String> {
    let file = beside.join(format!("bun{}", std::env::consts::EXE_SUFFIX));
    if file.is_file() {
        return Ok(file);
    }
    if cfg!(debug_assertions) {
        taji_bun::tool("bun")
    } else {
        Err(format!("bun is not beside {}", beside.display()))
    }
}

/// `running` as its plugin holds it, and the run its row's next start ends.
/// Its pipes are pumped by threads, its end by a task.
fn supervised(mut running: Running) -> (Run, Live) {
    let handle = Handle::current();
    let stdin: Box<dyn Write + Send> = Box::new(std::io::sink());
    let stdin = Arc::new(Mutex::new(Some(std::mem::replace(
        &mut running.stdin,
        stdin,
    ))));
    let stdout = std::mem::replace(&mut running.stdout, Box::new(std::io::empty()));
    let (plugin_in, ours_in) = tokio::io::duplex(PIPE);
    let (ours_out, plugin_out) = tokio::io::duplex(PIPE);
    let (exit, exited) = oneshot::channel();
    let (kill, killed) = oneshot::channel();
    let first = Arc::new(Mutex::new(First {
        killed,
        asked: None,
        own: false,
    }));
    pump_in(handle.clone(), ours_in, stdin.clone());
    pump_out(handle, stdout, ours_out, first.clone());
    let (over, overs) = oneshot::channel();
    let (done, finished) = oneshot::channel();
    tokio::spawn(ends(running, stdin, first, overs, exit, done));
    let run = Run::from_parts(plugin_in, plugin_out, exited, kill);
    (
        run,
        Live {
            over: Some(over),
            done: finished,
        },
    )
}

/// Which came first: the plugin's ask for its run's end, or its program's
/// stdout's end. An end whose stdout ended before any ask is the program's
/// own, counted: its plugin reads that end before the exit is seen.
struct First {
    /// The plugin's ask: sent the wait before its group is killed, or dropped.
    killed: oneshot::Receiver<Duration>,
    /// The ask once read: its wait, `None` for the supervisor's own end.
    asked: Option<Option<Duration>>,
    /// Its stdout ended before any ask.
    own: bool,
}

impl First {
    /// Its program's stdout ended: its own end, unless asked already.
    fn eof(&mut self) {
        if self.asked.is_none() {
            match self.killed.try_recv() {
                Ok(wait) => self.asked = Some(Some(wait)),
                Err(TryRecvError::Closed) => self.asked = Some(None),
                Err(TryRecvError::Empty) => self.own = true,
            }
        }
    }

    /// The plugin's ask, once it comes.
    fn poll_asked(&mut self, cx: &mut Context<'_>) -> Poll<Option<Duration>> {
        if let Some(asked) = self.asked {
            return Poll::Ready(asked);
        }
        let asked = std::task::ready!(Pin::new(&mut self.killed).poll(cx)).ok();
        self.asked = Some(asked);
        Poll::Ready(asked)
    }

    /// The ask as its end begins, a row's next start's being the
    /// supervisor's own, and whether its stdout ended first.
    fn settled(&mut self) -> (Option<Duration>, bool) {
        let asked = *self
            .asked
            .get_or_insert_with(|| self.killed.try_recv().ok());
        (asked, self.own)
    }
}

/// The program's stdin, shared by its pump and its end: `None` once closed.
type Stdin = Arc<Mutex<Option<Box<dyn Write + Send>>>>;

/// What the plugin writes, to the program's stdin, until either closes.
fn pump_in(handle: Handle, mut from: DuplexStream, to: Stdin) {
    std::thread::spawn(move || {
        let mut buf = vec![0; PIPE];
        while let Ok(n @ 1..) = handle.block_on(from.read(&mut buf)) {
            let mut to = lock(&to);
            let Some(stdin) = to.as_mut() else { break };
            if stdin
                .write_all(&buf[..n])
                .and_then(|()| stdin.flush())
                .is_err()
            {
                break;
            }
        }
        lock(&to).take();
    });
}

/// The program's stdout, to the plugin, until either closes; its end
/// noted on `first` before the plugin can read it.
fn pump_out(
    handle: Handle,
    mut from: Box<dyn Read + Send>,
    mut to: DuplexStream,
    first: Arc<Mutex<First>>,
) {
    std::thread::spawn(move || {
        let mut buf = vec![0; PIPE];
        loop {
            match from.read(&mut buf) {
                Ok(0) => {
                    lock(&first).eof();
                    break;
                }
                Ok(n) if handle.block_on(to.write_all(&buf[..n])).is_ok() => {}
                _ => break,
            }
        }
        drop(to);
    });
}

/// Closes the program's stdin, off the runtime: its pump may be blocked
/// writing to it.
fn close(stdin: Stdin) {
    std::thread::spawn(move || drop(lock(&stdin).take()));
}

/// The run's end: its own exit, counted, a breach of its ceiling its `why`;
/// or asked, by its plugin's `kill` (sent the wait before its group is
/// killed, its stdin left to the plugin; dropped, its stdin closed and
/// [`GRACE`]) or by its row's next start or its row dropped (its stdin
/// closed and [`GRACE`]), not counted. An ask that comes once its stdout has
/// ended finds its own end: counted where the program exits within that
/// wait, else killed uncounted. Told on `exit`; `done` dropped once booked.
async fn ends(
    mut running: Running,
    stdin: Stdin,
    first: Arc<Mutex<First>>,
    mut overs: oneshot::Receiver<()>,
    exit: oneshot::Sender<Ended>,
    done: oneshot::Sender<()>,
) {
    let asked = std::future::poll_fn(|cx| lock(&first).poll_asked(cx));
    tokio::select! {
        biased;
        _ = asked => {}
        _ = &mut overs => {}
        ended = running.ended() => {
            let _ = exit.send(Ended { status: ended.status.code, why: ended.breach });
            drop(done);
            return;
        }
    }
    let (wait, own) = lock(&first).settled();
    let wait = wait.unwrap_or_else(|| {
        close(stdin);
        GRACE
    });
    let at = tokio::time::Instant::now();
    let ended = if own {
        match tokio::time::timeout(wait, running.ended()).await {
            Ok(ended) => ended,
            Err(_) => running.stop(Duration::ZERO).await,
        }
    } else {
        running.stop(wait).await
    };
    // `stop` kills only once `wait` has passed with the program running.
    let why = (ended.breach.clone())
        .or_else(|| (at.elapsed() >= wait).then(|| format!("killed after {} s", wait.as_secs())));
    let _ = exit.send(Ended {
        status: ended.status.code,
        why,
    });
    drop(done);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The row `run` under `runtime`, its program beside `beside`.
    fn row(beside: &Path, run: &str, runtime: Option<SidecarRuntime>, source: Option<&str>) -> Row {
        Row {
            decl: SidecarDecl {
                name: "s".into(),
                run: vec![run.into(), "--fixed".into()],
                runtime,
                source: source.map(Into::into),
            },
            log: Arc::new(Log::new(beside.join("log"))),
            beside: beside.to_path_buf(),
            dir: beside.join("run/sidecar-s"),
            slot: Slot::new(beside.join("log"), beside.join("pid"), Budget::Counted),
            live: tokio::sync::Mutex::new(None),
        }
    }

    #[test]
    fn a_bun_row_runs_its_script_beside_the_kernel_on_the_bun_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let exe = std::env::consts::EXE_SUFFIX;
        std::fs::write(dir.path().join(format!("bun{exe}")), "").unwrap();
        std::fs::write(dir.path().join("chat.js"), "").unwrap();
        let row = row(dir.path(), "chat.js", Some(SidecarRuntime::Bun), None);
        let text = |p: PathBuf| p.to_string_lossy().into_owned();
        let mut argv = vec![text(dir.path().join(format!("bun{exe}")))];
        argv.extend(taji_bun::GUARDS.map(String::from));
        argv.extend([
            text(dir.path().join("chat.js")),
            "--fixed".into(),
            "-v".into(),
        ]);
        assert_eq!(row.argv(vec!["-v".into()]), Ok(argv));
    }

    #[test]
    fn a_compiled_in_row_runs_under_the_sidecar_ceiling() {
        let dir = tempfile::tempdir().unwrap();
        let exe = std::env::consts::EXE_SUFFIX;
        std::fs::write(dir.path().join(format!("helper{exe}")), "").unwrap();
        let start = row(dir.path(), "helper", None, None)
            .run(Vec::new())
            .unwrap();
        assert_eq!(start.ceiling, Some(Ceiling::SIDECAR));
    }

    /// A breach of its ceiling reaches the plugin as its run's `why`.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn heavy_a_run_past_its_ceiling_ends_with_the_sentence() {
        let dir = tempfile::tempdir().unwrap();
        let slot = Slot::new(
            dir.path().join("log"),
            dir.path().join("pid"),
            Budget::Counted,
        );
        let holds = "x=$(head -c 100000000 /dev/zero | tr '\\0' a); sleep 120";
        let start = Start {
            argv: vec!["/bin/sh".into(), "-c".into(), holds.into()],
            cwd: dir.path().to_path_buf(),
            confine: Confine::sandboxed(
                crate::sandbox::Backend::Unsandboxed,
                crate::sandbox::Policy {
                    read: Vec::new(),
                    write: Vec::new(),
                    env: vec![("PATH".into(), "/usr/bin:/bin".into())],
                    proxy: None,
                },
            ),
            ceiling: Some(Ceiling {
                footprint: 64 << 20,
                ..Ceiling::SIDECAR
            }),
            low: false,
        };
        let (mut run, _live) = supervised(slot.start(start).unwrap());
        let ended = tokio::time::timeout(Duration::from_secs(60), run.exited())
            .await
            .unwrap();
        let why = ended.why.unwrap_or_default();
        assert!(
            why.starts_with("ceiling: memory ") && why.ends_with(" past 64 MiB"),
            "{why}"
        );
    }

    #[test]
    fn a_run0_that_is_not_a_file_name_beside_the_kernel_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let beside = dir.path().join("kernel");
        std::fs::create_dir(&beside).unwrap();
        std::fs::create_dir(beside.join("sub")).unwrap();
        let exe = std::env::consts::EXE_SUFFIX;
        std::fs::write(beside.join(format!("bun{exe}")), "").unwrap();
        for file in [format!("x{exe}"), "x.js".into()] {
            std::fs::write(dir.path().join(&file), "").unwrap();
            std::fs::write(beside.join("sub").join(&file), "").unwrap();
        }
        let outside = dir.path().join("x");
        for (run0, runtime) in [
            ("../x", None),
            ("sub/x", None),
            (outside.to_str().unwrap(), None),
            ("../x.js", Some(SidecarRuntime::Bun)),
            ("sub/x.js", Some(SidecarRuntime::Bun)),
        ] {
            let row = row(&beside, run0, runtime, None);
            assert_eq!(
                row.argv(Vec::new()),
                Err(format!(
                    "{run0} is not a file name beside {}",
                    beside.display()
                )),
                "{run0}"
            );
        }
    }

    /// A process plugin's `runtime = "bun"` row runs its script, inside its
    /// package, on Taji's Bun with its guards, which it reads beside its plugin's paths.
    #[test]
    fn a_process_plugins_bun_row_runs_its_script_on_tajis_bun() {
        let (code, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let code = process::real(code.path()).unwrap();
        std::fs::write(code.join("main"), "").unwrap();
        std::fs::write(code.join("side.js"), "").unwrap();
        let m = Manifest::parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"main\"]\n\n[[sidecars]]\nname = \"side\"\nrun = [\"side.js\", \"--fixed\"]\nruntime = \"bun\"\n",
        );
        let home = state.path().join("plugins/p");
        let python = Err(String::new());
        let spec = crate::spec(
            &code,
            &code.join("main"),
            &m,
            &python,
            crate::Kind::Dev,
            state.path(),
            home,
        )
        .unwrap();
        let gate: Arc<dyn Fn(bool) -> Gate + Send + Sync> =
            Arc::new(|_| Ok(crate::Backend::Unsandboxed));
        let sidecars = sandboxed(&m, &spec, gate, Ceiling::SIDECAR).unwrap();
        let bun = process::real(&taji_bun::tool("bun").unwrap()).unwrap();
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let mut argv = vec![text(&bun)];
        argv.extend(taji_bun::GUARDS.map(String::from));
        argv.extend([text(&code.join("side.js")), "--fixed".into()]);
        let row = &sidecars.kept.as_ref().unwrap().rows[0];
        assert_eq!((&row.argv, &row.reads), (&argv, &vec![bun]));
        // Windows' container starts no such row, and says why.
        let gate: Arc<dyn Fn(bool) -> Gate + Send + Sync> =
            Arc::new(|_| Ok(crate::Backend::ProcessContainer));
        let sidecars = sandboxed(&m, &spec, gate, Ceiling::SIDECAR).unwrap();
        let kept = sidecars.kept.as_ref().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let started = rt.block_on(kept.start(&kept.rows[0])).map(drop);
        assert_eq!(started, Err(crate::sandbox::NO_BUN.to_string()));
    }

    /// `load` holds a process plugin's sidecars to [`Ceiling::SIDECAR`] (decision 9).
    #[test]
    fn load_holds_a_process_plugins_sidecars_to_the_sidecar_ceiling() {
        let (code, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(
            code.path().join("taji-plugin.toml"),
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"bin\"]\n\n[[sidecars]]\nname = \"side\"\nrun = [\"bin\"]\n",
        )
        .unwrap();
        std::fs::write(code.path().join("bin"), "").unwrap();
        let asks = crate::Asks {
            get: Arc::new(|_, _| Box::pin(async { (503, String::new(), Vec::new()) })),
            stream: Arc::new(|_, _, _, _| {
                Err(taji_plugin::Refusal::new(
                    503,
                    "starting",
                    "nothing streams here",
                ))
            }),
            scan: Arc::new(|_| {
                Box::pin(async {
                    Err(taji_plugin::Refusal::new(
                        503,
                        "starting",
                        "nothing scans here",
                    ))
                })
            }),
            held: Arc::new(|_| {
                Box::pin(async {
                    Err(taji_plugin::Refusal::new(
                        503,
                        "starting",
                        "nothing is held here",
                    ))
                })
            }),
            buy: Arc::new(|_| Box::pin(async { (503, String::new(), Vec::new()) })),
            document: Arc::new(|_, _| Box::pin(async { (503, String::new(), Vec::new()) })),
            desks: Arc::new(Vec::new),
            records: false,
            orders: Arc::new(|_, _, _| {
                Box::pin(async {
                    Err(taji_plugin::Refusal::new(
                        503,
                        "starting",
                        "nothing places here",
                    ))
                })
            }),
            order_feeds: Arc::new(|_, _, _| {
                Err(taji_plugin::Refusal::new(
                    503,
                    "starting",
                    "nothing feeds here",
                ))
            }),
        };
        let hosted = crate::load(
            code.path(),
            state.path(),
            &Err(String::new()),
            &asks,
            crate::Kind::Dev,
            crate::proxy::system,
            |_| Ok(crate::Backend::Unsandboxed),
        )
        .map_err(|(_, why)| why)
        .unwrap();
        let kept = hosted.sidecars().unwrap().kept.as_ref().unwrap();
        assert_eq!(kept.ceiling, Ceiling::SIDECAR);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_debug_build_runs_a_scripts_checkout_source_when_none_is_beside() {
        let dir = tempfile::tempdir().unwrap();
        let exe = std::env::consts::EXE_SUFFIX;
        std::fs::write(dir.path().join(format!("bun{exe}")), "").unwrap();
        let source = "agent/src/mcp/cli.ts";
        let row = row(
            dir.path(),
            "chat.js",
            Some(SidecarRuntime::Bun),
            Some(source),
        );
        let argv = row.argv(Vec::new()).unwrap();
        let checkout = Path::new(env!("TAJI_CHECKOUT")).join(source);
        assert_eq!(argv[argv.len() - 2], checkout.to_string_lossy());
        let none = self::row(dir.path(), "chat.js", Some(SidecarRuntime::Bun), None);
        assert_eq!(
            none.argv(Vec::new()),
            Err(format!("chat.js is not beside {}", dir.path().display()))
        );
    }

    #[test]
    fn bar_port_fences_a_sidecar_port_from_plugin_proxies() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = Manifest::parse("id = \"fenced\"\nname = \"Fenced\"\nversion = \"0.1.0\"\n");
        let sidecars = compiled(&manifest, dir.path(), dir.path());
        let port = 29_471;
        assert!(!crate::proxy::barred(port));
        sidecars.bar_port(port);
        assert!(crate::proxy::barred(port));
        let err = crate::proxy::Hosts::parse(&[format!("127.0.0.1:{port}")]).unwrap_err();
        assert!(err.contains("Taji itself listens on"), "{err}");
    }
}
