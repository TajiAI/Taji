//! The process runner. A [`Process`] starts at its first call (concurrent
//! first calls share one start) under the gate's backend, with its stdio as
//! the protocol: its first line must be `{"hello": "taji-plugin/1", "id"}`,
//! answered `{"hello", "taji": API}` and what [`Process::greet`] adds; then each call is `{id, <kind>: body}`,
//! answered `{id, ok}` or `{id, refusal}`, and any line without an `id` is an
//! unasked message handed to [`Process::on_message`] by its one key, but an
//! ask, `{ask: n, <kind>: body}`, which [`Process::on_ask`]'s handler answers
//! `{ask: n, ok}` or `{ask: n, refusal}` while the run lasts, but a `stream`
//! or `unsubscribe`, a feed of the run's (`feed`). An ask holds
//! one of [`ASKS`] places until its answer is written to the process's
//! stdin, so what it never reads stays bounded; an ask with no place free
//! is dropped unanswered, and the ninth so dropped in a row is an exit.
//! The two directions share no lock: a call waiting on the process never
//! holds up an ask, nor an ask a call.
//!
//! Supervision: a call unanswered in its `call_timeout` answers `504 timeout`
//! and the process keeps running; an exit answers every call in flight
//! `502 plugin_exited` and restarts at the next call after 1, 2, 4, then 8 s,
//! or at that backoff's end while a [`Process::restart_while`] holds;
//! the fifth exit in 10 minutes, or a start without its hello, turns it off
//! until the next boot. [`Process::recycle`] ends a run without counting it. Ten lines in a row that are not JSON objects, or one
//! over `taji_plugin::MAX_LINE`, count as an exit, as does a `{id, ping}`,
//! sent every [`PING`] while a [`Process::restart_while`] holds, unanswered
//! in `call_timeout`: any answer, a refusal included, proves its stdin loop
//! alive, never its vendor. `<home>` holds `data` (its `HOME`), `tmp`, `log` (its stderr and
//! these lines, rotated at 10 MiB) and, while it runs, `pid` (pid and start
//! time), which [`reap`] reads at boot. A process with `hosts` or a `relay`
//! starts behind its own proxy (`proxy`), opened before the spawn and closed
//! at its exit, the relay's routes on it (`TAJI_RELAY` set); each refusal is a
//! line in its `log`. A Python process reads its
//! runtime and, with a lock, that lock's environment (`python`), laid before
//! its first start; a lay that fails is a start that fails. A `Process` is a
//! worker's `taji_python::Run`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};
use taji_plugin::vendor::python::{BoxFuture, Run as Worker};
use taji_plugin::{MAX_LINE, Refusal};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior, Timeout};

use crate::feed::{Fed, Feeds, Open};
use crate::proxy::{self, Hosts, Proxy};
use crate::python::{self, Runtime};
use crate::relay::Relay;
use crate::sandbox::{self, Gate, Policy, Proc};

const PROTOCOL: &str = "taji-plugin/1";
const HELLO_WAIT: Duration = Duration::from_secs(30);
const BACKOFF: Duration = Duration::from_secs(1);
const EXITS: usize = 5;
const WINDOW: Duration = Duration::from_secs(600);
const JUNK: usize = 10;
const LOG_CAP: u64 = 10 * 1024 * 1024;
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

/// What its stdin pump is handed: a line, with the place of the ask it
/// answers, freed once written; or the end, which closes its stdin.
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

/// What starting a process takes.
#[derive(Debug, Clone)]
pub struct Spec {
    pub id: String,
    /// `argv[0]` resolved inside `code`.
    pub argv: Vec<String>,
    /// Its directory, resolved: read-only to it, and its working directory.
    pub code: PathBuf,
    /// `<state dir>/plugins/<id>/`.
    pub home: PathBuf,
    pub call_timeout: Duration,
    /// Its `[grants] net.hosts`: none, no network; else its own proxy (`proxy`).
    pub hosts: Vec<String>,
    /// Installed, not under `TAJI_PLUGINS`: its hosts are held to
    /// [`Hosts::installed`].
    pub installed: bool,
    /// What its `[sign_in]` lets the relay on its proxy send.
    pub relay: Option<Arc<Relay>>,
    /// Paths it reads beside `code`.
    pub read: Vec<PathBuf>,
    /// Its environment beside the host's own.
    pub env: Vec<(String, String)>,
    /// The Python it runs on, and its lock, a file.
    pub python: Option<(Runtime, Option<PathBuf>)>,
}

/// One process plugin's process, started at its first call.
#[derive(Clone)]
pub struct Process(Arc<Inner>);

type Handler = Arc<dyn Fn(&str, &Value) + Send + Sync>;
type Asker = Arc<dyn Fn(String, Value) -> Asked + Send + Sync>;
type Greeter = Arc<dyn Fn() -> serde_json::Map<String, Value> + Send + Sync>;

struct Inner {
    spec: Spec,
    gate: Arc<dyn Fn() -> Gate + Send + Sync>,
    /// The gate's answer, asked at its first need.
    gated: OnceLock<Gate>,
    log: Arc<Log>,
    state: Mutex<State>,
    starting: tokio::sync::Mutex<()>,
    exits: Mutex<Vec<Instant>>,
    next: AtomicU64,
    /// Hellos answered, the last run's its number.
    greets: AtomicU64,
    handlers: Mutex<Vec<Handler>>,
    lives: Mutex<Vec<OnLife>>,
    restarts: Mutex<Vec<Restart>>,
    asker: Mutex<Option<Asker>>,
    streamer: Mutex<Option<Open>>,
    greeter: Mutex<Option<Greeter>>,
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
type Restart = Arc<dyn Fn() -> bool + Send + Sync>;

enum State {
    Idle,
    Running(Arc<Run>),
    Exited { status: String, until: Instant },
    Off(String),
}

/// A process past its hello. Dropping the last handle kills it.
struct Run {
    stdin: mpsc::UnboundedSender<Line>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Value>>>,
    kill: std::sync::mpsc::Sender<()>,
    /// How it exited, once it has.
    gone: watch::Sender<Option<String>>,
    /// Its asks in flight, aborted with it.
    asks: Mutex<JoinSet<()>>,
    /// Its [`ASKS`] places.
    places: Arc<Semaphore>,
    /// Its feeds, dropped at its exit.
    feeds: Feeds,
    /// Its way out, closed with it.
    _proxy: Option<Proxy>,
    /// Its hello's number: counted before the greeter is read, so a recycle
    /// asked after a change ends every run that may hold what changed.
    greeted: u64,
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn clip(line: &str) -> String {
    line.chars().take(200).collect()
}

/// `30 s`, or a test's `300 ms`.
fn seconds(d: Duration) -> String {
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
        Self::gated(spec, Arc::new(move || gate.clone()))
    }

    /// Spawns nothing and asks nothing: the gate is asked once, at its first
    /// need (a start, [`Self::status`] or [`Self::sandbox`]). A gate `Err`
    /// holds it off with that sentence.
    #[must_use]
    pub fn gated(spec: Spec, gate: Arc<dyn Fn() -> Gate + Send + Sync>) -> Self {
        Self(Arc::new(Inner {
            log: Arc::new(Log::new(spec.home.join("log"))),
            spec,
            gate,
            gated: OnceLock::new(),
            state: Mutex::new(State::Idle),
            lives: Mutex::new(Vec::new()),
            restarts: Mutex::new(Vec::new()),
            starting: tokio::sync::Mutex::new(()),
            exits: Mutex::new(Vec::new()),
            next: AtomicU64::new(1),
            greets: AtomicU64::new(0),
            handlers: Mutex::new(Vec::new()),
            asker: Mutex::new(None),
            streamer: Mutex::new(None),
            greeter: Mutex::new(None),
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
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = lock(&run.pending);
            if let Some(gone) = run.gone.borrow().as_deref() {
                return Err(self.exited(gone));
            }
            pending.insert(id, tx);
        }
        let _ = run.stdin.send(Line::Line(
            json!({ "id": id, kind: body }).to_string(),
            None,
        ));
        match tokio::time::timeout(self.0.spec.call_timeout, rx).await {
            Ok(Ok(msg)) => self.answer(msg),
            Ok(Err(_)) => Err(self.exited(run.gone.borrow().as_deref().unwrap_or("exited"))),
            Err(_) => {
                lock(&run.pending).remove(&id);
                Err(Refusal::new(
                    504,
                    "timeout",
                    format!(
                        "{} did not answer in {}",
                        self.0.spec.id,
                        seconds(self.0.spec.call_timeout)
                    ),
                ))
            }
        }
    }

    /// `f(key, value)` for each unasked line, `{"set": …}` as `("set", …)`.
    pub fn on_message(&self, f: impl Fn(&str, &Value) + Send + Sync + 'static) {
        lock(&self.0.handlers).push(Arc::new(f));
    }

    /// `f` on every hello, every exit and the turn off, from the runner's task.
    pub fn on_life(&self, f: impl Fn(&Life) + Send + Sync + 'static) {
        lock(&self.0.lives).push(Arc::new(f));
    }

    /// While any `f()` holds, a run is pinged every [`PING`], and after an
    /// exit that leaves it restartable it starts again at the backoff's end.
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

    fn told(&self, life: &Life) {
        let lives = lock(&self.0.lives).clone();
        for f in lives {
            f(life);
        }
    }

    /// `f(kind, body)` answers each `{ask, <kind>: body}` line but a feed's; one handler, set once.
    pub fn on_ask(&self, f: impl Fn(String, Value) -> Asked + Send + Sync + 'static) {
        *lock(&self.0.asker) = Some(Arc::new(f));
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

    /// `f()`'s keys merged into each hello answer; one greeter, set once.
    pub fn greet(&self, f: impl Fn() -> serde_json::Map<String, Value> + Send + Sync + 'static) {
        *lock(&self.0.greeter) = Some(Arc::new(f));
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
                let mut state = lock(&me.0.state);
                let State::Running(run) = &*state else { return };
                if run.greeted > asked {
                    return;
                }
                let run = run.clone();
                *state = State::Idle;
                run
            };
            me.told(&Life::Exited);
            let mut gone = run.gone.subscribe();
            let _ = run.kill.send(());
            let _ =
                tokio::time::timeout(Duration::from_secs(2), gone.wait_for(Option::is_some)).await;
            // Apart from the locks, as [`Self::restart`] is.
            if me.wanted() {
                let _ = me.running().await;
            }
        }
    }

    /// # Errors
    /// Why it is off: the gate's sentence, a start without its hello, its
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
    /// to end itself, then kills it and waits up to 2 s for it to be gone.
    pub async fn stop(&self) {
        let run = {
            let _starting = self.0.starting.lock().await;
            let mut state = lock(&self.0.state);
            match std::mem::replace(&mut *state, State::Off("stopped".into())) {
                State::Running(run) => Some(run),
                State::Off(why) => {
                    *state = State::Off(why);
                    return;
                }
                State::Idle | State::Exited { .. } => None,
            }
        };
        self.told(&Life::Off("stopped".into()));
        let Some(run) = run else { return };
        let mut gone = run.gone.subscribe();
        let _ = run.stdin.send(Line::End);
        if tokio::time::timeout(Duration::from_secs(1), gone.wait_for(Option::is_some))
            .await
            .is_ok()
        {
            return;
        }
        let _ = run.kill.send(());
        let _ = tokio::time::timeout(Duration::from_secs(2), gone.wait_for(Option::is_some)).await;
    }

    /// Asked before it ever ran, so a refusal holds it off over an idle or
    /// stopped state, as one answered at [`Self::new`] would.
    fn gate(&self) -> &Gate {
        self.0.gated.get_or_init(|| {
            let gate = (self.0.gate)();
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
            return Err(Refusal::new(status, error, clip(reason)));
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

    /// Starts it now, as its first call would: its Python environment laid,
    /// then run past its hello.
    ///
    /// # Errors
    /// Why it is off: the gate's sentence, a lay that failed, no hello.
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
        match &*lock(&self.0.state) {
            State::Running(run) => return Ok(run.clone()),
            State::Off(why) => return Err(off(why)),
            State::Exited { status, until } => {
                let left = until.saturating_duration_since(Instant::now());
                if !left.is_zero() {
                    return Err(self.exited(&format!(
                        "{status}; it restarts on a call after {} s",
                        left.as_secs_f64().ceil()
                    )));
                }
            }
            State::Idle => {}
        }
        match self.spawn().await {
            Ok(run) => Ok(run),
            Err(why) => {
                let why = format!("not started: {why}");
                self.0.log.line(&why);
                log::warn!("plugin {}: {why}", self.0.spec.id);
                *lock(&self.0.state) = State::Off(why.clone());
                self.told(&Life::Off(why.clone()));
                Err(off(&why))
            }
        }
    }

    async fn spawn(&self) -> Result<Arc<Run>, String> {
        let spec = &self.0.spec;
        let backend = self.gate().clone()?;
        // Resolved: seatbelt matches real paths, never a link to one.
        let made = |dir: PathBuf| {
            private_dir(&dir)
                .and_then(|()| real(&dir))
                .map_err(|e| format!("{}: {e}", dir.display()))
        };
        let (data, tmp) = (made(spec.home.join("data"))?, made(spec.home.join("tmp"))?);
        let proxy = if spec.hosts.is_empty() && spec.relay.is_none() {
            None
        } else {
            let hosts = if spec.installed {
                Hosts::installed(&spec.hosts)?
            } else {
                Hosts::parse(&spec.hosts)?
            };
            let (id, log) = (spec.id.as_str().into(), self.0.log.clone());
            let listened = proxy::listen(id, hosts, spec.relay.clone(), log).await;
            Some(listened.map_err(|e| format!("its proxy: {e}"))?)
        };
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let mut policy = Policy {
            read: std::iter::once(spec.code.clone())
                .chain(spec.read.iter().cloned())
                .collect(),
            write: vec![data.clone(), tmp.clone()],
            env: [
                ("HOME".into(), text(&data)),
                ("TMPDIR".into(), text(&tmp)),
                ("TAJI_PLUGIN".into(), spec.id.clone()),
            ]
            .into_iter()
            .chain(spec.env.iter().cloned())
            .collect(),
            proxy: proxy.as_ref().map(|p| p.addr),
        };
        // A flag, not an address: the relay is on the proxy's listener, which
        // only the backend's `HTTP_PROXY` names as the sandbox reaches it
        // (bubblewrap: `10.0.2.2`, its loopback being the sandbox's own).
        if spec.relay.is_some() {
            policy.env.push(("TAJI_RELAY".into(), "1".into()));
        }
        if let Some((rt, lock)) = &spec.python {
            policy.read.extend(rt.reads()?);
            if let Some(lock) = lock {
                // `home` is `<state dir>/plugins/<id>`.
                let state_dir = spec
                    .home
                    .parent()
                    .and_then(Path::parent)
                    .unwrap_or(&spec.home);
                let site = python::environment(rt, lock, state_dir, backend, &self.0.log).await?;
                policy.env.push(("TAJI_SITE".into(), text(&site)));
                policy.read.push(site);
            }
        }
        let child = sandbox::spawn(backend, &spec.argv, &spec.code, &policy)?;
        self.0.log.line(&format!("started pid {}", child.pid));
        let pid = PidFile::write(spec.home.join("pid"), child.pid);
        pump_log(child.stderr, self.0.log.clone());
        let mut lines = pump_lines(child.stdout);
        let stdin = pump_stdin(child.stdin);
        let (kill, exit) = watch_exit(child.proc);
        let got = match tokio::time::timeout(HELLO_WAIT, lines.recv()).await {
            Ok(Some(Ok(line))) => line,
            Ok(Some(Err(why))) => why,
            Ok(None) => "nothing: its process exited or closed stdout".into(),
            Err(_) => format!("nothing in {}", seconds(HELLO_WAIT)),
        };
        let hello = serde_json::from_str::<Value>(&got).ok();
        if hello.is_none_or(|h| h["hello"] != PROTOCOL || h["id"] != spec.id.as_str()) {
            // Dropping `kill` kills it.
            if let Some(pid) = &pid {
                pid.release();
            }
            return Err(format!(
                "its first line must be {{\"hello\": \"{PROTOCOL}\", \"id\": \"{}\", …}}; got {}; see {}",
                spec.id,
                clip(&got),
                self.0.log.path.display()
            ));
        }
        let greeted = self.0.greets.fetch_add(1, Ordering::SeqCst) + 1;
        let mut hello = lock(&self.0.greeter)
            .clone()
            .map(|f| f())
            .unwrap_or_default();
        hello.insert("hello".into(), PROTOCOL.into());
        hello.insert("taji".into(), taji_plugin::API.into());
        let _ = stdin.send(Line::Line(Value::Object(hello).to_string(), None));
        let run = Arc::new(Run {
            stdin,
            pending: Mutex::new(HashMap::new()),
            kill,
            gone: watch::Sender::new(None),
            asks: Mutex::new(JoinSet::new()),
            places: Arc::new(Semaphore::new(ASKS)),
            feeds: Feeds::default(),
            _proxy: proxy,
            greeted,
        });
        // Running before `serve` can see an exit, so the exit it records is never overwritten.
        *lock(&self.0.state) = State::Running(run.clone());
        tokio::spawn(self.clone().serve(run.clone(), lines, exit, pid));
        self.told(&Life::Started);
        Ok(run)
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

    /// Reads its lines and pings it until it exits, then records the exit:
    /// the backoff before the next start, or off at the fifth in [`WINDOW`];
    /// then answers every call in flight.
    async fn serve(
        self,
        run: Arc<Run>,
        mut lines: mpsc::Receiver<Result<String, String>>,
        mut exit: oneshot::Receiver<String>,
        pid: Option<PidFile>,
    ) {
        let (mut junk, mut drops) = (0, 0);
        let mut why = None;
        let mut pings = tokio::time::interval_at(Instant::now() + PING, PING);
        pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut ping: Option<Ping> = None;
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
                        let _ = run.kill.send(());
                    }
                }
                line = lines.recv() => match line {
                    // Killed: what it said after is drained, never taken.
                    Some(_) if why.is_some() => {}
                    Some(Err(over)) => {
                        why = Some(over);
                        let _ = run.kill.send(());
                    }
                    Some(Ok(line)) => match self.take(&run, &line) {
                        Taken::Junk => {
                            junk += 1;
                            if junk == JUNK {
                                why = Some(format!("sent {JUNK} lines in a row that are not JSON objects"));
                                let _ = run.kill.send(());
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
                                let _ = run.kill.send(());
                            }
                        }
                    },
                    None => {
                        if let Ok(status) =
                            tokio::time::timeout(Duration::from_secs(2), &mut exit).await
                        {
                            break status;
                        }
                        why.get_or_insert_with(|| "closed stdout".into());
                        let _ = run.kill.send(());
                        break (&mut exit).await;
                    }
                },
                status = &mut exit => break status,
            }
        };
        let said = status.unwrap_or_else(|_| "its watcher stopped".into());
        let status = format!("exited ({})", why.unwrap_or(said));
        self.0.log.line(&status);
        log::info!("plugin {}: {status}", self.0.spec.id);
        if let Some(pid) = &pid {
            pid.release();
        }
        let now = Instant::now();
        let life = {
            // Before the calls in flight are answered, so a caller sees what follows.
            let mut state = lock(&self.0.state);
            // Else stopped or recycled while it ran, which counts nothing.
            matches!(&*state, State::Running(r) if Arc::ptr_eq(r, &run)).then(|| {
                let n = {
                    let mut exits = lock(&self.0.exits);
                    exits.retain(|t| now.duration_since(*t) < WINDOW);
                    exits.push(now);
                    exits.len()
                };
                if n >= EXITS {
                    let why = format!(
                        "{} {status}, its {n}th exit in 10 minutes; off until Taji restarts",
                        self.0.spec.id
                    );
                    *state = State::Off(why.clone());
                    Life::Off(why)
                } else {
                    let doubled = 2u32.pow(u32::try_from(n - 1).unwrap_or(0));
                    let until = now + BACKOFF * doubled;
                    *state = State::Exited {
                        status: status.clone(),
                        until,
                    };
                    tokio::spawn(self.clone().restart(until));
                    Life::Exited
                }
            })
        };
        if let Some(life) = life {
            self.told(&life);
        }
        run.feeds.close();
        let pending = {
            let mut pending = lock(&run.pending);
            run.gone.send_replace(Some(status));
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
    fn take(&self, run: &Run, line: &str) -> Taken {
        let Ok(Value::Object(msg)) = serde_json::from_str::<Value>(line) else {
            self.0.log.line(&format!(
                "dropped a line that is not a JSON object: {}",
                clip(line)
            ));
            return Taken::Junk;
        };
        if let Some(id) = msg.get("id").and_then(Value::as_u64) {
            // A late answer, after its timeout, finds nothing pending.
            if let Some(tx) = lock(&run.pending).remove(&id) {
                let _ = tx.send(Value::Object(msg));
            }
            return Taken::Took;
        }
        if let Some(ask) = msg.get("ask").and_then(Value::as_u64) {
            return self.ask(run, ask, msg);
        }
        let mut keys = msg.into_iter();
        match (keys.next(), keys.next()) {
            (Some((key, value)), None) => {
                let handlers = lock(&self.0.handlers).clone();
                for handler in handlers {
                    handler(&key, &value);
                }
            }
            _ => self.0.log.line(&format!(
                "dropped an unasked line that is not one key: {}",
                clip(line)
            )),
        }
        Taken::Took
    }

    /// Answers ask `ask` in one of `run`'s places: through the handler on a
    /// task of `run`'s, or at once when it is not one kind or there is no
    /// handler. With no place free it is dropped unanswered.
    fn ask(&self, run: &Run, ask: u64, msg: serde_json::Map<String, Value>) -> Taken {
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
        let Some(asker) = lock(&self.0.asker).clone() else {
            let _ = stdin.send(Line::Line(
                answered(ask, Err(unknown_ask(&kind))),
                Some(place),
            ));
            return Taken::Asked;
        };
        let asked = asker(kind, body);
        let mut asks = lock(&run.asks);
        while asks.try_join_next().is_some() {}
        asks.spawn(async move {
            let _ = stdin.send(Line::Line(answered(ask, asked.await), Some(place)));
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

/// The line answering ask `ask`; one over [`MAX_LINE`] is `413 too_large` instead.
pub(crate) fn answered(ask: u64, answer: Result<Value, Refusal>) -> String {
    let refused = |r: Refusal| {
        json!({ "ask": ask, "refusal": { "status": r.status, "error": r.error, "reason": r.reason } })
            .to_string()
    };
    let line = match answer {
        Ok(ok) => json!({ "ask": ask, "ok": ok }).to_string(),
        Err(r) => refused(r),
    };
    if line.len() <= MAX_LINE {
        return line;
    }
    refused(too_large())
}

/// Whether an answer `ok`, grown by `more` bytes, fits one line under any ask number.
pub(crate) fn fits(ok: &Value, more: usize) -> bool {
    json!({ "ask": u64::MAX, "ok": ok }).to_string().len() + more <= MAX_LINE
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

/// A thread writing each line sent whole, then freeing the place it holds;
/// [`Line::End`], or dropping the sender, closes its stdin.
fn pump_stdin(mut stdin: Box<dyn Write + Send>) -> mpsc::UnboundedSender<Line> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Line>();
    std::thread::spawn(move || {
        while let Some(Line::Line(mut line, _place)) = rx.blocking_recv() {
            line.push('\n');
            if stdin
                .write_all(line.as_bytes())
                .and_then(|()| stdin.flush())
                .is_err()
            {
                return;
            }
        }
    });
    tx
}

fn pump_log(mut stderr: Box<dyn Read + Send>, log: Arc<Log>) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n @ 1..) = stderr.read(&mut buf) {
            log.write(&buf[..n]);
        }
    });
}

/// The process's owner: polls for its exit, and kills it on a send or once
/// every sender is dropped. An exit it sees is ended too: what the process
/// started dies with it, however it went.
fn watch_exit(mut proc: Box<dyn Proc>) -> (std::sync::mpsc::Sender<()>, oneshot::Receiver<String>) {
    let (kill, killed) = std::sync::mpsc::channel::<()>();
    let (done, exit) = oneshot::channel();
    std::thread::spawn(move || {
        let status = loop {
            match killed.recv_timeout(Duration::from_millis(50)) {
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => match proc.try_wait() {
                    Ok(None) => {}
                    Ok(Some(status)) => {
                        proc.end();
                        break status;
                    }
                    Err(e) => break e.to_string(),
                },
                _ => break proc.end(),
            }
        };
        let _ = done.send(status);
    });
    (kill, exit)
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

/// `<home>/log`, its process's stderr and the runner's lines about it.
pub(crate) struct Log {
    pub(crate) path: PathBuf,
    file: Mutex<Option<std::fs::File>>,
}

impl Log {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            file: Mutex::new(None),
        }
    }

    pub(crate) fn line(&self, text: &str) {
        self.write(format!("taji: {text}\n").as_bytes());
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
    }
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

/// A run's `<home>/pid`: `<pid> <start time>`.
struct PidFile {
    path: PathBuf,
    line: String,
}

impl PidFile {
    fn write(path: PathBuf, pid: u32) -> Option<Self> {
        let line = format!("{pid} {}", started_at(pid)?);
        std::fs::write(&path, &line).ok()?;
        Some(Self { path, line })
    }

    /// Removes the file while it still names this run.
    fn release(&self) {
        if std::fs::read_to_string(&self.path).is_ok_and(|l| l == self.line) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// When process `pid` started, as the OS records it; `None` when there is none.
#[cfg(target_os = "macos")]
fn started_at(pid: u32) -> Option<u64> {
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
fn started_at(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Field 22 counts from after the `)` closing the command name, which may hold spaces.
    let rest = stat.get(stat.rfind(')')? + 2..)?;
    rest.split(' ').nth(19)?.parse().ok()
}

/// The creation `FILETIME`.
#[cfg(windows)]
fn started_at(pid: u32) -> Option<u64> {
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
fn started_at(_pid: u32) -> Option<u64> {
    None
}

/// At boot: kills each process a SIGKILLed kernel left running (its pid
/// file's pid, only while that pid started when the file says, so a recycled
/// pid is never killed), then removes the file.
pub fn reap(state_dir: &Path) {
    let Ok(dirs) = std::fs::read_dir(state_dir.join("plugins")) else {
        return;
    };
    for dir in dirs.flatten() {
        let file = dir.path().join("pid");
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let mut words = text.split_whitespace().map(str::parse::<u64>);
        if let (Some(Ok(pid)), Some(Ok(started))) = (words.next(), words.next())
            && let Ok(pid) = u32::try_from(pid)
            && pid > 1
            && started_at(pid) == Some(started)
        {
            log::warn!(
                "plugin {}: killed its process {pid}, left by a kernel that did not stop",
                dir.file_name().to_string_lossy()
            );
            kill(pid);
        }
        let _ = std::fs::remove_file(&file);
    }
}

#[cfg(unix)]
fn kill(pid: u32) {
    if let Ok(pid) = i32::try_from(pid) {
        // SAFETY: kill(2) on a pid above 1 whose start time matched the one
        // recorded at its spawn.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
}

#[cfg(windows)]
fn kill(pid: u32) {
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

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn a_verbatim_path_loses_its_prefix() {
        assert_eq!(plain(r"\\?\C:\x\y"), r"C:\x\y");
        assert_eq!(plain(r"\\?\UNC\server\share\x"), r"\\server\share\x");
        assert_eq!(plain(r"C:\x"), r"C:\x");
        assert_eq!(plain(r"\\?\Volume{0}\x"), r"\\?\Volume{0}\x");
        assert_eq!(plain("/x/y"), "/x/y");
    }
}
