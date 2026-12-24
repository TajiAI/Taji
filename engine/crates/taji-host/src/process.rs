//! The process runner. A [`Process`] starts at its first call, or at
//! [`Process::start`] (a boot plugin's seat), concurrent starts sharing one,
//! under the gate's backend, with its stdio as
//! the protocol: its first line must be `{"hello": "taji-plugin/1", "id"}`,
//! answered `{"hello", "taji": API}` and what [`Process::greet`] adds. An
//! armed child's ([`crate::child::armed`]) is `{"hello": "taji-automation/1"}`,
//! its start built anew by its owner at each start, what that start adds
//! in its answer before the greeter's, and a start without its hello a
//! counted exit; its fifth exit in ten minutes is off until it is made anew
//! ([`crate::child::ArmedRun::anew`]). Then each call is `{id, <kind>: body}`,
//! answered `{id, ok}` or `{id, refusal}`, and any line without an `id` is an
//! unasked message handed to [`Process::on_message`] by its one key, but an
//! ask, `{ask: n, <kind>: body}`, which [`Process::on_ask`]'s handler answers
//! `{ask: n, ok}` or `{ask: n, refusal}` while the run lasts, but a `stream`
//! or `unsubscribe`, a feed of the run's (`feed`), a `feed` or `bars`, an
//! order feed of the run's, one of each kind open at once for a row, a `scan`, read on the
//! run's frames and their credit (`scan`, with its unasked `more` and
//! `stop`), and a `child`, which
//! [`crate::child`] answers and whose end it calls the run that asked
//! with, never another (`Back`). An ask holds
//! one of [`ASKS`] places until its answer is written to the process's
//! stdin, so what it never reads stays bounded; an ask with no place free
//! is dropped unanswered, and the ninth so dropped in a row is an exit.
//! The two directions share no lock: a call waiting on the process never
//! holds up an ask, nor an ask a call.
//!
//! Supervision: a call unanswered in its `call_timeout` answers `504 timeout`
//! and the process keeps running; one sent by [`Process::call_open`] waits
//! instead up to [`OPEN_CEILING`], at most [`OPEN_MAX`] at once, and settles
//! at its desk's delete ([`Process::desk`]). Each `verb` call is held open
//! ([`Process::open_desk`]) until it settles, at the latest as its answer
//! is read, before the process's next line. A desk move is sent only to a
//! run past its hello, queued while one starts. An exit answers every call in flight
//! `502 plugin_exited` and restarts at the next call after the delay its
//! [`Slot`] owes (1, 2, 4, then 8 s), or at that delay's end while a
//! [`Process::restart_while`] holds; the fifth exit in 10 minutes, or a
//! plugin's first line that is no hello, turns it off until the next boot,
//! while a start silent for [`HELLO_WAIT`] is an exit. A process
//! under a [`Spec::ceiling`] is killed at its tree's breach (its [`Slot`]'s sampler), an exit that reads why. [`Process::recycle`] ends a run without counting it. Ten lines in a row that are not JSON objects, or one
//! over `taji_plugin::MAX_LINE`, count as an exit, as does a `{id, ping}`,
//! sent every [`PING`] while a [`Process::restart_while`] holds, unanswered
//! in `call_timeout`: any answer, a refusal included, proves its stdin loop
//! alive, never its vendor. `<home>` holds `data` (its `HOME`), `tmp`, its
//! slot's `log` (its stderr and these lines, rotated at 10 MiB) and, while it
//! runs, its slot's `pid` (pid, start time and boot), which [`crate::supervise::reap`] reads at boot.
//! A process with `hosts` or a `relay`
//! starts behind its own proxy (`proxy`), opened before the spawn and closed
//! at its exit, the relay's routes on it (`TAJI_RELAY` set); each refusal is a
//! line in its `log`. A Python process reads its
//! runtime and, with a lock, that lock's environment (`python`), laid before
//! its first start; a lay that fails is a start that fails. A Bun process
//! reads Taji's Bun and its program, in a package the whole `bin/` holding
//! both ([`Bun`]), and, with a lock, that lock's
//! environment (`npm`), laid the same way and named by the `node_modules`
//! link beside its script, made again at each start, each through
//! [`Spec::resolve`]. What happens to it is told to its health
//! ([`Process::on_health`], [`Told`]): each start, each counted exit, a start
//! that failed (its lay's `Fail` kept), a call's throw (500 `python` or `typescript`), each
//! line of its log, its products' rows (`source`), and what each of its
//! sidecars and children tells ([`Told::Program`]). A `Process` is a
//! worker's `taji_python::Run`.
//!
//! A handler may hand back a [`Wait`]; no line is taken until it ends, so a
//! process outpacing its handlers blocks on its own pipe.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use serde_json::{Value, json};
use taji_plugin::vendor::python::Run as Worker;
use taji_plugin::{At, BoxFuture, DeskMove, MAX_LINE, Refusal};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior, Timeout};

use crate::ceiling::Ceiling;
use crate::child::Off;
use crate::feed::{Fed, Feeds, Open as Opener, OrderOpen};
use crate::proxy::{self, Hosts, Proxy};
use crate::python::{self, Runtime};
use crate::relay::Relay;
use crate::sandbox::{Backend, Gate, Policy};
use crate::scan::{Scan, Scans};
use crate::supervise::{Budget, Confine, End, Exit, Held, Log, NotStarted, Running, Slot, Start};
use crate::{npm, registry};

const PROTOCOL: &str = "taji-plugin/1";
/// An armed child's hello word ([`crate::child::armed`]); Contract 3's, so it keeps
/// the pre-rename word until the child runner goes.
pub const ARMED: &str = "taji-automation/1";
const HELLO_WAIT: Duration = Duration::from_secs(30);
const JUNK: usize = 10;
const PING: Duration = Duration::from_secs(10);
/// Lines read ahead of the runner: with the line its reader fills and the one
/// the runner takes, at most 3 × [`MAX_LINE`] (48 MiB) of its stdout held.
const PUMPED: usize = 1;
/// The refusal words the host says of a process; one it answers in is forged.
const HOST_WORDS: [&str; 4] = ["plugin_exited", "plugin_disabled", "timeout", "bad_answer"];
/// Asks per run unanswered, or answered and not yet written to its stdin.
const ASKS: usize = 8;
/// Asks dropped in a row, no place free, before the next is an exit.
const DROPS: usize = 8;
/// How long a [`Process::call_open`] call stays open unanswered.
pub const OPEN_CEILING: Duration = Duration::from_secs(30 * 60);
/// [`Process::call_open`] calls open at once per run.
pub const OPEN_MAX: usize = 8;

/// What its stdin pump is handed: a line, with the place of the ask it
/// answers, freed before its newline; or the end, which closes its stdin.
pub(crate) enum Line {
    Line(String, Option<OwnedSemaphorePermit>),
    End,
}

/// What [`Process::take`] made of a line.
enum Taken {
    Took,
    /// An ask, given a place.
    Asked,
    /// An ask with no place free, unanswered.
    Dropped,
    /// No JSON object.
    Junk,
}

/// A ping in flight: its id, and its answer within `call_timeout`.
type Ping = (u64, Pin<Box<Timeout<oneshot::Receiver<Value>>>>);

/// An ask's answer: its `ok`, or its refusal.
pub type Asked = Pin<Box<dyn Future<Output = Result<Value, Refusal>> + Send>>;

/// An ask's `ok` as its line carries it: a value, or the object's JSON already written, as
/// `serde_json` writes it.
pub(crate) enum Answer {
    Value(Value),
    Written(Vec<u8>),
}

/// An answer [`Answer`] of the host's own asks.
pub(crate) type Answering = Pin<Box<dyn Future<Output = Result<Answer, Refusal>> + Send>>;

/// What starting a process takes.
#[derive(Debug, Clone)]
pub struct Spec {
    pub id: String,
    /// `argv[0]` resolved inside `code`.
    pub argv: Vec<String>,
    /// Its directory, resolved: read-only to it, and its working directory.
    pub code: PathBuf,
    /// Where its `log`, `pid`, `data` and `tmp` are: `<state dir>/plugins/<id>/`.
    pub home: PathBuf,
    /// The state dir its lock's environment is found or laid under,
    /// `<state>/python/envs` or `<state>/bun/envs`.
    pub state: PathBuf,
    pub call_timeout: Duration,
    /// Its `[grants] net.hosts`: none, no network; else its own proxy (`proxy`).
    pub hosts: Vec<String>,
    /// Its hosts are held to [`Hosts::installed`]: an installed or bundled
    /// plugin's, and a written one's in a release build (`Kind`).
    pub installed: bool,
    /// What its `[sign_in]` lets the relay on its proxy send.
    pub relay: Option<Arc<Relay>>,
    /// Paths it reads beside `code`.
    pub read: Vec<PathBuf>,
    /// Its environment beside the host's own.
    pub env: Vec<(String, String)>,
    /// The Python it runs on, and its lock, a file.
    pub python: Option<(Runtime, Option<PathBuf>)>,
    /// The Bun a `[process.bun]` script runs on.
    pub bun: Option<Bun>,
    /// What its tree may hold (`ceiling`): a written plugin's [`Ceiling::WRITTEN`].
    pub ceiling: Option<Ceiling>,
    /// How a start's lay of its environment resolves its registry's names:
    /// [`proxy::system`] in the kernel.
    pub resolve: proxy::Resolve,
}

/// Taji's Bun and the program a `[process.bun]` script is started through.
#[derive(Debug, Clone)]
pub struct Bun {
    /// Its binary, resolved.
    pub exe: PathBuf,
    /// `taji-process.js` beside the kernel, else, in a debug build, the checkout's `boot.ts`, resolved.
    pub program: PathBuf,
    /// The arguments [`taji_bun::program`] puts between the binary and the program.
    flags: Vec<String>,
    /// A written plugin's `bun.lock`, a file: its packages' environment.
    pub lock: Option<PathBuf>,
}

impl Bun {
    /// [`taji_bun::program`]'s `taji-process`, its binary and program
    /// resolved: seatbelt matches real paths. Its environment is not kept: the
    /// sandbox starts the process on its `Policy`'s alone.
    ///
    /// # Errors
    /// No Bun beside the kernel or on `PATH`, or a path not resolved.
    pub fn taji() -> Result<Self, String> {
        let resolved = |p: &Path| real(p).map_err(|e| format!("{}: {e}", p.display()));
        let cmd = taji_bun::program("taji-process", "packages/taji-ts/boot.ts")?;
        let mut args: Vec<&std::ffi::OsStr> = cmd.get_args().collect();
        let program = args.pop().ok_or("taji_bun::program named no program")?;
        Ok(Self {
            exe: resolved(Path::new(cmd.get_program()))?,
            program: resolved(Path::new(program))?,
            flags: args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
            lock: None,
        })
    }

    /// [`taji_bun::program`]'s argv, its binary and program resolved, with `script` appended.
    #[must_use]
    pub fn argv(&self, script: &Path) -> Vec<String> {
        let text = |p: &Path| p.to_string_lossy().into_owned();
        std::iter::once(text(&self.exe))
            .chain(self.flags.iter().cloned())
            .chain([text(&self.program), text(script)])
            .collect()
    }

    /// What a process on it reads: a package's `bin/` when the bundled program
    /// lies there beside the binary, as Bun lists its program's directory and
    /// seatbelt refuses that to a grant of the file; else the binary, and the
    /// program, or the unbundled `boot.ts`'s directory, whose `index.ts` it imports.
    fn reads(&self) -> Vec<PathBuf> {
        let unbundled = self.program.extension().is_some_and(|e| e == "ts");
        match self.program.parent() {
            Some(dir) if unbundled => vec![self.exe.clone(), dir.to_path_buf()],
            // bin/ must hold only files the release ships publicly (stage.sh's `check`): every plugin reads all of it.
            Some(dir) if dir.ends_with("bin") && self.exe.parent() == Some(dir) => {
                vec![dir.to_path_buf()]
            }
            _ => vec![self.exe.clone(), self.program.clone()],
        }
    }
}

impl Spec {
    /// Whether it starts behind its own proxy: it has `hosts` or a `relay`.
    #[must_use]
    pub fn network(&self) -> bool {
        !self.hosts.is_empty() || self.relay.is_some()
    }
}

/// One process plugin's process, started at its first call.
#[derive(Clone)]
pub struct Process(Arc<Inner>);

/// One open `node` or `read` call, counted until dropped.
struct Reading(Arc<AtomicUsize>);

impl Reading {
    fn of(open: &Arc<AtomicUsize>) -> Self {
        open.fetch_add(1, Ordering::Relaxed);
        Self(open.clone())
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A [`Process`] held weakly ([`Process::weak`]).
pub(crate) struct Weakly(Weak<Inner>);

impl Weakly {
    /// The process, while anything else holds it.
    pub(crate) fn upgrade(&self) -> Option<Process> {
        self.0.upgrade().map(Process)
    }
}

type Handler = Arc<dyn Fn(&str, &Value) -> Option<Wait> + Send + Sync>;

/// What a handler hands back to hold the process's next line until it ends.
pub type Wait = Pin<Box<dyn Future<Output = ()> + Send>>;
type Asker = Arc<dyn Fn(String, Value) -> Answering + Send + Sync>;
type Childer = Arc<dyn Fn(Back, Value, oneshot::Receiver<()>) -> Asked + Send + Sync>;
type Greeter = Arc<dyn Fn() -> serde_json::Map<String, Value> + Send + Sync>;
/// An armed child's start, built by its owner at each start under the
/// gate's backend, and what its hello's answer carries.
pub(crate) type Built =
    Arc<dyn Fn(Backend) -> Result<(Start, serde_json::Map<String, Value>), Unbuilt> + Send + Sync>;

/// Who an armed child's turns off are told to.
type OffTold = Arc<dyn Fn(Off) + Send + Sync>;

/// Why an armed child's start was not built: its sentence, and whether its
/// snapshot is not what was armed.
pub(crate) struct Unbuilt {
    pub(crate) why: String,
    pub(crate) changed: bool,
}

impl From<String> for Unbuilt {
    fn from(why: String) -> Self {
        Self {
            why,
            changed: false,
        }
    }
}
type Hear = Arc<dyn Fn(Told) + Send + Sync>;

/// What a process tells its health ([`Process::on_health`]), as it happens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    /// A run past its hello.
    Started,
    /// A call answered a throw, 500 `python` or `typescript`, its `at`
    /// where a frame of its own files placed it, of the read it was where it
    /// was one.
    Threw(Refusal, Option<ReadAsk>),
    /// A counted exit, `status` as its log reads it, `breach` its tree's
    /// ceiling where that killed it.
    Exited {
        status: String,
        breach: Option<String>,
    },
    /// A start that failed, `why` as its log reads it, `unlaid` its lay's
    /// [`registry::Fail`] where its environment was not laid.
    Unstarted {
        why: String,
        unlaid: Option<registry::Fail>,
    },
    /// A line of its log, its stderr's or the runner's, cut at [`TAIL_LINE`] bytes.
    Line(String),
    /// Rows of its own product `product` (its wire name): `served` of them
    /// stamped and served, or an answer or push of `refused.0` rows refused
    /// off its columns, `refused.1` why; `read` the read an answer was of,
    /// `None` for a push.
    Rows {
        product: String,
        served: usize,
        refused: Option<(usize, String)>,
        read: Option<ReadAsk>,
    },
    /// A read of its own product answered: `rows` as served, stamped.
    Answered { read: ReadAsk, rows: Vec<Value> },
    /// Off after a sidecar's fifth exit in 10 minutes, its slot's sentence
    /// and what turns it on again.
    Off(String),
    /// A child's end, its own or with the run that asked, told after its
    /// last line: no fault.
    Ended,
    /// What one of its plugin's programs beside it told: `sidecar:<name>`
    /// or `child:<k>`, by [`Teller::program`].
    Program { name: String, told: Box<Told> },
}

/// A `read` call's ask, as its body names it: the product, the asked item's
/// class and key, and its other words. What a throw or an answer was of.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReadAsk {
    pub product: String,
    pub class: String,
    pub asked: Option<String>,
    pub words: BTreeMap<String, String>,
}

impl ReadAsk {
    /// The ask of a `read` call's `body`; `None` where it names no product.
    #[must_use]
    pub fn of(body: &Value) -> Option<Self> {
        let text = |v: &Value| v.as_str().map(str::to_owned);
        Some(Self {
            product: text(&body["product"])?,
            class: text(&body["class"]).unwrap_or_default(),
            asked: text(&body["asked"]),
            words: (body["words"].as_object().into_iter().flatten())
                .filter_map(|(k, v)| Some((k.clone(), text(v)?)))
                .collect(),
        })
    }
}

/// The bytes of a log line [`Told::Line`] carries; past them the line is cut.
pub const TAIL_LINE: usize = 1024;

/// Where a process's health is told what happens to it: one hearer, set by
/// [`Process::on_health`], shared with its products' rows (`source`).
#[derive(Clone, Default)]
pub(crate) struct Teller(Arc<Mutex<Option<Hear>>>);

impl Teller {
    /// `f` hears each [`Told`] from now on, in place of any before it.
    pub(crate) fn hear(&self, f: impl Fn(Told) + Send + Sync + 'static) {
        *lock(&self.0) = Some(Arc::new(f));
    }

    pub(crate) fn tell(&self, told: Told) {
        let hear = lock(&self.0).clone();
        if let Some(hear) = hear {
            hear(told);
        }
    }

    /// A teller of the program `name` beside the process this tells of:
    /// each [`Told`] told to it is told here as [`Told::Program`].
    pub(crate) fn program(&self, name: String) -> Self {
        let (here, program) = (self.clone(), Self::default());
        program.hear(move |told| {
            here.tell(Told::Program {
                name: name.clone(),
                told: Box::new(told),
            });
        });
        program
    }
}

/// Where its run stands ([`Process::phase`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Not running: it starts at its next call.
    Idle,
    /// Past its hello.
    Live,
    /// Exited, restarting at a call after its backoff.
    Exited,
    /// Off until the next boot, or stopped: why.
    Off(String),
}

/// Why a start failed: its sentence, and its lay's [`registry::Fail`] where
/// its environment was not laid.
struct Unstarted {
    why: String,
    unlaid: Option<registry::Fail>,
    /// An armed child's start without its hello, or a plugin's silent past
    /// [`HELLO_WAIT`], booked as its exit: the refusal its caller is answered.
    booked: Option<Box<Refusal>>,
    /// An armed child's snapshot not as armed.
    changed: bool,
}

impl From<String> for Unstarted {
    fn from(why: String) -> Self {
        Self {
            why,
            unlaid: None,
            booked: None,
            changed: false,
        }
    }
}

impl From<Unbuilt> for Unstarted {
    fn from(unbuilt: Unbuilt) -> Self {
        Self {
            changed: unbuilt.changed,
            ..unbuilt.why.into()
        }
    }
}

struct Inner {
    spec: Spec,
    /// `taji-plugin/1`, or an armed child's [`ARMED`].
    hello: &'static str,
    /// An armed child's start; `None`, a plugin's, built from [`Self::spec`].
    built: Option<Built>,
    gate: Arc<dyn Fn(bool) -> Gate + Send + Sync>,
    /// The gate's answer for its [`Spec::network`], asked at its first need.
    gated: OnceLock<Gate>,
    log: Arc<Log>,
    /// Its spawn, its pid file and its exits, on [`Self::log`].
    slot: Slot,
    teller: Teller,
    state: Mutex<State>,
    /// Held from a change of [`Self::state`] through the [`Life`] telling
    /// it, so each is told one at a time, in the order of the changes.
    turn: Mutex<()>,
    starting: tokio::sync::Mutex<()>,
    /// Counts each [`Process::stop`], so a start it cuts short ends its child at once.
    halts: watch::Sender<u64>,
    next: AtomicU64,
    /// The `node` and `read` calls not yet answered ([`Process::reading`]).
    reading: Arc<AtomicUsize>,
    /// Hellos answered, the last run's its number.
    greets: AtomicU64,
    handlers: Mutex<Vec<Handler>>,
    lives: Mutex<Vec<OnLife>>,
    stops: Mutex<Vec<OnStop>>,
    restarts: Mutex<Vec<Restart>>,
    asker: Mutex<Option<Asker>>,
    childer: Mutex<Option<Childer>>,
    streamer: Mutex<Option<Opener>>,
    order_feeder: Mutex<Option<OrderOpen>>,
    scanner: Mutex<Option<Scan>>,
    greeter: Mutex<Option<Greeter>>,
    /// An armed child's turns off, told past its life ([`Process::on_off`]).
    offs: Mutex<Option<OffTold>>,
    /// The desk moves told while a start is under way, sent once it is
    /// running; `None` while none is.
    moves: Mutex<Option<Vec<DeskMove>>>,
}

/// A `verb` call not yet settled: the desk it is bound to, whether the
/// window's page made it (`by`), and whether [`Process::call_open`] sent it.
struct Open {
    desk: Option<String>,
    page: bool,
    unbounded: bool,
}

/// A call sent to its run and not yet settled: however its wait ends, by
/// its answer, its limit or the drop of the future awaiting it, dropping
/// this takes it out of its run's `pending` and `open`.
struct Sent {
    run: Arc<Run>,
    id: u64,
    /// The route of a call [`Process::call_open`] sent, logged past its ceiling.
    route: Option<String>,
    /// A `read` call's ask, which its throw is told with.
    read: Option<ReadAsk>,
}

impl Sent {
    fn settle(&self) {
        let mut pending = lock(&self.run.pending);
        pending.remove(&self.id);
        lock(&self.run.open).remove(&self.id);
    }
}

impl Drop for Sent {
    fn drop(&mut self) {
        self.settle();
    }
}

/// Held through a start: the moves it queued go with it when it fails.
struct Starting<'a>(&'a Mutex<Option<Vec<DeskMove>>>);

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        *lock(self.0) = None;
    }
}

/// The way back to the run that asked: its calls, never another run's.
pub(crate) struct Back {
    process: Weak<Inner>,
    run: Weak<Run>,
}

impl Back {
    /// Whether the run that asked is its process's run now.
    pub(crate) fn current(&self) -> bool {
        let (Some(inner), Some(run)) = (self.process.upgrade(), self.run.upgrade()) else {
            return false;
        };
        matches!(&*lock(&inner.state), State::Running(now) if Arc::ptr_eq(now, &run))
    }

    /// `{id, <kind>: body}` to the run that asked, never starting one.
    ///
    /// # Errors
    /// As [`Process::call`]'s; `502 plugin_exited` once that run has ended.
    pub(crate) async fn call(&self, kind: &str, body: Value) -> Result<Value, Refusal> {
        let gone = || Refusal::new(502, "plugin_exited", "the run that asked has exited");
        let process = Process(self.process.upgrade().ok_or_else(gone)?);
        let run = self.run.upgrade().ok_or_else(gone)?;
        process.send(&run, kind, body).await
    }
}

/// What [`Process::on_life`] is told: a start past its hello, an exit, or
/// the turn off, with why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Life {
    Started,
    Exited,
    Off(String),
}

type OnLife = Arc<dyn Fn(&Life) + Send + Sync>;
type OnStop = Arc<dyn Fn() -> Wait + Send + Sync>;
type Restart = Arc<dyn Fn() -> bool + Send + Sync>;

enum State {
    Idle,
    Running(Arc<Run>),
    /// Restarting once its [`Slot`] owes no delay.
    Exited {
        status: String,
    },
    Off(String),
}

/// A process past its hello. Dropping the last handle kills it.
struct Run {
    stdin: mpsc::UnboundedSender<Line>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Value>>>,
    /// Its `verb` calls not yet settled, by id.
    open: Mutex<HashMap<u64, Open>>,
    end: End,
    /// How it exited, once it has.
    gone: watch::Sender<Option<String>>,
    /// Its asks in flight, aborted with it.
    asks: Mutex<JoinSet<()>>,
    /// Its [`ASKS`] places.
    places: Arc<Semaphore>,
    /// Its feeds, dropped at its exit.
    feeds: Feeds,
    /// Its scans, dropped at its exit.
    scans: Scans,
    /// Its way out, closed with it.
    _proxy: Option<Proxy>,
    /// Its hello's number: counted before the greeter is read, so a recycle
    /// asked after a change ends every run that may hold what changed.
    greeted: u64,
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// `line`'s first 200 characters: what Taji keeps or repeats of text a plugin chose.
pub fn clip(line: &str) -> String {
    line.chars().take(200).collect()
}

/// `30 s`, or a test's `300 ms`.
pub(crate) fn seconds(d: Duration) -> String {
    if d.subsec_nanos() == 0 {
        format!("{} s", d.as_secs())
    } else {
        format!("{} ms", d.as_millis())
    }
}

fn off(why: &str) -> Refusal {
    Refusal::new(403, "plugin_disabled", why)
}

impl Process {
    /// [`Self::gated`] on a gate already answered.
    #[must_use]
    pub fn new(spec: Spec, gate: &Gate) -> Self {
        let gate = gate.clone();
        Self::gated(spec, Arc::new(move |_| gate.clone()))
    }

    /// Spawns nothing and asks nothing: the gate is asked once, for its
    /// [`Spec::network`], at its first need (a start, [`Self::status`] or
    /// [`Self::sandbox`]). A gate `Err` holds it off with that sentence. A
    /// start that must lay its environment asks it again for a process with
    /// a proxy, which that lay is, and is not started on its `Err`.
    #[must_use]
    pub fn gated(spec: Spec, gate: Arc<dyn Fn(bool) -> Gate + Send + Sync>) -> Self {
        let (log, pid) = (spec.home.join("log"), spec.home.join("pid"));
        Self::of(spec, gate, (log, pid), PROTOCOL, None)
    }

    /// An armed child's lane, `spec.id` its row's key: greeted on [`ARMED`],
    /// started from what `built` builds at each start, logged to `files`'
    /// `log` and `pid`. As [`Self::new`] spawns nothing.
    pub(crate) fn armed(spec: Spec, gate: &Gate, files: &Path, built: Built) -> Self {
        let gate = gate.clone();
        let named = |ext| files.with_extension(ext);
        let paths = (named("log"), named("pid"));
        Self::of(
            spec,
            Arc::new(move |_| gate.clone()),
            paths,
            ARMED,
            Some(built),
        )
    }

    fn of(
        spec: Spec,
        gate: Arc<dyn Fn(bool) -> Gate + Send + Sync>,
        (log, pid): (PathBuf, PathBuf),
        hello: &'static str,
        built: Option<Built>,
    ) -> Self {
        let teller = Teller::default();
        let log = Arc::new(Log::telling(log, teller.clone()));
        Self(Arc::new(Inner {
            slot: Slot::logged(log.clone(), pid, Budget::Counted),
            log,
            teller,
            spec,
            hello,
            built,
            gate,
            gated: OnceLock::new(),
            state: Mutex::new(State::Idle),
            turn: Mutex::new(()),
            lives: Mutex::new(Vec::new()),
            stops: Mutex::new(Vec::new()),
            restarts: Mutex::new(Vec::new()),
            starting: tokio::sync::Mutex::new(()),
            halts: watch::Sender::new(0),
            next: AtomicU64::new(1),
            reading: Arc::default(),
            greets: AtomicU64::new(0),
            handlers: Mutex::new(Vec::new()),
            asker: Mutex::new(None),
            childer: Mutex::new(None),
            streamer: Mutex::new(None),
            order_feeder: Mutex::new(None),
            scanner: Mutex::new(None),
            greeter: Mutex::new(None),
            offs: Mutex::new(None),
            moves: Mutex::new(None),
        }))
    }

    /// `{id, <kind>: body}`, starting it first when it is not running, and its
    /// answer's `ok`.
    ///
    /// # Errors
    /// Its refusal; `504 timeout` past `call_timeout`; `502 plugin_exited`
    /// when it exits first or is waiting out its backoff; `403
    /// plugin_disabled` while it is off.
    pub async fn call(&self, kind: &str, body: Value) -> Result<Value, Refusal> {
        let run = self.running().await?;
        self.send(&run, kind, body).await
    }

    /// `{id, <kind>: body}` to `run`, as [`Self::call`] sends it.
    async fn send(&self, run: &Arc<Run>, kind: &str, body: Value) -> Result<Value, Refusal> {
        let _reading = matches!(kind, "node" | "read").then(|| Reading::of(&self.0.reading));
        let (sent, rx) = self.sent(run, kind, body, false)?;
        self.awaited(sent, rx, self.0.spec.call_timeout).await
    }

    /// Whether a `node` or `read` call is open: a read of one of its figures
    /// that the kernel is answering, never one the process began.
    #[must_use]
    pub fn reading(&self) -> bool {
        self.0.reading.load(Ordering::Relaxed) > 0
    }

    /// As [`Self::call`], but awaited up to [`OPEN_CEILING`] in place of
    /// `call_timeout`: the outer result once it is sent, the future its
    /// answer. A call past its ceiling is settled and logged, and the
    /// process's later answer to it dropped.
    ///
    /// # Errors
    /// As [`Self::call`]'s start; `429 busy` while [`OPEN_MAX`] such calls
    /// are open, the process never reached. Its answer, as [`Self::call`]'s,
    /// or `409 call_settled` once its desk is deleted ([`Self::desk`]).
    pub async fn call_open(
        &self,
        kind: &str,
        body: Value,
    ) -> Result<impl Future<Output = Result<Value, Refusal>> + Send + 'static, Refusal> {
        let run = self.running().await?;
        let (sent, rx) = self.sent(&run, kind, body, true)?;
        let me = self.clone();
        Ok(async move { me.awaited(sent, rx, OPEN_CEILING).await })
    }

    /// `{id, <kind>: body}` written to `run`, with the way its answer comes;
    /// a `verb` call held in [`Run::open`] until its [`Sent`] settles it.
    fn sent(
        &self,
        run: &Arc<Run>,
        kind: &str,
        body: Value,
        unbounded: bool,
    ) -> Result<(Sent, oneshot::Receiver<Value>), Refusal> {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        let route = (kind == "verb" && unbounded)
            .then(|| body["route"].as_str().unwrap_or_default().to_owned());
        let read = (kind == "read").then(|| ReadAsk::of(&body)).flatten();
        {
            let mut pending = lock(&run.pending);
            if let Some(gone) = run.gone.borrow().as_deref() {
                return Err(self.exited(gone));
            }
            if kind == "verb" {
                let mut open = lock(&run.open);
                if unbounded && open.values().filter(|o| o.unbounded).count() >= OPEN_MAX {
                    return Err(Refusal::new(
                        429,
                        "busy",
                        format!(
                            "{} holds {OPEN_MAX} calls open: one must settle first",
                            self.0.spec.id
                        ),
                    ));
                }
                let open_call = Open {
                    desk: body["bindings"]["desk"].as_str().map(str::to_owned),
                    page: body["by"] == "page",
                    unbounded,
                };
                open.insert(id, open_call);
            }
            pending.insert(id, tx);
        }
        let _ = run.stdin.send(Line::Line(
            json!({ "id": id, kind: body }).to_string(),
            None,
        ));
        let run = run.clone();
        Ok((
            Sent {
                run,
                id,
                route,
                read,
            },
            rx,
        ))
    }

    /// `sent`'s answer on `rx` within `limit`, settled whatever it is.
    async fn awaited(
        &self,
        sent: Sent,
        rx: oneshot::Receiver<Value>,
        limit: Duration,
    ) -> Result<Value, Refusal> {
        let answered = tokio::time::timeout(limit, rx).await;
        sent.settle();
        let (run, id) = (&sent.run, sent.id);
        match answered {
            Ok(Ok(msg)) => self.answer(msg).inspect_err(|r| {
                if r.status == 500 && matches!(r.error.as_str(), "python" | "typescript") {
                    self.0
                        .teller
                        .tell(Told::Threw(r.clone(), sent.read.clone()));
                }
            }),
            // Its sender dropped with the run alive: its desk was deleted.
            Ok(Err(_)) => Err(run.gone.borrow().as_deref().map_or_else(
                || {
                    Refusal::new(
                        409,
                        "call_settled",
                        format!(
                            "{}'s call {id} was settled: its desk was deleted",
                            self.0.spec.id
                        ),
                    )
                },
                |gone| self.exited(gone),
            )),
            Err(_) => {
                if let Some(route) = &sent.route {
                    let said = format!(
                        "call {id} of `{route}` passed its {} ceiling: settled",
                        seconds(limit)
                    );
                    self.0.log.line(&said);
                    log::warn!("plugin {}: {said}", self.0.spec.id);
                }
                Err(Refusal::new(
                    504,
                    "timeout",
                    format!("{} did not answer in {}", self.0.spec.id, seconds(limit)),
                ))
            }
        }
    }

    /// The desk a `verb` call still open is bound to (`Some(None)`: none);
    /// `None` once it has settled, or when it is no call of the run now.
    #[must_use]
    pub fn open_desk(&self, call: u64) -> Option<Option<String>> {
        self.open_call(call).map(|(desk, _)| desk)
    }

    /// [`Self::open_desk`], and whether the window's page made the call.
    #[must_use]
    pub fn open_call(&self, call: u64) -> Option<(Option<String>, bool)> {
        let State::Running(run) = &*lock(&self.0.state) else {
            return None;
        };
        (lock(&run.open).get(&call)).map(|open| (open.desk.clone(), open.page))
    }

    /// `{id, desk: {made | restored | deleted: <desk>}}` to a run past its
    /// hello, its answer unread; queued while a run starts and sent once it
    /// is running; else nothing, since the next hello lists the desks. A
    /// delete settles every call open on that desk first. Never starts one.
    pub fn desk(&self, mv: &DeskMove) {
        let run = match &*lock(&self.0.state) {
            State::Running(run) => run.clone(),
            _ => {
                if let Some(queued) = lock(&self.0.moves).as_mut() {
                    queued.push(mv.clone());
                }
                return;
            }
        };
        self.moved(&run, mv);
    }

    /// `mv` written to `run`, as [`Self::desk`] sends it.
    fn moved(&self, run: &Run, mv: &DeskMove) {
        let (word, desk) = match mv {
            DeskMove::Made(desk) => ("made", desk),
            DeskMove::Restored(desk) => ("restored", desk),
            DeskMove::Deleted(desk) => ("deleted", desk),
        };
        if matches!(mv, DeskMove::Deleted(_)) {
            let mut pending = lock(&run.pending);
            lock(&run.open).retain(|id, open| {
                let on = open.desk.as_deref() == Some(desk.as_str());
                if on {
                    // Its dropped sender answers it `409 call_settled`.
                    pending.remove(id);
                }
                !on
            });
        }
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        let _ = run.stdin.send(Line::Line(
            json!({ "id": id, "desk": { word: desk } }).to_string(),
            None,
        ));
    }

    /// `f(key, value)` for each unasked line, `{"set": …}` as `("set", …)`,
    /// of a run whose exit [`Self::on_life`] is not yet told: a line is heard
    /// before that telling or never. The line after waits on what `f` hands
    /// back.
    pub fn on_message(&self, f: impl Fn(&str, &Value) -> Option<Wait> + Send + Sync + 'static) {
        lock(&self.0.handlers).push(Arc::new(f));
    }

    /// `f(told)` for each [`Told`], from the thread or task it happened on;
    /// one hearer, set once.
    pub fn on_health(&self, f: impl Fn(Told) + Send + Sync + 'static) {
        self.0.teller.hear(f);
    }

    /// Where its products' rows are told ([`Told::Rows`]).
    pub(crate) fn teller(&self) -> Teller {
        self.0.teller.clone()
    }

    /// Where its run stands now; the gate's refusal is [`Phase::Off`], as
    /// [`Self::status`] reads it.
    #[must_use]
    pub fn phase(&self) -> Phase {
        self.gate();
        match &*lock(&self.0.state) {
            State::Idle => Phase::Idle,
            State::Running(_) => Phase::Live,
            State::Exited { .. } => Phase::Exited,
            State::Off(why) => Phase::Off(why.clone()),
        }
    }

    /// `f` on every hello, every exit and the turn off, told one at a time
    /// and in the order of the changes they tell, from the task that made each.
    pub fn on_life(&self, f: impl Fn(&Life) + Send + Sync + 'static) {
        lock(&self.0.lives).push(Arc::new(f));
    }

    /// `f()` waited out by each [`Self::stop`] once its process has ended:
    /// what ends with it, its sidecars and children, has ended when a stop returns.
    pub(crate) fn on_stop(&self, f: impl Fn() -> Wait + Send + Sync + 'static) {
        lock(&self.0.stops).push(Arc::new(f));
    }

    /// While any `f()` holds, a run is pinged every [`PING`], and after an
    /// exit that leaves it restartable it starts again at the backoff's end:
    /// a live read's open subs hold it, as a boot plugin's seat does.
    pub fn restart_while(&self, f: impl Fn() -> bool + Send + Sync + 'static) {
        lock(&self.0.restarts).push(Arc::new(f));
    }

    /// Whether a process is past its hello now.
    #[must_use]
    pub fn up(&self) -> bool {
        matches!(&*lock(&self.0.state), State::Running(_))
    }

    pub(crate) fn log_line(&self, text: &str) {
        self.0.log.line(text);
    }

    /// Its log, held apart from it: a handler it holds writes there with no
    /// cycle back to it.
    pub(crate) fn log(&self) -> Arc<Log> {
        self.0.log.clone()
    }

    /// It, held by a handler it holds with no cycle back to it.
    pub(crate) fn weak(&self) -> Weakly {
        Weakly(Arc::downgrade(&self.0))
    }

    /// `life` to each [`Self::on_life`], `turn` held since the change it tells.
    fn told(&self, _turn: &MutexGuard<'_, ()>, life: &Life) {
        let lives = lock(&self.0.lives).clone();
        for f in lives {
            f(life);
        }
    }

    /// `f(kind, body)` answers each `{ask, <kind>: body}` line but a feed's,
    /// an order feed's and a child's; one handler, set once.
    pub fn on_ask(&self, f: impl Fn(String, Value) -> Asked + Send + Sync + 'static) {
        self.on_answer(move |kind, body| {
            let asked = f(kind, body);
            Box::pin(async move { asked.await.map(Answer::Value) })
        });
    }

    /// [`Process::on_ask`], its answers [`Answer`]s.
    pub(crate) fn on_answer(&self, f: impl Fn(String, Value) -> Answering + Send + Sync + 'static) {
        *lock(&self.0.asker) = Some(Arc::new(f));
    }

    /// `f(back, body, answered)` answers each `{ask, child: body}` line,
    /// `back` the run that asked and `answered` told once its answer is on
    /// the run's stdin; one handler, set once ([`crate::child`]). Without
    /// one a `child` is `403 child`.
    pub(crate) fn on_child(
        &self,
        f: impl Fn(Back, Value, oneshot::Receiver<()>) -> Asked + Send + Sync + 'static,
    ) {
        *lock(&self.0.childer) = Some(Arc::new(f));
    }

    /// `f(product, query, every)` opens each `stream` ask's subscription,
    /// `every` (`None`: each event) parsed out of `query`; one opener, set
    /// once. Without one a `stream` is `400 unknown_ask`.
    pub fn on_stream(
        &self,
        f: impl Fn(&str, &str, Option<Duration>) -> Result<mpsc::Receiver<Fed>, Refusal>
        + Send
        + Sync
        + 'static,
    ) {
        *lock(&self.0.streamer) = Some(Arc::new(f));
    }

    /// `f(kind, body)` opens each `feed` or `bars` ask's order feed; one
    /// opener, set once. Without one either is `400 unknown_ask`.
    pub fn on_order_feed(
        &self,
        f: impl Fn(&str, Value) -> Result<mpsc::Receiver<Fed>, Refusal> + Send + Sync + 'static,
    ) {
        *lock(&self.0.order_feeder) = Some(Arc::new(f));
    }

    /// `f(body)` reads each `scan` ask's history, its `credit` taken out;
    /// one reader, set once. Without one a `scan` is `400 unknown_ask`.
    pub(crate) fn on_scan(&self, f: Scan) {
        *lock(&self.0.scanner) = Some(f);
    }

    /// `f()`'s keys merged into each hello answer; one greeter, set once.
    pub fn greet(&self, f: impl Fn() -> serde_json::Map<String, Value> + Send + Sync + 'static) {
        *lock(&self.0.greeter) = Some(Arc::new(f));
    }

    /// `f` told each turn off but a stop's, once its life is told; one
    /// hearer, set once ([`crate::child::ArmedRun::on_off`]).
    pub(crate) fn on_off(&self, f: impl Fn(Off) + Send + Sync + 'static) {
        *lock(&self.0.offs) = Some(Arc::new(f));
    }

    fn off_told(&self, off: Off) {
        let told = lock(&self.0.offs).clone();
        if let Some(told) = told {
            told(off);
        }
    }

    /// Off no more, back to idle, its slot's exits and owed delay cleared;
    /// a run past its hello, or one starting, is left as it is.
    pub(crate) fn anew(&self) {
        let _turn = lock(&self.0.turn);
        let mut state = lock(&self.0.state);
        if matches!(&*state, State::Off(_)) {
            *state = State::Idle;
        }
        self.0.slot.anew();
    }

    /// Ends the run greeted before this call, back to idle: its next call
    /// starts it, greeted anew. A run greeted since is kept, so what changed
    /// a greeting may recycle off the caller's thread. Not an exit: no
    /// backoff, the crash budget untouched; calls in flight answer
    /// `502 plugin_exited`. The streams are told of the gap as an exit tells
    /// them, and the new run starts at once while any [`Self::restart_while`]
    /// holds, so open subs are sent again.
    pub fn recycle(&self) -> impl Future<Output = ()> + Send + 'static {
        let (me, asked) = (self.clone(), self.0.greets.load(Ordering::SeqCst));
        async move {
            let run = {
                let _starting = me.0.starting.lock().await;
                let turn = lock(&me.0.turn);
                let run = {
                    let mut state = lock(&me.0.state);
                    let State::Running(run) = &*state else { return };
                    if run.greeted > asked {
                        return;
                    }
                    let run = run.clone();
                    run.end.ask();
                    *state = State::Idle;
                    run
                };
                me.told(&turn, &Life::Exited);
                run
            };
            let mut gone = run.gone.subscribe();
            run.end.kill();
            let _ =
                tokio::time::timeout(Duration::from_secs(2), gone.wait_for(Option::is_some)).await;
            // Apart from the locks, as [`Self::restart`] is.
            if me.wanted() {
                let _ = me.running().await;
            }
        }
    }

    /// # Errors
    /// Why it is off: the gate's sentence, a first line that is no hello, its
    /// fifth exit in 10 minutes, or `stopped`.
    pub fn status(&self) -> Result<(), String> {
        self.gate();
        match &*lock(&self.0.state) {
            State::Off(why) => Err(why.clone()),
            _ => Ok(()),
        }
    }

    /// Its package directory, resolved ([`Spec::code`]).
    #[must_use]
    pub fn code(&self) -> &Path {
        &self.0.spec.code
    }

    /// The backend confining it, or the gate's sentence.
    #[must_use]
    pub fn sandbox(&self) -> String {
        match self.gate() {
            Ok(backend) => backend.name().into(),
            Err(why) => why.clone(),
        }
    }

    /// Turns it off (`stopped`), closes its stdin and waits up to 1 s for it
    /// to end itself, then kills it and waits up to 2 s for it to be gone;
    /// then waits out what ends with it ([`Self::on_stop`]). A
    /// start under way is not waited on: its lay runs out, and it starts
    /// nothing, its child, if one was spawned, killed.
    pub async fn stop(&self) {
        self.end().await;
        let stops = lock(&self.0.stops).clone();
        for ended in stops {
            ended().await;
        }
    }

    /// [`Self::stop`]'s own process.
    async fn end(&self) {
        let run = {
            let turn = lock(&self.0.turn);
            let run = {
                let mut state = lock(&self.0.state);
                let run = match std::mem::replace(&mut *state, State::Off("stopped".into())) {
                    State::Running(run) => {
                        run.end.ask();
                        Some(run)
                    }
                    State::Off(why) => {
                        *state = State::Off(why);
                        return;
                    }
                    State::Idle | State::Exited { .. } => None,
                };
                self.0.halts.send_modify(|n| *n += 1);
                run
            };
            self.told(&turn, &Life::Off("stopped".into()));
            run
        };
        let Some(run) = run else { return };
        let mut gone = run.gone.subscribe();
        let _ = run.stdin.send(Line::End);
        if tokio::time::timeout(Duration::from_secs(1), gone.wait_for(Option::is_some))
            .await
            .is_ok()
        {
            return;
        }
        run.end.kill();
        let _ = tokio::time::timeout(Duration::from_secs(2), gone.wait_for(Option::is_some)).await;
    }

    /// Why it is off, where it is.
    fn stopped(&self) -> Option<String> {
        match &*lock(&self.0.state) {
            State::Off(why) => Some(why.clone()),
            _ => None,
        }
    }

    /// Asked before it ever ran, so a refusal holds it off over an idle or
    /// stopped state, as one answered at [`Self::new`] would.
    fn gate(&self) -> &Gate {
        self.0.gated.get_or_init(|| {
            let gate = (self.0.gate)(self.0.spec.network());
            if let Err(why) = &gate {
                *lock(&self.0.state) = State::Off(why.clone());
            }
            gate
        })
    }

    fn exited(&self, status: &str) -> Refusal {
        Refusal::new(502, "plugin_exited", format!("{} {status}", self.0.spec.id))
    }

    fn answer(&self, mut msg: Value) -> Result<Value, Refusal> {
        if let Some(ok) = msg.get_mut("ok") {
            return Ok(ok.take());
        }
        let r = &msg["refusal"];
        let status = r["status"]
            .as_u64()
            .and_then(|s| u16::try_from(s).ok())
            .filter(|s| (400..600).contains(s));
        let error = r["error"]
            .as_str()
            .filter(|e| !e.is_empty() && e.bytes().all(|c| c.is_ascii_lowercase() || c == b'_'));
        if let (Some(status), Some(error), Some(reason)) = (status, error, r["reason"].as_str()) {
            if HOST_WORDS.contains(&error) {
                return Err(Refusal::new(
                    502,
                    "bad_answer",
                    format!(
                        "{} refused in `{error}`, a word only Taji says: {}",
                        self.0.spec.id,
                        clip(reason)
                    ),
                ));
            }
            let at = match r.get("at") {
                None => None,
                Some(said) => Some(at(said).ok_or_else(|| {
                    Refusal::new(
                        502,
                        "bad_answer",
                        format!(
                            "{} refused with an `at` that is no {{file, line, column}} from 1: {}",
                            self.0.spec.id,
                            clip(&said.to_string())
                        ),
                    )
                })?),
            };
            return Err(Refusal {
                at,
                ..Refusal::new(status, error, clip(reason))
            });
        }
        Err(Refusal::new(
            502,
            "bad_answer",
            format!(
                "{} answered neither `ok` nor a refusal: {}",
                self.0.spec.id,
                clip(&msg.to_string())
            ),
        ))
    }

    /// Starts it now, as its first call would: its environment laid, then
    /// run past its hello.
    ///
    /// # Errors
    /// Why it is off: the gate's sentence, a lay that failed, a first line
    /// that is no hello; or its exit, silent past [`HELLO_WAIT`] or not yet
    /// past its backoff.
    pub async fn start(&self) -> Result<(), String> {
        self.running().await.map(drop).map_err(|r| r.reason)
    }

    /// Its running process: started now when idle, or when its backoff is over.
    async fn running(&self) -> Result<Arc<Run>, Refusal> {
        if let State::Running(run) = &*lock(&self.0.state) {
            return Ok(run.clone());
        }
        let _starting = self.0.starting.lock().await;
        self.gate();
        let status = match &*lock(&self.0.state) {
            State::Running(run) => return Ok(run.clone()),
            State::Off(why) => return Err(off(why)),
            State::Exited { status } => Some(status.clone()),
            State::Idle => None,
        };
        if let Some(Held::Owed(until)) = self.0.slot.held() {
            let left = until.saturating_duration_since(Instant::now());
            return Err(self.exited(&format!(
                "{}; it restarts on a call after {} s",
                status.as_deref().unwrap_or("exited"),
                left.as_secs_f64().ceil()
            )));
        }
        match self.spawn().await {
            Ok(run) => Ok(run),
            Err(Unstarted {
                booked: Some(refused),
                ..
            }) => Err(*refused),
            Err(Unstarted {
                why,
                unlaid,
                changed,
                ..
            }) => {
                let why = format!("not started: {why}");
                {
                    let turn = lock(&self.0.turn);
                    {
                        let mut state = lock(&self.0.state);
                        // Stopped while it started: the stop's sentence stands.
                        if let State::Off(stopped) = &*state {
                            return Err(off(stopped));
                        }
                        *state = State::Off(why.clone());
                    }
                    self.0.slot.off(&why);
                    self.0.log.line(&why);
                    log::warn!("plugin {}: {why}", self.0.spec.id);
                    self.told(&turn, &Life::Off(why.clone()));
                }
                (self.0.teller).tell(Told::Unstarted {
                    why: why.clone(),
                    unlaid,
                });
                self.off_told(if changed {
                    Off::Changed(why.clone())
                } else {
                    Off::Unstarted(why.clone())
                });
                Err(off(&why))
            }
        }
    }

    async fn spawn(&self) -> Result<Arc<Run>, Unstarted> {
        let spec = &self.0.spec;
        let mut halts = self.0.halts.subscribe();
        *lock(&self.0.moves) = Some(Vec::new());
        let _starting = Starting(&self.0.moves);
        let backend = self.gate().clone()?;
        let (start, proxy, mut hello) = match &self.0.built {
            Some(built) => {
                let (start, said) = built(backend)?;
                (start, None, said)
            }
            None => {
                let (start, proxy) = self.laid(backend).await?;
                (start, proxy, serde_json::Map::new())
            }
        };
        if let Some(why) = self.stopped() {
            return Err(why.into());
        }
        let Running {
            stdin,
            stdout,
            mut exit,
            end,
            ..
        } = self.0.slot.start(start).map_err(|held| match held {
            NotStarted::Held(Held::Off(why)) | NotStarted::Spawn(why) => why,
            NotStarted::Held(Held::Owed(_)) => "a restart's delay is owed".into(),
        })?;
        let mut lines = pump_lines(stdout);
        let stdin = pump_stdin(stdin);
        let mut silent = false;
        let got = tokio::select! {
            got = tokio::time::timeout(HELLO_WAIT, lines.recv()) => match got {
                Ok(Some(Ok(line))) => line,
                Ok(Some(Err(why))) => why,
                Ok(None) => "nothing: its process exited or closed stdout".into(),
                Err(_) => {
                    silent = true;
                    format!("nothing in {}", seconds(HELLO_WAIT))
                }
            },
            _ = halts.changed() => {
                end.abandon();
                return Err("stopped".to_string().into());
            }
        };
        let word = self.0.hello;
        let said = serde_json::from_str::<Value>(&got).ok();
        let plugin = word == PROTOCOL;
        if said.is_none_or(|h| h["hello"] != word || (plugin && h["id"] != spec.id.as_str())) {
            let shape = if plugin {
                format!("{{\"hello\": \"{word}\", \"id\": \"{}\", …}}", spec.id)
            } else {
                format!("{{\"hello\": \"{word}\"}}")
            };
            let breach = end.breach();
            let why = breach.clone().unwrap_or_else(|| {
                format!(
                    "its first line must be {shape}; got {}; see {}",
                    clip(&got),
                    self.0.log.path.display()
                )
            });
            // A silent one may only be slow, as at a first start off a cold disk: it is tried again.
            if plugin && !silent {
                end.abandon();
                return Err(why.into());
            }
            end.kill();
            let exit = (&mut exit).await.ok();
            return Err(Unstarted {
                booked: Some(Box::new(self.unhelloed(exit.as_ref(), &why, breach))),
                ..why.into()
            });
        }
        let greeted = self.0.greets.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(greeter) = lock(&self.0.greeter).clone() {
            hello.extend(greeter());
        }
        hello.insert("hello".into(), word.into());
        hello.insert("taji".into(), taji_plugin::API.into());
        let _ = stdin.send(Line::Line(Value::Object(hello).to_string(), None));
        let run = Arc::new(Run {
            stdin,
            pending: Mutex::new(HashMap::new()),
            open: Mutex::new(HashMap::new()),
            end,
            gone: watch::Sender::new(None),
            asks: Mutex::new(JoinSet::new()),
            places: Arc::new(Semaphore::new(ASKS)),
            feeds: Feeds::default(),
            scans: Scans::default(),
            _proxy: proxy,
            greeted,
        });
        {
            let turn = lock(&self.0.turn);
            {
                let mut state = lock(&self.0.state);
                if let State::Off(why) = &*state {
                    // Stopped since its hello.
                    run.end.abandon();
                    return Err(why.clone().into());
                }
                // Running before `serve` can see an exit, so the exit it records is never overwritten.
                *state = State::Running(run.clone());
                for mv in lock(&self.0.moves).take().unwrap_or_default() {
                    self.moved(&run, &mv);
                }
            }
            tokio::spawn(self.clone().serve(run.clone(), lines, exit));
            self.told(&turn, &Life::Started);
        }
        self.0.teller.tell(Told::Started);
        Ok(run)
    }

    /// An armed child's start without its hello, or a plugin's silent past
    /// [`HELLO_WAIT`], `exit` its end: booked on its slot as [`Self::serve`]
    /// books an exit, uncounted where it was stopped meanwhile; the refusal
    /// its caller is answered.
    fn unhelloed(&self, exit: Option<&Exit>, why: &str, breach: Option<String>) -> Refusal {
        let status = format!("exited ({why})");
        self.0.log.line(&status);
        let turn = lock(&self.0.turn);
        let (life, counted) = {
            let mut state = lock(&self.0.state);
            if let State::Off(stopped) = &*state {
                if let Some(exit) = exit {
                    self.0.slot.book(exit, true);
                }
                return off(stopped);
            }
            let held = exit.and_then(|e| self.0.slot.book(e, false));
            self.settled(&mut state, held, &status)
        };
        self.told(&turn, &life);
        drop(turn);
        if counted {
            self.0.teller.tell(Told::Exited {
                status: status.clone(),
                breach,
            });
        }
        if let Life::Off(why) = &life {
            self.off_told(Off::Exits(why.clone()));
        }
        match life {
            Life::Off(why) => off(&why),
            _ => self.exited(&status),
        }
    }

    /// The state an exit booked `held` leaves, `status` as its log reads
    /// it: off at its fifth, restarting after the delay it owes, or idle
    /// where it was not counted; the life it tells, and whether it counted.
    fn settled(&self, state: &mut State, held: Option<Held>, status: &str) -> (Life, bool) {
        match held {
            Some(Held::Off(exits)) => {
                let until = if self.0.hello == ARMED {
                    "you resume it"
                } else {
                    "Taji restarts"
                };
                let why = format!("{} {status}, {exits}; off until {until}", self.0.spec.id);
                self.0.slot.off(&why);
                *state = State::Off(why.clone());
                (Life::Off(why), true)
            }
            Some(Held::Owed(until)) => {
                *state = State::Exited {
                    status: status.to_owned(),
                };
                tokio::spawn(self.clone().restart(until));
                (Life::Exited, true)
            }
            None => {
                *state = State::Idle;
                (Life::Exited, false)
            }
        }
    }

    /// A plugin's start: its proxy, its policy, its environment laid.
    async fn laid(&self, backend: Backend) -> Result<(Start, Option<Proxy>), Unstarted> {
        let spec = &self.0.spec;
        let proxy = proxied(spec, spec.relay.clone(), &self.0.log).await?;
        let mut policy = policy(spec, proxy.as_ref())?;
        // A flag, not an address: the relay is on the proxy's listener, which
        // only the backend's `HTTP_PROXY` names as the sandbox reaches it
        // (bubblewrap: `10.0.2.2`, its loopback being the sandbox's own).
        if spec.relay.is_some() {
            policy.env.push(("TAJI_RELAY".into(), "1".into()));
        }
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let log = &self.0.log;
        let unlaid = |fail: registry::Fail| match fail {
            registry::Fail::Gate(why) => Unstarted::from(why),
            fail => {
                let at = log.path.display();
                Unstarted {
                    why: format!("its environment was not laid: {fail}; see {at}"),
                    unlaid: Some(fail),
                    booked: None,
                    changed: false,
                }
            }
        };
        // A lay runs behind a proxy, whatever the plugin itself reaches.
        let networked = || (self.0.gate)(true);
        let runs = registry::Runs::new(log.clone(), spec.home.join("run"));
        if let Some(bun) = &spec.bun {
            backend.runs_bun()?;
            policy.read.extend(bun.reads());
            if let Some(lock) = &bun.lock {
                let env = npm::environment(lock, &spec.state, spec.resolve, networked, &runs)
                    .await
                    .map_err(unlaid)?;
                npm::link(&spec.code, &env)
                    .map_err(|e| format!("its node_modules link to {}: {e}", env.display()))?;
                policy.read.push(env);
            }
        }
        if let Some((rt, lock)) = &spec.python {
            policy.read.extend(rt.reads()?);
            if let Some(lock) = lock {
                let site =
                    python::environment(rt, lock, &spec.state, spec.resolve, networked, &runs)
                        .await
                        .map_err(unlaid)?;
                policy.env.push(("TAJI_SITE".into(), text(&site)));
                policy.read.push(site);
            }
        }
        let start = Start {
            argv: spec.argv.clone(),
            cwd: spec.code.clone(),
            confine: Confine::sandboxed(backend, policy),
            ceiling: spec.ceiling,
            low: false,
        };
        Ok((start, proxy))
    }

    /// Whether any [`Self::restart_while`] holds. Called holding none of its
    /// locks: a predicate may take its own lock, which a holder of it may
    /// hold while it reads this state.
    fn wanted(&self) -> bool {
        let wanted = lock(&self.0.restarts).clone();
        wanted.iter().any(|f| f())
    }

    /// `{id, ping: {}}` to `run`.
    fn ping(&self, run: &Run) -> Ping {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&run.pending).insert(id, tx);
        let _ = run.stdin.send(Line::Line(
            json!({ "id": id, "ping": {} }).to_string(),
            None,
        ));
        (
            id,
            Box::pin(tokio::time::timeout(self.0.spec.call_timeout, rx)),
        )
    }

    /// Reads its lines and pings it until it exits, then books the exit on
    /// its [`Slot`]: the backoff before the next start, or off at the fifth
    /// in 10 minutes; then answers every call in flight.
    async fn serve(
        self,
        run: Arc<Run>,
        mut lines: mpsc::Receiver<Result<String, String>>,
        mut exit: oneshot::Receiver<Exit>,
    ) {
        let (mut junk, mut drops) = (0, 0);
        let mut why = None;
        let mut pings = tokio::time::interval_at(Instant::now() + PING, PING);
        pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut ping: Option<Ping> = None;
        let mut held: Option<Wait> = None;
        let status = loop {
            tokio::select! {
                _ = pings.tick(), if why.is_none() && ping.is_none() => {
                    if self.wanted() {
                        ping = Some(self.ping(&run));
                    }
                }
                answer = async { ping.as_mut().map(|(_, a)| a.as_mut()).expect("a ping").await }, if ping.is_some() => {
                    let (id, _) = ping.take().expect("a ping");
                    if answer.is_err() && why.is_none() {
                        lock(&run.pending).remove(&id);
                        why = Some(format!("did not answer a ping in {}", seconds(self.0.spec.call_timeout)));
                        run.end.kill();
                    }
                }
                () = async { held.as_mut().expect("a wait").await }, if held.is_some() => held = None,
                line = lines.recv(), if held.is_none() || why.is_some() => match line {
                    // Killed: what it said after is drained, never taken.
                    Some(_) if why.is_some() => {}
                    Some(Err(over)) => {
                        why = Some(over);
                        run.end.kill();
                    }
                    Some(Ok(line)) => {
                        let (taken, wait) = self.take(&run, &line);
                        held = wait;
                        match taken {
                            Taken::Junk => {
                                junk += 1;
                                if junk == JUNK {
                                    why = Some(format!("sent {JUNK} lines in a row that are not JSON objects"));
                                    run.end.kill();
                                }
                            }
                            taken => {
                                junk = 0;
                                match taken {
                                    Taken::Asked => drops = 0,
                                    Taken::Dropped => drops += 1,
                                    Taken::Took | Taken::Junk => {}
                                }
                                if drops == DROPS + 1 {
                                    why = Some(format!("sent {drops} asks in a row past its {ASKS} unanswered or untaken"));
                                    run.end.kill();
                                }
                            }
                        }
                    }
                    None => {
                        if let Ok(status) =
                            tokio::time::timeout(Duration::from_secs(2), &mut exit).await
                        {
                            break status;
                        }
                        why.get_or_insert_with(|| "closed stdout".into());
                        run.end.kill();
                        break (&mut exit).await;
                    }
                },
                status = &mut exit => break status,
            }
        };
        let exit = status.ok();
        let said = exit
            .as_ref()
            .map_or_else(|| "its watcher stopped".into(), |e| e.status.said.clone());
        // A breach is why its kill came, whatever the run saw of it.
        let breach = run.end.breach();
        let status = format!("exited ({})", breach.clone().or(why).unwrap_or(said));
        self.0.log.line(&status);
        log::info!("plugin {}: {status}", self.0.spec.id);
        let turn = lock(&self.0.turn);
        let life = {
            // Before the calls in flight are answered, so a caller sees what follows.
            let mut state = lock(&self.0.state);
            // Else stopped or recycled while it ran: asked, booked under this
            // lock so an exit either is counted and restarts, or neither.
            let ours = matches!(&*state, State::Running(r) if Arc::ptr_eq(r, &run));
            let held = exit.as_ref().and_then(|e| self.0.slot.book(e, !ours));
            ours.then(|| self.settled(&mut state, held, &status))
        };
        if let Some((life, _)) = &life {
            self.told(&turn, life);
        }
        drop(turn);
        if let Some((_, true)) = life {
            self.0.teller.tell(Told::Exited {
                status: status.clone(),
                breach,
            });
        }
        if let Some((Life::Off(why), _)) = life {
            self.off_told(Off::Exits(why));
        }
        run.feeds.close();
        run.scans.close();
        let pending = {
            let mut pending = lock(&run.pending);
            run.gone.send_replace(Some(status));
            lock(&run.open).clear();
            std::mem::take(&mut *pending)
        };
        // Each dropped sender answers its call `plugin_exited`.
        drop(pending);
    }

    /// At `until`, the backoff's end, a start while any [`Self::restart_while`]
    /// holds and nothing started it since. Boxed: it starts the process whose
    /// `serve` spawns it.
    fn restart(self, until: Instant) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(async move {
            tokio::time::sleep_until(until).await;
            // Apart, as [`Self::wanted`] is called.
            let exited = matches!(&*lock(&self.0.state), State::Exited { .. });
            if !exited || !self.wanted() {
                return;
            }
            // Its refusal is the state `running` leaves and the life it tells.
            let _ = self.running().await;
        })
    }

    /// One line: an answer, an ask, or an unasked message. A line that is no
    /// JSON object is logged clipped and dropped.
    fn take(&self, run: &Arc<Run>, line: &str) -> (Taken, Option<Wait>) {
        let Ok(Value::Object(msg)) = serde_json::from_str::<Value>(line) else {
            self.0.log.line(&format!(
                "dropped a line that is not a JSON object: {}",
                clip(line)
            ));
            return (Taken::Junk, None);
        };
        if let Some(id) = msg.get("id").and_then(Value::as_u64) {
            // A late answer, after its timeout, finds nothing pending.
            let tx = {
                let mut pending = lock(&run.pending);
                // Settled as its answer is taken: a buy on the next line finds it closed.
                lock(&run.open).remove(&id);
                pending.remove(&id)
            };
            if let Some(tx) = tx {
                let _ = tx.send(Value::Object(msg));
            }
            return (Taken::Took, None);
        }
        if let Some(ask) = msg.get("ask").and_then(Value::as_u64) {
            return (self.ask(run, ask, msg), None);
        }
        let mut keys = msg.into_iter();
        match (keys.next(), keys.next()) {
            (Some((key, value)), None) if matches!(key.as_str(), "more" | "stop") => {
                if let Err(why) = run.scans.said(&key, &value) {
                    self.0.log.line(&format!("dropped `{key}`: {why}"));
                }
                (Taken::Took, None)
            }
            (Some((key, value)), None) => {
                // Held through the handlers: a run's line is heard before its
                // exit is told, or never, as a recycle or a stop drains the rest.
                let _turn = lock(&self.0.turn);
                if !matches!(&*lock(&self.0.state), State::Running(now) if Arc::ptr_eq(now, run)) {
                    return (Taken::Took, None);
                }
                let handlers = lock(&self.0.handlers).clone();
                let waits: Vec<Wait> = handlers.iter().filter_map(|h| h(&key, &value)).collect();
                let wait = (!waits.is_empty()).then(|| -> Wait {
                    Box::pin(async move {
                        for wait in waits {
                            wait.await;
                        }
                    })
                });
                (Taken::Took, wait)
            }
            _ => {
                self.0.log.line(&format!(
                    "dropped an unasked line that is not one key: {}",
                    clip(line)
                ));
                (Taken::Took, None)
            }
        }
    }

    /// Answers ask `ask` in one of `run`'s places: through the handler on a
    /// task of `run`'s, or at once when it is not one kind or there is no
    /// handler. With no place free it is dropped unanswered.
    fn ask(&self, run: &Arc<Run>, ask: u64, msg: serde_json::Map<String, Value>) -> Taken {
        let Ok(place) = run.places.clone().try_acquire_owned() else {
            self.0.log.line(&format!(
                "dropped ask {ask}: {ASKS} asks unanswered or untaken"
            ));
            return Taken::Dropped;
        };
        let stdin = run.stdin.clone();
        let mut kinds = msg.into_iter().filter(|(key, _)| key != "ask");
        let (kind, body) = match (kinds.next(), kinds.next()) {
            (Some(one), None) => one,
            (None, _) => {
                let _ = stdin.send(Line::Line(
                    answered(ask, Err(not_one_kind("none"))),
                    Some(place),
                ));
                return Taken::Asked;
            }
            (Some((a, _)), Some((b, _))) => {
                let named: Vec<String> = [a, b]
                    .into_iter()
                    .chain(kinds.map(|(key, _)| key))
                    .map(|key| format!("`{key}`"))
                    .collect();
                let refused = Err(not_one_kind(&named.join(", ")));
                let _ = stdin.send(Line::Line(answered(ask, refused), Some(place)));
                return Taken::Asked;
            }
        };
        if matches!(kind.as_str(), "stream" | "unsubscribe") {
            let open = lock(&self.0.streamer).clone();
            run.feeds
                .ask(ask, &kind, &body, open.as_ref(), &stdin, place);
            return Taken::Asked;
        }
        if matches!(kind.as_str(), "feed" | "bars") {
            let Some(open) = lock(&self.0.order_feeder).clone() else {
                let _ = stdin.send(Line::Line(
                    answered(ask, Err(unknown_ask(&kind))),
                    Some(place),
                ));
                return Taken::Asked;
            };
            let row = (self.0.hello != ARMED)
                .then(|| body["automation"].as_str().map(str::to_owned))
                .flatten();
            run.feeds
                .order(ask, (kind, row), body, &open, &stdin, place);
            return Taken::Asked;
        }
        if kind == "scan" {
            let scan = lock(&self.0.scanner).clone();
            run.scans.ask(ask, body, scan.as_ref(), &stdin, place);
            return Taken::Asked;
        }
        let (asked, told): (Answering, _) = if kind == "child" {
            let Some(childer) = lock(&self.0.childer).clone() else {
                let refused = Refusal::new(
                    403,
                    "child",
                    format!(
                        "{} declares no [process.children]: it may ask for no child",
                        self.0.spec.id
                    ),
                );
                let _ = stdin.send(Line::Line(answered(ask, Err(refused)), Some(place)));
                return Taken::Asked;
            };
            let back = Back {
                process: Arc::downgrade(&self.0),
                run: Arc::downgrade(run),
            };
            let (told, answered) = oneshot::channel();
            let asked = childer(back, body, answered);
            (
                Box::pin(async move { asked.await.map(Answer::Value) }),
                Some(told),
            )
        } else {
            let Some(asker) = lock(&self.0.asker).clone() else {
                let _ = stdin.send(Line::Line(
                    answered(ask, Err(unknown_ask(&kind))),
                    Some(place),
                ));
                return Taken::Asked;
            };
            (asker(kind, body), None)
        };
        let mut asks = lock(&run.asks);
        while asks.try_join_next().is_some() {}
        asks.spawn(async move {
            let _ = stdin.send(Line::Line(line(ask, asked.await), Some(place)));
            if let Some(told) = told {
                let _ = told.send(());
            }
        });
        Taken::Asked
    }
}

/// `400 unknown_ask` for an ask naming no kind, or more than one.
fn not_one_kind(named: &str) -> Refusal {
    Refusal::new(
        400,
        "unknown_ask",
        format!("an ask names one kind; this one names {named}"),
    )
}

/// `400 unknown_ask`: `taji-plugin/1` has no ask of `kind`.
#[must_use]
pub(crate) fn unknown_ask(kind: &str) -> Refusal {
    Refusal::new(
        400,
        "unknown_ask",
        format!("{PROTOCOL} has no `{kind}` ask"),
    )
}

/// A refusal's `at` held to the protocol: a non-empty `file`, `line` and
/// `column` from 1; `None` off it.
fn at(at: &Value) -> Option<At> {
    serde_json::from_value::<At>(at.clone())
        .ok()
        .filter(|at| !at.file.is_empty() && at.line >= 1 && at.column >= 1)
}

/// The line answering ask `ask`; one over [`MAX_LINE`] is `413 too_large` instead.
pub(crate) fn answered(ask: u64, answer: Result<Value, Refusal>) -> String {
    line(ask, answer.map(Answer::Value))
}

/// [`answered`] of an [`Answer`]: a written `ok` goes into the line as it is.
pub(crate) fn line(ask: u64, answer: Result<Answer, Refusal>) -> String {
    let refused = |r: Refusal| {
        json!({ "ask": ask, "refusal": { "status": r.status, "error": r.error, "reason": r.reason } })
            .to_string()
    };
    let line = match answer {
        Ok(Answer::Value(ok)) => json!({ "ask": ask, "ok": ok }).to_string(),
        Ok(Answer::Written(ok)) => {
            let mut line = format!("{{\"ask\":{ask},\"ok\":").into_bytes();
            line.extend_from_slice(&ok);
            line.push(b'}');
            String::from_utf8(line).unwrap_or_else(|_| refused(bad_answer()))
        }
        Err(r) => refused(r),
    };
    if line.len() <= MAX_LINE {
        return line;
    }
    refused(too_large())
}

/// `500 bad_answer`: a written answer that is no UTF-8.
fn bad_answer() -> Refusal {
    Refusal::new(500, "bad_answer", "the answer is no UTF-8 text")
}

/// Whether an answer `ok`, grown by `more` bytes, fits one line under any ask number.
pub(crate) fn fits(ok: &Value, more: usize) -> bool {
    json!({ "ask": u64::MAX, "ok": ok }).to_string().len() + more <= MAX_LINE
}

/// Whether an `ok` written `len` bytes long fits one line under any ask number.
pub(crate) fn fits_written(len: usize) -> bool {
    json!({ "ask": u64::MAX, "ok": null }).to_string().len() - "null".len() + len <= MAX_LINE
}

/// `413 too_large`: an answer over [`MAX_LINE`] as one line.
pub(crate) fn too_large() -> Refusal {
    Refusal::new(
        413,
        "too_large",
        format!(
            "the answer is over {} MiB as one line: narrow the ask or page it with `limit`",
            MAX_LINE >> 20
        ),
    )
}

/// Its stdout as lines, read on a thread; a line over [`MAX_LINE`] is the
/// last, an `Err` naming it. Bounded: a process writing faster than its lines
/// are taken blocks on its own pipe.
fn pump_lines(stdout: Box<dyn Read + Send>) -> mpsc::Receiver<Result<String, String>> {
    let (tx, rx) = mpsc::channel(PUMPED);
    std::thread::spawn(move || {
        let mut from = BufReader::new(stdout);
        let cap = u64::try_from(MAX_LINE).unwrap_or(u64::MAX) + 1;
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match (&mut from).take(cap).read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => return,
                Ok(_) if buf.last() != Some(&b'\n') && buf.len() > MAX_LINE => {
                    let _ =
                        tx.blocking_send(Err(format!("sent a line over {} MiB", MAX_LINE >> 20)));
                    return;
                }
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf);
                    if tx
                        .blocking_send(Ok(line.trim_end_matches(['\n', '\r']).to_string()))
                        .is_err()
                    {
                        return;
                    }
                }
            }
        }
    });
    rx
}

/// A thread writing each line sent whole, freeing the place it holds before
/// its newline: a process that asks again on reading the answer finds the
/// place free. [`Line::End`], or dropping the sender, closes its stdin.
fn pump_stdin(mut stdin: Box<dyn Write + Send>) -> mpsc::UnboundedSender<Line> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Line>();
    std::thread::spawn(move || {
        while let Some(Line::Line(line, place)) = rx.blocking_recv() {
            let written = stdin.write_all(line.as_bytes());
            drop(place);
            if written
                .and_then(|()| stdin.write_all(b"\n"))
                .and_then(|()| stdin.flush())
                .is_err()
            {
                return;
            }
        }
    });
    tx
}

/// A worker's process: its calls, and its `data` its writable directory.
impl Worker for Process {
    fn send(
        &self,
        kind: &'static str,
        body: Value,
    ) -> BoxFuture<'_, Result<Value, (u16, String, String)>> {
        Box::pin(async move {
            self.call(kind, body)
                .await
                .map_err(|r| (r.status, r.error, r.reason))
        })
    }

    fn data(&self) -> PathBuf {
        self.0.spec.home.join("data")
    }
}

/// `dir` made by [`private_dir`], its parent resolved: seatbelt matches real
/// paths, never a link to one. `dir` itself is never followed: a plugin
/// writing it can swap it for a link, and the path returned grants what
/// lies there, never where a link put there later leads.
///
/// # Errors
/// Why it could not be made or resolved, or that it is a link, naming it.
pub(crate) fn made(dir: &Path) -> Result<PathBuf, String> {
    let made = || {
        private_dir(dir)?;
        if std::fs::symlink_metadata(dir)?.is_symlink() {
            return Err(std::io::Error::other("is a link"));
        }
        match (dir.parent(), dir.file_name()) {
            (Some(parent), Some(name)) => Ok(real(parent)?.join(name)),
            _ => real(dir),
        }
    };
    made().map_err(|e| format!("{}: {e}", dir.display()))
}

/// The proxy `spec`'s program starts behind, with `relay` on it, where it
/// reaches any host or has a relay; its refusals are lines of `log`.
///
/// # Errors
/// Its hosts refused ([`Hosts::installed`], [`Hosts::parse`]), or its listener not bound.
pub(crate) async fn proxied(
    spec: &Spec,
    relay: Option<Arc<Relay>>,
    log: &Arc<Log>,
) -> Result<Option<Proxy>, String> {
    if spec.hosts.is_empty() && relay.is_none() {
        return Ok(None);
    }
    let hosts = if spec.installed {
        Hosts::installed(&spec.hosts)?
    } else {
        Hosts::parse(&spec.hosts)?
    };
    let listened = proxy::listen(spec.id.as_str().into(), hosts, relay, log.clone()).await;
    listened.map(Some).map_err(|e| format!("its proxy: {e}"))
}

/// The policy a program of `spec`'s plugin runs under behind `proxy`: it
/// reads its code and [`Spec::read`] and writes `<home>/data`, its `HOME`,
/// and `<home>/tmp`, its `TMPDIR`, each made; its environment names its
/// plugin and holds [`Spec::env`] and, in a debug kernel, `TAJI_CLOCK`.
///
/// # Errors
/// A directory not made ([`made`]).
pub(crate) fn policy(spec: &Spec, proxy: Option<&Proxy>) -> Result<Policy, String> {
    let (data, tmp) = (
        made(&spec.home.join("data"))?,
        made(&spec.home.join("tmp"))?,
    );
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let mut policy = Policy {
        read: std::iter::once(spec.code.clone())
            .chain(spec.read.iter().cloned())
            .collect(),
        env: [
            ("HOME".into(), text(&data)),
            ("TMPDIR".into(), text(&tmp)),
            ("TAJI_PLUGIN".into(), spec.id.clone()),
        ]
        .into_iter()
        .chain(spec.env.iter().cloned())
        .collect(),
        write: vec![data, tmp],
        proxy: proxy.map(|p| p.addr),
    };
    // The pin a debug kernel runs on, for a plugin that reads
    // `taji_plugin::clock`; a `@ready` one starts here at the latest, so the
    // plugin is given its anchor.
    if let Some(pin) = taji_plugin::clock::start() {
        policy.env.push(("TAJI_CLOCK".into(), pin));
    }
    Ok(policy)
}

/// `dir` and its parents, private to the user where the OS says so.
pub(crate) fn private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)
}

/// Scratch directories this process made, so two at once never share one.
static SCRATCHES: AtomicU64 = AtomicU64::new(0);

/// A directory of the kernel's own beside another, removed when dropped.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    /// A new `<prefix>-<pid>-<n>` beside `dir`, made by [`private_dir`].
    ///
    /// # Errors
    /// Why it could not be made, naming it.
    pub(crate) fn beside(dir: &Path, prefix: &str) -> Result<Self, String> {
        let n = SCRATCHES.fetch_add(1, Ordering::Relaxed);
        let parent = dir.parent().unwrap_or(dir);
        let at = parent.join(format!("{prefix}-{}-{n}", std::process::id()));
        // One left by a process that held this pid before.
        let _ = std::fs::remove_dir_all(&at);
        private_dir(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        Ok(Self(at))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `path` with every link resolved. On Windows without the verbatim prefix
/// `canonicalize` gives it, under which a `..` is a name and not the parent.
pub(crate) fn real(path: &Path) -> std::io::Result<PathBuf> {
    let real = path.canonicalize()?;
    #[cfg(windows)]
    let real = real
        .to_str()
        .map_or_else(|| real.clone(), |p| plain(p).into());
    Ok(real)
}

/// A verbatim path as the one it names: `\\?\C:\x` is `C:\x`, `\\?\UNC\s\h`
/// is `\\s\h`, any other as given.
#[cfg(any(windows, test))]
fn plain(path: &str) -> String {
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        rest.into()
    } else {
        path.into()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::Arc;

    use tokio::sync::Semaphore;

    use super::{ASKS, Bun, Line, Scratch, plain, pump_stdin};

    /// A stdin that, at each newline, reports the places free.
    struct Stdin(Arc<Semaphore>, std::sync::mpsc::Sender<usize>);

    impl Write for Stdin {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if buf.contains(&b'\n') {
                let _ = self.1.send(self.0.available_permits());
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_scratch_is_private_beside_its_directory_and_removed_when_dropped() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("check");
        let scratch = Scratch::beside(&dir, "lint").unwrap();
        let at = scratch.path().to_path_buf();
        assert_eq!(at.parent(), Some(root.path()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&at).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        drop(scratch);
        assert!(!at.exists());
    }

    #[test]
    fn an_answers_place_is_free_before_its_line_ends() {
        let places = Arc::new(Semaphore::new(ASKS));
        let (tx, free) = std::sync::mpsc::channel();
        let stdin = pump_stdin(Box::new(Stdin(places.clone(), tx)));
        let place = places.clone().try_acquire_owned().unwrap();
        stdin
            .send(Line::Line("{\"ask\":1,\"ok\":null}".into(), Some(place)))
            .ok();
        assert_eq!(free.recv().unwrap(), ASKS);
    }

    #[test]
    fn a_verbatim_path_loses_its_prefix() {
        assert_eq!(plain(r"\\?\C:\x\y"), r"C:\x\y");
        assert_eq!(plain(r"\\?\UNC\server\share\x"), r"\\server\share\x");
        assert_eq!(plain(r"C:\x"), r"C:\x");
        assert_eq!(plain(r"\\?\Volume{0}\x"), r"\\?\Volume{0}\x");
        assert_eq!(plain("/x/y"), "/x/y");
    }

    fn bun(exe: &str, program: &str) -> Bun {
        Bun {
            exe: exe.into(),
            program: program.into(),
            flags: Vec::new(),
            lock: None,
        }
    }

    #[test]
    fn a_process_on_bun_reads_the_packages_bin_alone_or_the_binary_and_its_program() {
        for (case, exe, program, reads) in [
            (
                "bundled in the package's bin",
                "/opt/taji/bin/bun",
                "/opt/taji/bin/taji-process.js",
                &["/opt/taji/bin"][..],
            ),
            (
                "bundled outside a bin",
                "/repo/target/debug/bun",
                "/repo/target/debug/taji-process.js",
                &[
                    "/repo/target/debug/bun",
                    "/repo/target/debug/taji-process.js",
                ],
            ),
            (
                "bundled in a bin that holds no Bun of its own",
                "/home/me/.bun/bin/bun",
                "/opt/taji/bin/taji-process.js",
                &["/home/me/.bun/bin/bun", "/opt/taji/bin/taji-process.js"],
            ),
            (
                "the unbundled boot, by its directory",
                "/home/me/.bun/bin/bun",
                "/repo/packages/taji-ts/boot.ts",
                &["/home/me/.bun/bin/bun", "/repo/packages/taji-ts"],
            ),
        ] {
            let reads: Vec<PathBuf> = reads.iter().map(PathBuf::from).collect();
            assert_eq!(bun(exe, program).reads(), reads, "{case}");
        }
    }
}
