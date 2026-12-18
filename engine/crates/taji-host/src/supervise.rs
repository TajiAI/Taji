//! The supervisor core: one [`Slot`] per program it supervises, a plugin's
//! own process ([`crate::Process`]), each of its sidecars
//! ([`crate::sidecar`]), and each registry run and checker
//! ([`crate::registry::Runs`]). A slot starts its program
//! ([`Slot::start`], under its [`Confine`]: sandboxed, or on an exact
//! environment unconfined), the leader of its own process group (an
//! unconfined one on Unix; a sandboxed one by its backend), and every end
//! of the program kills that group. A descendant that leaves the group
//! (`setsid`, `setpgid`) is beyond that kill and the boot reap's, and once
//! its parent has exited, outside the bubblewrap sandbox, beyond its
//! ceiling's too: on Linux a sandboxed one dies with its sandbox, an
//! unconfined one runs on. It writes `started pid <n>` and the program's
//! stderr to its [`Log`], rotated at 10 MiB, keeps its pid file (pid,
//! start time and boot, whose group [`reap`] kills at boot) while it runs, and
//! books each exit by its [`Budget`] once the exit's owner reads it
//! ([`Running::ended`]), so an owner that asked for an end while the exit
//! was on its way is never counted. Under [`Budget::Counted`] an exit owes
//! a delay of 1, 2, 4, then 8 s before the next start, and the fifth in 10
//! minutes turns the slot off until [`Slot::anew`]; [`Budget::Once`] books
//! nothing. An end that is asked ([`Running::stop`], a dropped [`Running`])
//! is never counted, nor is a second start's kill of the program running:
//! a kill at once, since a start never sleeps, so an owner that wants its
//! program to end itself stops it before it starts the next. While a delay
//! is owed, or off, a start answers [`Held`] at once; a spawn that fails
//! turns nothing off. An exit carries its code as data beside its sentence
//! ([`Status`]). A start under a [`Start::ceiling`] has its tree sampled
//! against it ([`Ceiling`]): a breach kills it, counted, and its end carries
//! the ceiling's sentence ([`Ended::breach`]). A low start ([`Start::low`])
//! runs at lowered priority: on Unix ten nice levels down, set before its
//! program runs (sandboxed, by `nice -n 10` inside the sandbox, under
//! Seatbelt by a renice of its shell held before it runs the program;
//! unconfined, by the spawn itself, so a program that cannot run is still a
//! failed spawn), so nothing it starts, a descendant that leaves its group
//! included, runs higher; on Windows its priority class below normal, set
//! once it has started. On macOS a compiled-in plugin's helper is spawned
//! with Taji's own privacy permissions disclaimed, so it asks for its own; a
//! sandboxed one, started by its backend, is not (P2), nor is one under
//! [`Backend::Unsandboxed`], which stands in for that backend. A sidecar's or a
//! child's slot tells its health its log's lines, a spawn that failed, each
//! exit counted or past its ceiling and its turn off ([`Slot::telling`]).

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::ceiling::{Ceiling, Sampler};
use crate::process::{TAIL_LINE, Teller, Told, lock, private_dir};
use crate::sandbox::{self, Backend, Policy, Proc, Status};

#[cfg(target_os = "macos")]
mod disclaim;

const BACKOFF: Duration = Duration::from_secs(1);
const EXITS: usize = 5;
const WINDOW: Duration = Duration::from_secs(600);
const LOG_CAP: u64 = 10 * 1024 * 1024;

/// How a slot books its program's exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Budget {
    /// Each unasked exit owes 1, 2, 4, then 8 s; the fifth in 10 minutes is off.
    Counted,
    /// Run once: no exit is booked.
    Once,
}

/// Why a start did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    /// A delay is owed until then.
    Owed(Instant),
    /// Off, said: past the fifth exit, or [`Slot::off`].
    Off(String),
}

/// Why [`Slot::start`] started nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotStarted {
    /// Its slot held the start.
    Held(Held),
    /// The spawn failed, said; it turns nothing off.
    Spawn(String),
}

/// How its program runs: confined by a backend under a policy, or, the
/// build's own helper alone, unconfined on an exact environment.
#[derive(Debug, Clone)]
pub struct Confine(How);

#[derive(Debug, Clone)]
enum How {
    Sandboxed(Backend, Policy),
    /// On exactly `env`, its `HOME` and `TMPDIR` made under `dir` first.
    Unconfined {
        dir: PathBuf,
        env: Vec<(String, String)>,
    },
}

impl Confine {
    #[must_use]
    pub fn sandboxed(backend: Backend, policy: Policy) -> Self {
        Self(How::Sandboxed(backend, policy))
    }

    /// Unconfined, for a compiled-in plugin's helper alone: `dir` is the
    /// program's own (`<home>/run/sidecar-<name>`), its `home` and `tmp`
    /// the program's `HOME` and `TMPDIR`, and of the kernel's environment
    /// only the proxy names reach it ([`exact`]); on macOS it is spawned
    /// with Taji's privacy permissions disclaimed. Built by [`crate::sidecar`] alone.
    #[must_use]
    pub(crate) fn unconfined(dir: &Path) -> Self {
        Self(How::Unconfined {
            dir: dir.to_path_buf(),
            env: exact(dir, |name| std::env::var(name).ok()),
        })
    }
}

/// An unconfined program's whole environment, `kernel` naming the kernel's
/// own: `HOME` and `TMPDIR` (on Windows `USERPROFILE`, `APPDATA`,
/// `LOCALAPPDATA`, `TEMP` and `TMP`) under `dir`, `PATH` fixed on Unix, and
/// passed through, Windows' `SystemRoot` and `SystemDrive` and the proxy names.
fn exact(dir: &Path, kernel: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let text = |p: PathBuf| p.to_string_lossy().into_owned();
    let (home, tmp) = (text(dir.join("home")), text(dir.join("tmp")));
    let (mut env, system): (Vec<(&str, String)>, &[&str]) = if cfg!(windows) {
        (
            vec![
                ("USERPROFILE", home.clone()),
                ("APPDATA", home.clone()),
                ("LOCALAPPDATA", home),
                ("TEMP", tmp.clone()),
                ("TMP", tmp),
            ],
            &["SystemRoot", "SystemDrive"],
        )
    } else {
        (
            vec![
                ("HOME", home),
                ("TMPDIR", tmp),
                ("PATH", "/usr/bin:/bin".into()),
            ],
            &[],
        )
    };
    let proxies = [
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "NO_PROXY",
        "https_proxy",
        "http_proxy",
        "no_proxy",
    ];
    for name in system.iter().chain(&proxies) {
        if let Some(value) = kernel(name) {
            env.push((name, value));
        }
    }
    env.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// What a start runs: `argv` in `cwd`, under `confine`, its tree held to
/// `ceiling` where it has one, at lowered priority where `low`.
#[derive(Debug, Clone)]
pub struct Start {
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    pub confine: Confine,
    pub ceiling: Option<Ceiling>,
    pub low: bool,
}

/// How a program ended: its exit, what that exit made its slot answer a
/// start (`None` where it was not counted), and its ceiling's sentence
/// where a breach ended it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub status: Status,
    pub held: Option<Held>,
    pub breach: Option<String>,
}

/// One named program: its log, its pid file and its exits.
pub struct Slot(Arc<Shared>);

struct Shared {
    log: Arc<Log>,
    pid: PathBuf,
    budget: Budget,
    book: Mutex<Book>,
    /// Where a sidecar's or a child's slot tells its faults ([`Slot::telling`]).
    told: Option<Teller>,
    /// What turns it on again once off, told after its off sentence.
    until: Option<&'static str>,
}

#[derive(Default)]
struct Book {
    /// Its counted exits in the last [`WINDOW`].
    exits: Vec<Instant>,
    owed: Option<Instant>,
    off: Option<String>,
    /// The program it runs now, ended by the next start.
    live: Weak<Ender>,
}

/// A started program: its stdio, its pid, and its exit once it comes.
pub struct Running {
    pub stdin: Box<dyn Write + Send>,
    pub stdout: Box<dyn Read + Send>,
    pub pid: u32,
    pub(crate) exit: oneshot::Receiver<Exit>,
    pub(crate) end: End,
    /// Its stderr's last lines, as [`pump_log`] sends them at the stderr's end.
    pub(crate) last_said: oneshot::Receiver<String>,
    slot: Arc<Shared>,
    /// Its end once read: a receiver read twice panics.
    got: Option<Ended>,
}

/// An exit as its watcher saw it, not yet booked ([`Slot::book`]).
pub(crate) struct Exit {
    pub(crate) status: Status,
    /// Asked by its slot: a second start, or every [`End`] dropped.
    asked: bool,
    at: Instant,
    live: Weak<Ender>,
}

/// A run's way to its end. Dropping every one ends it, asked.
#[derive(Clone)]
pub(crate) struct End(Arc<Ender>);

struct Ender {
    kill: mpsc::Sender<()>,
    asked: Arc<AtomicBool>,
    pid: Option<PidFile>,
    /// Its tree's sampler, which kills through `kill` at a breach.
    ceiling: Option<Sampler>,
}

impl Slot {
    /// A slot logging to `log` and keeping its pid file at `pid`.
    #[must_use]
    pub fn new(log: PathBuf, pid: PathBuf, budget: Budget) -> Self {
        Self::logged(Arc::new(Log::new(log)), pid, budget)
    }

    /// A slot on a log its caller writes to as well.
    pub(crate) fn logged(log: Arc<Log>, pid: PathBuf, budget: Budget) -> Self {
        Self(Arc::new(Shared {
            log,
            pid,
            budget,
            book: Mutex::new(Book::default()),
            told: None,
            until: None,
        }))
    }

    /// A sidecar's or a child's slot: [`Self::logged`], and where its log
    /// tells its lines, each spawn that fails ([`Told::Unstarted`]), each
    /// exit counted or ended by its ceiling ([`Told::Exited`]) and its turn
    /// off ([`Told::Off`]) told too, `until` saying what turns it on again.
    /// A plugin's own process tells its own.
    pub(crate) fn telling(
        log: Arc<Log>,
        pid: PathBuf,
        budget: Budget,
        until: Option<&'static str>,
    ) -> Self {
        Self(Arc::new(Shared {
            told: log.teller.clone(),
            log,
            pid,
            budget,
            book: Mutex::new(Book::default()),
            until,
        }))
    }

    /// Starts `start`, killing the program it runs first, uncounted: that
    /// program's stdin is not closed and it is given no grace.
    ///
    /// # Errors
    /// [`NotStarted::Held`] while a delay is owed or off;
    /// [`NotStarted::Spawn`] when the program did not start.
    pub fn start(&self, start: Start) -> Result<Running, NotStarted> {
        let shared = &self.0;
        let mut book = lock(&shared.book);
        if let Some(held) = book.held(Instant::now()) {
            return Err(NotStarted::Held(held));
        }
        if let Some(live) = book.live.upgrade() {
            let first = End(live);
            first.ask();
            first.kill();
        }
        let Start {
            argv,
            cwd,
            confine,
            ceiling,
            low,
        } = start;
        let child = match confine.0 {
            How::Sandboxed(backend, policy) => sandbox::spawn(backend, &argv, &cwd, &policy, low),
            How::Unconfined { dir, env } => [dir.join("home"), dir.join("tmp")]
                .iter()
                .try_for_each(|d| private_dir(d).map_err(|e| format!("{}: {e}", d.display())))
                .and_then(|()| unconfined(&argv, &cwd, &env, low, true)),
        };
        #[cfg(windows)]
        let child = child.and_then(|child| if low { lower(child) } else { Ok(child) });
        let child = child.map_err(|why| {
            shared.tell(|| Told::Unstarted {
                why: why.clone(),
                unlaid: None,
            });
            NotStarted::Spawn(why)
        })?;
        shared.log.line(&format!("started pid {}", child.pid));
        let pid = PidFile::write(shared.pid.clone(), child.pid);
        let last_said = pump_log(child.stderr, shared.log.clone());
        let asked = Arc::new(AtomicBool::new(false));
        let (kill, killed) = mpsc::channel();
        let ceiling = ceiling.map(|c| Sampler::start(child.pid, c, kill.clone()));
        let ender = Arc::new(Ender {
            kill,
            asked: asked.clone(),
            pid: pid.clone(),
            ceiling,
        });
        book.live = Arc::downgrade(&ender);
        drop(book);
        let (tell, exit) = oneshot::channel();
        let (live, proc) = (Arc::downgrade(&ender), child.proc);
        // The paused clock of a test's runtime, read off its thread.
        let clock = tokio::runtime::Handle::try_current().ok();
        std::thread::spawn(move || {
            let status = watch(proc, &killed, &asked);
            if let Some(pid) = &pid {
                pid.release();
            }
            let at = {
                let _clock = clock.as_ref().map(tokio::runtime::Handle::enter);
                Instant::now()
            };
            let _ = tell.send(Exit {
                status,
                asked: asked.load(Ordering::SeqCst),
                at,
                live,
            });
        });
        Ok(Running {
            stdin: child.stdin,
            stdout: child.stdout,
            pid: child.pid,
            exit,
            end: End(ender),
            last_said,
            slot: shared.clone(),
            got: None,
        })
    }

    /// Books `exit`, counted unless it or its owner asked for it: what its
    /// slot then answers a start, `None` where it was not counted. An owner
    /// that decides under its own lock whether it asked calls this there.
    pub(crate) fn book(&self, exit: &Exit, asked: bool) -> Option<Held> {
        self.0.book(exit.at, asked || exit.asked, &exit.live)
    }

    /// Off, said: a start with no hello.
    pub fn off(&self, why: &str) {
        lock(&self.0.book).off = Some(why.into());
    }

    /// Clears off, the delay owed and every counted exit.
    pub fn anew(&self) {
        let mut book = lock(&self.0.book);
        book.off = None;
        book.owed = None;
        book.exits.clear();
    }

    /// What a start would answer now, `None` where it would start.
    pub(crate) fn held(&self) -> Option<Held> {
        lock(&self.0.book).held(Instant::now())
    }
}

impl Shared {
    /// `told()` told, where this slot tells.
    fn tell(&self, told: impl FnOnce() -> Told) {
        if let Some(teller) = &self.told {
            teller.tell(told());
        }
    }

    /// Books the exit at `at` of the run `live` names, unless `asked`: the
    /// delay it owes, or off at the fifth in [`WINDOW`].
    fn book(&self, at: Instant, asked: bool, live: &Weak<Ender>) -> Option<Held> {
        let mut book = lock(&self.book);
        if book.live.ptr_eq(live) {
            book.live = Weak::new();
        }
        if asked || self.budget == Budget::Once {
            return None;
        }
        book.exits.retain(|t| at.duration_since(*t) < WINDOW);
        book.exits.push(at);
        let n = book.exits.len();
        if n >= EXITS {
            let why = format!("its {n}th exit in 10 minutes");
            book.off = Some(why.clone());
            return Some(Held::Off(why));
        }
        let until = at + BACKOFF * 2u32.pow(u32::try_from(n - 1).unwrap_or(0));
        book.owed = Some(until);
        Some(Held::Owed(until))
    }
}

impl Book {
    fn held(&self, now: Instant) -> Option<Held> {
        if let Some(why) = &self.off {
            return Some(Held::Off(why.clone()));
        }
        self.owed.filter(|until| *until > now).map(Held::Owed)
    }
}

impl Running {
    /// Its end once it comes, booked: counted unless asked. Booked once,
    /// and answered again after.
    pub async fn ended(&mut self) -> Ended {
        if let Some(got) = &self.got {
            return got.clone();
        }
        let exit = (&mut self.exit).await;
        let got = booked(&self.slot, exit, false, &self.end);
        self.got = Some(got.clone());
        got
    }

    /// An asked end, not counted: its stdin closed, `grace` for it to end
    /// itself, then killed. After [`Self::ended`], that end.
    pub async fn stop(self, grace: Duration) -> Ended {
        let Self {
            stdin,
            mut exit,
            end,
            slot,
            got,
            ..
        } = self;
        if let Some(got) = got {
            return got;
        }
        end.ask();
        drop(stdin);
        let got = match tokio::time::timeout(grace, &mut exit).await {
            Ok(got) => got,
            Err(_) => {
                end.kill();
                exit.await
            }
        };
        booked(&slot, got, true, &end)
    }
}

/// `exit` booked on `slot`, asked where its owner says, with the breach
/// `end`'s sampler recorded, which comes before the kill it sends.
fn booked(
    slot: &Arc<Shared>,
    exit: Result<Exit, oneshot::error::RecvError>,
    asked: bool,
    end: &End,
) -> Ended {
    let breach = end.breach();
    let ended = match exit {
        Ok(exit) => Ended {
            held: slot.book(exit.at, asked || exit.asked, &exit.live),
            status: exit.status,
            breach,
        },
        Err(_) => Ended {
            status: Status::failed("its watcher stopped"),
            held: None,
            breach,
        },
    };
    if ended.held.is_some() || ended.breach.is_some() {
        slot.tell(|| Told::Exited {
            status: ended.status.said.clone(),
            breach: ended.breach.clone(),
        });
    }
    if let Some(Held::Off(why)) = &ended.held {
        slot.tell(|| match slot.until {
            Some(until) => Told::Off(format!("{why}, {until}")),
            None => Told::Off(why.clone()),
        });
    }
    ended
}

impl End {
    /// Kills it; its exit counts.
    pub(crate) fn kill(&self) {
        let _ = self.0.kill.send(());
    }

    /// Its end, from now, is asked: not counted.
    pub(crate) fn ask(&self) {
        self.0.asked.store(true, Ordering::SeqCst);
    }

    /// A start given up: asked, its pid file removed now, then killed.
    pub(crate) fn abandon(&self) {
        self.ask();
        if let Some(pid) = &self.0.pid {
            pid.release();
        }
        self.kill();
    }

    /// Its ceiling's sentence, where its tree breached it.
    pub(crate) fn breach(&self) -> Option<String> {
        self.0.ceiling.as_ref().and_then(Sampler::breach)
    }
}

/// The program's owner: polls for its exit, and kills it on a send, or
/// once every sender is dropped, which is an asked end. An exit it sees is
/// ended too: what the program started dies with it, however it went.
fn watch(mut proc: Box<dyn Proc>, killed: &mpsc::Receiver<()>, asked: &AtomicBool) -> Status {
    loop {
        match killed.recv_timeout(Duration::from_millis(50)) {
            Err(mpsc::RecvTimeoutError::Timeout) => match proc.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    proc.end();
                    return status;
                }
                Err(e) => return Status::failed(e.to_string()),
            },
            Ok(()) => return proc.end(),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                asked.store(true, Ordering::SeqCst);
                return proc.end();
            }
        }
    }
}

/// The nice a low start runs at on Unix: ten past the calling thread's,
/// as `nice -n 10` sets it, at most the platform's highest: 20 on macOS, 19
/// on Linux. A lower cap is a raise `setpriority` refuses a kernel above it.
#[cfg(unix)]
pub(crate) fn lowered() -> i32 {
    // SAFETY: getpriority(2) on the calling thread reads its nice and
    // writes nothing; it cannot fail, so a -1 is a nice.
    let own = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
    (own + 10).min(if cfg!(target_os = "macos") { 20 } else { 19 })
}

/// `child` at below normal priority, ended where it cannot be. What it
/// started before this runs at normal (unmeasured, P3).
#[cfg(windows)]
fn lower(mut child: sandbox::Child) -> Result<sandbox::Child, String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_SET_INFORMATION, SetPriorityClass,
    };
    let pid = child.pid;
    // SAFETY: OpenProcess on the pid just started answers a handle or null;
    // the handle, when there is one, is set and closed once.
    let set = unsafe {
        let process = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if process.is_null() {
            Err(std::io::Error::last_os_error())
        } else {
            let set = SetPriorityClass(process, BELOW_NORMAL_PRIORITY_CLASS);
            let error = std::io::Error::last_os_error();
            CloseHandle(process);
            if set == 0 { Err(error) } else { Ok(()) }
        }
    };
    match set {
        Ok(()) => Ok(child),
        Err(e) => {
            child.proc.end();
            Err(format!("pid {pid} below normal priority: {e}"))
        }
    }
}

/// `argv` started in `cwd` on exactly `env`, unconfined, on Unix at
/// [`lowered`] priority where `low`, set before its program runs: a
/// compiled-in plugin's helper ([`Confine::unconfined`]) and the debug
/// build's [`Backend::Unsandboxed`]. On macOS, where `disclaimed`, with
/// Taji's own privacy permissions disclaimed ([`disclaim`]): the helper's.
///
/// # Errors
/// Why it did not start.
pub(crate) fn unconfined(
    argv: &[String],
    cwd: &Path,
    env: &[(String, String)],
    low: bool,
    disclaimed: bool,
) -> Result<sandbox::Child, String> {
    let program = argv.first().ok_or("no program")?;
    #[cfg(target_os = "macos")]
    let child = if disclaimed {
        disclaim::spawn(argv, cwd, env, low.then(lowered))
    } else {
        commanded(argv, cwd, env, low)
    };
    #[cfg(not(target_os = "macos"))]
    let child = {
        let _ = disclaimed;
        commanded(argv, cwd, env, low)
    };
    child.map_err(|e| format!("{program}: {e}"))
}

/// [`unconfined`]'s start where it is not disclaimed: on Unix its nice set
/// between its fork and its exec.
fn commanded(
    argv: &[String],
    cwd: &Path,
    env: &[(String, String)],
    low: bool,
) -> std::io::Result<sandbox::Child> {
    #[cfg(unix)]
    sandbox::close_on_exec_past_stdio().map_err(std::io::Error::other)?;
    let piped = std::process::Stdio::piped;
    let mut command = std::process::Command::new(&argv[0]);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(unix)]
    if low {
        let nice = lowered();
        // SAFETY: setpriority(2) alone runs between fork and exec: a system
        // call on the child itself that takes no lock and allocates nothing.
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(&mut command, move || {
                if libc::setpriority(libc::PRIO_PROCESS, 0, nice) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    #[cfg(not(unix))]
    let _ = low;
    let mut child = command
        .args(&argv[1..])
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(cwd)
        .stdin(piped())
        .stdout(piped())
        .stderr(piped())
        .spawn()?;
    let missing = || std::io::Error::other("no stdio pipe");
    Ok(sandbox::Child {
        pid: child.id(),
        stdin: Box::new(child.stdin.take().ok_or_else(missing)?),
        stdout: Box::new(child.stdout.take().ok_or_else(missing)?),
        stderr: Box::new(child.stderr.take().ok_or_else(missing)?),
        proc: Box::new(Group(child)),
    })
}

/// An unconfined program, on Unix the leader of its own process group.
struct Group(std::process::Child);

impl Proc for Group {
    fn try_wait(&mut self) -> std::io::Result<Option<Status>> {
        Ok(self.0.try_wait()?.map(|s| Status::exited(s.code())))
    }

    /// Kills its group, then it. A group's id is no other process's while
    /// any of the group lives, even once its leader is waited, so what it
    /// started dies with it whether or not it ended first.
    fn end(&mut self) -> Status {
        #[cfg(unix)]
        if let Ok(group) = i32::try_from(self.0.id()) {
            // SAFETY: kill(2) on the group this program leads.
            unsafe {
                libc::kill(-group, libc::SIGKILL);
            }
        }
        let _ = self.0.kill();
        self.0.wait().map_or_else(
            |e| Status::failed(e.to_string()),
            |s| Status::exited(s.code()),
        )
    }
}

/// How many of a program's last lines [`pump_log`] sends: an error's chain
/// (ty's `ty failed`, then each `Cause:`) names what failed above its last line.
const SAID_LINES: usize = 8;

/// `from` written to `log` until its end, which then sends the last
/// [`SAID_LINES`] lines it held more than whitespace in, each its first
/// [`TAIL_LINE`] bytes, joined by newlines.
pub(crate) fn pump_log(mut from: Box<dyn Read + Send>, log: Arc<Log>) -> oneshot::Receiver<String> {
    let (tell, last) = oneshot::channel();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let (mut lines, mut kept) = (Lines::default(), VecDeque::with_capacity(SAID_LINES));
        let mut keep = |line: Vec<u8>| {
            if !line.trim_ascii().is_empty() {
                if kept.len() == SAID_LINES {
                    kept.pop_front();
                }
                kept.push_back(String::from_utf8_lossy(&line).into_owned());
            }
        };
        while let Ok(n @ 1..) = from.read(&mut buf) {
            log.write(&buf[..n]);
            lines.cut(&buf[..n]).into_iter().for_each(&mut keep);
        }
        keep(lines.0);
        let _ = tell.send(Vec::from(kept).join("\n"));
    });
    last
}

/// A program's output cut into lines as it comes: each line's first
/// [`TAIL_LINE`] bytes, the bytes after its last newline held.
#[derive(Default)]
struct Lines(Vec<u8>);

impl Lines {
    /// Each line `bytes` ends, the bytes after its last newline held for the next.
    fn cut(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut ended = Vec::new();
        let mut parts = bytes.split(|&b| b == b'\n').peekable();
        while let Some(part) = parts.next() {
            let room = TAIL_LINE.saturating_sub(self.0.len());
            self.0.extend_from_slice(&part[..part.len().min(room)]);
            if parts.peek().is_some() {
                ended.push(std::mem::take(&mut self.0));
            }
        }
        ended
    }
}

/// A program's log: its stderr and the supervisor's lines about it, each
/// line told to its process's health ([`Told::Line`]) where it has one.
pub struct Log {
    pub(crate) path: PathBuf,
    file: Mutex<Option<std::fs::File>>,
    teller: Option<Teller>,
    /// The bytes written since the last newline, at most [`TAIL_LINE`].
    pending: Mutex<Lines>,
}

impl Log {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            file: Mutex::new(None),
            teller: None,
            pending: Mutex::default(),
        }
    }

    /// [`Self::new`], each line told to `teller`.
    pub(crate) fn telling(path: PathBuf, teller: Teller) -> Self {
        Self {
            teller: Some(teller),
            ..Self::new(path)
        }
    }

    /// Each line `bytes` ends told, the bytes after its last newline held
    /// for the next write; a line's bytes past [`TAIL_LINE`] are dropped.
    fn heard(&self, bytes: &[u8]) {
        let Some(teller) = &self.teller else { return };
        let lines = lock(&self.pending).cut(bytes);
        for line in lines {
            let line = String::from_utf8_lossy(&line);
            teller.tell(Told::Line(line.trim_end_matches('\r').to_string()));
        }
    }

    pub(crate) fn line(&self, text: &str) {
        self.write(format!("taji: {text}\n").as_bytes());
    }

    /// `told` told where its lines are.
    pub(crate) fn tell(&self, told: Told) {
        if let Some(teller) = &self.teller {
            teller.tell(told);
        }
    }

    /// Appends, moving a log past [`LOG_CAP`] to `log.1` first.
    pub(crate) fn write(&self, bytes: &[u8]) {
        let mut file = lock(&self.file);
        let full = file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .is_some_and(|m| m.len() >= LOG_CAP);
        if full {
            *file = None;
            let _ = std::fs::rename(&self.path, self.path.with_extension("1"));
        }
        if file.is_none() {
            *file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)
                .ok();
        }
        if let Some(f) = file.as_mut() {
            let _ = f.write_all(bytes);
        }
        drop(file);
        self.heard(bytes);
    }
}

/// At boot: kills the group of each program a SIGKILLed kernel left
/// running, named by a pid file in `<state>/plugins/*/pid`,
/// `<state>/plugins/*/run/*.pid` or `<state>/run/*.pid`, only while its pid
/// started when the file says, in the boot it names where it names one, so
/// a recycled pid is never killed. A leader
/// that has ended since (a helper exits at its stdin's end) leaves its group
/// behind: that group is killed where the file was written this boot. Then
/// removes the file.
pub fn reap(state_dir: &Path) {
    let pids = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir).map_or_else(
            |_| Vec::new(),
            |files| {
                (files.flatten())
                    .map(|f| f.path())
                    .filter(|f| f.extension().is_some_and(|e| e == "pid"))
                    .collect()
            },
        )
    };
    let mut files = pids(&state_dir.join("run"));
    if let Ok(plugins) = std::fs::read_dir(state_dir.join("plugins")) {
        for plugin in plugins.flatten() {
            files.push(plugin.path().join("pid"));
            files.extend(pids(&plugin.path().join("run")));
        }
    }
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let mut words = text.split_whitespace();
        if let (Some(Ok(pid)), Some(Ok(started))) = (
            words.next().map(str::parse::<u32>),
            words.next().map(str::parse::<u64>),
        ) && pid > 1
        {
            // A start is counted from its boot: one of another boot is a stranger's.
            let written = words.next();
            let this_boot = written.is_none_or(|b| Some(b) == boot().as_deref());
            match started_at(pid) {
                Some(now) if now == started && this_boot => {
                    log::warn!(
                        "{}: killed {pid} and its group, left by a kernel that did not stop",
                        file.display()
                    );
                    kill_group(pid);
                }
                None if written.is_some() && this_boot && kill_left(pid) => {
                    log::warn!(
                        "{}: killed the group {pid} led, left by a kernel that did not stop",
                        file.display()
                    );
                }
                _ => {}
            }
        }
        let _ = std::fs::remove_file(&file);
    }
}

/// Kills `pid` and the group it leads, as `mxc-sdk` kills its own: a
/// sandboxed start may lead none (seatbelt's is unmeasured), so the pid
/// itself too.
#[cfg(unix)]
fn kill_group(pid: u32) {
    if let Ok(pid) = i32::try_from(pid) {
        // SAFETY: kill(2) on a pid above 1 whose start time matched the one
        // recorded at its spawn, and on the group it leads.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
            libc::kill(-pid, libc::SIGKILL);
        }
    }
}

/// Kills the group whose leader `pid` has ended; whether one was there.
/// While a group has a member the OS gives no new process its number, so
/// the group is the one that leader led, unless the pid space wrapped
/// within the boot.
#[cfg(unix)]
fn kill_left(pid: u32) -> bool {
    // SAFETY: kill(2) on the group a pid above 1 led, recorded at its spawn.
    i32::try_from(pid).is_ok_and(|pid| unsafe { libc::kill(-pid, libc::SIGKILL) } == 0)
}

/// An unconfined program on Windows leads no group.
#[cfg(not(unix))]
fn kill_left(_pid: u32) -> bool {
    false
}

/// Kills `pid` alone: a sandboxed tree is its process container's, and an
/// unconfined program on Windows leads no group.
#[cfg(windows)]
fn kill_group(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    // SAFETY: OpenProcess on a pid whose start time matched the one recorded
    // at its spawn; the handle, when there is one, is terminated and closed once.
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !process.is_null() {
            TerminateProcess(process, 1);
            CloseHandle(process);
        }
    }
}

/// A run's pid file: `<pid> <start time> <boot>`, the boot where the OS
/// names one.
#[derive(Clone)]
pub(crate) struct PidFile {
    path: PathBuf,
    line: String,
}

/// Held by each write and each release of a pid file: a release reads then
/// removes, and the next run's write between the two would lose its file.
static PID_FILES: Mutex<()> = Mutex::new(());

impl PidFile {
    pub(crate) fn write(path: PathBuf, pid: u32) -> Option<Self> {
        let started = started_at(pid)?;
        let line = match boot() {
            Some(boot) => format!("{pid} {started} {boot}"),
            None => format!("{pid} {started}"),
        };
        let _one = lock(&PID_FILES);
        std::fs::write(&path, &line).ok()?;
        Some(Self { path, line })
    }

    /// Removes the file while it still names this run.
    fn release(&self) {
        let _one = lock(&PID_FILES);
        if std::fs::read_to_string(&self.path).is_ok_and(|l| l == self.line) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// This boot of the OS, one word.
#[cfg(target_os = "linux")]
fn boot() -> Option<String> {
    let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(id.trim().to_string()).filter(|id| !id.is_empty() && !id.contains(char::is_whitespace))
}

#[cfg(target_os = "macos")]
fn boot() -> Option<String> {
    let mut time = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut size = std::mem::size_of::<libc::timeval>();
    // SAFETY: kern.boottime fills a `timeval` of `size` bytes, and writes
    // `size` back; nothing is set.
    let got = unsafe {
        libc::sysctlbyname(
            c"kern.boottime".as_ptr(),
            (&raw mut time).cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (got == 0 && size == std::mem::size_of::<libc::timeval>())
        .then(|| format!("{}.{}", time.tv_sec, time.tv_usec))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn boot() -> Option<String> {
    None
}

/// When process `pid` started, as the OS records it; `None` when there is none.
#[cfg(target_os = "macos")]
pub(crate) fn started_at(pid: u32) -> Option<u64> {
    // SAFETY: a zeroed `proc_bsdinfo` is a valid value of a C struct of integers.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = i32::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).ok()?;
    // SAFETY: `info` is a `proc_bsdinfo` of `size` bytes, which PROC_PIDTBSDINFO fills.
    let got = unsafe {
        libc::proc_pidinfo(
            i32::try_from(pid).ok()?,
            libc::PROC_PIDTBSDINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    (got == size).then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

#[cfg(target_os = "linux")]
pub(crate) fn started_at(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Field 22 counts from after the `)` closing the command name, which may hold spaces.
    let rest = stat.get(stat.rfind(')')? + 2..)?;
    rest.split(' ').nth(19)?.parse().ok()
}

/// The creation `FILETIME`.
#[cfg(windows)]
pub(crate) fn started_at(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: OpenProcess on any pid answers a handle or null.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: `process` is open with the query right, each out-pointer is a
    // `FILETIME` on this stack, and the handle is closed once.
    let got = unsafe {
        let got = GetProcessTimes(
            process,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        );
        CloseHandle(process);
        got
    };
    (got != 0).then(|| u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub(crate) fn started_at(_pid: u32) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Log, SAID_LINES, pump_log};

    /// ty's error is its last line, a bare `Cause: Access is denied`; what failed is in the lines above.
    #[test]
    fn a_program_said_ends_on_its_last_lines_blank_ones_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let err = "noise\nty failed\n\n  Cause: Failed to canonicalize `C:\\h`\n  Cause: Access is denied. (os error 5)\n\n";
        let said = pump_log(
            Box::new(std::io::Cursor::new(err)),
            Arc::new(Log::new(dir.path().join("log"))),
        );
        assert_eq!(
            said.blocking_recv().unwrap(),
            "noise\nty failed\n  Cause: Failed to canonicalize `C:\\h`\n  Cause: Access is denied. (os error 5)"
        );
        let long: String = (0..=SAID_LINES).map(|n| format!("{n}\n")).collect();
        let said = pump_log(
            Box::new(std::io::Cursor::new(long)),
            Arc::new(Log::new(dir.path().join("log"))),
        );
        assert!(said.blocking_recv().unwrap().starts_with("1\n"));
    }
}

#[cfg(test)]
mod heavy_tests {
    use std::time::Duration;

    use tokio::time::Instant;

    use super::{
        Budget, Confine, Ended, Exit, Held, How, Log, NotStarted, Running, Slot, Start, exact,
    };
    use crate::process::{Teller, Told};
    use crate::sandbox::{Backend, Policy, Status};

    /// The hang guard, on the wall's clock.
    const HANG: Duration = Duration::from_secs(60);

    fn slot(dir: &std::path::Path) -> Slot {
        Slot::new(dir.join("log"), dir.join("pid"), Budget::Counted)
    }

    /// The platform's shell running `unix`, or `windows` on Windows.
    fn shell(dir: &std::path::Path, unix: &str, windows: &str) -> Start {
        let argv = if cfg!(windows) {
            let root = std::env::var("SystemRoot").unwrap();
            vec![
                format!(r"{root}\System32\cmd.exe"),
                "/d".into(),
                "/c".into(),
                windows.into(),
            ]
        } else {
            vec!["/bin/sh".into(), "-c".into(), unix.into()]
        };
        Start {
            argv,
            cwd: dir.to_path_buf(),
            ceiling: None,
            confine: Confine::sandboxed(
                Backend::Unsandboxed,
                Policy {
                    read: Vec::new(),
                    write: Vec::new(),
                    env: Vec::new(),
                    proxy: None,
                },
            ),
            low: false,
        }
    }

    /// A program that exits 3 at once.
    fn crash(dir: &std::path::Path) -> Start {
        shell(dir, "exit 3", "exit /b 3")
    }

    /// A program that ends itself, 0, when its stdin closes.
    fn waits(dir: &std::path::Path) -> Start {
        shell(dir, "read line; exit 0", "set /p line= & exit /b 0")
    }

    /// Its exit, unbooked, waited on the wall's clock: a timer on a paused
    /// clock would move the clock the exit reads.
    async fn exit(running: &mut Running) -> Exit {
        let exit = std::mem::replace(&mut running.exit, tokio::sync::oneshot::channel().1);
        tokio::task::spawn_blocking(move || {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(exit.blocking_recv());
            });
            rx.recv_timeout(HANG).expect("an end within the hang guard")
        })
        .await
        .unwrap()
        .expect("its watcher's end")
    }

    /// Its end, booked: [`Running::ended`] once its exit is in.
    async fn ended(running: &mut Running) -> Ended {
        let (tell, exit) = tokio::sync::oneshot::channel();
        let _ = tell.send(self::exit(running).await);
        running.exit = exit;
        running.ended().await
    }

    /// What held a start, `None` where it started.
    fn held(started: Result<Running, NotStarted>) -> Option<Held> {
        match started {
            Ok(_) => None,
            Err(NotStarted::Held(held)) => Some(held),
            Err(NotStarted::Spawn(why)) => panic!("not spawned: {why}"),
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_slot_owes_one_two_four_then_eight_seconds() {
        let dir = tempfile::tempdir().unwrap();
        let slot = slot(dir.path());
        for owed in [1, 2, 4, 8] {
            let mut running = slot.start(crash(dir.path())).unwrap();
            let end = ended(&mut running).await;
            let until = Instant::now() + Duration::from_secs(owed);
            assert_eq!(end.status.code, Some(3));
            assert_eq!(end.status.said, "exit code 3");
            assert_eq!(end.held, Some(Held::Owed(until)), "exit owing {owed} s");
            assert_eq!(held(slot.start(crash(dir.path()))), Some(Held::Owed(until)));
            tokio::time::advance(Duration::from_secs(owed) - Duration::from_millis(1)).await;
            assert_eq!(held(slot.start(crash(dir.path()))), Some(Held::Owed(until)));
            tokio::time::advance(Duration::from_millis(1)).await;
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_slot_turns_off_at_the_fifth_unasked_exit_in_ten_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let slot = slot(dir.path());
        let exit = async || {
            let mut running = slot.start(crash(dir.path())).unwrap();
            let held = ended(&mut running).await.held;
            if let Some(Held::Owed(until)) = held {
                tokio::time::advance(until - Instant::now()).await;
            }
            held
        };
        for _ in 0..4 {
            assert!(matches!(exit().await, Some(Held::Owed(_))));
        }
        // Four exits older than ten minutes no longer count.
        tokio::time::advance(Duration::from_secs(600)).await;
        let first = exit().await;
        assert!(matches!(first, Some(Held::Owed(_))), "{first:?}");
        for _ in 0..3 {
            assert!(matches!(exit().await, Some(Held::Owed(_))));
        }
        let off = Held::Off("its 5th exit in 10 minutes".into());
        assert_eq!(exit().await, Some(off.clone()));
        assert_eq!(held(slot.start(crash(dir.path()))), Some(off.clone()));
        tokio::time::advance(Duration::from_secs(3600)).await;
        assert_eq!(held(slot.start(crash(dir.path()))), Some(off));
    }

    /// A sidecar's or a child's slot tells its failed spawn, each counted
    /// exit and its turn off where its log tells its lines; an asked end
    /// tells nothing.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_telling_slot_tells_a_failed_spawn_each_counted_exit_and_its_turn_off() {
        let dir = tempfile::tempdir().unwrap();
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let teller = Teller::default();
        let heard = told.clone();
        teller.hear(move |t| {
            if !matches!(t, Told::Line(_)) {
                heard.lock().unwrap().push(t);
            }
        });
        let log = std::sync::Arc::new(Log::telling(dir.path().join("log"), teller));
        let slot = Slot::telling(
            log,
            dir.path().join("pid"),
            Budget::Counted,
            Some("until x"),
        );
        let mut absent = crash(dir.path());
        absent.argv = vec![dir.path().join("absent").to_string_lossy().into_owned()];
        let Err(NotStarted::Spawn(why)) = slot.start(absent) else {
            panic!("an absent program started");
        };
        // Killed at once: a grace would be the paused clock's.
        let running = slot.start(waits(dir.path())).unwrap();
        running.stop(Duration::ZERO).await;
        for _ in 0..5 {
            let mut running = slot.start(crash(dir.path())).unwrap();
            if let Some(Held::Owed(until)) = ended(&mut running).await.held {
                tokio::time::advance(until - Instant::now()).await;
            }
        }
        let exited = Told::Exited {
            status: "exit code 3".into(),
            breach: None,
        };
        let mut want = vec![Told::Unstarted { why, unlaid: None }];
        want.extend(std::iter::repeat_n(exited, 5));
        want.push(Told::Off("its 5th exit in 10 minutes, until x".into()));
        assert_eq!(*told.lock().unwrap(), want);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_asked_stop_is_not_counted() {
        let dir = tempfile::tempdir().unwrap();
        let slot = slot(dir.path());
        let running = slot.start(waits(dir.path())).unwrap();
        let pid = running.pid;
        let file = std::fs::read_to_string(dir.path().join("pid")).unwrap();
        assert!(file.starts_with(&format!("{pid} ")), "{file}");
        let log = std::fs::read_to_string(dir.path().join("log")).unwrap();
        assert!(log.contains(&format!("taji: started pid {pid}")), "{log}");
        let end = tokio::time::timeout(HANG, running.stop(HANG))
            .await
            .unwrap();
        assert_eq!(
            end,
            Ended {
                status: Status {
                    code: Some(0),
                    said: "exit code 0".into()
                },
                held: None,
                breach: None
            }
        );
        assert!(!dir.path().join("pid").exists());
        assert_eq!(slot.held(), None);
        slot.start(crash(dir.path())).unwrap();
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_second_start_ends_the_first_uncounted() {
        let dir = tempfile::tempdir().unwrap();
        let slot = slot(dir.path());
        let mut first = slot.start(waits(dir.path())).unwrap();
        let second = slot.start(waits(dir.path())).unwrap();
        let end = tokio::time::timeout(HANG, ended(&mut first)).await.unwrap();
        assert_eq!(end.held, None, "{end:?}");
        assert_ne!(
            end.status.code,
            Some(0),
            "it was killed, not ended by itself"
        );
        assert_eq!(slot.held(), None);
        let file = std::fs::read_to_string(dir.path().join("pid")).unwrap();
        assert!(file.starts_with(&format!("{} ", second.pid)), "{file}");
        let end = tokio::time::timeout(HANG, second.stop(HANG)).await.unwrap();
        assert_eq!(end.held, None);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_stop_or_an_end_after_its_end_answers_that_end() {
        let dir = tempfile::tempdir().unwrap();
        let slot = slot(dir.path());
        let mut running = slot.start(crash(dir.path())).unwrap();
        let end = tokio::time::timeout(HANG, ended(&mut running))
            .await
            .unwrap();
        assert!(matches!(end.held, Some(Held::Owed(_))), "{end:?}");
        assert_eq!(running.ended().await, end, "booked once");
        let stopped = tokio::time::timeout(HANG, running.stop(HANG))
            .await
            .unwrap();
        assert_eq!(stopped, end);
        assert_eq!(slot.held(), end.held);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_once_slot_books_no_exit() {
        let dir = tempfile::tempdir().unwrap();
        let slot = Slot::new(dir.path().join("log"), dir.path().join("pid"), Budget::Once);
        for _ in 0..6 {
            let mut running = slot.start(crash(dir.path())).unwrap();
            assert_eq!(ended(&mut running).await.held, None);
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_exit_counts_only_once_its_owner_books_it() {
        let dir = tempfile::tempdir().unwrap();
        let slot = slot(dir.path());
        let mut running = slot.start(crash(dir.path())).unwrap();
        // Past its watcher's poll: the exit is seen, and its owner has not read it.
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(slot.held(), None, "an exit its owner has not booked");
        let asked = exit(&mut running).await;
        assert!(!asked.asked, "it ended itself");
        assert_eq!(slot.book(&asked, true), None, "its owner asked since");
        assert_eq!(slot.held(), None);
        let mut running = slot.start(crash(dir.path())).unwrap();
        let end = ended(&mut running).await;
        assert!(matches!(end.held, Some(Held::Owed(_))), "{end:?}");
        assert_eq!(slot.held(), end.held);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_once_slot_starts_again_after_a_failed_spawn() {
        let dir = tempfile::tempdir().unwrap();
        let slot = Slot::new(dir.path().join("log"), dir.path().join("pid"), Budget::Once);
        let mut missing = crash(dir.path());
        missing.argv = vec!["/nonexistent/program".into()];
        assert!(matches!(slot.start(missing), Err(NotStarted::Spawn(_))));
        assert_eq!(slot.held(), None, "a failed spawn turns nothing off");
        slot.start(crash(dir.path())).unwrap();
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_low_start_is_refused_as_a_start_not_low_is() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("run/sidecar-s");
        let slot = Slot::new(dir.path().join("log"), dir.path().join("pid"), Budget::Once);
        let refused = |start: Start, low: bool| match slot.start(Start { low, ..start }) {
            Err(NotStarted::Spawn(why)) => why,
            Err(NotStarted::Held(held)) => panic!("held: {held:?}"),
            Ok(running) => panic!("started pid {}", running.pid),
        };
        for confine in [crash(dir.path()).confine, Confine::unconfined(&own)] {
            let empty = Start {
                argv: Vec::new(),
                confine,
                ..crash(dir.path())
            };
            let lost = Start {
                argv: crash(dir.path()).argv,
                cwd: dir.path().join("gone"),
                ..empty.clone()
            };
            let missing = Start {
                argv: vec!["/nonexistent/program".into()],
                ..empty.clone()
            };
            assert_eq!(refused(empty.clone(), true), "no program");
            assert_eq!(refused(empty, false), "no program");
            assert_eq!(refused(lost.clone(), true), refused(lost, false));
            let gone = refused(missing.clone(), false);
            assert!(gone.starts_with("/nonexistent/program: "), "{gone}");
            assert_eq!(refused(missing, true), gone);
        }
    }

    /// A low start runs a program whose name reads as an option of `nice`.
    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn a_low_start_runs_a_program_named_like_an_option() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("-x");
        std::fs::write(&program, "#!/bin/sh\nexit 7\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let slot = Slot::new(dir.path().join("log"), dir.path().join("pid"), Budget::Once);
        for low in [false, true] {
            let start = Start {
                argv: vec!["-x".into()],
                confine: Confine::sandboxed(
                    Backend::Unsandboxed,
                    Policy {
                        read: Vec::new(),
                        write: Vec::new(),
                        env: vec![("PATH".into(), dir.path().to_string_lossy().into_owned())],
                        proxy: None,
                    },
                ),
                low,
                ..crash(dir.path())
            };
            let mut running = slot.start(start).unwrap();
            let end = tokio::time::timeout(HANG, ended(&mut running))
                .await
                .unwrap();
            assert_eq!(end.status.code, Some(7), "low {low}: {end:?}");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_unconfined_program_sees_only_the_allowlist() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("run/sidecar-s");
        let mut kernel = std::collections::BTreeMap::from([
            ("HOME", "/home/kernel".to_string()),
            ("PATH", "/opt/bin".into()),
            ("LD_PRELOAD", "/x.so".into()),
            ("TAJI_STATE_DIR", "/state".into()),
            ("HTTPS_PROXY", "http://proxy.example:3128".into()),
            ("no_proxy", "localhost".into()),
        ]);
        let text = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
        let (home, tmp) = (text(own.join("home")), text(own.join("tmp")));
        let mut allowed: Vec<(String, String)> = if cfg!(windows) {
            for name in ["SystemRoot", "SystemDrive"] {
                kernel.insert(name, std::env::var(name).unwrap());
            }
            [
                ("USERPROFILE", &home),
                ("APPDATA", &home),
                ("LOCALAPPDATA", &home),
                ("TEMP", &tmp),
                ("TMP", &tmp),
                ("SystemRoot", &kernel["SystemRoot"]),
                ("SystemDrive", &kernel["SystemDrive"]),
            ]
            .map(|(k, v)| (k.to_string(), v.clone()))
            .to_vec()
        } else {
            vec![
                ("HOME".into(), home.clone()),
                ("TMPDIR".into(), tmp.clone()),
                ("PATH".into(), "/usr/bin:/bin".into()),
            ]
        };
        allowed.extend([
            ("HTTPS_PROXY".into(), "http://proxy.example:3128".into()),
            ("no_proxy".into(), "localhost".into()),
        ]);
        allowed.sort();
        let printed = async |confine: Confine| {
            let slot = Slot::new(dir.path().join("log"), dir.path().join("pid"), Budget::Once);
            let mut start = shell(dir.path(), "", "");
            start.argv = if cfg!(windows) {
                let mut argv = start.argv;
                argv[3] = "set".into();
                argv
            } else {
                vec!["/usr/bin/env".into()]
            };
            start.confine = confine;
            let mut running = slot.start(start).unwrap();
            let mut out = String::new();
            std::io::Read::read_to_string(&mut running.stdout, &mut out).unwrap();
            ended(&mut running).await;
            // cmd.exe sets these in its own environment when they are absent.
            let cmds_own = ["COMSPEC", "PATHEXT", "PROMPT"];
            let mut vars: Vec<(String, String)> = (out.lines())
                .filter_map(|l| l.split_once('='))
                .filter(|(k, _)| !(cfg!(windows) && cmds_own.contains(k)))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            vars.sort();
            vars
        };
        let fed = Confine(How::Unconfined {
            dir: own.clone(),
            env: exact(&own, |name| kernel.get(name).cloned()),
        });
        assert_eq!(printed(fed).await, allowed);
        assert!(own.join("home").is_dir() && own.join("tmp").is_dir());
        let names: Vec<String> = allowed.into_iter().map(|(k, _)| k).collect();
        let proxies = [
            "HTTPS_PROXY",
            "HTTP_PROXY",
            "NO_PROXY",
            "https_proxy",
            "http_proxy",
            "no_proxy",
        ];
        for (name, _) in printed(Confine::unconfined(&own)).await {
            assert!(
                names.contains(&name) || proxies.contains(&name.as_str()),
                "{name} reached an unconfined program from the kernel's own environment"
            );
        }
    }

    /// An unconfined program is responsible for itself, so what it asks of
    /// the privacy permissions is asked as its own; a child spawned without
    /// the disclaim answers to its parent's.
    #[cfg(target_os = "macos")]
    #[tokio::test(flavor = "current_thread")]
    async fn an_unconfined_program_is_disclaimed() {
        unsafe extern "C" {
            fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
        }
        let responsible = |pid: u32| {
            let pid = i32::try_from(pid).unwrap();
            // SAFETY: a read of the responsibility of a running pid.
            (pid, unsafe {
                responsibility_get_pid_responsible_for_pid(pid)
            })
        };
        let dir = tempfile::tempdir().unwrap();
        let mut plain = std::process::Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let (pid, of) = responsible(plain.id());
        plain.kill().unwrap();
        plain.wait().unwrap();
        assert_ne!(of, pid, "a child not disclaimed answers to its parent's");
        let slot = Slot::new(dir.path().join("log"), dir.path().join("pid"), Budget::Once);
        let start = Start {
            confine: Confine::unconfined(&dir.path().join("run/sidecar-s")),
            ..waits(dir.path())
        };
        let running = slot.start(start).unwrap();
        let (pid, of) = responsible(running.pid);
        tokio::time::timeout(HANG, running.stop(HANG))
            .await
            .unwrap();
        assert_eq!(of, pid, "a disclaimed program is responsible for itself");
        // `waits` runs under `Backend::Unsandboxed`.
        let running = slot.start(waits(dir.path())).unwrap();
        let (pid, of) = responsible(running.pid);
        tokio::time::timeout(HANG, running.stop(HANG))
            .await
            .unwrap();
        assert_ne!(
            of, pid,
            "an unsandboxed start answers to its parent's, as a sandboxed one does"
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn anew_clears_off() {
        let dir = tempfile::tempdir().unwrap();
        let slot = slot(dir.path());
        slot.off("not started: no hello");
        let off = Held::Off("not started: no hello".into());
        assert_eq!(held(slot.start(crash(dir.path()))), Some(off));
        slot.anew();
        assert_eq!(slot.held(), None);
        for _ in 0..5 {
            let mut running = slot.start(crash(dir.path())).unwrap();
            if let Some(Held::Owed(until)) = ended(&mut running).await.held {
                tokio::time::advance(until - Instant::now()).await;
            }
        }
        assert!(matches!(slot.held(), Some(Held::Off(_))));
        slot.anew();
        let mut running = slot.start(crash(dir.path())).unwrap();
        let end = ended(&mut running).await;
        let first = Held::Owed(Instant::now() + Duration::from_secs(1));
        assert_eq!(end.held, Some(first), "its exits were cleared too");
    }
}
