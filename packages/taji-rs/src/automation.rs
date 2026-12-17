//! An automation's runtime: an armed child's `main` speaks
//! `taji-automation/1` on stdio through [`Program::start`], and a process
//! plugin trades one of its `process` rows through [`Cx::automation`](crate::Cx::automation).
//! Both give a [`Lane`], whose asks run inside a [`Lane::turn`]: a `park`
//! from the kernel waits for the turn in progress to end, then reaches
//! [`Program::on_park`] and is answered; a `seated` runs
//! [`Program::on_seated`] in a turn of its own, then is answered. An
//! answer's shape is the kernel's; an order, a position, a fact's row, a bar
//! and a discrepancy policy are its JSON as it is.
//!
//! A place names an [`Intent`] of a [`Decided`] alone: [`Turn::decide`]
//! records the decision and its intents in the lane's state directory
//! before it asks, and each intent placed is marked there, so a program
//! restarted re-sends the same decision and intent ids from
//! [`Lane::pending`]; the kernel answers a decision's first stamp again and
//! places no intent twice. [`Lane::feed`] resumes after the last fact it
//! yielded, its cursor kept there too. The state directory is `taji-sdk/`
//! in `HOME` (an armed child's row state), and for a plugin's automation
//! `taji-sdk/<hex of desk/name>/` in the plugin's `HOME`.
//!
//! Each refusal is an [`Error`] by its word: `403 lane`, `409 side`,
//! `409 held`, `409 parked`, `400 bad_ask`, `409 replaced` (a feed's end),
//! and the door's.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

use rust_decimal::Decimal;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::Refusal;
use crate::serve::{self, Hub, lock, parse_refusal, send};

/// The armed child's hello word.
pub const PROTOCOL: &str = "taji-automation/1";

/// A place in the row's own stream of facts: after its first `n` rows,
/// `at` row `n`'s instant (`None` iff `n` is 0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub n: u64,
    pub at: Option<String>,
}

/// The side of the paper/live line the row was armed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Paper,
    Sim,
    Live,
}

/// The row's per-source gate rules, `position_limits` keyed by underlying.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caps {
    pub notional_cap: Decimal,
    pub max_contracts: Decimal,
    pub max_future_contracts: Decimal,
    pub max_intents_per_minute: u32,
    pub max_ref_price_age_ms: i64,
    pub position_limits: BTreeMap<String, Decimal>,
}

/// What a row may place: `classes` are `[orders]` words (`equity`), `kinds`
/// order words (`limit`, `stop_limit`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orders {
    pub classes: Vec<String>,
    pub kinds: Vec<String>,
    pub reprice: bool,
}

/// What the kernel tells a lane once a trading root is seated, and in an
/// armed child's hello.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seated {
    /// `seat:<desk>/<plugin>/<name>`.
    pub key: String,
    pub desk: String,
    pub name: String,
    /// The account's handle.
    pub account: String,
    pub side: Side,
    /// Whether the row trades now; `why` says why not.
    pub bound: bool,
    pub why: Option<String>,
    pub orders: Orders,
    /// Data products, `bars` among them where the row reads bars.
    pub reads: Vec<String>,
    pub caps: Caps,
    /// Where the row's facts stood at the last seat. Not this lane's cursor:
    /// a restarted child is told the last seat's, facts it saw included.
    pub through: Mark,
    /// Each decision journaled and not all placed: finish it under its id,
    /// or decide anew.
    pub open: Vec<Open>,
    /// `<desk>/<name>`, on a plugin lane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation: Option<String>,
}

/// A decision a [`Seated`] names open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Open {
    pub decision: String,
    pub placed: Vec<String>,
    pub unplaced: Vec<String>,
}

/// The kernel's answer to an armed child's hello.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Hello {
    /// The plugin API version.
    pub taji: String,
    /// The row's parameters as armed.
    pub params: Value,
    /// Absent where the kernel holds no row for the lane now.
    #[serde(default)]
    pub seated: Option<Seated>,
}

/// A `park`: answered once the lane's turn in progress has ended and
/// [`Program::on_park`] has returned. Until the next `seated` every ask is
/// refused [`Error::Parked`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Park {
    /// The time the kernel gives every lane together to park.
    pub deadline_ms: u64,
    /// `<desk>/<name>`, on a plugin lane.
    #[serde(default)]
    pub automation: Option<String>,
}

/// A `place`'s answer. An outcome other than `Accepted` placed nothing at
/// the venue.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Placed {
    pub intent_id: String,
    pub outcome: Submitted,
    /// Taji holds it until its `activate` rule passes; nothing was sent.
    pub held: bool,
}

/// What the account's actor did with a place.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub enum Submitted {
    Accepted {
        intent_id: String,
    },
    /// Refused before the venue, its reason as the kernel says it: no order exists.
    Rejected(Value),
    WireRejected {
        intent_id: String,
        reason: Value,
    },
}

/// A `cancel`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub enum Cancelled {
    Canceled,
    FilledInstead,
    ExitsWithdrawn,
    /// Its terminal state (`Filled`, `Rejected`, `Expired`).
    AlreadyTerminal(String),
    /// No terminal within the cancel's wait: the order may still work.
    Unresolved {
        reason: String,
    },
    /// The venue did not take the cancel: the order works as before.
    Refused {
        reason: String,
    },
}

/// A `reprice`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub enum Repriced {
    Replaced { new_order_id: String },
    AlreadyTerminal(String),
    NotReplaced { reason: String },
    NotReplaceable { detail: String },
    Unresolved { reason: String },
}

/// A tranche's exit leg a reprice moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Leg {
    Take,
    Stop,
}

/// What the row stands on in its account.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Facts {
    pub positions: Vec<Value>,
    /// Its working orders' intent ids.
    pub working: Vec<String>,
    /// `(claim key, owner)` of every other owner, on its listed underlyings.
    pub claims: Vec<(String, String)>,
    pub unowned: Vec<Value>,
    /// The mark after the last row read: a feed after it delivers every later fact.
    pub through: Mark,
}

/// The venue's positions on the row's listed underlyings.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Sight {
    pub listed_at: String,
    pub positions: Vec<Value>,
}

/// One fact of the row's own feed: a fill, an order's end, an adjusted
/// position, or its halt state (`{"Halt": {latched, held, breaks}}`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Fed {
    /// The mark after it.
    pub at: Mark,
    pub fact: Value,
}

/// A [`Lane::bars`] read: `symbol`'s (`equity:SPY`) bars at `timeframe`
/// (`1m`, `D`), warmed from the store from `from`, UTC seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BarsAsk {
    symbol: String,
    timeframe: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<i64>,
}

impl BarsAsk {
    /// `symbol`'s bars at `timeframe`, from now.
    pub fn of(symbol: impl Into<String>, timeframe: impl Into<String>) -> Self {
        Self {
            symbol: symbol.into(),
            timeframe: timeframe.into(),
            from: None,
        }
    }

    /// The store's bars from `t`, UTC seconds, first.
    #[must_use]
    pub fn from(mut self, t: i64) -> Self {
        self.from = Some(t);
        self
    }
}

/// One line of a [`Lane::bars`] feed.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum BarsLine {
    /// A stored or streamed bar; `lag_ms` past its window's end.
    Bar {
        bar: Value,
        forming: bool,
        lag_ms: i64,
    },
    /// A part refused (`missing` from the store) or a lapsed stream.
    State { state: BarsState, why: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarsState {
    Refused,
    Lapsed,
}

/// Who trades a proposed row: an armed child the kernel starts, or the
/// plugin's own process (paper and sim, approvals off).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runner {
    Child,
    Process,
}

/// When a row may act.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hours {
    Rth,
    Extended,
    All,
}

/// A `propose` or `check` body: an automation for you to arm in Taji's window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub desk: String,
    /// `^[a-z][a-z0-9_]{0,31}$`.
    pub name: String,
    /// The account's handle.
    pub account: String,
    pub runner: Runner,
    /// A `child` row's program, `code/<path>` or `data/<path>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// At most 64 KiB as JSON; an armed child reads them in its [`Hello`].
    pub params: Map<String, Value>,
    pub caps: Caps,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hours: Option<Hours>,
    /// An RFC 3339 instant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires: Option<String>,
    pub capital_usd: Decimal,
    /// Data products the row reads (`bars`).
    pub reads: Vec<String>,
    pub orders: Orders,
    /// The plugin's own words under its arm form, at most 4 KiB.
    pub says: String,
}

/// A `propose`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Proposed {
    /// `seat:<desk>/<plugin>/<name>`.
    pub key: String,
    /// `proposed`.
    pub state: String,
    /// The arm form's digest, which an arm posts.
    pub digest: String,
}

/// One reason a `check` names an arm would be refused now.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Unarmable {
    pub error: String,
    pub reason: String,
}

/// A refusal of an order ask, by its word; each holds the kernel's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// `403 lane`: no row of this lane's armed under that name, or the row
    /// is another runner's.
    Lane(Refusal),
    /// `403 orders`: the plugin declares no `[orders]`, or is not running.
    Orders(Refusal),
    /// `409 side`: a live row, or an account now on another side.
    Side(Refusal),
    /// `409 held`: the row is held; it may read.
    Held(Refusal),
    /// `409 parked`: no trading root is seated; ask again after `seated`.
    Parked(Refusal),
    /// `400 bad_ask`: a body off its shape.
    BadAsk(Refusal),
    /// `409 undecided`: no decision of the row's names the intent.
    Undecided(Refusal),
    /// `409 undeclared`: an order kind or class, or a reprice, the row does not declare.
    Undeclared(Refusal),
    /// `409 protective`: a protected entry that filled; place a close.
    Protective(Refusal),
    /// `409 decision`: the decision id names other intents.
    Decision(Refusal),
    /// `403 not_granted`: a read the row does not declare.
    NotGranted(Refusal),
    /// `409 cursor`: a feed's `after` the stream does not hold, as its end.
    Cursor(Refusal),
    /// `409 proposal`: what an arm of the proposal would meet.
    Proposal(Refusal),
    /// `409 replaced`: the feed's row opened another of its kind, which ended it.
    Replaced(Refusal),
    /// Any other: a gate's refusal, a disk's, the kernel's.
    Other(Refusal),
}

impl Error {
    /// The refusal as the kernel said it.
    pub fn refusal(&self) -> &Refusal {
        match self {
            Self::Lane(r)
            | Self::Orders(r)
            | Self::Side(r)
            | Self::Held(r)
            | Self::Parked(r)
            | Self::BadAsk(r)
            | Self::Undecided(r)
            | Self::Undeclared(r)
            | Self::Protective(r)
            | Self::Decision(r)
            | Self::NotGranted(r)
            | Self::Cursor(r)
            | Self::Proposal(r)
            | Self::Replaced(r)
            | Self::Other(r) => r,
        }
    }

    pub(crate) fn of(r: Refusal) -> Self {
        let by: fn(Refusal) -> Self = match (r.status, r.error.as_str()) {
            (403, "lane") => Self::Lane,
            (403, "orders") => Self::Orders,
            (409, "side") => Self::Side,
            (409, "held") => Self::Held,
            (409, "parked") => Self::Parked,
            (400, "bad_ask") => Self::BadAsk,
            (409, "undecided") => Self::Undecided,
            (409, "undeclared") => Self::Undeclared,
            (409, "protective") => Self::Protective,
            (409, "decision") => Self::Decision,
            (403, "not_granted") => Self::NotGranted,
            (409, "cursor") => Self::Cursor,
            (409, "proposal") => Self::Proposal,
            (409, "replaced") => Self::Replaced,
            _ => Self::Other,
        };
        by(r)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let r = self.refusal();
        write!(f, "{} {}: {}", r.status, r.error, r.reason)
    }
}

impl std::error::Error for Error {}

/// A decision to make before any of its orders is placed: its id, the
/// program's own, names it across restarts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    id: String,
    decision: String,
    detail: Value,
    intents: Vec<Intent>,
    /// Intents placed: a place answered.
    #[serde(default)]
    placed: Vec<String>,
}

/// One order of a decision, under the intent id minted for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Intent {
    decision: String,
    intent: String,
    order: Value,
}

impl Intent {
    /// Its intent id.
    pub fn id(&self) -> &str {
        &self.intent
    }

    /// Its decision's id.
    pub fn decision(&self) -> &str {
        &self.decision
    }

    /// Its order, as the kernel's `OrderKind` JSON.
    pub fn order(&self) -> &Value {
        &self.order
    }
}

impl Decision {
    /// Decision `id`, its word `decision` (`buy`), with no orders yet.
    pub fn new(id: impl Into<String>, decision: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            decision: decision.into(),
            detail: Value::Null,
            intents: Vec::new(),
            placed: Vec::new(),
        }
    }

    /// What the program journals with it.
    #[must_use]
    pub fn detail(mut self, detail: Value) -> Self {
        self.detail = detail;
        self
    }

    /// `order`, the kernel's `OrderKind` JSON, under a new intent id.
    #[must_use]
    pub fn order(mut self, order: Value) -> Self {
        self.intents.push(Intent {
            decision: self.id.clone(),
            intent: mint(),
            order,
        });
        self
    }

    /// Its id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Its intents' ids, in order.
    pub fn intent_ids(&self) -> impl Iterator<Item = &str> {
        self.intents.iter().map(Intent::id)
    }
}

/// A decision the kernel stamped: only its intents can be placed.
#[derive(Debug, Clone, PartialEq)]
pub struct Decided {
    decision: Decision,
    at: String,
}

impl Decided {
    /// Its id.
    pub fn id(&self) -> &str {
        &self.decision.id
    }

    /// The kernel's stamp: the first one, for a decision sent again.
    pub fn at(&self) -> &str {
        &self.at
    }

    /// Every intent, in order.
    pub fn intents(&self) -> &[Intent] {
        &self.decision.intents
    }

    /// The intents no place was answered for when it was decided.
    pub fn unplaced(&self) -> impl Iterator<Item = &Intent> {
        (self.decision.intents.iter()).filter(|i| !self.decision.placed.contains(&i.intent))
    }
}

/// An intent id: a UUID v4 from the process's random hasher keys, which
/// the OS seeds, and a count.
fn mint() -> String {
    static MINTED: AtomicU64 = AtomicU64::new(0);
    let n = MINTED.fetch_add(1, Ordering::Relaxed);
    let half = |salt: u64| {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(n);
        h.write_u64(salt);
        h.write_u32(std::process::id());
        h.finish()
    };
    let mut b = ((u128::from(half(0)) << 64) | u128::from(half(1))).to_be_bytes();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// A lane's decisions and feed cursor on disk: `decisions/<hex id>.json`
/// and `cursor.json`, each replaced whole.
struct Store {
    dir: PathBuf,
}

fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

fn disk(what: &str, e: &std::io::Error) -> Error {
    Error::Other(Refusal::new(500, "disk", format!("{what}: {e}")))
}

impl Store {
    fn decision(&self, id: &str) -> PathBuf {
        self.dir.join("decisions").join(format!("{}.json", hex(id)))
    }

    fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    fn write(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
        let dir = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let tmp = path.with_extension("tmp");
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(&serde_json::to_vec(value).map_err(std::io::Error::other)?)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    }

    /// `d` as recorded: the record already kept for its id where its intents
    /// are `d`'s, else `d` written now.
    fn record(&self, d: &Decision) -> Result<Decision, Error> {
        let path = self.decision(&d.id);
        if let Some(kept) = Self::read::<Decision>(&path) {
            if kept.intents == d.intents {
                return Ok(kept);
            }
            return Err(Error::Decision(Refusal::new(
                409,
                "decision",
                format!(
                    "decision {} is recorded with other intents: send it from Lane::pending, or Lane::forget it",
                    d.id
                ),
            )));
        }
        Self::write(&path, d).map_err(|e| disk("its decision's record", &e))?;
        Ok(d.clone())
    }

    /// `intent` of decision `id` placed; the record goes once all are.
    fn placed(&self, id: &str, intent: &str) -> std::io::Result<()> {
        let path = self.decision(id);
        let Some(mut kept) = Self::read::<Decision>(&path) else {
            return Ok(());
        };
        if !kept.placed.iter().any(|p| p == intent) {
            kept.placed.push(intent.to_owned());
        }
        if (kept.intents.iter()).all(|i| kept.placed.contains(&i.intent)) {
            return std::fs::remove_file(&path);
        }
        Self::write(&path, &kept)
    }

    fn pending(&self) -> Vec<Decision> {
        let Ok(entries) = std::fs::read_dir(self.dir.join("decisions")) else {
            return Vec::new();
        };
        let mut pending: Vec<Decision> = (entries.flatten())
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| Self::read(&e.path()))
            .collect();
        pending.sort_by(|a, b| a.id.cmp(&b.id));
        pending
    }

    fn cursor(&self) -> Option<Mark> {
        Self::read(&self.dir.join("cursor.json"))
    }

    fn keep(&self, mark: &Mark) -> std::io::Result<()> {
        Self::write(&self.dir.join("cursor.json"), mark)
    }
}

/// One automation's state in this process: its turns, its store, the last
/// `seated` it was told.
pub(crate) struct Row {
    automation: Option<String>,
    store: Store,
    turn: Mutex<()>,
    /// Parks and seats waiting for the turn: no new turn starts meanwhile.
    waiting: Mutex<u32>,
    left: Condvar,
    seated: Mutex<Option<Seated>>,
}

impl Row {
    fn new(automation: Option<&str>) -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let mut dir = home.join("taji-sdk");
        if let Some(automation) = automation {
            dir.push(hex(automation));
        }
        Self {
            automation: automation.map(str::to_owned),
            store: Store { dir },
            turn: Mutex::new(()),
            waiting: Mutex::new(0),
            left: Condvar::new(),
            seated: Mutex::new(None),
        }
    }

    /// `f` once the turn in progress has ended, ahead of any turn not begun.
    fn between_turns<T>(&self, f: impl FnOnce() -> T) -> T {
        *lock(&self.waiting) += 1;
        let turn = lock(&self.turn);
        let done = f();
        drop(turn);
        *lock(&self.waiting) -= 1;
        self.left.notify_all();
        done
    }
}

/// One automation's asks, feeds and decisions: an armed child's from
/// [`Program::start`], a plugin's `process` row's from
/// [`Cx::automation`](crate::Cx::automation). Clones share it.
#[derive(Clone)]
pub struct Lane {
    hub: Arc<Hub>,
    row: Arc<Row>,
}

impl Lane {
    pub(crate) fn of(hub: &Arc<Hub>, automation: Option<&str>) -> Self {
        let row = lock(&hub.rows)
            .entry(automation.unwrap_or_default().to_owned())
            .or_insert_with(|| Arc::new(Row::new(automation)))
            .clone();
        Self {
            hub: hub.clone(),
            row,
        }
    }

    /// Runs `f` as one turn: a `park` waits for it to end. A turn runs only
    /// one at a time; `f` takes no turn of its own.
    pub fn turn<T>(&self, f: impl FnOnce(&Turn) -> T) -> T {
        let mut waiting = lock(&self.row.waiting);
        while *waiting > 0 {
            waiting =
                (self.row.left.wait(waiting)).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        drop(waiting);
        let _turn = lock(&self.row.turn);
        f(&Turn { lane: self })
    }

    /// The last `seated` the kernel told the lane, a hello's included.
    pub fn seated(&self) -> Option<Seated> {
        lock(&self.row.seated).clone()
    }

    /// Each decision recorded and not all placed, as it was first decided:
    /// [`Turn::decide`] it again, then place [`Decided::unplaced`].
    pub fn pending(&self) -> Vec<Decision> {
        self.row.store.pending()
    }

    /// Decision `id`'s record dropped: a decision the program abandons.
    ///
    /// # Errors
    /// The disk's, where its record stays.
    pub fn forget(&self, id: &str) -> Result<(), Error> {
        match std::fs::remove_file(self.row.store.decision(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(disk("its record", &e)),
            _ => Ok(()),
        }
    }

    /// The row's own facts after the last one this lane yielded (from the
    /// stream's start the first time), each yielded once: the cursor is kept
    /// before a fact is yielded.
    ///
    /// # Errors
    /// The lane's refusals. A cursor the journal moved under is the feed's
    /// end, [`FactFeed::ended`] [`Error::Cursor`]: read [`Turn::facts`] and
    /// feed after its `through`.
    pub fn feed(&self) -> Result<FactFeed, Error> {
        self.feed_after(self.row.store.cursor())
    }

    /// The row's own facts after `after` (`None`: the stream's start); the
    /// cursor kept from here on as [`Self::feed`]'s. The kernel holds one
    /// feed a row: the row's next ends this one [`Error::Replaced`].
    ///
    /// # Errors
    /// As [`Self::feed`].
    pub fn feed_after(&self, after: Option<Mark>) -> Result<FactFeed, Error> {
        let (n, rx) = (self.hub)
            .order("feed", self.body(json!({ "after": after })))
            .map_err(Error::of)?;
        Ok(FactFeed {
            lane: self.clone(),
            n,
            rx,
            ended: None,
        })
    }

    /// `ask`'s bars, where the row declares bars. The kernel holds one bars
    /// feed a row: the row's next ends this one [`Error::Replaced`].
    ///
    /// # Errors
    /// [`Error::NotGranted`] for a row that reads no bars; the lane's refusals.
    pub fn bars(&self, ask: &BarsAsk) -> Result<BarsFeed, Error> {
        let body = serde_json::to_value(ask).unwrap_or(Value::Null);
        let (n, rx) = (self.hub)
            .order("bars", self.body(body))
            .map_err(Error::of)?;
        Ok(BarsFeed {
            hub: self.hub.clone(),
            n,
            rx,
            ended: None,
        })
    }

    /// `body` naming the lane's automation, on a plugin lane.
    fn body(&self, mut body: Value) -> Value {
        if let (Some(automation), Value::Object(members)) = (&self.row.automation, &mut body) {
            members.insert("automation".into(), automation.clone().into());
        }
        body
    }

    fn ask<T: DeserializeOwned>(&self, kind: &str, body: Value) -> Result<T, Error> {
        asked(&self.hub, kind, self.body(body))
    }
}

/// `kind` asked with `body`, its answer as `T`.
pub(crate) fn asked<T: DeserializeOwned>(hub: &Hub, kind: &str, body: Value) -> Result<T, Error> {
    let ok = hub.ask(kind, body).map_err(Error::of)?;
    T::deserialize(&ok).map_err(|e| {
        Error::Other(Refusal::new(
            502,
            "bad_answer",
            format!("the kernel's `{kind}` answer is off its shape: {e}"),
        ))
    })
}

/// `value` as an ask's body.
pub(crate) fn body(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// A lane's asks inside one turn.
pub struct Turn<'a> {
    lane: &'a Lane,
}

impl Turn<'_> {
    /// Journals `d` at the kernel's clock before any of its orders is
    /// placed, its record kept first: sent again, it answers the first stamp.
    ///
    /// # Errors
    /// [`Error::Decision`] for an id recorded or journaled with other
    /// intents; the lane's refusals.
    pub fn decide(&self, d: &Decision) -> Result<Decided, Error> {
        #[derive(Deserialize)]
        struct At {
            at: String,
        }
        let d = self.lane.row.store.record(d)?;
        let intents: Vec<&str> = d.intent_ids().collect();
        let At { at } = self.lane.ask(
            "decide",
            json!({ "id": d.id, "intents": intents, "decision": d.decision, "detail": d.detail }),
        )?;
        Ok(Decided { decision: d, at })
    }

    /// Places `intent`; one placed already is answered as it was, nothing
    /// placed again. Once answered it is marked placed in its record.
    ///
    /// # Errors
    /// [`Error::Undecided`], [`Error::Undeclared`], [`Error::Side`],
    /// [`Error::Parked`], [`Error::Held`]; the gate's words as [`Error::Other`].
    pub fn place(&self, intent: &Intent) -> Result<Placed, Error> {
        let placed: Placed = self.lane.ask(
            "place",
            json!({ "decision": intent.decision, "intent": intent.intent, "order": intent.order }),
        )?;
        if let Err(e) = self.lane.row.store.placed(&intent.decision, &intent.intent) {
            eprintln!(
                "taji-sdk: {} is placed but not marked so: a restart sends it again ({e})",
                intent.intent
            );
        }
        Ok(placed)
    }

    /// Cancels the row's own `intent`.
    ///
    /// # Errors
    /// [`Error::Held`], [`Error::Protective`]; the lane's refusals.
    pub fn cancel(&self, intent: &str) -> Result<Cancelled, Error> {
        self.lane.ask("cancel", json!({ "intent": intent }))
    }

    /// Reprices the row's own `intent`: its entry, or `at` a tranche's leg.
    ///
    /// # Errors
    /// [`Error::Undeclared`] where the row never reprices; [`Error::Held`].
    pub fn reprice(
        &self,
        intent: &str,
        at: Option<(usize, Leg)>,
        price: Decimal,
    ) -> Result<Repriced, Error> {
        let mut body = json!({ "intent": intent, "price": price });
        if let Some(at) = at {
            body["at"] = json!(at);
        }
        self.lane.ask("reprice", body)
    }

    /// Journals the row's discrepancy policy, the kernel's
    /// `DiscrepancyPolicy` JSON.
    ///
    /// # Errors
    /// The lane's refusals.
    pub fn policy(&self, policy: &Value) -> Result<(), Error> {
        self.lane
            .ask::<Value>("policy", json!({ "policy": policy }))
            .map(drop)
    }

    /// What the row stands on in its account now.
    ///
    /// # Errors
    /// The lane's refusals.
    pub fn facts(&self) -> Result<Facts, Error> {
        self.lane.ask("facts", json!({}))
    }

    /// The venue's positions on the row's listed underlyings, from a pass
    /// begun within 10 s.
    ///
    /// # Errors
    /// The lane's refusals.
    pub fn sight(&self) -> Result<Sight, Error> {
        self.lane.ask("sight", json!({}))
    }

    /// The lane this turn is of.
    pub fn lane(&self) -> &Lane {
        self.lane
    }
}

/// The row's facts, from [`Lane::feed`]: each kept as the cursor before it
/// is yielded. Dropped, it unsubscribes.
pub struct FactFeed {
    lane: Lane,
    n: u64,
    rx: Receiver<Value>,
    ended: Option<Error>,
}

impl FactFeed {
    /// The kernel's end of the feed (`409 parked` as a root drops,
    /// [`Error::Cursor`], [`Error::Replaced`]); `None` while open.
    pub fn ended(&self) -> Option<&Error> {
        self.ended.as_ref()
    }
}

impl Iterator for FactFeed {
    type Item = Fed;

    fn next(&mut self) -> Option<Fed> {
        if self.ended.is_some() {
            return None;
        }
        let msg = self.rx.recv().ok()?;
        if let Some(end) = msg.get("end") {
            self.ended = Some(Error::of(parse_refusal(end)));
            return None;
        }
        let fed = match Fed::deserialize(&msg) {
            Ok(fed) => fed,
            Err(e) => {
                self.ended = Some(Error::Other(Refusal::new(
                    502,
                    "bad_answer",
                    format!("the kernel's fact is off its shape: {e}"),
                )));
                self.lane.hub.unsubscribe(self.n);
                return None;
            }
        };
        if let Err(e) = self.lane.row.store.keep(&fed.at) {
            eprintln!(
                "taji-sdk: the feed's cursor was not kept: a restart yields this fact again ({e})"
            );
        }
        Some(fed)
    }
}

impl Drop for FactFeed {
    fn drop(&mut self) {
        self.lane.hub.unsubscribe(self.n);
    }
}

/// A row's bars, from [`Lane::bars`]. Dropped, it unsubscribes.
pub struct BarsFeed {
    hub: Arc<Hub>,
    n: u64,
    rx: Receiver<Value>,
    ended: Option<Error>,
}

impl BarsFeed {
    /// The kernel's end of the feed ([`Error::Replaced`], `503 lapsed`);
    /// `None` while open.
    pub fn ended(&self) -> Option<&Error> {
        self.ended.as_ref()
    }
}

impl Iterator for BarsFeed {
    type Item = BarsLine;

    fn next(&mut self) -> Option<BarsLine> {
        if self.ended.is_some() {
            return None;
        }
        let msg = self.rx.recv().ok()?;
        if let Some(end) = msg.get("end") {
            self.ended = Some(Error::of(parse_refusal(end)));
            return None;
        }
        match BarsLine::deserialize(&msg) {
            Ok(line) => Some(line),
            Err(e) => {
                self.ended = Some(Error::Other(Refusal::new(
                    502,
                    "bad_answer",
                    format!("the kernel's bars line is off its shape: {e}"),
                )));
                self.hub.unsubscribe(self.n);
                None
            }
        }
    }
}

impl Drop for BarsFeed {
    fn drop(&mut self) {
        self.hub.unsubscribe(self.n);
    }
}

pub(crate) type ParkFn = dyn Fn(&Park) + Send + Sync;
pub(crate) type SeatedFn = dyn Fn(&Turn, &Seated) + Send + Sync;

/// What runs a lane's `park` and `seated`.
#[derive(Default)]
pub(crate) struct Hooks {
    pub(crate) park: Option<Box<ParkFn>>,
    pub(crate) seated: Option<Box<SeatedFn>>,
}

/// A `park` or `seated` call; a hello's `seated` has no id and no answer,
/// and says when its `on_seated` has run.
pub(crate) enum Called {
    Park(u64, Value),
    Seated(u64, Value),
    Greeted(Box<Seated>, Sender<()>),
}

impl Called {
    /// Call `id`'s, where `msg` is a `park` or a `seated`.
    pub(crate) fn of(id: u64, msg: &Value) -> Option<Self> {
        if let Some(park) = msg.get("park") {
            return Some(Self::Park(id, park.clone()));
        }
        msg.get("seated")
            .map(|seated| Self::Seated(id, seated.clone()))
    }
}

/// The thread that runs each `park` and `seated`, one at a time, in order.
pub(crate) fn calls(hub: Arc<Hub>, hooks: Hooks) -> Sender<Called> {
    let (tx, rx) = channel::<Called>();
    std::thread::spawn(move || {
        for called in rx {
            match called {
                Called::Park(id, body) => {
                    let answer = Park::deserialize(&body).map(|park| {
                        let lane = Lane::of(&hub, park.automation.as_deref());
                        lane.row.between_turns(|| {
                            if let Some(f) = &hooks.park
                                && catch_unwind(AssertUnwindSafe(|| f(&park))).is_err()
                            {
                                eprintln!("taji-sdk: on_park panicked");
                            }
                        });
                    });
                    answer_call(&hub, id, "park", answer);
                }
                Called::Seated(id, body) => {
                    let answer =
                        Seated::deserialize(&body).map(|seated| seat(&hub, &hooks, seated));
                    answer_call(&hub, id, "seated", answer);
                }
                Called::Greeted(seated, ran) => {
                    seat(&hub, &hooks, *seated);
                    let _ = ran.send(());
                }
            }
        }
    });
    tx
}

/// `seated` kept as its lane's last, then told to `on_seated` between turns.
fn seat(hub: &Arc<Hub>, hooks: &Hooks, seated: Seated) {
    let lane = Lane::of(hub, seated.automation.as_deref());
    *lock(&lane.row.seated) = Some(seated.clone());
    lane.row.between_turns(|| {
        if let Some(f) = &hooks.seated
            && catch_unwind(AssertUnwindSafe(|| f(&Turn { lane: &lane }, &seated))).is_err()
        {
            eprintln!("taji-sdk: on_seated panicked");
        }
    });
}

fn answer_call(hub: &Hub, id: u64, kind: &str, answer: Result<(), serde_json::Error>) {
    send(
        &hub.out,
        &match answer {
            Ok(()) => json!({ "id": id, "ok": null }),
            Err(e) => json!({ "id": id, "refusal": {
                "status": 400, "error": "bad_ask",
                "reason": format!("a `{kind}` call is off its shape: {e}"),
            } }),
        },
    );
}

/// An armed child's program: its hooks, then [`Self::start`].
#[derive(Default)]
pub struct Program {
    hooks: Hooks,
}

impl Program {
    pub fn new() -> Self {
        Self::default()
    }

    /// Told each `park` once the turn in progress has ended; the call is
    /// answered when `f` returns. A park's deadline is 30 s for every lane together.
    #[must_use]
    pub fn on_park(mut self, f: impl Fn(&Park) + Send + Sync + 'static) -> Self {
        self.hooks.park = Some(Box::new(f));
        self
    }

    /// Told the hello's `seated` before [`Self::start`] returns, and each
    /// `seated` call, in a turn of its own, answered when `f` returns: finish
    /// or drop each `open` decision here, and declare the row's policy.
    #[must_use]
    pub fn on_seated(mut self, f: impl Fn(&Turn, &Seated) + Send + Sync + 'static) -> Self {
        self.hooks.seated = Some(Box::new(f));
        self
    }

    /// Says `taji-automation/1`'s hello on stdio and reads the kernel's
    /// answer; from then on a thread reads the kernel's lines, and the
    /// process exits 0 when the kernel closes stdin. Exits 1, saying why on
    /// stderr, where the first line is not the kernel's hello.
    pub fn start(self) -> (Lane, Hello) {
        let out = serve::writer(serve::protocol_out());
        send(&out, &json!({ "hello": PROTOCOL }));
        let mut buf = Vec::new();
        let first = serve::next_line(&mut std::io::stdin().lock(), &mut buf)
            .ok()
            .flatten()
            .unwrap_or_default();
        let hello = serde_json::from_str::<Value>(&first)
            .ok()
            .filter(|h| h["hello"] == PROTOCOL)
            .and_then(|h| Hello::deserialize(&h).ok())
            .unwrap_or_else(|| {
                serve::quit(&format!(
                    "the kernel's first line is not its hello: {first}"
                ))
            });
        let hub = Arc::new(Hub::new(out));
        let lane = Lane::of(&hub, None);
        let calls = calls(hub.clone(), self.hooks);
        let greeted = hello.seated.as_ref().map(|seated| {
            let (ran, done) = channel();
            let _ = calls.send(Called::Greeted(Box::new(seated.clone()), ran));
            done
        });
        let reader = hub.clone();
        std::thread::spawn(move || read(&reader, &calls));
        if let Some(done) = greeted {
            let _ = done.recv();
        }
        (lane, hello)
    }
}

/// The kernel's lines after the hello, until it closes stdin.
fn read(hub: &Arc<Hub>, calls: &Sender<Called>) -> ! {
    let mut stdin = std::io::stdin().lock();
    let mut buf = Vec::new();
    loop {
        let line = match serve::next_line(&mut stdin, &mut buf) {
            Ok(Some(line)) => line,
            Ok(None) => std::process::exit(0),
            Err(why) => serve::quit(&why),
        };
        let msg = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => msg,
            Err(e) => {
                eprintln!("taji-sdk: the kernel sent a line that is not JSON ({e}): {line}");
                continue;
            }
        };
        let Some(id) = msg["id"].as_u64() else {
            if let Some(n) = msg["ask"].as_u64() {
                hub.answered(n, msg);
            } else if let Some(n) = msg["feed"].as_u64().or_else(|| msg["bars"].as_u64()) {
                hub.feed(n, msg);
            }
            continue;
        };
        match Called::of(id, &msg) {
            Some(called) => {
                let _ = calls.send(called);
            }
            None => send(&hub.out, &serve::unknown_kind(PROTOCOL, id, &msg)),
        }
    }
}
