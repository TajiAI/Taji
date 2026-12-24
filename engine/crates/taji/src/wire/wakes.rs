//! The events that start a turn of the user's agent, each only where the user
//! opted in: an alert's fire (a watch with `notify.agent`), a fault of a tool the
//! agent wrote and a strategy Taji held (the setting `taji.agent.wakes`). A
//! client of the change feed, as `channels.rs` is, so the kernel loop never
//! waits on a start: it hears `desk/<id>/notes`, `plugins/<id>/health` and
//! `events`, reads the rows through the app, applies the opt-in and the limits
//! of [`Ledger::admit`], and asks a new background chat of the event's desk
//! ([`crate::agent::Agent::wake`]). Each wake is a row of `<state
//! dir>/agent-wakes.json`, served as `GET /read/agent/wakes`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use serde_json::{Value, json};
use taji_plugin::Scope;
use taji_trading::ModelEvent;
use tokio::sync::broadcast::error::RecvError;

use super::ws::{Stamped, Stamper};
use super::{Changed, Code, Reply, Request, answers, in_process, now};
use crate::agent::{Hand, HandState, Mention, STOPPED, Said, Woken};

const FILE: &str = "agent-wakes.json";
/// The most rows the log keeps.
const KEPT: usize = 100;
const TITLE_CHARS: usize = 160;
/// One started wake per subject within it; more fold.
const COOLDOWN_SECS: i64 = 300;
const DAY_SECS: i64 = 86_400;
const HOUR_SECS: i64 = 3_600;
/// Started wakes of one fault or strategy subject in a rolling day.
const PER_DAY: usize = 3;
/// Started wakes of all subjects in a rolling hour.
const PER_HOUR: usize = 6;
const DAY_CAP: &str = "3 turns on this in 24 hours: it is yours now";
const HOUR_CAP: &str = "6 turns started in the last hour";
const RESTARTED: &str = "Taji restarted";
const NO_DESK: &str = "No desk is open to start it on.";
/// The most a wake's row mention holds, as a mention's text may.
const ROW_MAX: usize = 32 * 1024;
/// The newest faults a fault's row carries.
const FAULTS_SHOWN: usize = 8;
const TICK: Duration = Duration::from_secs(5);
/// A fault starts nothing until this long after the newest, nor while the user's chat is busy.
const SETTLE_SECS: i64 = 60;
/// The most times a settle is put off while the user's chat is busy.
const PUT_OFF: u32 = 10;
/// The refusals a start is tried again on: `starting` and `session`.
const TRANSIENT: [&str; 2] = ["starting", "session"];
const RETRY_SECS: i64 = 5;
const RETRIES: u32 = 12;
/// The Kernel conditions that start a turn: a fault of the strategy's own, never a switch
/// of the user's or the clock.
const WAKING: [&str; 5] = [
    "crashed",
    "failed",
    "sandbox",
    "program_changed",
    "plugin_changed",
];

/// What `GET /read/agent/wakes` answers: the turns Taji started on an event, newest first.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct WakeLog {
    pub rows: Vec<Wake>,
    /// The rows not `read`.
    pub unread: u32,
}

/// A turn Taji started on an event, or one it did not start.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Wake {
    /// 16 hex.
    pub id: String,
    /// The Unix second Taji started it, or did not.
    pub at_utc: i64,
    /// What happened: an alert's fire, a tool's fault or a strategy's hold.
    pub kind: WakeKind,
    /// `desk/<desk>/watches/<id>`, `plugins/<id>` or `strategies/<key>`.
    pub subject: String,
    /// The turn's line, at most 160 characters.
    pub title: String,
    /// The desk its chat is filed under.
    pub desk: Option<String>,
    /// Its chat; `null` on a `skipped` row.
    pub session: Option<String>,
    /// The agent's id, as `GET /read/agent/adapters` lists it; `null` on a `skipped` row.
    pub agent: Option<String>,
    /// Where its turn is: `running`, or how it ended; `skipped`, never started.
    pub state: WakeState,
    /// `failed`: the error; `skipped` and `stopped`: the reason; else `null`.
    pub why: Option<String>,
    /// Events of its subject folded into it, none started.
    pub folded: u32,
    /// Whether the user has opened it, or marked it read.
    pub read: bool,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum WakeKind {
    Watch,
    Fault,
    Strategy,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum WakeState {
    Running,
    Done,
    Failed,
    Stopped,
    /// Not started: `why` says why.
    Skipped,
}

/// `POST /verb/agent/wakes/read`'s body: the rows read, every row when absent.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WakesRead {
    /// The rows' `id`s; absent, every row.
    pub ids: Option<Vec<String>>,
}

/// What [`Ledger::admit`] makes of an event.
#[derive(Debug, PartialEq)]
enum Verdict {
    Start,
    /// Counted on the subject's newest row.
    Fold,
    /// Not started, for the reason.
    Skip(String),
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Kept {
    rows: Vec<Wake>,
}

/// The rows, newest first, and the file they are kept in.
struct Ledger {
    rows: Vec<Wake>,
    path: PathBuf,
}

impl Ledger {
    /// The rows in `state`, a `running` one `stopped` (this run did not start it); an
    /// unreadable file is moved aside to `agent-wakes.json.bad`.
    fn load(state: &Path) -> Self {
        let path = state.join(FILE);
        let mut rows =
            match std::fs::read(&path).map(|bytes| serde_json::from_slice::<Kept>(&bytes)) {
                Ok(Ok(kept)) => kept.rows,
                Ok(Err(err)) => {
                    log::warn!(
                        "wakes: {} unreadable, moved to {FILE}.bad: {err}",
                        path.display()
                    );
                    let _ = std::fs::rename(&path, state.join(format!("{FILE}.bad")));
                    Vec::new()
                }
                Err(_) => Vec::new(),
            };
        for row in &mut rows {
            if row.state == WakeState::Running {
                row.state = WakeState::Stopped;
                row.why = Some(RESTARTED.to_string());
            }
        }
        Self { rows, path }
    }

    fn save(&mut self) {
        self.rows.truncate(KEPT);
        let body = serde_json::to_vec(&Kept {
            rows: self.rows.clone(),
        })
        .expect("plain data renders");
        if let Err(err) = taji_persist::write_atomic(&self.path, &body) {
            log::warn!("wakes: {}: {err}", self.path.display());
        }
    }

    /// Whether an event of `kind` on `subject` at `now` starts a turn ([`Verdict`]).
    fn admit(&self, kind: WakeKind, subject: &str, now: i64) -> Verdict {
        let started = |row: &&Wake| row.session.is_some();
        let own = || self.rows.iter().filter(|row| row.subject == subject);
        if own().any(|row| row.state == WakeState::Running) {
            return Verdict::Fold;
        }
        if own()
            .filter(started)
            .any(|row| now - row.at_utc < COOLDOWN_SECS)
        {
            return Verdict::Fold;
        }
        if kind != WakeKind::Watch
            && own()
                .filter(started)
                .filter(|row| now - row.at_utc < DAY_SECS)
                .count()
                >= PER_DAY
        {
            return Verdict::Skip(DAY_CAP.to_string());
        }
        if self.hour_full(now) {
            return Verdict::Skip(HOUR_CAP.to_string());
        }
        Verdict::Start
    }

    /// Whether [`PER_HOUR`] turns started in the hour before `now`.
    fn hour_full(&self, now: i64) -> bool {
        (self.rows.iter())
            .filter(|row| row.session.is_some() && now - row.at_utc < HOUR_SECS)
            .count()
            >= PER_HOUR
    }

    fn push(&mut self, row: Wake) -> String {
        let id = row.id.clone();
        self.rows.insert(0, row);
        self.save();
        id
    }

    /// A `running` row: its id.
    #[allow(clippy::too_many_arguments)]
    fn started(
        &mut self,
        kind: WakeKind,
        subject: &str,
        title: &str,
        desk: Option<&str>,
        session: &str,
        agent: &str,
        now: i64,
    ) -> String {
        self.push(Wake {
            session: Some(session.to_string()),
            agent: Some(agent.to_string()),
            ..row(kind, subject, title, desk, WakeState::Running, None, now)
        })
    }

    /// Row `id` ended in `state`.
    fn ended(&mut self, id: &str, state: WakeState, why: Option<String>) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
            row.state = state;
            row.why = why;
            self.save();
        }
    }

    /// A `skipped` row for `why`, unless the subject's newest row is under an hour old: then
    /// folded into it.
    fn skipped(
        &mut self,
        kind: WakeKind,
        subject: &str,
        title: &str,
        desk: Option<&str>,
        why: &str,
        now: i64,
    ) {
        let recent = (self.rows.iter())
            .find(|row| row.subject == subject)
            .is_some_and(|row| now - row.at_utc < HOUR_SECS);
        if recent {
            self.fold(subject);
            return;
        }
        let why = Some(why.to_string());
        self.push(row(
            kind,
            subject,
            title,
            desk,
            WakeState::Skipped,
            why,
            now,
        ));
    }

    /// One more event counted on `subject`'s newest row.
    fn fold(&mut self, subject: &str) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.subject == subject) {
            row.folded += 1;
            self.save();
        }
    }

    /// `ids` marked read, every row when `None`; the first id no row has, refused.
    fn read(&mut self, ids: Option<&[String]>) -> Result<(), String> {
        if let Some(ids) = ids
            && let Some(missing) = ids
                .iter()
                .find(|id| !self.rows.iter().any(|row| row.id == **id))
        {
            return Err(format!("no wake {missing}"));
        }
        for row in &mut self.rows {
            if ids.is_none_or(|ids| ids.contains(&row.id)) {
                row.read = true;
            }
        }
        self.save();
        Ok(())
    }

    fn log(&self) -> WakeLog {
        WakeLog {
            rows: self.rows.clone(),
            unread: u32::try_from(self.rows.iter().filter(|row| !row.read).count())
                .unwrap_or(u32::MAX),
        }
    }
}

fn row(
    kind: WakeKind,
    subject: &str,
    title: &str,
    desk: Option<&str>,
    state: WakeState,
    why: Option<String>,
    now: i64,
) -> Wake {
    Wake {
        id: super::random_hex()[..16].to_string(),
        at_utc: now,
        kind,
        subject: subject.to_string(),
        title: title.chars().take(TITLE_CHARS).collect(),
        desk: desk.map(str::to_string),
        session: None,
        agent: None,
        state,
        why,
        folded: 0,
        read: false,
    }
}

/// `Agent::wake`.
pub type Turn =
    Arc<dyn Fn(&str, &Woken) -> Result<(String, mpsc::Receiver<Said>), Reply> + Send + Sync>;

/// What `Wakes` is handed: the test's seam.
pub struct Seams {
    pub wake: Turn,
    /// The app, read in process as `local`.
    pub app: Arc<dyn Fn(Request) -> Reply + Send + Sync>,
    /// `Agent::hands`: the running adapter's chats and what each is doing.
    pub hands: Arc<dyn Fn() -> Vec<Hand> + Send + Sync>,
}

/// A wake admitted, not yet started.
#[derive(Clone)]
struct Start {
    kind: WakeKind,
    subject: String,
    desk: String,
    woken: Woken,
}

/// Work the timer finds due.
enum Due {
    /// A fault of plugin `id`'s, read again at `at`; put off `put_off` times.
    Settle { id: String, at: i64, put_off: u32 },
    /// A start refused for the moment, tried again at `at`; tried `tries` times.
    Retry { start: Start, at: i64, tries: u32 },
}

/// Where each path was last read up to, and what waits.
#[derive(Default)]
struct Cursors {
    /// By desk: its newest note's `at_utc` read; [`Cursors::boot`] for one never read.
    notes: HashMap<String, i64>,
    /// The events log's newest `seq`.
    events: u64,
    /// By plugin: its newest fault's `at_utc` read; [`Cursors::boot`] for one never read.
    faults: HashMap<String, i64>,
    /// The Unix second the client started.
    boot: i64,
    due: Vec<Due>,
}

/// What the feed asks of the client.
enum Work {
    Path(String),
    /// The feed lagged: every path read again.
    All,
    Tick,
}

/// The wake log and the client that fills it.
pub struct Wakes {
    ledger: Mutex<Ledger>,
    seams: Seams,
    cursors: Mutex<Cursors>,
    runtime: tokio::runtime::Handle,
    changes: Stamper,
}

impl Wakes {
    #[must_use]
    pub fn new(
        state: &Path,
        seams: Seams,
        runtime: tokio::runtime::Handle,
        changes: Stamper,
    ) -> Arc<Self> {
        Arc::new(Self {
            ledger: Mutex::new(Ledger::load(state)),
            seams,
            cursors: Mutex::new(Cursors::default()),
            runtime,
            changes,
        })
    }

    /// Seeds the cursors, then follows the feed.
    pub fn start(self: &Arc<Self>) {
        let mut feed = self.changes.subscribe();
        let me = self.clone();
        self.runtime.spawn(async move {
            let boot = me.clone();
            let _ = tokio::task::spawn_blocking(move || boot.seed(now())).await;
            let mut timer = tokio::time::interval(TICK);
            loop {
                let work = tokio::select! {
                    frame = feed.recv() => match frame {
                        Ok(Stamped(_, ModelEvent::Changed { path })) => Work::Path(path),
                        Ok(_) => continue,
                        Err(RecvError::Lagged(_)) => Work::All,
                        Err(RecvError::Closed) => return,
                    },
                    _ = timer.tick() => Work::Tick,
                };
                let me = me.clone();
                let _ = tokio::task::spawn_blocking(move || me.handle(&work, now())).await;
            }
        });
    }

    /// Whether [`Wakes::start`] seeded the cursors.
    #[cfg(all(test, unix))]
    pub(super) fn seeded(&self) -> bool {
        self.cursors().boot != 0
    }

    /// The events folded into a started wake, over every row.
    #[cfg(all(test, unix))]
    pub(super) fn folded(&self) -> u32 {
        self.ledger().rows.iter().map(|row| row.folded).sum()
    }

    fn handle(self: &Arc<Self>, work: &Work, now: i64) {
        match work {
            Work::Tick => self.tick(now),
            Work::Path(path) if path == "events" => self.events(now),
            Work::Path(path) => {
                if let Some(desk) =
                    (path.strip_prefix("desk/")).and_then(|p| p.strip_suffix("/notes"))
                {
                    self.notes(desk, now);
                } else if let Some(id) =
                    (path.strip_prefix("plugins/")).and_then(|p| p.strip_suffix("/health"))
                {
                    self.health(id, now);
                }
            }
            // What the feed lost is unknown: every desk, the events and each opted-in plugin read again.
            Work::All => {
                for desk in self.desks() {
                    self.notes(&desk, now);
                }
                self.events(now);
                for id in self.opted("plugins") {
                    self.health(&id, now);
                }
            }
        }
    }

    fn read(&self, path: String) -> Value {
        let reply = (self.seams.app)(in_process("GET", path, Vec::new(), Scope::Local)).settled();
        if reply.status != 200 {
            return Value::Null;
        }
        serde_json::from_slice(&reply.body).unwrap_or_default()
    }

    fn cursors(&self) -> std::sync::MutexGuard<'_, Cursors> {
        self.cursors.lock().expect("cursors lock")
    }

    fn desks(&self) -> Vec<String> {
        (self
            .read("/read/desks".into())
            .as_array()
            .into_iter()
            .flatten())
        .filter_map(|desk| desk["id"].as_str().map(str::to_string))
        .collect()
    }

    /// `taji.agent.wakes`'s `member` (`plugins` or `strategies`).
    fn opted(&self, member: &str) -> Vec<String> {
        let settings = self.read("/read/ui/settings".into());
        (settings["taji.agent.wakes"][member]
            .as_array()
            .into_iter()
            .flatten())
        .filter_map(|one| one.as_str().map(str::to_string))
        .collect()
    }

    /// Nothing that happened before `now` wakes: the events log's newest `seq` is read as
    /// seen, and a desk's notes and a plugin's faults are read from `now` on.
    fn seed(&self, now: i64) {
        let events = self.read("/read/events".into())["seq"]
            .as_u64()
            .unwrap_or(0);
        let mut cursors = self.cursors();
        cursors.events = events;
        cursors.boot = now;
    }

    /// `desk`'s notes past its cursor: each a fire of a watch with `notify.agent` wrote, not
    /// muted, starts a turn.
    fn notes(self: &Arc<Self>, desk: &str, now: i64) {
        let last = {
            let cursors = self.cursors();
            cursors.notes.get(desk).copied().unwrap_or(cursors.boot)
        };
        let read = self.read(format!("/read/desk/{desk}/notes?from={last}"));
        let fresh: Vec<&Value> = (read.as_array().into_iter().flatten())
            .filter(|note| note["at_utc"].as_i64().is_some_and(|at| at > last))
            .collect();
        if let Some(newest) = fresh
            .iter()
            .filter_map(|note| note["at_utc"].as_i64())
            .max()
        {
            self.cursors().notes.insert(desk.to_string(), newest);
        }
        for note in fresh {
            let Some(id) = note["author"]
                .as_str()
                .and_then(|a| a.strip_prefix("watch:"))
            else {
                continue;
            };
            let watch = self.read(format!("/read/desk/{desk}/watches/{id}"));
            let fire = watch["fires"].as_array().and_then(|fires| fires.last());
            // An expiry's note is no fire; a muted fire is told to no one.
            if watch["notify"]["agent"] != true
                || !fire.is_some_and(|f| f["at_utc"] == note["at_utc"] && f["muted"] != true)
            {
                continue;
            }
            let named = (watch["name"].as_str().filter(|name| !name.is_empty()))
                .or_else(|| watch["message"].as_str())
                .unwrap_or_default();
            let subject = format!("desk/{desk}/watches/{id}");
            self.admit(
                Start {
                    kind: WakeKind::Watch,
                    desk: desk.to_string(),
                    woken: Woken {
                        kind: "watch",
                        name: "Alert",
                        text: note["text"].as_str().unwrap_or_default().to_string(),
                        row: Mention {
                            uri: format!("taji://{subject}"),
                            name: format!("Alert · {}", cut_chars(named, 60)),
                            text: cut_bytes(&watch.to_string(), ROW_MAX),
                        },
                    },
                    subject,
                },
                now,
            );
        }
    }

    /// The `events` rows past the cursor: each Kernel hold on a waking condition of a key in
    /// `taji.agent.wakes`'s `strategies` starts a turn.
    fn events(self: &Arc<Self>, now: i64) {
        let after = self.cursors().events;
        let read = self.read(format!("/read/events?after={after}"));
        let Some(newest) = read["seq"].as_u64() else {
            return;
        };
        self.cursors().events = newest;
        let held: Vec<&Value> = (read["rows"].as_array().into_iter().flatten())
            .filter(|row| {
                let strategy = &row["strategy"];
                row["kind"] == "strategy_held"
                    && strategy["holder"] == "kernel"
                    && (strategy["conditions"].as_array().into_iter().flatten())
                        .any(|one| one.as_str().is_some_and(|one| WAKING.contains(&one)))
            })
            .collect();
        if held.is_empty() {
            return;
        }
        let opted = self.opted("strategies");
        for row in held {
            let strategy = &row["strategy"];
            let Some(key) = strategy["key"]
                .as_str()
                .filter(|key| opted.iter().any(|o| o == key))
            else {
                continue;
            };
            let words = row["words"].as_str().unwrap_or_default();
            let subject = format!("strategies/{key}");
            let text = json!({
                "key": key,
                "holder": strategy["holder"],
                "conditions": strategy["conditions"],
                "words": words,
            });
            self.admit(
                Start {
                    kind: WakeKind::Strategy,
                    desk: key.split('/').next().unwrap_or_default().to_string(),
                    woken: Woken {
                        kind: "strategy",
                        name: "Strategy",
                        text: format!("{key} was held: {words}"),
                        row: Mention {
                            uri: format!("taji://{subject}"),
                            name: format!("Strategy · {key}"),
                            text: text.to_string(),
                        },
                    },
                    subject,
                },
                now,
            );
        }
    }

    /// The faults of plugin `id` newer than its cursor, but its strategies' (`strategy:*`,
    /// theirs to wake), each with its process's name, newest last; and its state.
    fn faults(&self, id: &str) -> (Vec<Value>, Value) {
        let health = self.read(format!("/read/plugins/{id}/health"));
        let cursor = {
            let cursors = self.cursors();
            cursors.faults.get(id).copied().unwrap_or(cursors.boot)
        };
        let mut faults: Vec<Value> = (health["processes"].as_array().into_iter().flatten())
            .filter(|process| {
                (process["name"].as_str()).is_some_and(|name| !name.starts_with("strategy:"))
            })
            .flat_map(|process| {
                (process["faults"].as_array().into_iter().flatten()).map(|fault| {
                    let mut fault = fault.clone();
                    fault["process"] = process["name"].clone();
                    fault
                })
            })
            .filter(|fault| fault["at_utc"].as_i64().is_some_and(|at| at > cursor))
            .collect();
        faults.sort_by_key(|fault| fault["at_utc"].as_i64());
        (faults, health["state"].clone())
    }

    /// A fault of an opted-in plugin newer than its cursor is due [`SETTLE_SECS`] after the
    /// newest when none is pending: the agent that wrote it may be repairing it in its own
    /// turn. A pending settle keeps its time, so a tool that keeps faulting still wakes.
    fn health(self: &Arc<Self>, id: &str, now: i64) {
        if !self.opted("plugins").iter().any(|one| one == id) {
            return;
        }
        // Versions are a written plugin's alone: any other id the setting names is inert.
        if self.read(format!("/read/plugins/{id}/versions")).is_null() {
            return;
        }
        let (faults, _) = self.faults(id);
        let Some(newest) = faults.last().and_then(|fault| fault["at_utc"].as_i64()) else {
            return;
        };
        let at = newest.max(now - SETTLE_SECS) + SETTLE_SECS;
        let mut cursors = self.cursors();
        if (cursors.due.iter()).any(|due| matches!(due, Due::Settle { id: one, .. } if one == id)) {
            return;
        }
        cursors.due.push(Due::Settle {
            id: id.to_string(),
            at,
            put_off: 0,
        });
    }

    /// Each due settle and retry.
    fn tick(self: &Arc<Self>, now: i64) {
        let due: Vec<Due> = {
            let mut cursors = self.cursors();
            let (due, later) = std::mem::take(&mut cursors.due)
                .into_iter()
                .partition(|due| {
                    let at = match due {
                        Due::Settle { at, .. } | Due::Retry { at, .. } => *at,
                    };
                    at <= now
                });
            cursors.due = later;
            due
        };
        for one in due {
            match one {
                Due::Settle { id, put_off, .. } => self.settle(&id, put_off, now),
                Due::Retry { start, tries, .. } => self.retry(start, tries, now),
            }
        }
    }

    /// A retry due: nothing once the user turned its switch off, a `skipped` row once the
    /// hour's turns are spent, else tried again.
    fn retry(self: &Arc<Self>, start: Start, tries: u32, now: i64) {
        if !self.still_opted(&start) {
            return;
        }
        if self.ledger().hour_full(now) {
            self.skip(&start, HOUR_CAP, now);
            return;
        }
        self.begin(start, tries, now);
    }

    /// Whether `start`'s subject is still opted in: its watch's `notify.agent`, or its id or
    /// key in `taji.agent.wakes`.
    fn still_opted(&self, start: &Start) -> bool {
        let named = |member: &str, prefix: &str| {
            let id = start.subject.strip_prefix(prefix).unwrap_or_default();
            self.opted(member).iter().any(|one| one == id)
        };
        match start.kind {
            WakeKind::Watch => {
                self.read(format!("/read/{}", start.subject))["notify"]["agent"] == true
            }
            WakeKind::Fault => named("plugins", "plugins/"),
            WakeKind::Strategy => named("strategies", "strategies/"),
        }
    }

    /// Plugin `id`'s fault, read again: a turn when a fault newer than its cursor is of the
    /// version now seated, or it is in `fault`; none when a version was seated since. Put off
    /// while a chat not a wake's is working or waiting on the user, at most [`PUT_OFF`] times.
    fn settle(self: &Arc<Self>, id: &str, put_off: u32, now: i64) {
        if !self.opted("plugins").iter().any(|one| one == id) {
            return;
        }
        let (faults, state) = self.faults(id);
        let Some(newest) = faults.last().and_then(|fault| fault["at_utc"].as_i64()) else {
            return;
        };
        let seated = self.read(format!("/read/plugins/{id}/versions"))["seated"].clone();
        if !(state == "fault" || faults.iter().any(|fault| fault["version"] == seated)) {
            self.cursors().faults.insert(id.to_string(), newest);
            return;
        }
        if put_off < PUT_OFF && self.user_busy() {
            self.cursors().due.push(Due::Settle {
                id: id.to_string(),
                at: now + SETTLE_SECS,
                put_off: put_off + 1,
            });
            return;
        }
        self.cursors().faults.insert(id.to_string(), newest);
        let Some(desk) = (self
            .read("/read/desks".into())
            .as_array()
            .into_iter()
            .flatten())
        .find(|desk| desk["active"] == true)
        .and_then(|desk| desk["id"].as_str().map(str::to_string)) else {
            let subject = format!("plugins/{id}");
            let title = format!("{id} faulted");
            let mut ledger = self.ledger();
            ledger.skipped(WakeKind::Fault, &subject, &title, None, NO_DESK, now);
            drop(ledger);
            self.changed();
            return;
        };
        let message = faults
            .last()
            .and_then(|fault| fault["message"].as_str())
            .unwrap_or_default();
        let shown: Vec<&Value> = faults.iter().rev().take(FAULTS_SHOWN).collect();
        let text = json!({ "plugin": id, "seated": seated, "state": state, "faults": shown });
        let subject = format!("plugins/{id}");
        self.admit(
            Start {
                kind: WakeKind::Fault,
                desk,
                woken: Woken {
                    kind: "fault",
                    name: "Fault",
                    text: format!("{id} faulted: {}", cut_chars(message, 200)),
                    row: Mention {
                        uri: format!("taji://{subject}/health"),
                        name: format!("Fault · {id}"),
                        text: cut_bytes(&text.to_string(), ROW_MAX),
                    },
                },
                subject,
            },
            now,
        );
    }

    /// Whether a chat that is not a wake's is working, or waiting on a card or a question.
    fn user_busy(&self) -> bool {
        let woken: Vec<String> = (self.ledger().rows.iter())
            .filter_map(|row| row.session.clone())
            .collect();
        (self.seams.hands)().iter().any(|hand| {
            matches!(
                hand.state,
                HandState::Working | HandState::Asking | HandState::NeedsYou
            ) && !woken.contains(&hand.session)
        })
    }

    fn ledger(&self) -> std::sync::MutexGuard<'_, Ledger> {
        self.ledger.lock().expect("wakes lock")
    }

    /// `start` as [`Ledger::admit`] says: folded, skipped or started.
    fn admit(self: &Arc<Self>, start: Start, now: i64) {
        let retrying = self.cursors().due.iter().any(
            |due| matches!(due, Due::Retry { start: one, .. } if one.subject == start.subject),
        );
        let verdict = if retrying {
            Verdict::Fold
        } else {
            self.ledger().admit(start.kind, &start.subject, now)
        };
        match verdict {
            Verdict::Start => self.begin(start, 0, now),
            Verdict::Fold => {
                self.ledger().fold(&start.subject);
                self.changed();
            }
            Verdict::Skip(why) => self.skip(&start, &why, now),
        }
    }

    fn skip(self: &Arc<Self>, start: &Start, why: &str, now: i64) {
        let desk = Some(start.desk.as_str());
        (self.ledger()).skipped(
            start.kind,
            &start.subject,
            &start.woken.text,
            desk,
            why,
            now,
        );
        self.changed();
    }

    /// `start` asked of the agent, its `tries`th time: a `running` row whose end is
    /// recorded as its turn says; a refusal for the moment tried again [`RETRY_SECS`] later,
    /// [`RETRIES`] times; any other, a `skipped` row with its sentence.
    fn begin(self: &Arc<Self>, start: Start, tries: u32, now: i64) {
        let (session, said) = match (self.seams.wake)(&start.desk, &start.woken) {
            Ok(started) => started,
            Err(refused) => {
                let body: Value = serde_json::from_slice(&refused.body).unwrap_or_default();
                let code = body["error"].as_str().unwrap_or_default();
                if TRANSIENT.contains(&code) && tries < RETRIES {
                    self.cursors().due.push(Due::Retry {
                        start,
                        at: now + RETRY_SECS,
                        tries: tries + 1,
                    });
                } else {
                    let why = body["reason"].as_str().unwrap_or(code);
                    self.skip(&start, why, now);
                }
                return;
            }
        };
        let agent = ((self.seams.hands)().into_iter())
            .find(|hand| hand.session == session)
            .map(|hand| hand.agent)
            .unwrap_or_default();
        let id = self.ledger().started(
            start.kind,
            &start.subject,
            &start.woken.text,
            Some(&start.desk),
            &session,
            &agent,
            now,
        );
        self.changed();
        let me = self.clone();
        std::thread::spawn(move || {
            let (state, why) = loop {
                match said.recv() {
                    // A card or a question waits in Taji's window.
                    Ok(Said::Card { .. } | Said::Question(_)) => {}
                    Ok(Said::Answer(_)) => break (WakeState::Done, None),
                    Ok(Said::Failed(why)) => break (WakeState::Failed, Some(why)),
                    Ok(Said::Stopped) => break (WakeState::Stopped, Some(STOPPED.to_string())),
                    Err(_) => break (WakeState::Stopped, None),
                }
            };
            me.ledger().ended(&id, state, why);
            me.changed();
        });
    }

    /// Frames `changed agent/wakes`: its `seq`.
    fn changed(&self) -> u64 {
        self.changes.send(ModelEvent::Changed {
            path: "agent/wakes".into(),
        })
    }

    /// `GET /read/agent/wakes` and `POST /verb/agent/wakes/read`; `None` for any other.
    pub fn route(&self, request: &Request) -> Option<Reply> {
        Some(match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/read/agent/wakes") => Reply::of(200, &self.ledger().log()),
            ("POST", "/verb/agent/wakes/read") => match answers::ask::<WakesRead>(&request.body) {
                Err(refused) => refused,
                Ok(body) => match self.ledger().read(body.ids.as_deref()) {
                    Err(why) => Reply::refusal(Code::Wake, why),
                    Ok(()) => Reply::of(200, &Changed::at("agent/wakes").sequenced(self.changed())),
                },
            },
            _ => return None,
        })
    }
}

/// `text` cut to `chars` characters.
fn cut_chars(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

/// `text` cut to at most `bytes` bytes, on a character's edge.
fn cut_bytes(text: &str, bytes: usize) -> String {
    let mut end = text.len().min(bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use taji_types::testing::until;

    /// A fake app answering each read by its path (its query dropped), and a fake agent
    /// handing each wake a stream the test ends.
    struct Rig {
        reads: Arc<Mutex<HashMap<String, Value>>>,
        woken: Arc<Mutex<Vec<(String, Woken)>>>,
        /// Answered, in order, before any wake starts.
        refusals: Arc<Mutex<VecDeque<Reply>>>,
        ends: Arc<Mutex<Vec<mpsc::Sender<Said>>>>,
        hands: Arc<Mutex<Vec<Hand>>>,
        runtime: tokio::runtime::Runtime,
    }

    impl Rig {
        fn new() -> Self {
            Self {
                reads: Arc::default(),
                woken: Arc::default(),
                refusals: Arc::default(),
                ends: Arc::default(),
                hands: Arc::default(),
                runtime: tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap(),
            }
        }

        fn seams(&self) -> Seams {
            let reads = self.reads.clone();
            let (woken, refusals, ends) =
                (self.woken.clone(), self.refusals.clone(), self.ends.clone());
            let hands = self.hands.clone();
            Seams {
                wake: Arc::new(move |desk: &str, one: &Woken| {
                    if let Some(refused) = refusals.lock().unwrap().pop_front() {
                        return Err(refused);
                    }
                    let mut woken = woken.lock().unwrap();
                    woken.push((desk.to_string(), one.clone()));
                    let (said, heard) = mpsc::channel();
                    ends.lock().unwrap().push(said);
                    Ok((format!("w{}", woken.len()), heard))
                }),
                app: Arc::new(move |request: Request| {
                    let (path, query) = crate::tree::split_query(&request.path);
                    let Some(mut read) = reads.lock().unwrap().get(path).cloned() else {
                        return Reply::refusal(Code::NotFound, path);
                    };
                    // As the kernel's: the rows past `after`.
                    if let Some(after) = query
                        .strip_prefix("after=")
                        .and_then(|a| a.parse::<u64>().ok())
                        && let Some(rows) = read["rows"].as_array_mut()
                    {
                        rows.retain(|row| row["seq"].as_u64().is_some_and(|seq| seq > after));
                    }
                    Reply::json(200, &read)
                }),
                hands: Arc::new(move || hands.lock().unwrap().clone()),
            }
        }

        /// The rig's wakes, its cursors seeded at `now`.
        fn wakes(&self, now: i64) -> Arc<Wakes> {
            self.set("/read/desks", json!([{ "id": "d1", "active": true }]));
            let state = tempfile::tempdir().unwrap().keep();
            let wakes = Wakes::new(
                &state,
                self.seams(),
                self.runtime.handle().clone(),
                Stamper::booted(),
            );
            wakes.seed(now);
            wakes
        }

        fn set(&self, path: &str, read: Value) {
            self.reads.lock().unwrap().insert(path.to_string(), read);
        }

        fn opt_in(&self, plugins: &[&str], strategies: &[&str]) {
            self.set(
                "/read/ui/settings",
                json!({ "taji.agent.wakes": { "plugins": plugins, "strategies": strategies } }),
            );
        }

        /// Watch `id` on `d1`, its last fire at `fired` and `muted`, and its note at `noted`.
        fn fire(&self, id: &str, agent: bool, fired: i64, muted: bool, noted: i64) {
            let mut notify = json!({ "toast": true });
            if agent {
                notify["agent"] = json!(true);
            }
            self.set(
                &format!("/read/desk/d1/watches/{id}"),
                json!({ "id": id, "name": "", "message": "SPY above 700", "notify": notify,
                    "fires": [{ "at_utc": fired, "muted": muted }] }),
            );
            let mut reads = self.reads.lock().unwrap();
            let notes = reads
                .entry("/read/desk/d1/notes".into())
                .or_insert(json!([]));
            notes.as_array_mut().unwrap().push(
                json!({ "at_utc": noted, "author": format!("watch:{id}"), "text": "SPY above 700: 701.20" }),
            );
        }

        fn woken(&self) -> usize {
            self.woken.lock().unwrap().len()
        }

        /// The `n`th wake's turn ended with `said`.
        fn end(&self, n: usize, said: Said) {
            self.ends.lock().unwrap()[n].send(said).unwrap();
        }
    }

    fn rows(wakes: &Wakes) -> Vec<Wake> {
        wakes.ledger().rows.clone()
    }

    fn notes(wakes: &Arc<Wakes>, now: i64) {
        wakes.handle(&Work::Path("desk/d1/notes".into()), now);
    }

    #[test]
    fn a_fire_of_an_opted_in_watch_starts_exactly_one_turn() {
        let rig = Rig::new();
        let wakes = rig.wakes(1_000);
        rig.fire("w1", true, 1_010, false, 1_010);
        notes(&wakes, 1_010);
        notes(&wakes, 1_011);
        assert_eq!(rig.woken(), 1);
        {
            let woken = rig.woken.lock().unwrap();
            let (desk, one) = &woken[0];
            assert_eq!(
                (desk.as_str(), one.kind, one.name),
                ("d1", "watch", "Alert")
            );
            assert_eq!(one.text, "SPY above 700: 701.20");
            assert_eq!(one.row.uri, "taji://desk/d1/watches/w1");
            assert_eq!(one.row.name, "Alert · SPY above 700");
        }
        let row = &rows(&wakes)[0];
        assert_eq!(
            (
                row.state,
                row.kind,
                row.subject.as_str(),
                row.session.as_deref()
            ),
            (
                WakeState::Running,
                WakeKind::Watch,
                "desk/d1/watches/w1",
                Some("w1")
            )
        );
        rig.end(0, Said::Answer("SPY is 701.".into()));
        until("done", || rows(&wakes)[0].state == WakeState::Done);
        assert_eq!(rows(&wakes).len(), 1);
    }

    #[test]
    fn a_note_of_no_fire_or_of_one_muted_or_with_agent_off_starts_none() {
        for (case, id, agent, fired, muted, noted) in [
            ("agent off", "w1", false, 1_010, false, 1_010),
            ("a muted fire", "w2", true, 1_011, true, 1_011),
            ("an expiry's note", "w1", true, 900, false, 1_010),
        ] {
            let rig = Rig::new();
            let wakes = rig.wakes(1_000);
            rig.fire(id, agent, fired, muted, noted);
            notes(&wakes, noted);
            assert_eq!(rig.woken(), 0, "{case}");
            assert!(rows(&wakes).is_empty(), "{case} records nothing");
        }
    }

    #[test]
    fn a_watch_firing_each_minute_starts_one_turn_in_five_minutes_and_folds_the_rest() {
        let rig = Rig::new();
        let wakes = rig.wakes(990);
        for at in (1_000..1_300).step_by(60) {
            rig.fire("w1", true, at, false, at);
            notes(&wakes, at);
            if at == 1_000 {
                rig.end(0, Said::Answer("ok".into()));
                until("done", || rows(&wakes)[0].state == WakeState::Done);
            }
        }
        assert_eq!(rig.woken(), 1);
        assert_eq!((rows(&wakes).len(), rows(&wakes)[0].folded), (1, 4));
        rig.fire("w1", true, 1_300, false, 1_300);
        notes(&wakes, 1_300);
        assert_eq!(rig.woken(), 2, "past the cooldown");
    }

    fn health(rig: &Rig, process: &str, faults: Value, seated: u32) {
        rig.set(
            "/read/plugins/tool/health",
            json!({ "state": "live", "processes": [{ "name": process, "faults": faults }] }),
        );
        rig.set("/read/plugins/tool/versions", json!({ "seated": seated }));
    }

    fn fault(at: i64, version: u32) -> Value {
        json!({ "at_utc": at, "kind": "throw", "message": "boom", "version": version })
    }

    #[test]
    fn a_fault_wakes_after_its_settle_unless_a_newer_version_is_seated() {
        let rig = Rig::new();
        rig.opt_in(&["tool"], &[]);
        let wakes = rig.wakes(1_000);
        let heard = |now| wakes.handle(&Work::Path("plugins/tool/health".into()), now);
        health(&rig, "main", json!([fault(1_010, 2)]), 2);
        heard(1_010);
        wakes.tick(1_069);
        assert_eq!(rig.woken(), 0, "settling");
        // The user's own chat working puts it off.
        rig.hands.lock().unwrap().push(Hand {
            session: "mine".into(),
            agent: "claude".into(),
            name: "Claude Code".into(),
            state: HandState::Working,
            why: None,
            last: None,
            flow: None,
        });
        wakes.tick(1_070);
        assert_eq!(rig.woken(), 0, "put off");
        rig.hands.lock().unwrap().clear();
        wakes.tick(1_130);
        assert_eq!(rig.woken(), 1);
        {
            let woken = rig.woken.lock().unwrap();
            let (desk, one) = &woken[0];
            assert_eq!(
                (desk.as_str(), one.kind, one.text.as_str()),
                ("d1", "fault", "tool faulted: boom")
            );
            assert_eq!(one.row.uri, "taji://plugins/tool/health");
            let row: Value = serde_json::from_str(&one.row.text).unwrap();
            assert_eq!(
                (&row["plugin"], &row["seated"], &row["faults"][0]["process"]),
                (&json!("tool"), &json!(2), &json!("main"))
            );
        }
        rig.end(0, Said::Failed("no".into()));
        until("failed", || rows(&wakes)[0].state == WakeState::Failed);
        // A fault the agent repaired since: version 3 seated, the fault of 2.
        health(&rig, "main", json!([fault(1_010, 2), fault(2_000, 2)]), 3);
        heard(2_000);
        wakes.tick(2_060);
        wakes.tick(3_000);
        assert_eq!(rig.woken(), 1, "a repair cancels it");
    }

    /// A tool faulting again while its settle runs keeps the settle's time: one faulting
    /// every half minute still wakes 60 s after its first fault.
    #[test]
    fn a_tool_that_keeps_faulting_wakes_after_its_first_settle() {
        let rig = Rig::new();
        rig.opt_in(&["tool"], &[]);
        let wakes = rig.wakes(1_000);
        let mut faults = Vec::new();
        for at in [1_010, 1_040, 1_069] {
            faults.push(fault(at, 2));
            health(&rig, "main", json!(faults), 2);
            wakes.handle(&Work::Path("plugins/tool/health".into()), at);
        }
        wakes.tick(1_070);
        assert_eq!(rig.woken(), 1, "60 s after the first");
        faults.push(fault(1_100, 2));
        health(&rig, "main", json!(faults), 2);
        wakes.handle(&Work::Path("plugins/tool/health".into()), 1_100);
        wakes.tick(1_160);
        assert_eq!(rig.woken(), 1, "the running wake folds it");
    }

    /// An id in `taji.agent.wakes` that no written plugin holds stays inert (a bundled
    /// plugin has no versions), and a strategy child's fault is its strategy's to wake.
    #[test]
    fn a_fault_of_no_written_plugin_or_of_a_strategy_child_starts_none() {
        for (case, plugin, state, process, version, versions) in [
            ("a bundled plugin's", "bundled", "fault", "main", 1, None),
            (
                "a strategy child's",
                "tool",
                "live",
                "strategy:d1/s",
                2,
                Some(json!({ "seated": 2 })),
            ),
        ] {
            let rig = Rig::new();
            rig.opt_in(&[plugin], &[]);
            let wakes = rig.wakes(1_000);
            rig.set(
                &format!("/read/plugins/{plugin}/health"),
                json!({ "state": state, "processes": [{ "name": process, "faults": [fault(1_010, version)] }] }),
            );
            if let Some(versions) = versions {
                rig.set(&format!("/read/plugins/{plugin}/versions"), versions);
            }
            wakes.handle(&Work::Path(format!("plugins/{plugin}/health")), 1_010);
            wakes.tick(2_000);
            assert_eq!(rig.woken(), 0, "{case}");
            assert!(rows(&wakes).is_empty(), "{case} records nothing");
        }
    }

    /// `rows` the events log's, numbered from 1.
    fn held(rig: &Rig, mut rows: Value) {
        let rows = rows.as_array_mut().unwrap();
        for (seq, row) in rows.iter_mut().enumerate() {
            row["seq"] = json!(seq + 1);
        }
        rig.set("/read/events", json!({ "seq": rows.len(), "rows": rows }));
    }

    fn hold(key: &str, holder: &str, conditions: &[&str]) -> Value {
        json!({ "kind": "strategy_held", "words": "crashed: it exited", "strategy":
            { "key": key, "holder": holder, "conditions": conditions, "positions": [], "working": [] } })
    }

    #[test]
    fn a_kernel_hold_on_crashed_starts_a_turn_and_a_persons_halt_or_a_locked_vault_does_not() {
        let rig = Rig::new();
        rig.opt_in(&[], &["d1/tool/s", "d1/tool/t", "d1/tool/u", "d1/tool/v"]);
        let wakes = rig.wakes(1_000);
        held(
            &rig,
            json!([
                hold("d1/tool/s", "kernel", &["crashed"]),
                hold("d1/tool/t", "person", &[]),
                hold("d1/tool/u", "kernel", &[]),
                hold("d1/tool/v", "kernel", &["vault_locked"])
            ]),
        );
        wakes.handle(&Work::Path("events".into()), 1_010);
        let woken = rig.woken.lock().unwrap();
        let texts: Vec<_> = woken.iter().map(|(_, one)| one.text.as_str()).collect();
        assert_eq!(texts, ["d1/tool/s was held: crashed: it exited"]);
        let (desk, one) = &woken[0];
        assert_eq!((desk.as_str(), one.kind), ("d1", "strategy"));
        assert_eq!(one.row.uri, "taji://strategies/d1/tool/s");
        let row: Value = serde_json::from_str(&one.row.text).unwrap();
        assert!(row.get("positions").is_none(), "{row}");
    }

    /// A start refused is a `skipped` row with its sentence, never tried again; one
    /// refused for the moment (`starting`) is tried again 5 seconds later, unless the
    /// watch's switch is off by then.
    #[test]
    fn only_a_start_refused_for_the_moment_is_tried_again_while_its_switch_is_on() {
        let uninstalled = "Agents: `claude` (Claude Code: not installed).";
        let starting = "An Agent chat is already starting.";
        for (case, refusal, still_on, refused, retried) in [
            (
                "not installed",
                Reply::refusal(Code::BadAgent, uninstalled),
                true,
                vec![(WakeState::Skipped, Some(uninstalled.to_string()), None)],
                0,
            ),
            (
                "still on",
                Reply::refusal(Code::Starting, starting),
                true,
                Vec::new(),
                1,
            ),
            (
                "turned off",
                Reply::refusal(Code::Starting, starting),
                false,
                Vec::new(),
                0,
            ),
        ] {
            let rig = Rig::new();
            let wakes = rig.wakes(1_000);
            rig.refusals.lock().unwrap().push_back(refusal);
            rig.fire("w1", true, 1_010, false, 1_010);
            notes(&wakes, 1_010);
            let told: Vec<_> = (rows(&wakes).into_iter())
                .map(|row| (row.state, row.why, row.session))
                .collect();
            assert_eq!(told, refused, "{case}");
            if !still_on {
                rig.fire("w1", false, 1_010, false, 1_010);
            }
            wakes.tick(1_014);
            assert_eq!(rig.woken(), 0, "{case}: before its time");
            wakes.tick(1_015);
            assert_eq!(rig.woken(), retried, "{case}");
            wakes.tick(2_000);
            assert_eq!(rig.woken(), retried, "{case}: never tried again");
            let states: Vec<_> = rows(&wakes).iter().map(|row| row.state).collect();
            let mut want = vec![WakeState::Running; retried];
            want.extend(refused.iter().map(|(state, ..)| *state));
            assert_eq!(states, want, "{case}");
        }
    }

    /// A retry is held to the hourly cap at its own start: five started and two retries due,
    /// one starts and the other is skipped.
    #[test]
    fn a_retry_counts_against_the_hourly_cap() {
        let rig = Rig::new();
        let wakes = rig.wakes(1_000);
        for (n, at) in (1_010..1_060).step_by(10).enumerate() {
            rig.fire(&format!("w{n}"), true, at, false, at);
            notes(&wakes, at);
        }
        assert_eq!(rig.woken(), 5);
        for (id, at) in [("w5", 1_100), ("w6", 1_101)] {
            rig.refusals.lock().unwrap().push_back(Reply::refusal(
                Code::Starting,
                "An Agent chat is already starting.",
            ));
            rig.fire(id, true, at, false, at);
            notes(&wakes, at);
        }
        wakes.tick(1_200);
        assert_eq!(rig.woken(), 6);
        let skipped: Vec<_> = (rows(&wakes).into_iter())
            .filter(|row| row.state == WakeState::Skipped)
            .map(|row| (row.subject, row.why))
            .collect();
        assert_eq!(
            skipped,
            [("desk/d1/watches/w6".to_string(), Some(HOUR_CAP.to_string()))]
        );
    }

    #[test]
    fn nothing_before_boot_wakes() {
        let rig = Rig::new();
        rig.opt_in(&["tool"], &["d1/tool/s"]);
        rig.fire("w1", true, 900, false, 900);
        health(&rig, "main", json!([fault(900, 2)]), 2);
        held(&rig, json!([hold("d1/tool/s", "kernel", &["crashed"])]));
        let wakes = rig.wakes(1_000);
        notes(&wakes, 1_010);
        wakes.handle(&Work::Path("plugins/tool/health".into()), 1_010);
        wakes.handle(&Work::Path("events".into()), 1_010);
        wakes.handle(&Work::All, 1_010);
        wakes.tick(2_000);
        assert_eq!(rig.woken(), 0);
    }

    const SUBJECT: &str = "plugins/my_tool";

    fn ledger() -> Ledger {
        Ledger::load(&tempfile::tempdir().unwrap().keep())
    }

    /// A started wake of `kind` on `subject` at `now`, ended `done`.
    fn ran(ledger: &mut Ledger, kind: WakeKind, subject: &str, now: i64) {
        let id = ledger.started(kind, subject, "t", None, "s", "claude", now);
        ledger.ended(&id, WakeState::Done, None);
    }

    /// An event folds into its own subject's wake, one live or under 300 seconds old, and
    /// into no other's. The seventh start in an hour, whatever its subject, is skipped.
    #[test]
    fn an_event_folds_into_its_subjects_live_or_300_second_wake_and_a_seventh_an_hour_skips() {
        let mut ledger = ledger();
        ledger.started(WakeKind::Fault, SUBJECT, "t", None, "s", "claude", 0);
        assert_eq!(
            ledger.admit(WakeKind::Fault, SUBJECT, 10_000),
            Verdict::Fold
        );
        assert_eq!(
            ledger.admit(WakeKind::Fault, "plugins/other", 10_000),
            Verdict::Start
        );
        ledger.fold(SUBJECT);
        assert_eq!(ledger.rows[0].folded, 1);
        ran(&mut ledger, WakeKind::Watch, "desk/d1/watches/w1", 1_000);
        let at = |secs: i64| ledger.admit(WakeKind::Watch, "desk/d1/watches/w1", 1_000 + secs);
        assert_eq!(at(299), Verdict::Fold);
        assert_eq!(at(300), Verdict::Start);

        // An hour of none started before it.
        let base = 20_000;
        for one in 0..6 {
            let subject = format!("desk/d1/watches/w{one}");
            assert_eq!(
                ledger.admit(WakeKind::Watch, &subject, base + one),
                Verdict::Start
            );
            ran(&mut ledger, WakeKind::Watch, &subject, base + one);
        }
        assert_eq!(
            ledger.admit(WakeKind::Watch, "desk/d1/watches/w7", base + 60),
            Verdict::Skip(HOUR_CAP.to_string())
        );
        assert_eq!(
            ledger.admit(WakeKind::Watch, "desk/d1/watches/w7", base + HOUR_SECS + 6),
            Verdict::Start
        );
    }

    #[test]
    fn the_fourth_wake_in_a_day_skips_and_the_fifth_folds_into_it_and_a_watch_has_no_daily_cap() {
        let (mut ledger, mut watched) = (ledger(), ledger());
        for at in [0, 300, 600] {
            assert_eq!(ledger.admit(WakeKind::Fault, SUBJECT, at), Verdict::Start);
            ran(&mut ledger, WakeKind::Fault, SUBJECT, at);
        }
        // Past the hour, so the skip is a row of its own.
        let fourth = 600 + HOUR_SECS;
        let verdict = ledger.admit(WakeKind::Fault, SUBJECT, fourth);
        assert_eq!(verdict, Verdict::Skip(DAY_CAP.to_string()));
        ledger.skipped(WakeKind::Fault, SUBJECT, "t", None, DAY_CAP, fourth);
        assert_eq!(
            (
                ledger.rows.len(),
                ledger.rows[0].state,
                ledger.rows[0].why.as_deref()
            ),
            (4, WakeState::Skipped, Some(DAY_CAP))
        );
        assert_eq!(ledger.rows[0].session, None);
        let fifth = fourth + 300;
        assert_eq!(
            ledger.admit(WakeKind::Fault, SUBJECT, fifth),
            Verdict::Skip(DAY_CAP.to_string())
        );
        ledger.skipped(WakeKind::Fault, SUBJECT, "t", None, DAY_CAP, fifth);
        assert_eq!((ledger.rows.len(), ledger.rows[0].folded), (4, 1));
        assert_eq!(
            ledger.admit(WakeKind::Fault, SUBJECT, DAY_SECS + 1),
            Verdict::Start,
            "the first has left the day"
        );
        let watch = "desk/d1/watches/w1";
        for at in [0, 300, 600] {
            ran(&mut watched, WakeKind::Watch, watch, at);
        }
        assert_eq!(watched.admit(WakeKind::Watch, watch, 900), Verdict::Start);
        assert_eq!(
            watched.admit(WakeKind::Strategy, watch, 900),
            Verdict::Skip(DAY_CAP.to_string())
        );
    }

    /// The log is kept in its file, a row still running when it was written `stopped` by
    /// the next run, and holds the newest hundred.
    #[test]
    fn the_file_round_trips_a_running_row_stopped_and_keeps_the_newest_hundred() {
        let state = tempfile::tempdir().unwrap().keep();
        let mut ledger = Ledger::load(&state);
        ran(&mut ledger, WakeKind::Watch, "desk/d1/watches/w1", 0);
        ledger.started(WakeKind::Fault, SUBJECT, "t", Some("d1"), "s2", "codex", 5);
        let before = ledger.rows.clone();
        let mut again = Ledger::load(&state);
        assert_eq!(again.rows[1], before[1]);
        assert_eq!(
            (again.rows[0].state, again.rows[0].why.as_deref()),
            (WakeState::Stopped, Some(RESTARTED))
        );
        assert_eq!(again.rows[0].session.as_deref(), Some("s2"));

        for at in 0..(KEPT as i64 + 5) {
            ran(
                &mut again,
                WakeKind::Watch,
                &format!("desk/d1/watches/w{at}"),
                at,
            );
        }
        assert_eq!(again.rows.len(), KEPT);
        assert_eq!(again.rows[0].at_utc, KEPT as i64 + 4);
    }

    #[test]
    fn an_unreadable_file_is_moved_aside() {
        let state = tempfile::tempdir().unwrap().keep();
        std::fs::write(state.join(FILE), "not json").unwrap();
        let ledger = Ledger::load(&state);
        assert!(ledger.rows.is_empty());
        assert_eq!(
            std::fs::read_to_string(state.join("agent-wakes.json.bad")).unwrap(),
            "not json"
        );
        assert!(!state.join(FILE).exists());
    }

    /// `read/agent/wakes` counts the unread, and `agent/wakes/read` marks the ids it is
    /// handed, every row with none, framing `agent/wakes`; an id no row has marks nothing.
    #[test]
    fn the_routes_read_the_log_and_mark_it_read() {
        let state = tempfile::tempdir().unwrap().keep();
        let rig = Rig::new();
        let wakes = Wakes::new(
            &state,
            rig.seams(),
            rig.runtime.handle().clone(),
            Stamper::booted(),
        );
        let mut frames = wakes.changes.subscribe();
        for subject in ["desk/d1/watches/w1", "desk/d1/watches/w2"] {
            ran(
                &mut wakes.ledger.lock().unwrap(),
                WakeKind::Watch,
                subject,
                0,
            );
        }
        let request = |method: &str, path: &str, body: &str| {
            super::super::in_process(
                method,
                path.to_string(),
                body.as_bytes().to_vec(),
                taji_plugin::Scope::Local,
            )
        };
        let unread = || {
            let read = wakes
                .route(&request("GET", "/read/agent/wakes", ""))
                .unwrap();
            let log: serde_json::Value = serde_json::from_slice(&read.body).unwrap();
            (read.status, log["unread"].clone())
        };
        let mut marked = |body: &str| {
            let marked = wakes
                .route(&request("POST", "/verb/agent/wakes/read", body))
                .unwrap();
            assert_eq!(
                marked.status,
                200,
                "{}",
                String::from_utf8_lossy(&marked.body)
            );
            assert!(matches!(
                frames.try_recv(),
                Ok(super::super::ws::Stamped(_, ModelEvent::Changed { path })) if path == "agent/wakes"
            ));
        };
        assert_eq!(unread(), (200, json!(2)));

        let first = rows(&wakes)[1].id.clone();
        marked(&json!({ "ids": [first] }).to_string());
        assert_eq!(unread(), (200, json!(1)));
        assert!(rows(&wakes)[1].read);

        let refused = wakes
            .route(&request(
                "POST",
                "/verb/agent/wakes/read",
                r#"{"ids":["nope"]}"#,
            ))
            .unwrap();
        assert_eq!(refused.status, 404);
        let body: Value = serde_json::from_slice(&refused.body).unwrap();
        assert_eq!(body["reason"], "no wake nope");
        assert_eq!(unread(), (200, json!(1)), "a refused read marks none");

        marked("");
        assert_eq!(unread(), (200, json!(0)));
        assert!(wakes.route(&request("GET", "/read/agent", "")).is_none());
    }
}
