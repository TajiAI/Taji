//! The Robinhood plugin's Legend window: one task ([`run`]) owns Taji's Chrome, the `window` sidecar on
//! `<state dir>/robinhood-window/profile`, from [`Shared::start`] to [`Shared::stop`]: while the hub reads the
//! provider. It waits for the user's own sign-in, turns the tap
//! on, brings Taji's Legend layout and its first chart to the front, adds the layout's two watchlist widgets after the
//! chart, each on one of Taji's lists, then its option chain (unlinked, strikes All, IV shown), its asset insights
//! widget (unlinked), the futures list's watchlist widget ([`list_rows`]) and its further charts up to
//! [`charts::CHARTS`] (each unlinked) unless the layout lists each, else
//! unlinks the one shown, puts Level 2 on chart 1 through the MCP and reloads once (twice at most, then a
//! health note, depth off the window), steers each chart's main and comparisons as [`charts::Charts`] chooses off what
//! the seated stream holds, and hands the page's live rows to that stream. A history read at another interval than 1m
//! takes a chart no live hold rides ([`charts::Charts::wanted`]), which is set through the MCP, reloaded once and read
//! back ([`retime`]); a miss is drift. Each chart's interval is read back at ready ([`listed_intervals`]), never assumed,
//! and stays until a 1m hold needs it, which sets it the same way. Every state but ready sets `down`, which the
//! option's state reports, and lapses the stream; each change of ready is told to the source, which seats its plan. Hidden while
//! ready, it streams on and refuses only asks for a symbol it does not hold. After a wait, or at once on Reopen ([`Shared::reopen`]), it runs
//! the page again, or a new Chrome; ten steer-backs within 30 minutes wait for Reopen alone, a sign-out waits in the
//! shown window, and Reopen while signed out brings it to the front. An md socket silent 120 s while ready reloads the
//! page once, and 60 s more is not ready. A symbol Legend's search answers without is refused alone for 5 minutes. Steers past 20 a minute or 1000 a day are refused,
//! as hidden is, until the first counted ages out; the Level 2 reload waits it out, the starting window saying when
//! it resumes. A futures search ask ([`Shared::futures_search`]) answers from a
//! `bonfire` search body received within 10 s, else types its query into the search of the chart no live hold rides,
//! chart 1 if none, once on the same budget and gap, never a pick, and Escapes once the body is read. An asset insights
//! ask ([`Shared::snapshot_body`]) answers from a body loaded within 5 minutes, else waits for a ready tick with no chart steer and steers that widget once, on the same
//! budget and gap, never a steer-back. A dialog still open a tick after one Escape (one a build or a steer meets, a
//! moment after) shows the window once and waits for Reopen, a window closed meanwhile too; a window moved off its
//! parked place is parked again. Each ready tick also places the held trades
//! and quote symbols on Taji's lists ([`Rows`]), then, after the charts' choice, the futures past chart 1's main on
//! Taji's futures list: what the page draws is served, what it cannot is refused, and the health note says why. The option chain's target ([`ChainView`]) is the first live chain hold's underlying and expiry,
//! else the first statistics hold's underlying on its nearest expiry, equities alone, kept while a hold needs it; it is
//! steered on the chart's budget once the chart, its interval and asset insights asks are idle, and again after a
//! reload, three misses in a row drift; an option trades contract in it the page does not draw for 30 s is refused,
//! then lapsed, as is an option statistics hold whose contract is not in view within 10 s ([`Shared::viewed`]). A
//! future's statistics hold lapses once chart 1's main moves off it, and its book hold or a pair's once that main is
//! another's.

pub(crate) mod bodies;
pub(crate) mod cdp;
pub(crate) mod chart;
pub(crate) mod charts;
pub(crate) mod dxlink;
pub(crate) mod legend;
pub(crate) mod list_rows;
pub(crate) mod lists;
pub(crate) mod live_set;
pub(crate) mod refusals;
pub(crate) mod snapshot;
mod steer;
pub(crate) mod stream;
pub(crate) mod tap;

#[cfg(test)]
mod daily_iv;
#[cfg(test)]
mod deep_history;
#[cfg(test)]
mod futures_search;
#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod ready_tests;
#[cfg(test)]
mod unlisted;

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use chrono::NaiveDate;
use serde_json::{Value, json};
use taji_plugin::BoxFuture;
use taji_plugin::launch::{Refused, Run, Sidecar, Stdin};
use taji_plugin::vendor::brokerage::data_request::Interval;
use taji_plugin::vendor::brokerage::{DataProduct, Instrument, InstrumentClass, Subject};
use taji_plugin::vendor::{DownState, Downed};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::{Instant, sleep, timeout};

use crate::mcp::McpSession;
use crate::mcp::calls::{
    AddLegendIndicator, AgentCall, DataCall, LegendChartSettings, LegendInterval, McpError, Search,
    data_of, rows_of,
};
use crate::mcp::session::Lane;
use cdp::{Cdp, CdpError, Event, Method};
use chart::{ChartHolds, Steer};
use charts::{CHARTS, Charts};
use dxlink::Kind;
use legend::{Miss, Page};
use list_rows::{FutureList, RowPage, Ticking};
use lists::{Applied, Lists};
use live_set::{Item, LiveSet, Widget, Write};
use refusals::{Blocked, ChainTarget, Refusals};
use stream::{Control, WindowEnd, WindowStream, locked};
use tap::{At, Out, Subscribed, Tap, at};

const LEGEND: &str = "https://robinhood.com/legend";
/// Off every screen, never minimized (handbook §2).
const PARKED: (i64, i64, i64, i64) = (100_000, 100_000, 2400, 1400);
const SHOWN: (i64, i64, i64, i64) = (80, 80, 1280, 900);
const SIGN_IN: Duration = Duration::from_secs(20);
const FRONT: Duration = Duration::from_secs(15);
const NEW_LAYOUT: Duration = Duration::from_secs(10);
const SEEN: Duration = Duration::from_secs(30);
const READY_TICK: Duration = Duration::from_secs(5);
const STEER_GAP: Duration = Duration::from_secs(3);
const CONFIRM: Duration = Duration::from_secs(6);
const MISSES: u32 = 3;
/// Level 2's add and reload confirmed within this, its `Order` subscribed.
const LEVEL_TWO_CONFIRM: Duration = Duration::from_secs(30);
/// A busy lane, a chart not listed yet or an `Order` not yet subscribed is looked at again after this.
const LEVEL_TWO_POLL: Duration = Duration::from_secs(1);
/// A chart interval's write and reload read back within this, its main's `Candle` at it subscribed (spec Safety).
const INTERVAL_CONFIRM: Duration = Duration::from_secs(10);
/// Legend's built-in order-book indicator.
const LEVEL_TWO: &str = "Level 2";
const NO_LEVEL_TWO: &str = "Legend's chart has no Level 2";
/// A page step's [`Miss::Dialog`] as drift, which [`page`] escapes once.
const DIALOG: &str = "a dialog opened";
/// An Escape closes a dialog within this.
const ESCAPED: Duration = Duration::from_secs(1);
/// No md frame this long while ready reloads the page once; this much more is not ready.
const SILENCE: Duration = Duration::from_secs(120);
const SILENCE_AFTER_RELOAD: Duration = Duration::from_secs(60);
/// Each retry's wait, the last repeated.
const WAITS: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(60),
    Duration::from_secs(300),
];
/// A life ready this long resets the waits.
const STEADY: Duration = Duration::from_secs(600);
/// The rows a full-height watchlist widget draws.
const ROWS: usize = 33;
/// A failed read-back waits this long before the next.
const READ_RETRY_MS: u64 = 60_000;
/// A served quote's row arrives at least this often, or its symbol goes back to the poll.
const FRESH_MS: u64 = 30_000;
/// An ask waits this long for the ready loop to steer for it, a few chart steers and their gaps, or is refused.
const QUEUE_WAIT: Duration = Duration::from_secs(30);
/// A body received this recently answers an asset insights ask with no steer.
const LOADED_MS: u64 = 300_000;
/// A futures search body received this recently answers an ask for its query with no typing.
const SEARCH_FRESH_MS: u64 = 10_000;
/// An asset insights steer's body arrives within this (211-386 ms), or the ask is refused.
const BODY_WAIT: Duration = Duration::from_secs(10);
const BODY_POLL: Duration = Duration::from_millis(100);
const NOT_READY: &str = "Robinhood's window is not ready";
/// The DevTools port is picked once per install from here: below macOS's (49152) and Linux's (32768) ephemeral ports.
const PORTS: std::ops::Range<u16> = 10_000..32_768;

/// The window's health; the words are the provider's `down` sentence on the wire.
#[derive(Debug, Clone, PartialEq)]
enum Health {
    Starting,
    SignedOut,
    Hidden,
    LayoutMissing,
    LayoutCap,
    Silent,
    SteeredBack,
    NeedsYou,
    Drift(String),
    /// With the supervisor's words when it refused the start.
    Closed(Option<String>),
    Ready,
}

impl Health {
    fn name(&self) -> &'static str {
        match self {
            Health::Starting => "starting",
            Health::SignedOut => "signed out",
            Health::Hidden => "hidden",
            Health::LayoutMissing => "layout missing",
            Health::LayoutCap => "layout cap",
            Health::Silent => "silent",
            Health::SteeredBack => "steered back",
            Health::NeedsYou => "needs you",
            Health::Drift(_) => "drift",
            Health::Closed(_) => "closed",
            Health::Ready => "ready",
        }
    }

    /// Its name for the log, a drift's with its cause.
    fn logged(&self) -> String {
        match self {
            Health::Drift(why) => format!("drift: {why}"),
            other => other.name().into(),
        }
    }

    fn down(&self) -> Option<String> {
        Some(match self {
            Health::Starting => "Robinhood's window is starting".into(),
            Health::SignedOut => "Sign in to Robinhood in Taji's Chrome window".into(),
            Health::Hidden => "Robinhood's window is hidden, so Taji cannot switch symbols".into(),
            Health::LayoutMissing => "Taji's Robinhood Legend layout is not in front".into(),
            Health::LayoutCap => "Robinhood Legend holds 8 layouts: delete one; Taji will retry".into(),
            Health::Silent => "Robinhood Legend's market data went silent".into(),
            Health::SteeredBack => {
                "Taji steered Robinhood Legend's chart back 10 times in 30 minutes and stopped: reopen to steer again"
                    .into()
            }
            Health::NeedsYou => {
                "A dialog in Robinhood Legend did not close on Escape: close it in Taji's Chrome window, then reopen"
                    .into()
            }
            Health::Drift(why) => format!("Robinhood Legend changed: {why}"),
            Health::Closed(None) => "Robinhood's window closed".into(),
            Health::Closed(Some(words)) => format!("Robinhood's window closed: {words}"),
            Health::Ready => return None,
        })
    }

    /// Its `down` with who acts.
    fn downed(&self) -> Option<Downed> {
        let state = match self {
            Health::Starting => DownState::Starting,
            Health::SignedOut => DownState::SignIn,
            Health::SteeredBack | Health::NeedsYou => DownState::Stopped,
            _ => DownState::Retrying,
        };
        Some(Downed {
            state,
            reason: self.down()?,
        })
    }
}

impl From<CdpError> for Health {
    fn from(e: CdpError) -> Self {
        match e {
            CdpError::Closed => Health::Closed(None),
            CdpError::Timeout(method) => Health::Drift(format!("Chrome did not answer {method}")),
            CdpError::Protocol {
                method,
                code,
                message,
            } => Health::Drift(format!("Chrome refused {method} ({code}: {message})")),
            CdpError::Refused(why) => Health::Drift(format!("a call was off Taji's list ({why})")),
        }
    }
}

/// A steering miss as a state: no visible page is hidden, any other is drift.
impl From<Miss> for Health {
    fn from(m: Miss) -> Self {
        match m {
            Miss::NotThere(legend::VISIBLE) => Health::Hidden,
            Miss::NotThere(what) => Health::Drift(format!("expected {what}")),
            Miss::Covered(name) => Health::Drift(format!("{name} was covered")),
            Miss::Zoomed => Health::Drift("the page is zoomed".into()),
            Miss::Dialog => Health::Drift(DIALOG.into()),
            Miss::Refused => Health::Drift("a control was off Taji's list".into()),
            Miss::Cdp(e) => e.into(),
        }
    }
}

/// What [`Shared`] tells of each change of ready.
type Ready = Arc<dyn Fn(bool) + Send + Sync>;

/// What the source, the window task and the Reopen verb share, built once in `Plugin::build`.
pub(crate) struct Shared {
    sidecar: Sidecar,
    /// `<state dir>/robinhood-window`.
    dir: PathBuf,
    down: Arc<Mutex<Option<String>>>,
    orders: mpsc::UnboundedSender<Control>,
    /// The orders' reader, held by the running task for its life, so the next task reads the orders sent since.
    inbox: tokio::sync::Mutex<mpsc::UnboundedReceiver<Control>>,
    stream: Mutex<Weak<WindowStream>>,
    /// The chart's main as last read, and its button's text then (`/MES`, `/MESH27`).
    shown: Mutex<Option<(String, String)>>,
    reopen: Notify,
    /// Reopen while signed out: the shown window to the front.
    front: Notify,
    /// The helpers started and not yet exited: each closes its Chrome before it exits, so none alive is no Chrome.
    helpers: watch::Sender<usize>,
    /// The running task; `None` while stopped. Held across each write of `down`, so a write by a task being aborted
    /// cannot land after [`Shared::stop`] cleared it.
    task: Mutex<Option<AbortHandle>>,
    /// Told that `down` changed.
    moved: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Told whether the window is ready, at each change.
    ready: Mutex<Option<Ready>>,
    /// The state last set and since when, so each change is logged once.
    health: Mutex<Option<(Health, Instant)>>,
    /// Where what the chart holds and what blocks a steer are written: [`refusals::REFUSALS`], a test's own.
    refusals: &'static refusals::Refusals,
    /// The steers spent, over every life.
    budget: Mutex<steer::Budget>,
    /// The steer-backs since the last Reopen.
    backs: Mutex<steer::Backs>,
    /// The seated login's session, which writes Taji's lists.
    mcp: Mutex<Weak<McpSession>>,
    /// The same session as Legend's layouts are read and its chart set through; a test's own.
    legend: Mutex<Weak<dyn LegendMcp>>,
    /// The ready window's health sentence: what keeps Taji's lists from carrying every held symbol.
    note: Mutex<Option<String>>,
    /// This life's build found no Level 2 on Taji's chart after its retry: depth stays off the window.
    no_level_two: AtomicBool,
    /// The ready loop's asset insights asks and the life whose tap answers them, set at each ready.
    snapshots: Mutex<Option<(mpsc::UnboundedSender<Ask>, Weak<Life>)>>,
    /// Each equity's instrument id, once searched.
    instrument_ids: Mutex<BTreeMap<String, String>>,
    /// The pair catalog, shared with Taji's lists.
    pairs: lists::Pairs,
    /// What the live chain and statistics holds ask of the chain widget.
    wants: Arc<Mutex<Wants>>,
}

/// An ask the ready loop serves with the chart idle, one at a time.
enum Ask {
    Snapshot(SnapshotAsk),
    Search(SearchAsk),
}

impl Ask {
    fn closed(&self) -> bool {
        match self {
            Ask::Snapshot(ask) => ask.reply.is_closed(),
            Ask::Search(ask) => ask.reply.is_closed(),
        }
    }

    /// Told it is `blocked` now.
    fn refuse(self, blocked: Blocked) {
        let (widget, reply) = match self {
            Ask::Snapshot(ask) => (refusals::SNAPSHOT, ask.reply),
            Ask::Search(ask) => (refusals::SEARCH, ask.reply),
        };
        let _ = reply.send(Err(blocked.sentence(widget, Instant::now())));
    }
}

/// An asset insights ask the ready loop steers for: the widget to `symbol` unless `prefix`'s body of `id` is fresh by
/// then; told the life's ms its body must be received at or after, or why not.
struct SnapshotAsk {
    symbol: String,
    prefix: &'static str,
    id: String,
    reply: oneshot::Sender<Result<u64, String>>,
}

/// A futures search ask: `query` typed into a chart's search unless its body is fresh; told when its body was
/// received, or why not.
struct SearchAsk {
    query: String,
    reply: oneshot::Sender<Result<u64, String>>,
}

impl Shared {
    pub(crate) fn new(sidecar: Sidecar, dir: PathBuf) -> Self {
        if let Some(port) = stored_port(&dir) {
            sidecar.bar_port(port);
        }
        let (orders, inbox) = mpsc::unbounded_channel();
        Self {
            sidecar,
            dir,
            down: Arc::default(),
            orders,
            inbox: tokio::sync::Mutex::new(inbox),
            stream: Mutex::default(),
            shown: Mutex::default(),
            reopen: Notify::new(),
            front: Notify::new(),
            helpers: watch::Sender::new(0),
            task: Mutex::default(),
            moved: Mutex::default(),
            ready: Mutex::default(),
            health: Mutex::default(),
            refusals: &refusals::REFUSALS,
            budget: Mutex::default(),
            backs: Mutex::default(),
            mcp: Mutex::default(),
            legend: Mutex::new(Weak::<McpSession>::new()),
            note: Mutex::default(),
            no_level_two: AtomicBool::new(false),
            snapshots: Mutex::default(),
            instrument_ids: Mutex::default(),
            pairs: lists::Pairs::default(),
            wants: Arc::default(),
        }
    }

    /// The session Taji's lists are written through, the seat's own.
    pub(crate) fn mcp(&self, session: &Arc<McpSession>) {
        *locked(&self.mcp) = Arc::downgrade(session);
        let legend: Arc<dyn LegendMcp> = session.clone();
        *locked(&self.legend) = Arc::downgrade(&legend);
    }

    /// A window stream's end of the task.
    pub(crate) fn end(&self) -> WindowEnd {
        WindowEnd {
            orders: self.orders.clone(),
            down: self.down.clone(),
        }
    }

    /// `stream` is the one the task feeds; the one it replaces lapses.
    pub(crate) fn seat(&self, stream: &Arc<WindowStream>) {
        let old = std::mem::replace(&mut *locked(&self.stream), Arc::downgrade(stream));
        if let Some(old) = old.upgrade()
            && !Arc::ptr_eq(&old, stream)
        {
            old.lapse();
        }
    }

    /// Whether Chrome's profile for the window exists, which holds Robinhood's sign-in.
    pub(crate) fn signed_in(&self) -> bool {
        self.dir.join("profile").exists()
    }

    /// Removes the profile once the window's task has ended and every helper it started has exited, its Chrome closed
    /// with it; an error, removing nothing, if either still runs after 10 s. The layout's id stays, so the next sign-in
    /// finds the same layout.
    pub(crate) async fn sign_out(&self) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.running() || *self.helpers.borrow() > 0 {
            if Instant::now() >= deadline {
                return Err(
                    "Chrome still holds the Legend profile; quit it and sign out again".into(),
                );
            }
            sleep(Duration::from_millis(250)).await;
        }
        let gone = |path: PathBuf| match std::fs::remove_dir_all(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => std::fs::remove_file(&path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            done => done,
        };
        gone(self.dir.join("profile"))
            .map_err(|e| format!("could not remove the Legend profile: {e}"))
    }

    /// The ready window's health sentence; `None` while down or with nothing to say.
    pub(crate) fn note(&self) -> Option<String> {
        if !self.ready() {
            return None;
        }
        locked(&self.note).clone()
    }

    /// `note` as the health sentence, "moved" told when it changed.
    fn noted(&self, note: Option<String>) {
        let changed = std::mem::replace(&mut *locked(&self.note), note.clone()) != note;
        if changed && let Some(moved) = locked(&self.moved).clone() {
            moved();
        }
    }

    /// Whether the window runs: started and not stopped.
    pub(crate) fn running(&self) -> bool {
        locked(&self.task).is_some()
    }

    /// Why the window is down and who acts; `None` while ready, and always with the switch off.
    pub(crate) fn down(&self) -> Option<Downed> {
        let task = locked(&self.task);
        locked(&self.down).as_ref()?;
        let health = locked(&self.health)
            .as_ref()
            .map_or(Health::Starting, |(health, _)| health.clone());
        drop(task);
        let mut downed = health.downed()?;
        // A Level 2 reload waiting out a steer cap ([`Shared::waits`]) is said while the window starts.
        if health == Health::Starting
            && let Some(blocked) = self.refusals.blocked()
        {
            downed.reason = format!("{}; {blocked}", downed.reason);
        }
        Some(downed)
    }

    /// What blocks the Level 2 reload, `None` once nothing does: said as the chart's blocks are, "moved" told.
    fn waits(&self, blocked: Option<Blocked>) {
        self.refusals.block(blocked);
        if let Some(moved) = locked(&self.moved).clone() {
            moved();
        }
    }

    /// While signed out, the shown window to the front; otherwise an off sidecar may start again, and the task runs
    /// the page again, or a new Chrome if it is gone. Only a task waiting now is woken: none is left a stored permit.
    pub(crate) fn reopen(&self) {
        locked(&self.backs).clear();
        let signed_out = locked(&self.health)
            .as_ref()
            .is_some_and(|(health, _)| *health == Health::SignedOut);
        if signed_out {
            self.front.notify_waiters();
            return;
        }
        self.sidecar.anew();
        self.reopen.notify_waiters();
    }

    /// Down as starting at once, then [`run`] through `spawn`, `moved` told each later change of `down` and `ready`
    /// each change of [`Shared::ready`], before the stream lapses; nothing while a task runs. `ready` is told under the
    /// task's lock, so it must not call back into the window.
    pub(crate) fn start(
        self: &Arc<Self>,
        spawn: impl FnOnce(BoxFuture<'static, ()>) -> AbortHandle,
        moved: impl Fn() + Send + Sync + 'static,
        ready: impl Fn(bool) + Send + Sync + 'static,
    ) {
        let mut task = locked(&self.task);
        if task.is_some() {
            return;
        }
        *locked(&self.moved) = Some(Arc::new(moved));
        *locked(&self.ready) = Some(Arc::new(ready));
        *locked(&self.down) = Health::Starting.down();
        *task = Some(spawn(Box::pin(run(self.clone()))));
    }

    /// The task aborted, so its helper is ended and closes Chrome, its exit awaited apart; not down, the stream lapsed. The
    /// profile stays, so the next start needs no sign-in.
    pub(crate) fn stop(&self) {
        let mut task = locked(&self.task);
        let Some(running) = task.take() else {
            return;
        };
        running.abort();
        let was = locked(&self.down).take().is_none();
        *locked(&self.health) = None;
        *locked(&self.shown) = None;
        *locked(&self.note) = None;
        self.refusals.block(None);
        if was {
            self.told_ready(false);
        }
        if let Some(stream) = self.stream() {
            stream.lapse();
        }
        drop(task);
        log::info!("robinhood: window off");
    }

    pub(crate) fn stream(&self) -> Option<Arc<WindowStream>> {
        locked(&self.stream).upgrade()
    }

    /// Why the chart refuses `symbol`'s `product`, as the window's tap spells it.
    pub(crate) fn why(&self, product: DataProduct, symbol: &str) -> Option<String> {
        self.refusals.why(product, symbol)
    }

    /// Why the chart cannot steer or reload now: hidden, or at a steer cap.
    pub(crate) fn blocked(&self) -> Option<String> {
        self.refusals.blocked()
    }

    /// Whether the window streams: running and not down.
    pub(crate) fn ready(&self) -> bool {
        let task = locked(&self.task);
        task.is_some() && locked(&self.down).is_none()
    }

    /// The dated contract (`/MESH27`) the chart's button shows for the continuous it holds, spelled `root` (`/MES`);
    /// `None` for any other symbol, or while not ready.
    pub(crate) fn front_contract(&self, root: &str) -> Option<String> {
        let shown = locked(&self.shown).clone()?;
        (self.ready()
            && root.starts_with('/')
            && shown.0 == root
            && shown.1 != root
            && legend::shows(&shown.1, root))
        .then_some(shown.1)
    }

    fn told_ready(&self, ready: bool) {
        if let Some(told) = locked(&self.ready).clone() {
            told(ready);
        }
    }

    /// Ready for [`STEADY`] or longer.
    fn steady(&self) -> bool {
        locked(&self.health)
            .as_ref()
            .is_some_and(|(health, since)| *health == Health::Ready && since.elapsed() >= STEADY)
    }

    /// One steer-back now; the tenth within 30 minutes stops steering.
    fn steer_back(&self) -> Result<(), Health> {
        if locked(&self.backs).back(Instant::now()) {
            return Err(Health::SteeredBack);
        }
        Ok(())
    }

    /// `health` as the window's, "moved" told when it changed; nothing once stopped. Ready and the stream are told
    /// under the task's lock, so a stop racing this is told after it.
    fn set(&self, health: Health) {
        let task = locked(&self.task);
        if task.is_none() {
            return;
        }
        let was = locked(&self.down).is_none();
        *locked(&self.down) = health.down();
        let mut last = locked(&self.health);
        let changed = last.as_ref().is_none_or(|(was, _)| *was != health);
        if changed {
            *last = Some((health.clone(), Instant::now()));
            log::info!("robinhood: window {}", health.logged());
        }
        drop(last);
        let ready = health == Health::Ready;
        if !ready {
            self.refusals.block(None);
        }
        if was != ready {
            self.told_ready(ready);
        }
        if let Some(stream) = self.stream() {
            match health {
                Health::Ready => stream.up(),
                _ => stream.lapse(),
            }
        }
        // Moved's hook may read the window's state, which takes the task's lock.
        drop(task);
        if changed && let Some(moved) = locked(&self.moved).clone() {
            moved();
        }
    }

    /// `prefix`'s body ([`tap::FEED`], [`tap::FOREX`]) for the equity or pair `symbol` as the window spells it (`AAPL`,
    /// `BTC/USD:CXBITS`): one received within 5 minutes, else what the ready loop's one steer of the asset insights
    /// widget to it loads within 10 s; otherwise why not.
    pub(crate) async fn snapshot_body(
        &self,
        class: InstrumentClass,
        symbol: &str,
        prefix: &'static str,
    ) -> Result<String, String> {
        let id = self.snapshot_id(class, symbol).await?;
        if !self.ready() {
            return Err(NOT_READY.into());
        }
        let Some((asks, life)) = locked(&self.snapshots).clone() else {
            return Err(NOT_READY.into());
        };
        let loaded = |since| {
            let life = life.upgrade()?;
            life.loaded(prefix, &id, since).map(|(body, _)| body)
        };
        if let Some(body) = loaded(0) {
            return Ok(body);
        }
        let (reply, told) = oneshot::channel();
        let ask = SnapshotAsk {
            symbol: symbol.into(),
            prefix,
            id: id.clone(),
            reply,
        };
        asks.send(Ask::Snapshot(ask))
            .map_err(|_| NOT_READY.to_string())?;
        // A dropped ask is a page flow that ended before it.
        let since = timeout(QUEUE_WAIT, told).await.map_err(|_| {
            format!(
                "Robinhood Legend's chart kept steering, so the asset insights widget could not switch to {symbol} within 30 s"
            )
        })?;
        let since = since.map_err(|_| NOT_READY.to_string())??;
        let end = Instant::now() + BODY_WAIT;
        loop {
            if let Some(body) = loaded(since) {
                return Ok(body);
            }
            if Instant::now() >= end {
                return Err(format!(
                    "Robinhood Legend's asset insights widget loaded nothing for {symbol} within 10 s"
                ));
            }
            sleep(BODY_POLL).await;
        }
    }

    /// `prefix`'s body of `id` received within 5 minutes: never a steer.
    pub(crate) fn loaded(&self, prefix: &str, id: &str) -> Option<String> {
        let life = locked(&self.snapshots).as_ref()?.1.upgrade()?;
        life.loaded(prefix, id, 0).map(|(body, _)| body)
    }

    /// The equity `symbol`'s instrument id, where an asset insights ask already searched it.
    pub(crate) fn searched_id(&self, symbol: &str) -> Option<String> {
        locked(&self.instrument_ids).get(symbol).cloned()
    }

    /// The id the asset insights bodies key `symbol` by: an equity's instrument id, searched once, or a pair's id.
    async fn snapshot_id(&self, class: InstrumentClass, symbol: &str) -> Result<String, String> {
        if class == InstrumentClass::Equity
            && let Some(id) = self.searched_id(symbol)
        {
            return Ok(id);
        }
        let s = locked(&self.mcp).upgrade().ok_or(NOT_READY)?;
        let id = match class {
            InstrumentClass::Equity => instrument_id(&s, symbol).await,
            InstrumentClass::Crypto => lists::pair_id(&self.pairs, &s, symbol).await,
            _ => {
                return Err(format!(
                    "Robinhood Legend's asset insights widget shows an equity or a pair, not {symbol}"
                ));
            }
        };
        let id = (id.map_err(|e| e.to_string())?)
            .ok_or_else(|| format!("Robinhood lists no {symbol}"))?;
        if class == InstrumentClass::Equity {
            locked(&self.instrument_ids).insert(symbol.into(), id.clone());
        }
        Ok(id)
    }

    /// The helper started on the profile and the install's port, counted until it exits, or the supervisor's words.
    async fn launch(&self) -> Result<(Run, Helper), String> {
        let port = port(&self.dir).map_err(|e| e.to_string())?;
        // Chrome's DevTools answers any local caller: no process plugin's proxy may reach it.
        self.sidecar.bar_port(port);
        let profile = self.dir.join("profile").to_string_lossy().into_owned();
        let run =
            (self.sidecar.start([profile, port.to_string()]).await).map_err(
                |refused| match refused {
                    Refused::Off(words) | Refused::Missing(words) => words,
                },
            )?;
        self.helpers.send_modify(|n| *n += 1);
        Ok((run, Helper(self.helpers.clone())))
    }
}

/// `search`'s instrument id for the equity `symbol`: its `results[]` row of that symbol.
async fn instrument_id(s: &McpSession, symbol: &str) -> Result<Option<String>, McpError> {
    use crate::mcp::calls::text;
    const TOOL: &str = "search";
    let frame = s.read(DataCall::Search(Search::new(symbol))).await?;
    let data = data_of(TOOL, &frame)?;
    for row in rows_of(TOOL, &data, "results")? {
        if text(TOOL, &row, "symbol")? == symbol {
            return Ok(Some(text(TOOL, &row, "instrument_id")?));
        }
    }
    Ok(None)
}

/// One helper counted in [`Shared::helpers`] until dropped, once its exit is read.
struct Helper(watch::Sender<usize>);

impl Drop for Helper {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n = n.saturating_sub(1));
    }
}

/// A helper's run as [`io`] holds it: dropped before its exit (the task aborted), it is ended on a task of its own,
/// as the supervisor ends a dropped run, and counted until that end is read.
struct Held {
    run: Option<Run>,
    stdin: Option<Stdin>,
    helper: Option<Helper>,
}

impl Drop for Held {
    fn drop(&mut self) {
        let (Some(run), stdin, helper) = (self.run.take(), self.stdin.take(), self.helper.take())
        else {
            return;
        };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let ended = run.ending().await;
                log::info!("robinhood: the window's helper ended ({:?})", ended.status);
                // After the run, so the end is asked before the helper sees its stdin close.
                drop((stdin, helper));
            });
        }
    }
}

/// The install's DevTools port: the stored one while `127.0.0.1` can bind it, else a new random one, stored.
fn port(dir: &Path) -> std::io::Result<u16> {
    let free = |port: u16| std::net::TcpListener::bind(("127.0.0.1", port)).is_ok();
    if let Some(port) = stored_port(dir).filter(|port| free(*port)) {
        return Ok(port);
    }
    let span = u128::from(PORTS.end - PORTS.start);
    let pick = || {
        // Random bits for a port, not an id.
        #[allow(clippy::disallowed_methods)]
        let bits = uuid::Uuid::new_v4().as_u128();
        PORTS.start + u16::try_from(bits % span).unwrap_or(0)
    };
    let port = (0..8)
        .map(|_| pick())
        .find(|p| free(*p))
        .unwrap_or_else(pick);
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("port"), format!("{port}\n"))?;
    Ok(port)
}

/// The install's stored DevTools port, where it is one of [`PORTS`].
fn stored_port(dir: &Path) -> Option<u16> {
    std::fs::read_to_string(dir.join("port"))
        .ok()
        .and_then(|text| text.trim().parse::<u16>().ok())
        .filter(|port| PORTS.contains(port))
}

/// The launch's line for its Chrome and Legend `build`, with the pair kept in `<dir>/seen` where either changed;
/// keeps them.
fn seen_line(dir: &Path, chrome: &str, build: &str) -> String {
    let path = dir.join("seen");
    let now = format!("{chrome}\n{build}\n");
    let mut line = format!("the window's Chrome is {chrome}, Legend build {build}");
    match std::fs::read_to_string(&path) {
        Ok(was) if was == now => return line,
        Ok(was) => line += &format!(" (was {})", was.trim().replace('\n', ", ")),
        Err(_) => {}
    }
    if let Err(e) = std::fs::write(&path, now) {
        log::warn!("robinhood: the window's Chrome and Legend build were not kept: {e}");
    }
    line
}

/// Taji's layout id, as built: one line of 36 of `0-9a-f-`.
fn stored_layout(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("layout")).ok()?;
    let id = text.trim();
    (id.len() == 36
        && id
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'-')))
    .then(|| id.to_string())
}

/// `id` kept as Taji's layout, any build's record gone.
fn keep_layout(dir: &Path, id: &str) -> Result<(), Health> {
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(dir.join("layout"), format!("{id}\n")))
        .map_err(|e| Health::Drift(format!("Taji could not keep its layout: {e}")))?;
    end_build(dir);
    Ok(())
}

fn end_build(dir: &Path) {
    match std::fs::remove_file(dir.join(BUILDING)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            log::warn!("robinhood: the layout build's record was not removed: {e}");
        }
        _ => {}
    }
}

/// Before a build, the ids of the account's `layouts`, kept in `<dir>/building` until a layout's id is.
const BUILDING: &str = "building";

/// Taji's layout among the account's: the kept id, whatever the layout is named now, else the account's layout named
/// [`TAJI`], else one Legend named untitled that a build cut off before keeping its id made (not listed before that
/// build), each adopted and its id kept; `None` where none is listed, so it is built.
fn taji_layout(dir: &Path, layouts: &[Layout]) -> Result<Option<Layout>, Health> {
    let kept = stored_layout(dir);
    if let Some(layout) = layouts.iter().find(|l| kept.as_ref() == Some(&l.id)) {
        return Ok(Some(layout.clone()));
    }
    let before = std::fs::read_to_string(dir.join(BUILDING)).ok();
    let made = |l: &&Layout| {
        before.as_deref().is_some_and(|before| {
            l.name.starts_with(UNTITLED) && !before.lines().any(|id| id == l.id)
        })
    };
    let Some(found) =
        (layouts.iter().find(|l| l.name == TAJI)).or_else(|| layouts.iter().find(made))
    else {
        return Ok(None);
    };
    keep_layout(dir, &found.id)?;
    log::info!(
        "robinhood: the account's layout named {} is Taji's",
        found.name
    );
    Ok(Some(found.clone()))
}

/// The `widget_type`s the layout build counts.
const WATCHLIST: &str = "WATCHLIST";
const CHAIN: &str = "OPTION_CHAIN";
const SNAPSHOT: &str = "SNAPSHOT";

/// Taji's layout's name, which one found by its id under another is renamed to.
const TAJI: &str = "Taji";
/// The head of the name Legend gives a layout started from scratch (`Untitled layout 2`).
const UNTITLED: &str = "Untitled layout";

/// One of the account's Legend layouts as `get_legend_layouts` lists it: `data.layouts[]` (`layout_id`, `name`,
/// `widgets[]` of `widget_id` and `widget_type`). It does not say which is in front.
#[derive(Debug, Clone, PartialEq)]
struct Layout {
    id: String,
    name: String,
    /// Each widget's id and type (`CHART`, `WATCHLIST`, …); a chart's id is its `chart_id`.
    widgets: Vec<(String, String)>,
}

impl Layout {
    /// How many widgets of `kind` (`WATCHLIST`, `OPTION_CHAIN`, `SNAPSHOT`, …) it holds.
    fn count(&self, kind: &str) -> usize {
        self.widgets.iter().filter(|(_, k)| k == kind).count()
    }

    /// Its charts' ids, as listed: the page's charts in tree order, by assumption (unconfirmed live).
    fn charts(&self) -> Vec<&str> {
        (self.widgets.iter())
            .filter(|(_, kind)| kind == "CHART")
            .map(|(id, _)| id.as_str())
            .collect()
    }
}

fn decode_layouts(frame: &Value) -> Result<Vec<Layout>, McpError> {
    const TOOL: &str = "get_legend_layouts";
    let data = data_of(TOOL, frame)?;
    (rows_of(TOOL, &data, "layouts")?.iter())
        .map(|row| {
            Ok(Layout {
                id: crate::mcp::calls::text(TOOL, row, "layout_id")?,
                name: crate::mcp::calls::text(TOOL, row, "name")?,
                widgets: (row["widgets"].as_array().into_iter().flatten())
                    .filter_map(|w| {
                        let id = w["widget_id"].as_str()?;
                        Some((id.to_string(), w["widget_type"].as_str()?.to_string()))
                    })
                    .collect(),
            })
        })
        .collect()
}

/// What the window reads and writes of Legend through the MCP: the seated session's, or a test's own.
trait LegendMcp: Send + Sync {
    /// The account's layouts, on the data budget.
    fn layouts(&self) -> BoxFuture<'_, Result<Vec<Layout>, McpError>>;
    /// The chart `chart` set to `interval` through the lane, which never waits.
    fn interval<'a>(
        &'a self,
        chart: &'a str,
        interval: Interval,
    ) -> BoxFuture<'a, Result<(), Lane>>;
    /// The interval `get_legend_charts` lists the chart `chart` on, on the data budget; `None` for none it reads.
    fn chart_interval<'a>(
        &'a self,
        chart: &'a str,
    ) -> BoxFuture<'a, Result<Option<Interval>, McpError>>;
    /// Whether `get_legend_indicators` lists [`LEVEL_TWO`] on the chart `chart`, on the data budget.
    fn level_two<'a>(&'a self, chart: &'a str) -> BoxFuture<'a, Result<bool, McpError>>;
    /// [`LEVEL_TWO`] added to the chart `chart` through the lane, which never waits.
    fn add_level_two<'a>(&'a self, chart: &'a str) -> BoxFuture<'a, Result<(), Lane>>;
}

impl LegendMcp for McpSession {
    fn layouts(&self) -> BoxFuture<'_, Result<Vec<Layout>, McpError>> {
        Box::pin(async move { decode_layouts(&self.read(DataCall::LegendLayouts).await?) })
    }

    fn interval<'a>(
        &'a self,
        chart: &'a str,
        interval: Interval,
    ) -> BoxFuture<'a, Result<(), Lane>> {
        Box::pin(async move {
            let mut set =
                LegendChartSettings::new(chart).map_err(|e| Lane::Mcp(McpError::Shape(e)))?;
            set.interval = Some(legend_interval(interval));
            let call = AgentCall::LegendChartSettings(set);
            self.background(call).await.map(drop)
        })
    }

    fn chart_interval<'a>(
        &'a self,
        chart: &'a str,
    ) -> BoxFuture<'a, Result<Option<Interval>, McpError>> {
        Box::pin(async move { listed_interval(&self.read(DataCall::LegendCharts).await?, chart) })
    }

    fn level_two<'a>(&'a self, chart: &'a str) -> BoxFuture<'a, Result<bool, McpError>> {
        Box::pin(
            async move { lists_level_two(&self.read(DataCall::LegendIndicators).await?, chart) },
        )
    }

    fn add_level_two<'a>(&'a self, chart: &'a str) -> BoxFuture<'a, Result<(), Lane>> {
        Box::pin(async move {
            let catalog = (self.read(DataCall::LegendIndicatorCatalog).await).map_err(Lane::Mcp)?;
            let id = level_two_id(&catalog).map_err(Lane::Mcp)?;
            let add =
                AddLegendIndicator::new(chart, &id).map_err(|e| Lane::Mcp(McpError::Shape(e)))?;
            self.background(AgentCall::AddLegendIndicator(add))
                .await
                .map(drop)
        })
    }
}

/// `interval` as Legend's `{amount, unit}`.
fn legend_interval(interval: Interval) -> LegendInterval {
    let (amount, unit) = match interval {
        Interval::OneSecond => (1, "second"),
        Interval::OneMinute => (1, "minute"),
        Interval::FiveMinute => (5, "minute"),
        Interval::HalfHour => (30, "minute"),
        Interval::Hour => (1, "hour"),
        Interval::FourHour => (4, "hour"),
        Interval::Daily => (1, "day"),
    };
    LegendInterval {
        amount,
        unit: unit.into(),
    }
}

/// The hub interval `get_legend_charts` lists the chart `chart` on: `charts[]`, each a `chart_id` and its `interval`
/// `{amount, unit}`; `None` for a chart not listed or an interval no hub one is.
fn listed_interval(frame: &Value, chart: &str) -> Result<Option<Interval>, McpError> {
    let data = data_of("get_legend_charts", frame)?;
    let charts = (data.get("charts").and_then(Value::as_array))
        .ok_or_else(|| McpError::Shape("get_legend_charts: no charts".into()))?;
    let Some(listed) = (charts.iter())
        .find(|c| c.get("chart_id").and_then(Value::as_str) == Some(chart))
        .map(|c| &c["interval"])
    else {
        return Ok(None);
    };
    Ok(Interval::ALL.into_iter().find(|i| {
        let LegendInterval { amount, unit } = legend_interval(*i);
        listed["amount"].as_u64() == Some(u64::from(amount)) && listed["unit"] == unit.as_str()
    }))
}

/// Whether `get_legend_indicators` lists [`LEVEL_TWO`] on the chart `chart`: `charts[]`, each a `chart_id` and its
/// `indicators[]` by `name`.
fn lists_level_two(frame: &Value, chart: &str) -> Result<bool, McpError> {
    let data = data_of("get_legend_indicators", frame)?;
    let charts = (data.get("charts").and_then(Value::as_array))
        .ok_or_else(|| McpError::Shape("get_legend_indicators: no charts".into()))?;
    Ok((charts.iter())
        .filter(|c| c.get("chart_id").and_then(Value::as_str) == Some(chart))
        .flat_map(|c| {
            c.get("indicators")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        })
        .any(|i| i.get("name").and_then(Value::as_str) == Some(LEVEL_TWO)))
}

/// Level 2's id in Legend's built-in catalog, which `add_legend_indicator` takes in place of its name.
fn level_two_id(frame: &Value) -> Result<String, McpError> {
    let data = data_of("get_legend_indicator_catalog", frame)?;
    (data
        .get("built_in")
        .and_then(Value::as_array)
        .into_iter()
        .flatten())
    .find(|i| i.get("name").and_then(Value::as_str) == Some(LEVEL_TWO))
    .and_then(|i| i.get("id").and_then(Value::as_str))
    .map(str::to_string)
    .ok_or_else(|| McpError::Shape("get_legend_indicator_catalog: no Level 2".into()))
}

/// Taji's charts' ids, read off the layouts; none while they do not list them.
async fn charts_of(mcp: &dyn LegendMcp, taji: &str) -> Vec<String> {
    match mcp.layouts().await {
        Ok(layouts) => (layouts.into_iter())
            .find(|l| l.id == taji)
            .map(|l| l.charts().into_iter().map(str::to_string).collect())
            .unwrap_or_default(),
        Err(e) => {
            log::info!("robinhood: Legend's layouts were not read: {e:?}");
            Vec::new()
        }
    }
}

/// What [`level_two`] and [`retime`] do to the page: reload it, and read whether it subscribes an `Order` row or a
/// symbol's `Candle` at an interval.
trait Reloads {
    /// The page reloaded, one steer spent.
    async fn reload(&self) -> Result<(), Health>;
    fn orders(&self) -> bool;
    /// Whether the page subscribes `symbol`'s `Candle` at `interval`, `symbol` as the window's tap spells it.
    fn candles(&self, symbol: &str, interval: Interval) -> bool;
}

/// Level 2 on Taji's chart 1, the first listed: none added when listed; else added (a busy or paused lane waited out), the page reloaded,
/// and confirmed listed with an `Order` subscribed within [`LEVEL_TWO_CONFIRM`]; a miss is tried once more. Whether
/// the chart has it.
async fn level_two(mcp: &dyn LegendMcp, page: &impl Reloads, taji: &str) -> Result<bool, Health> {
    let listed_by = Instant::now() + LEVEL_TWO_CONFIRM;
    let chart = loop {
        if let Some(chart) = charts_of(mcp, taji).await.into_iter().next() {
            break chart;
        }
        if Instant::now() >= listed_by {
            log::warn!("robinhood: Taji's chart is not listed, so Level 2 was not read");
            return Ok(false);
        }
        sleep(LEVEL_TWO_POLL).await;
    };
    // An unread list may hold Level 2 already, and a second add would duplicate it: unread ends the step.
    let read = async |mcp: &dyn LegendMcp| {
        (mcp.level_two(&chart).await)
            .inspect_err(|e| {
                log::warn!("robinhood: Taji's chart's indicators were not read: {e:?}")
            })
            .ok()
    };
    let Some(mut listed) = read(mcp).await else {
        return Ok(false);
    };
    if listed {
        return Ok(true);
    }
    for _ in 0..2 {
        if !listed {
            let added = loop {
                match mcp.add_level_two(&chart).await {
                    Ok(()) => break true,
                    Err(Lane::Busy) => sleep(LEVEL_TWO_POLL).await,
                    Err(Lane::Paused(until)) => tokio::time::sleep_until(until).await,
                    Err(Lane::Mcp(e)) => {
                        log::warn!("robinhood: Level 2 was not added to Taji's chart: {e:?}");
                        break false;
                    }
                }
            };
            if !added {
                continue;
            }
        }
        page.reload().await?;
        let by = Instant::now() + LEVEL_TWO_CONFIRM;
        while !page.orders() && Instant::now() < by {
            sleep(LEVEL_TWO_POLL).await;
        }
        let Some(now) = read(mcp).await else {
            return Ok(false);
        };
        listed = now;
        if listed && page.orders() {
            log::info!("robinhood: Taji's chart has Level 2");
            return Ok(true);
        }
        log::warn!("robinhood: Level 2 on Taji's chart was not confirmed");
    }
    Ok(false)
}

/// `note`, after [`NO_LEVEL_TWO`] where the chart has no Level 2.
fn with_level_two(no_level_two: bool, note: Option<String>) -> Option<String> {
    (no_level_two.then(|| NO_LEVEL_TWO.to_string()).into_iter())
        .chain(note)
        .reduce(|said, more| format!("{said}; {more}"))
}

/// Taji's page as [`level_two`] reloads it.
struct Reload<'a> {
    shared: &'a Shared,
    life: &'a Life,
    ids: &'a Ids,
    p: &'a Page<'a>,
}

impl Reloads for Reload<'_> {
    async fn reload(&self) -> Result<(), Health> {
        loop {
            let spent = locked(&self.shared.budget).spend(Instant::now());
            match spent {
                Ok(()) => break,
                Err(capped @ Blocked::Capped { until, .. }) => {
                    self.shared.waits(Some(capped));
                    tokio::time::sleep_until(until).await;
                    self.shared.waits(None);
                }
                Err(Blocked::Hidden) => return Err(Health::Hidden),
            }
        }
        let session = Some(self.ids.session.as_str());
        self.life
            .call(Method::PageReload, json!({}), session)
            .await?;
        if self
            .life
            .layout(self.ids, SIGN_IN, |_| true)
            .await?
            .is_none()
        {
            return Err(Health::Drift("the page left Legend on its reload".into()));
        }
        self.life.bounds(self.ids, PARKED).await?;
        self.p.settled().await?;
        Ok(())
    }

    fn orders(&self) -> bool {
        (locked(&self.life.tap).subscribed().since.keys()).any(|(kind, _)| *kind == Kind::Order)
    }

    fn candles(&self, symbol: &str, interval: Interval) -> bool {
        (locked(&self.life.tap).subscribed().since.keys())
            .any(|(kind, s)| *kind == Kind::Candle && candle_of(s, symbol, interval))
    }
}

/// Whether a `Candle` subscription's symbol (`/MES:XCME{=h,tho=false}`) is `symbol`'s, as the window's tap spells it,
/// at `interval`.
fn candle_of(subscribed: &str, symbol: &str, interval: Interval) -> bool {
    let bare = subscribed
        .split_once('{')
        .map_or(subscribed, |(bare, _)| bare);
    let bare = match bare.split_once(':') {
        Some((root, _)) if root.starts_with('/') => root,
        _ => bare,
    };
    bare == symbol && stream::interval_of(subscribed) == Some(interval)
}

/// Taji's chart `chart` on `interval` with `main` its main: set by its listed id through the
/// MCP (a busy or paused lane waited out), the page reloaded once, one steer spent, then read back by
/// `get_legend_charts` and the page's `Candle` subscription of `main` at it within [`INTERVAL_CONFIRM`]. A miss is
/// drift, never tried again here.
async fn retime(
    mcp: &dyn LegendMcp,
    page: &impl Reloads,
    (taji, chart): (&str, usize),
    main: &str,
    interval: Interval,
) -> Result<(), Health> {
    let (iv, n) = (interval.wire(), chart + 1);
    let chart = (charts_of(mcp, taji).await.into_iter().nth(chart)).ok_or_else(|| {
        Health::Drift(format!("Taji's chart {n} was not listed to set it to {iv}"))
    })?;
    loop {
        match mcp.interval(&chart, interval).await {
            Ok(()) => break,
            Err(Lane::Busy) => sleep(LEVEL_TWO_POLL).await,
            Err(Lane::Paused(until)) => tokio::time::sleep_until(until).await,
            Err(Lane::Mcp(e)) => {
                return Err(Health::Drift(format!(
                    "Taji's chart {n} was not set to {iv}: {e}"
                )));
            }
        }
    }
    page.reload().await?;
    let by = Instant::now() + INTERVAL_CONFIRM;
    while !page.candles(main, interval) && Instant::now() < by {
        sleep(Duration::from_millis(500)).await;
    }
    let listed = (mcp.chart_interval(&chart).await)
        .inspect_err(|e| log::warn!("robinhood: Taji's chart's interval was not read: {e:?}"))
        .ok()
        .flatten();
    let missed = if listed != Some(interval) {
        match listed {
            Some(listed) => format!("Legend lists it on {}", listed.wire()),
            None => "Legend lists no interval for it".into(),
        }
    } else if !page.candles(main, interval) {
        format!("the page loaded no {main} at {iv}")
    } else {
        log::info!("robinhood: Taji's chart {n} is on {iv}");
        return Ok(());
    };
    Err(Health::Drift(format!(
        "Taji's chart {n} did not follow {iv}: {missed}"
    )))
}

/// The interval each of Taji's first `built` charts shows, read back by its listed id: a page showing a chart writes
/// its own interval back over a write it did not reload for, so what `get_legend_charts` lists is what the page shows.
/// `None` for a chart not listed (one just added is listed a little later) or not read, which a retime sets before a
/// live hold or a read relies on it.
async fn listed_intervals(
    mcp: &dyn LegendMcp,
    taji: &str,
    built: usize,
) -> [Option<Interval>; CHARTS] {
    let mut intervals = [None; CHARTS];
    for (i, chart) in (charts_of(mcp, taji).await.iter().take(built.min(CHARTS))).enumerate() {
        intervals[i] = (mcp.chart_interval(chart).await)
            .inspect_err(|e| log::warn!("robinhood: Taji's chart's interval was not read: {e:?}"))
            .ok()
            .flatten();
    }
    intervals
}

/// Until Reopen, or the next of [`WAITS`]; steering stopped or a dialog left open waits for Reopen alone, and a
/// sign-out not at all, as the page's sign-in branch waits for it.
async fn rest(shared: &Shared, health: &Health, tries: &mut usize) {
    match health {
        Health::SignedOut => return,
        Health::SteeredBack | Health::NeedsYou => return shared.reopen.notified().await,
        _ => {}
    }
    let wait = WAITS[(*tries).min(WAITS.len() - 1)];
    *tries += 1;
    log::info!(
        "robinhood: window {}; retry in {} s",
        health.logged(),
        wait.as_secs()
    );
    tokio::select! {
        () = shared.reopen.notified() => {}
        () = sleep(wait) => {}
    }
}

/// The window task: one Chrome life after another, each run again after a wait or by Reopen. A dropped task ends
/// its helper, which closes Chrome.
pub(crate) async fn run(shared: Arc<Shared>) {
    let mut orders = shared.inbox.lock().await;
    let mut rows = Rows::load(&shared.dir);
    rows.lists.share(shared.pairs.clone());
    let mut tries = 0;
    loop {
        shared.set(Health::Starting);
        let (run, helper) = match shared.launch().await {
            Ok(launched) => launched,
            Err(words) => {
                let health = Health::Closed(Some(words));
                shared.set(health.clone());
                rest(&shared, &health, &mut tries).await;
                continue;
            }
        };
        let (life, _tasks) = Life::begin(&shared, run, helper);
        loop {
            let health = tokio::select! {
                health = page(&shared, &life, &mut orders, &mut rows) => health,
                () = shared.reopen.notified() => {
                    if life.gone() {
                        break;
                    }
                    shared.set(Health::Starting);
                    continue;
                }
            };
            if shared.steady() {
                tries = 0;
            }
            shared.set(health.clone());
            // A window left open, hours for the person perhaps, keeps no tree either; one gone has none.
            let left = locked(&life.page).clone();
            if let Some(ids) = left {
                let _ = life.let_go(&ids.session).await;
            }
            // Closed while it waits for the person, it stays closed until Reopen.
            let watch = !matches!(
                health,
                Health::Closed(_) | Health::NeedsYou | Health::SteeredBack
            );
            tokio::select! {
                () = rest(&shared, &health, &mut tries) => {}
                () = life.lost(), if watch => {
                    shared.set(Health::Closed(None));
                    rest(&shared, &Health::Closed(None), &mut tries).await;
                }
            }
            if life.gone() {
                break;
            }
            shared.set(Health::Starting);
        }
    }
}

#[derive(Clone)]
struct Ids {
    target: String,
    session: String,
    window: i64,
}

/// One Chrome's life: its client, the tap over its page, and what the event pump tells the page flow.
struct Life {
    cdp: Cdp,
    t0: Instant,
    tap: Mutex<Tap>,
    page: Mutex<Option<Ids>>,
    detached: watch::Sender<bool>,
    gone: watch::Sender<bool>,
    /// The tap is on: each child session attached is enabled too.
    net: AtomicBool,
    /// The left and top Chrome reported right after the last park; `None` while not parked.
    parked_at: Mutex<Option<(i64, i64)>>,
}

impl Life {
    /// Lets go of the accessibility tree a read leaves in the page, to which Chrome queues every later change undrained.
    async fn let_go(&self, session: &str) -> Result<Value, Health> {
        self.call(Method::AccessibilityDisable, json!({}), Some(session))
            .await
    }

    /// The client over `run`: one task writes its lines to stdin, then feeds stdout's to the client and, at their
    /// end, reads the exit; another pumps the client's events. Both end with the returned set.
    fn begin(shared: &Arc<Shared>, run: Run, helper: Helper) -> (Arc<Life>, JoinSet<()>) {
        let (out, lines) = mpsc::channel(64);
        let (feed, inp) = mpsc::channel(1024);
        let (cdp, events) = Cdp::new(out, inp);
        let life = Arc::new(Life {
            cdp,
            t0: Instant::now(),
            tap: Mutex::default(),
            page: Mutex::default(),
            detached: watch::Sender::new(false),
            gone: watch::Sender::new(false),
            net: AtomicBool::new(false),
            parked_at: Mutex::default(),
        });
        let mut tasks = JoinSet::new();
        tasks.spawn(io(run, helper, lines, feed, life.clone()));
        tasks.spawn(pump(shared.clone(), life.clone(), events));
        (life, tasks)
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.t0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn gone(&self) -> bool {
        *self.gone.borrow()
    }

    fn is_page(&self, session: &str) -> bool {
        locked(&self.page)
            .as_ref()
            .is_some_and(|ids| ids.session == session)
    }

    /// Chrome ended or the page detached or crashed.
    async fn lost(&self) {
        let (mut gone, mut detached) = (self.gone.subscribe(), self.detached.subscribe());
        tokio::select! {
            _ = gone.wait_for(|g| *g) => {}
            _ = detached.wait_for(|d| *d) => {}
        }
    }

    /// What blocks a steer this tick: a page the tap reads as hidden; too few polls to tell is visible.
    fn blocked(&self) -> Option<Blocked> {
        let hidden = locked(&self.tap).visible(self.now_ms()) == Some(false);
        hidden.then_some(Blocked::Hidden)
    }

    /// The newest `prefix` body of `id`, received at or after `since` and within [`LOADED_MS`], with when.
    fn loaded(&self, prefix: &str, id: &str, since: u64) -> Option<(String, u64)> {
        self.loaded_within(prefix, id, since, LOADED_MS)
    }

    /// As [`Life::loaded`], received within `within` ms.
    fn loaded_within(
        &self,
        prefix: &str,
        id: &str,
        since: u64,
        within: u64,
    ) -> Option<(String, u64)> {
        let now = self.now_ms();
        let tap = locked(&self.tap);
        let (body, at) = tap.loaded(prefix, id)?;
        (at >= since && now.saturating_sub(at) < within).then(|| (body.to_string(), at))
    }

    /// Whether what Legend's search answered for `symbol` within [`LOADED_MS`] does not list it; `false` where it
    /// answered nothing, or in another shape, or while the page streams its candles.
    fn unlists(&self, symbol: &str) -> bool {
        if locked(&self.tap).carried().contains(symbol) {
            return false;
        }
        let answer = (legend::typed(symbol).ok())
            .and_then(|query| self.loaded(tap::SEARCH, &query, 0))
            .and_then(|(body, _)| bodies::lists(&body, symbol));
        answer == Some(false)
    }

    fn visible_now(&self) -> bool {
        locked(&self.tap).visible(self.now_ms()) == Some(true)
    }

    /// Check 2 before a click: the page is visible, re-read each second for up to 30 s.
    async fn visible(&self) -> Result<(), Health> {
        let end = Instant::now() + SEEN;
        while !self.visible_now() {
            if Instant::now() >= end {
                return Err(Health::Hidden);
            }
            sleep(Duration::from_secs(1)).await;
        }
        Ok(())
    }

    async fn call(&self, m: Method, params: Value, session: Option<&str>) -> Result<Value, Health> {
        Ok(self.cdp.call(m, params, session).await?)
    }

    /// The page's URL; a failed read is a closed window.
    async fn url(&self, ids: &Ids) -> Result<String, Health> {
        let info = (self.cdp)
            .call(
                Method::TargetGetTargetInfo,
                json!({"targetId": ids.target}),
                None,
            )
            .await
            .map_err(|_| Health::Closed(None))?;
        Ok(info["targetInfo"]["url"]
            .as_str()
            .unwrap_or_default()
            .to_string())
    }

    /// Where the URL is, re-read each second until `want` takes it or `within` passes.
    async fn until(
        &self,
        ids: &Ids,
        within: Duration,
        want: impl Fn(&At) -> bool,
    ) -> Result<Option<At>, Health> {
        let end = Instant::now() + within;
        loop {
            let now = at(&self.url(ids).await?);
            if want(&now) {
                return Ok(Some(now));
            }
            if Instant::now() >= end {
                return Ok(None);
            }
            sleep(Duration::from_secs(1)).await;
        }
    }

    /// The URL's layout id, re-read each second until `want` takes it or `within` passes.
    async fn layout(
        &self,
        ids: &Ids,
        within: Duration,
        want: impl Fn(&str) -> bool,
    ) -> Result<Option<String>, Health> {
        let found = self
            .until(ids, within, |now| matches!(now, At::Layout(id) if want(id)))
            .await?;
        Ok(found.and_then(|now| match now {
            At::Layout(id) => Some(id),
            _ => None,
        }))
    }

    /// The window's bounds as Chrome reports them.
    async fn read_bounds(&self, ids: &Ids) -> Result<Value, Health> {
        let now = self
            .call(
                Method::BrowserGetWindowBounds,
                json!({"windowId": ids.window}),
                None,
            )
            .await?;
        Ok(now["bounds"].clone())
    }

    /// Whether the window is where the last park left it, in its normal state: macOS clamps a park, so the place is
    /// the one Chrome reported, not [`PARKED`].
    async fn parked(&self, ids: &Ids) -> Result<bool, Health> {
        let now = self.read_bounds(ids).await?;
        let at = now["left"].as_i64().zip(now["top"].as_i64());
        Ok(now["windowState"] == "normal" && at.is_some() && at == *locked(&self.parked_at))
    }

    /// The window moved to the rectangle, restored first when minimized, maximized or fullscreen: Chrome refuses
    /// a rectangle on those. A park keeps where Chrome put it.
    async fn bounds(&self, ids: &Ids, rect: (i64, i64, i64, i64)) -> Result<(), Health> {
        let (left, top, width, height) = rect;
        *locked(&self.parked_at) = None;
        if self.read_bounds(ids).await?["windowState"]
            .as_str()
            .is_some_and(|state| state != "normal")
        {
            self.call(
                Method::BrowserSetWindowBounds,
                json!({"windowId": ids.window, "bounds": {"windowState": "normal"}}),
                None,
            )
            .await?;
        }
        let bounds = json!({"left": left, "top": top, "width": width, "height": height});
        self.call(
            Method::BrowserSetWindowBounds,
            json!({"windowId": ids.window, "bounds": bounds}),
            None,
        )
        .await?;
        if rect == PARKED {
            let now = self.read_bounds(ids).await?;
            *locked(&self.parked_at) = now["left"].as_i64().zip(now["top"].as_i64());
        }
        Ok(())
    }

    /// The page kept from an earlier run, else a new one in its own window.
    async fn ensure_page(&self) -> Result<Ids, Health> {
        if let Some(ids) = locked(&self.page).clone() {
            return Ok(ids);
        }
        let made = self
            .call(
                Method::TargetCreateTarget,
                json!({"url": "about:blank", "newWindow": true}),
                None,
            )
            .await?;
        let target = text(&made, "targetId")?;
        // After our page is known, so only another's is handed over (`pump`).
        self.call(
            Method::TargetSetDiscoverTargets,
            json!({"discover": true}),
            None,
        )
        .await?;
        let attached = self
            .call(
                Method::TargetAttachToTarget,
                json!({"targetId": target, "flatten": true}),
                None,
            )
            .await?;
        let session = text(&attached, "sessionId")?;
        self.net.store(false, Ordering::SeqCst);
        // Before the first call on it, so its detach is known.
        *locked(&self.page) = Some(Ids {
            target: target.clone(),
            session: session.clone(),
            window: 0,
        });
        self.call(
            Method::TargetSetAutoAttach,
            json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}),
            Some(&session),
        )
        .await?;
        let window = self
            .call(
                Method::BrowserGetWindowForTarget,
                json!({"targetId": target}),
                None,
            )
            .await?["windowId"]
            .as_i64()
            .ok_or_else(|| Health::Drift("Chrome named no window for its page".into()))?;
        let ids = Ids {
            target,
            session,
            window,
        };
        *locked(&self.page) = Some(ids.clone());
        Ok(ids)
    }
}

fn text(reply: &Value, key: &str) -> Result<String, Health> {
    reply[key]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| Health::Drift(format!("Chrome answered no {key}")))
}

/// The helper's lines both ways; at stdout's end the client closes and its exit is read.
async fn io(
    run: Run,
    helper: Helper,
    mut lines: mpsc::Receiver<String>,
    feed: mpsc::Sender<String>,
    life: Arc<Life>,
) {
    let (stdin, run) = run.split();
    // The stdin is dropped after the run: a stdin closed first ends the helper on its own, counted.
    let mut held = Held {
        run: Some(run),
        stdin: Some(stdin),
        helper: Some(helper),
    };
    let (Some(run), Some(stdin)) = (held.run.as_mut(), held.stdin.as_mut()) else {
        unreachable!("both held above");
    };
    let write = async {
        while let Some(line) = lines.recv().await {
            if stdin.send(&line).await.is_err() {
                break;
            }
        }
        std::future::pending::<()>().await;
    };
    let read = async {
        while let Some(line) = run.line().await {
            if feed.send(line).await.is_err() {
                break;
            }
        }
        drop(feed);
        run.exited().await
    };
    let ended = tokio::select! {
        ended = read => ended,
        () = write => unreachable!("the write loop never ends"),
    };
    held.run = None;
    held.helper = None;
    log::info!(
        "robinhood: the window's helper exited ({:?}{})",
        ended.status,
        ended.why.map(|why| format!(", {why}")).unwrap_or_default()
    );
    life.gone.send_replace(true);
}

/// A page Taji did not open, 1 s on (`createTarget`'s reply may trail its `targetCreated`), given to the person's
/// Chrome by the helper where it is a web page, and closed; the client refuses Taji's own.
async fn hand_over(life: Arc<Life>, target: String) {
    sleep(Duration::from_secs(1)).await;
    match (life.cdp)
        .call(Method::TajiHandOver, json!({"targetId": target}), None)
        .await
    {
        Ok(answer) => log::info!("robinhood: {}", handed_over(&answer)),
        Err(CdpError::Refused(_)) => {}
        Err(e) => log::warn!("robinhood: a page Taji did not open was not handed over: {e:?}"),
    }
}

/// What became of a page the helper answered a hand-over for: opened in the person's Chrome, or only closed.
fn handed_over(answer: &Value) -> &'static str {
    if answer["opened"] == true {
        "a page Taji did not open went to your Chrome"
    } else {
        "a page Taji did not open was closed"
    }
}

/// `Network.enable`'s params. Without the total, Chrome keeps up to 200 MB of each session's response bodies.
fn tapped() -> Value {
    json!({"maxPostDataSize": 1, "maxTotalBufferSize": 32 << 20})
}

/// Each event through the tap: live rows and keepalives to the seated stream while ready, a child session enabled
/// once the tap is on, the page's detach or crash noted.
async fn pump(shared: Arc<Shared>, life: Arc<Life>, mut events: mpsc::Receiver<Event>) {
    while let Some(ev) = events.recv().await {
        let session = ev.params["sessionId"].as_str();
        match ev.method.as_str() {
            "Target.detachedFromTarget" if session.is_some_and(|s| life.is_page(s)) => {
                life.detached.send_replace(true);
            }
            // A crashed renderer keeps its session attached; its page is as gone as a detached one.
            "Inspector.targetCrashed" if ev.session.as_deref().is_some_and(|s| life.is_page(s)) => {
                life.detached.send_replace(true);
            }
            "Target.targetCreated" if ev.params["targetInfo"]["type"] == "page" => {
                if let Some(target) = ev.params["targetInfo"]["targetId"].as_str() {
                    tokio::spawn(hand_over(life.clone(), target.to_string()));
                }
            }
            "Target.attachedToTarget" if life.net.load(Ordering::SeqCst) => {
                if let Some(child) = session.map(str::to_string) {
                    let life = life.clone();
                    tokio::spawn(async move {
                        let _ = (life.cdp)
                            .call(Method::NetworkEnable, tapped(), Some(&child))
                            .await;
                    });
                }
            }
            _ => {}
        }
        let outs = locked(&life.tap).event(&ev, life.now_ms());
        for out in outs {
            match out {
                Out::Bars(rows) => {
                    if let Some(stream) = shared.stream() {
                        stream.extend(&rows);
                        if shared.ready() {
                            stream.deliver(rows);
                        }
                    }
                }
                Out::Deep(rows) => {
                    if let Some(stream) = shared.stream() {
                        stream.load(&rows);
                    }
                }
                Out::Gone(symbols) => {
                    if let Some(stream) = shared.stream() {
                        stream.forget(&symbols);
                    }
                }
                // Folded before ready too: a book's snapshot and a quiet symbol's stated rows come once.
                Out::Ticks(rows) => {
                    if let Some(stream) = shared.stream() {
                        stream.feed_ticks(rows, shared.ready());
                    }
                }
                Out::Book(rows) => {
                    if let Some(stream) = shared.stream() {
                        stream.feed_book(&rows, shared.ready());
                    }
                }
                Out::WantBody {
                    request_id,
                    session,
                    prefix,
                    key,
                    answer,
                } => {
                    let life = life.clone();
                    tokio::spawn(async move {
                        let read = json!({"requestId": request_id});
                        let body = (life.cdp)
                            .call(Method::NetworkGetResponseBody, read, session.as_deref())
                            .await;
                        match body {
                            Ok(body) if body["base64Encoded"] != true => {
                                if let Some(text) = body["body"].as_str() {
                                    let now = life.now_ms();
                                    locked(&life.tap).body(
                                        prefix,
                                        key,
                                        answer,
                                        text.to_string(),
                                        now,
                                    );
                                }
                            }
                            Ok(_) => log::info!("robinhood: a {prefix} body came base64-encoded"),
                            Err(e) => log::info!("robinhood: a {prefix} body was not read: {e:?}"),
                        }
                    });
                }
            }
        }
    }
}

/// The page flow until it stops, in the state it stopped in.
async fn page(
    shared: &Shared,
    life: &Arc<Life>,
    orders: &mut mpsc::UnboundedReceiver<Control>,
    rows: &mut Rows,
) -> Health {
    if *life.detached.borrow() {
        *locked(&life.page) = None;
        life.detached.send_replace(false);
    }
    let flow = async {
        match flow(shared, life, orders, rows).await {
            Ok(never) => match never {},
            Err(health) => health,
        }
    };
    let health = tokio::select! {
        health = flow => health,
        () = life.lost() => return Health::Closed(None),
    };
    if health != Health::Drift(DIALOG.into()) {
        return health;
    }
    let shown = async {
        let ids = locked(&life.page).clone().ok_or(Health::Closed(None))?;
        escaped(life, &ids).await
    };
    tokio::select! {
        shown = shown => shown.err().unwrap_or(health),
        () = life.lost() => Health::Closed(None),
    }
}

/// A dialog a page step met, escaped once: one still open a moment later shows the window and needs the person.
async fn escaped(life: &Life, ids: &Ids) -> Result<(), Health> {
    let p = Page {
        cdp: &life.cdp,
        session: &ids.session,
    };
    p.escape().await?;
    sleep(ESCAPED).await;
    if !p.nodes().await?.iter().any(legend::is_dialog) {
        return Ok(());
    }
    life.bounds(ids, SHOWN).await?;
    let session = Some(ids.session.as_str());
    life.call(Method::PageBringToFront, json!({}), session)
        .await?;
    Err(Health::NeedsYou)
}

async fn flow(
    shared: &Shared,
    life: &Arc<Life>,
    orders: &mut mpsc::UnboundedReceiver<Control>,
    rows: &mut Rows,
) -> Result<Infallible, Health> {
    *locked(&life.tap) = Tap::default();
    let ids = life.ensure_page().await?;
    life.bounds(&ids, PARKED).await?;
    let session = Some(ids.session.as_str());
    life.call(Method::PageNavigate, json!({"url": LEGEND}), session)
        .await?;

    // The sign-in is the user's, by hand, in the shown window; Taji only reads the URL.
    let landed = life
        .until(&ids, SIGN_IN, |now| {
            matches!(now, At::Layout(_) | At::Login)
        })
        .await?;
    if !matches!(landed, Some(At::Layout(_))) {
        shared.set(Health::SignedOut);
        life.bounds(&ids, SHOWN).await?;
        loop {
            tokio::select! {
                found = life.layout(&ids, SIGN_IN, |_| true) => if found?.is_some() {
                    break;
                },
                () = shared.front.notified() => {
                    life.call(Method::PageBringToFront, json!({}), session).await?;
                }
            }
        }
        shared.set(Health::Starting);
    }

    // The tap from the first frame of a reloaded page.
    life.call(Method::NetworkEnable, tapped(), session).await?;
    life.net.store(true, Ordering::SeqCst);
    life.call(Method::PageReload, json!({}), session).await?;
    if life.layout(&ids, SIGN_IN, |_| true).await?.is_none() {
        return Err(Health::Drift("the page left Legend on its reload".into()));
    }
    life.bounds(&ids, PARKED).await?;

    let Some(mcp) = locked(&shared.legend).upgrade() else {
        log::info!("robinhood: no session yet; the window reads Legend's layouts on the next run");
        return Err(Health::Starting);
    };
    let layouts = mcp.layouts().await;
    drop(mcp);
    let layouts = layouts.map_err(|e| {
        log::warn!("robinhood: Legend's layouts were not read: {e:?}");
        Health::Drift("no layouts were read".into())
    })?;
    let p = Page {
        cdp: &life.cdp,
        session: &ids.session,
    };
    // Taji's layout and its name as listed; a layout just built is not listed yet.
    let (taji, name) = match taji_layout(&shared.dir, &layouts)? {
        Some(layout) => {
            if !matches!(at(&life.url(&ids).await?), At::Layout(front) if front == layout.id) {
                to_front(life, &ids, &layout.id).await?;
            }
            (layout.id, Some(layout.name))
        }
        None => (build(shared, life, &ids, &p, &layouts).await?, None),
    };

    // The chart, unless Taji's layout already shows one; its interval is set through the MCP once ready.
    let mut nodes = p.settled().await?;
    if legend::symbol_buttons(&nodes).is_empty() {
        life.visible().await?;
        p.add_chart().await?;
        nodes = p.nodes().await?;
    }
    if !legend::unlinked(&nodes) {
        life.visible().await?;
        p.unlinked(0).await?;
    }
    // Read once a chart has drawn, so the reloaded page's scripts are in.
    let version = life
        .call(Method::BrowserGetVersion, json!({}), None)
        .await?;
    let legend = locked(&life.tap).legend_build();
    let seen = seen_line(
        &shared.dir,
        version["product"].as_str().unwrap_or("unknown"),
        legend.as_deref().unwrap_or("unknown"),
    );
    log::info!("robinhood: {seen}");
    let name = match name {
        Some(name) => Some(name),
        None => listed_name(shared, &taji).await,
    };
    if let Some(from) = name.filter(|name| name != TAJI) {
        life.visible().await?;
        match p.rename_layout(&from, TAJI).await {
            Ok(()) => log::info!("robinhood: Taji's layout is named {TAJI}"),
            Err(Miss::Cdp(e)) => return Err(e.into()),
            Err(m) => log::warn!("robinhood: Taji's layout was not renamed {TAJI}: {m:?}"),
        }
    }
    // Level 2 before any steer, comparison or ready tick: depth stays off the window without it.
    let Some(mcp) = locked(&shared.legend).upgrade() else {
        return Err(Health::Starting);
    };
    let page = Reload {
        shared,
        life,
        ids: &ids,
        p: &p,
    };
    let has = level_two(&*mcp, &page, &taji).await?;
    drop(mcp);
    shared.no_level_two.store(!has, Ordering::SeqCst);
    let listed = layouts.iter().find(|l| l.id == taji);
    // The futures list's widget is no slot's.
    let futures_shown = legend::shows_list(&p.nodes().await?, list_rows::NAME);
    let held =
        (listed.map_or(0, |l| l.count(WATCHLIST))).saturating_sub(usize::from(futures_shown));
    let mounted = watchlists(shared, life, &p, held, rows).await?;
    let nodes = p.nodes().await?;
    let add = !listed.is_some_and(|l| l.count(CHAIN) > 0) && legend::chain_scope(&nodes).is_none();
    let unset = |ns: &[_]| legend::chain_linked(ns) || !legend::shows_iv(ns);
    if add || legend::chain_scope(&nodes).is_some() && unset(&nodes) {
        life.visible().await?;
        let done = match add {
            true => p.add_chain().await,
            false => p.set_chain(nodes).await,
        };
        built("option chain", add, done)?;
    }
    let nodes = p.nodes().await?;
    let add =
        !listed.is_some_and(|l| l.count(SNAPSHOT) > 0) && legend::snapshot_scope(&nodes).is_none();
    if add || legend::snapshot_linked(&nodes) {
        life.visible().await?;
        let done = match add {
            true => p.add_snapshot().await,
            false => p.snapshot_unlinked(nodes).await.map(drop),
        };
        built("asset insights widget", add, done)?;
    }
    futures_widget(shared, life, &p, rows).await?;
    // Taji's further charts unless the layout lists or the page shows them, each unlinked: an added one comes up linked.
    let nodes = p.nodes().await?;
    let shown = legend::symbol_buttons(&nodes).len();
    for _ in listed.map_or(0, |l| l.charts().len()).max(shown)..CHARTS {
        life.visible().await?;
        let done = match p.add_another_chart().await {
            Ok(()) => p.unlinked(0).await.map(drop),
            missed => missed,
        };
        let missed = done.is_err();
        built("chart", true, done)?;
        if missed {
            break;
        }
    }
    let built = legend::symbol_buttons(&p.nodes().await?).len();
    let Some(mcp) = locked(&shared.legend).upgrade() else {
        return Err(Health::Starting);
    };
    let mut intervals = listed_intervals(&*mcp, &taji, built).await;
    drop(mcp);
    rows.loaded(mounted, life.t0);
    // Dropped with this flow, so an ask it never answered is refused.
    let (ask, mut asks) = mpsc::unbounded_channel();
    *locked(&shared.snapshots) = Some((ask, Arc::downgrade(life)));
    let mut asked: Option<Ask> = None;
    shared.set(Health::Ready);

    let mut last: Option<Instant> = None;
    let mut misses: (Option<(usize, Steer)>, u32) = (None, 0);
    // Which symbols each chart shows as its main and its comparisons.
    let mut charts = Charts::new(built);
    // The symbol each chart's button last showed as wanted, so steering to it again is a steer-back.
    let mut confirmed: [Option<String>; CHARTS] = Default::default();
    let ready_ms = life.now_ms();
    // When the page was reloaded for silence.
    let mut reloaded: Option<u64> = None;
    // Escape was sent for a dialog last tick.
    let mut escaped = false;
    let mut view = ChainView::default();
    // A chart took a new step last tick: the next waits the steer gap alone, a steer-back the whole tick.
    let mut stepped = false;
    // The page load Chrome last collected after.
    let mut collected: Option<u64> = None;
    loop {
        life.let_go(&ids.session).await?;
        let tick = match std::mem::take(&mut stepped) {
            true => Duration::ZERO,
            false => READY_TICK,
        };
        tokio::select! {
            biased;
            Some(ask) = asks.recv(), if asked.is_none() => asked = Some(ask),
            _ = orders.recv() => {}
            () = sleep(tick) => {}
        }
        // An ask given up behind the chart's steers frees its place for the next.
        asked = asked.take().filter(|ask| !ask.closed());
        while orders.try_recv().is_ok() {}
        let stream = shared.stream();
        if let Some(stream) = &stream {
            stream.sweep();
        }
        // Until its next full collection Chrome keeps the page before a reload in memory, about 300 MB towards the 4 GiB
        // at which the window is ended.
        if collected != rows.reloaded {
            life.call(Method::HeapProfilerCollectGarbage, json!({}), session)
                .await?;
            collected = rows.reloaded;
        }
        let (now, heard) = (life.now_ms(), locked(&life.tap).heard());
        let since = |t: u64| Duration::from_millis(now.saturating_sub(t));
        match reloaded {
            _ if since(heard.map_or(ready_ms, |t| t.max(ready_ms))) < SILENCE => reloaded = None,
            None => {
                log::info!("robinhood: the window's md socket is silent; reloading");
                life.call(Method::PageReload, json!({}), session).await?;
                reloaded = Some(now);
                rows.reloaded();
            }
            Some(at) if since(at) >= SILENCE_AFTER_RELOAD => return Err(Health::Silent),
            Some(_) => {}
        }
        // Check 1.
        match at(&life.url(&ids).await?) {
            At::Layout(front) if front == taji => {}
            At::Login => return Err(Health::SignedOut),
            _ => {
                shared.steer_back()?;
                log::info!("robinhood: another layout is in front; steering back to Taji's");
                to_front(life, &ids, &taji).await?;
                p.settled().await?;
                rows.reloaded();
                continue;
            }
        }
        if !life.parked(&ids).await? {
            log::info!("robinhood: the window moved; parking it again");
            life.bounds(&ids, PARKED).await?;
        }
        let blocked = (life.blocked()).or_else(|| locked(&shared.budget).capped(Instant::now()));
        shared.refusals.block(blocked);
        if let Some(blocked) = blocked
            && let Some(ask) = asked.take()
        {
            ask.refuse(blocked);
        }
        let nodes = p.nodes().await?;
        if nodes.iter().any(legend::is_dialog) {
            if escaped {
                life.bounds(&ids, SHOWN).await?;
                life.call(Method::PageBringToFront, json!({}), session)
                    .await?;
                return Err(Health::NeedsYou);
            }
            p.escape().await?;
            escaped = true;
            continue;
        }
        escaped = false;
        let mut noted = Vec::new();
        let unlisted = shared.refusals.unlisted();
        if let Some(stream) = &stream {
            stream.lapse_unlisted(&unlisted);
            let mut shown = lists::NAMES.map(|list| legend::shows_list(&nodes, list));
            let subs = locked(&life.tap).subscribed();
            stream.serve_books(ordered(&subs));
            stream.keep_stated(&stated(&subs));
            let session = locked(&shared.mcp).upgrade();
            if let Some(s) = &session
                && blocked.is_none()
                && life.visible_now()
            {
                shown = repick(&p, s, rows, shown).await?;
            }
            let at = Facing {
                session: session.as_deref(),
                stream,
                refusals: shared.refusals,
            };
            noted.extend(rows.tick(&at, &subs, life.visible_now(), shown).await);
            let contracts = (stream.held(DataProduct::Trades).into_iter())
                .filter(|(class, _)| *class == InstrumentClass::Option)
                .map(|(_, spelled)| spelled)
                .collect();
            let mut wants = shared.wants();
            wants.retain(|want| !unlisted.contains(want.underlying()));
            let lapse = view.tick(&wants, &contracts, &subs, now);
            // Refused before lapsed, so the re-ask a lapse brings is routed elsewhere.
            shared.refusals.chain(
                view.target.clone(),
                view.shows(rows.reloaded),
                view.undrawn.clone(),
            );
            shared.refusals.viewed(&stream.in_view());
            stream.lapse_trades(&lapse);
        }
        let mut step = None;
        if let Some(stream) = &stream {
            let buttons: Vec<String> = (legend::symbol_buttons(&nodes).iter())
                .map(|(_, b)| b.name.clone())
                .collect();
            let button = buttons.first().cloned();
            let holds = ChartHolds {
                front_contract: button.clone().filter(|b| dated(b)),
                ..stream.chart_holds()
            }
            .without(&unlisted);
            let carried = locked(&life.tap).carried();
            for i in 0..charts.len() {
                charts.adopt(i, legend::comparisons(&nodes, i, &carried), now);
            }
            // Read off the page: a chart someone else switched is steered back like any other miss.
            step = charts.want(&holds, now, |i, main| {
                let shown = buttons.get(i).is_some_and(|b| legend::shows(b, main));
                if shown {
                    confirmed[i] = Some(main.to_string());
                }
                shown
            });
            stream.free(charts.free());
            shared.refusals.chart(charts.refused());
            // Refused before lapsed, so the re-ask a lapse brings is routed elsewhere.
            stream.lapse_statistics(|spelled| {
                shared
                    .refusals
                    .main_why(DataProduct::Quotes, spelled)
                    .is_some()
            });
            if let Some(main) = charts.main(0) {
                stream.lapse_books(|spelled| chart::shows_book(main, button.as_deref(), spelled));
            }
            *locked(&shared.shown) = charts.main(0).map(str::to_string).zip(button);
            // After the charts' choice: chart 1's main's root takes no row.
            let session = locked(&shared.mcp).upgrade();
            let subs = locked(&life.tap).subscribed();
            let fronts = legend::future_fronts(&nodes);
            stream.set_future_fronts(fronts.clone());
            let ticking = Ticking {
                session: session.as_deref(),
                budget: &shared.budget,
                stream,
                refusals: shared.refusals,
                subs: &subs,
                fronts: &fronts,
                main: charts.main(0),
                shown: legend::shows_list(&nodes, list_rows::NAME),
                visible: life.visible_now(),
                reloaded: rows.reloaded.unwrap_or(0),
                now: rows.now_ms(),
            };
            noted.extend(rows.futures.tick(&Rowing { p: &p, life }, &ticking).await?);
            shared.noted(with_level_two(
                shared.no_level_two.load(Ordering::SeqCst),
                (!noted.is_empty()).then(|| noted.join("; ")),
            ));
        }
        // A chart's steer first, then its interval, then an asset insights ask, then the chain's.
        let Some((on, step)) = step else {
            let reading = stream.as_ref().and_then(|s| s.reading());
            let due = charts.due(reading, &intervals, |i| !legend::unsupported(&nodes, i));
            let mcp = locked(&shared.legend).upgrade();
            if let (Some((i, main, want)), Some(mcp), None) = (due, mcp, blocked) {
                let page = Reload {
                    shared,
                    life,
                    ids: &ids,
                    p: &p,
                };
                // A retime reloads the page.
                retime(&*mcp, &page, (&taji, i), &main, want).await?;
                intervals[i] = Some(want);
                rows.reloaded();
                continue;
            }
            if let Some(ask) = asked.take() {
                match ask {
                    Ask::Snapshot(ask) => snapshot(shared, life, &p, ask, &mut last).await?,
                    Ask::Search(ask) => {
                        search(shared, life, &p, charts.idle(), ask, &mut last).await?;
                    }
                }
            } else if blocked.is_none()
                && let Some(target) = view.steer(rows.reloaded).cloned()
                && let Ok(confirmed) = chain(shared, life, &p, &target, &mut last).await?
            {
                view.steered(confirmed, rows.reloaded)?;
            }
            continue;
        };
        if blocked.is_some() {
            charts.missed(on, &step);
            continue;
        }
        if let Some(last) = last {
            sleep(STEER_GAP.saturating_sub(last.elapsed())).await;
        }
        // Hidden while ready blocks the steer, not the stream.
        let steered = match life.visible().await {
            Ok(()) => {
                // Missed steers spend too.
                if let Err(capped) = locked(&shared.budget).spend(Instant::now()) {
                    shared.refusals.block(Some(capped));
                    charts.missed(on, &step);
                    continue;
                }
                last = Some(Instant::now());
                match &step {
                    Steer::Main(want) => {
                        if confirmed[on].as_ref() == Some(want) {
                            shared.steer_back()?;
                        }
                        steer(life, &p, on, want, intervals[on]).await
                    }
                    Steer::Compare(symbol) => compare(life, &p, on, symbol, intervals[on]).await,
                    Steer::Uncompare(symbol) => uncompare(&p, on, symbol).await,
                }
            }
            Err(hidden) => Err(hidden),
        };
        log::debug!(
            "robinhood: chart {} {step:?} took {} ms: {steered:?}",
            on + 1,
            last.map_or(0, |at| at.elapsed().as_millis())
        );
        match steered {
            Ok(Outcome::Landed) => {
                stepped = true;
                if let Steer::Main(want) = &step {
                    stepped = confirmed[on].replace(want.clone()).as_ref() != Some(want);
                }
                misses = (None, 0);
                continue;
            }
            Ok(Outcome::Missed) => charts.missed(on, &step),
            Ok(Outcome::Unlisted) => {
                charts.missed(on, &step);
                let (Steer::Main(symbol) | Steer::Compare(symbol) | Steer::Uncompare(symbol)) =
                    step;
                log::info!("robinhood: Legend's search does not list {symbol}");
                shared.refusals.unlist(symbol);
                stepped = true;
                misses = (None, 0);
                continue;
            }
            Err(Health::Hidden) => {
                shared.refusals.block(Some(Blocked::Hidden));
                charts.missed(on, &step);
                continue;
            }
            Err(health) => return Err(health),
        }
        let step = (on, step);
        if misses.0.as_ref() == Some(&step) {
            misses.1 += 1;
        } else {
            misses = (Some(step.clone()), 1);
        }
        let (on, step) = step;
        if misses.1 >= MISSES {
            let n = on + 1;
            return Err(Health::Drift(match step {
                Steer::Main(want) => format!("Taji's chart {n} did not switch to {want}"),
                Steer::Compare(symbol) => format!("Taji's chart {n} did not compare {symbol}"),
                Steer::Uncompare(symbol) => {
                    format!("Taji's chart {n} did not remove its comparison {symbol}")
                }
            }));
        }
    }
}

/// The symbols whose `Order` rows the page subscribes, keyed as the tap keys their rows.
fn ordered(subs: &tap::Subscribed) -> BTreeSet<String> {
    subscribed(subs, |kind| kind == Kind::Order)
}

/// The symbols whose statistics rows the page subscribes, keyed as the tap keys their rows.
fn stated(subs: &tap::Subscribed) -> BTreeSet<String> {
    subscribed(subs, |kind| {
        matches!(
            kind,
            Kind::Summary | Kind::Underlying | Kind::Series | Kind::Configuration
        )
    })
}

fn subscribed(subs: &tap::Subscribed, of: impl Fn(Kind) -> bool) -> BTreeSet<String> {
    (subs.since.keys())
        .filter(|(kind, _)| of(*kind))
        .map(|(_, symbol)| tap::keyed(symbol).to_string())
        .collect()
}

/// One asset insights ask with the chart idle, answered: its body if fresh by now, else the widget steered to its
/// symbol once, spent from the budget, after the steer gap, on a visible page; the life's ms its body must be received
/// at or after, or why not. Never a steer-back: the widget is Taji's alone. An ask given up meanwhile spends nothing.
async fn snapshot(
    shared: &Shared,
    life: &Life,
    p: &Page<'_>,
    ask: SnapshotAsk,
    last: &mut Option<Instant>,
) -> Result<(), Health> {
    let refused = |blocked: Blocked| {
        shared.refusals.block(Some(blocked));
        Err(blocked.sentence(refusals::SNAPSHOT, Instant::now()))
    };
    let answer = 'answer: {
        if let Some((_, at)) = life.loaded(ask.prefix, &ask.id, 0) {
            break 'answer Ok(at);
        }
        if let Some(at) = *last {
            sleep(STEER_GAP.saturating_sub(at.elapsed())).await;
        }
        if life.visible().await.is_err() {
            break 'answer refused(Blocked::Hidden);
        }
        if ask.reply.is_closed() {
            return Ok(());
        }
        // Missed steers spend too.
        if let Err(capped) = locked(&shared.budget).spend(Instant::now()) {
            break 'answer refused(capped);
        }
        *last = Some(Instant::now());
        let since = life.now_ms();
        match p.steer_snapshot(&ask.symbol, || life.visible_now()).await {
            Ok(()) => Ok(since),
            Err(Miss::NotThere(legend::VISIBLE)) => refused(Blocked::Hidden),
            Err(Miss::Cdp(e)) => return Err(e.into()),
            Err(m) => {
                log::warn!(
                    "robinhood: the asset insights widget did not switch to {}: {m:?}",
                    ask.symbol
                );
                Err(format!(
                    "Robinhood Legend's asset insights widget did not switch to {}",
                    ask.symbol
                ))
            }
        }
    };
    let _ = ask.reply.send(answer);
    Ok(())
}

/// One futures search ask with the chart idle, answered: a body received within 10 s if any, else the query typed
/// into chart `chart`'s search once, spent from the budget, after the steer gap, on a visible page, and Escape once
/// the body is read; when its body was received, or why not. Never a pick: the search is closed, not answered.
async fn search(
    shared: &Shared,
    life: &Life,
    p: &Page<'_>,
    chart: usize,
    ask: SearchAsk,
    last: &mut Option<Instant>,
) -> Result<(), Health> {
    let refused = |blocked: Blocked| {
        shared.refusals.block(Some(blocked));
        Err(blocked.sentence(refusals::SEARCH, Instant::now()))
    };
    let query = &ask.query;
    let answer = 'answer: {
        if let Some((_, at)) = life.loaded_within(tap::SEARCH, query, 0, SEARCH_FRESH_MS) {
            break 'answer Ok(at);
        }
        if let Some(at) = *last {
            sleep(STEER_GAP.saturating_sub(at.elapsed())).await;
        }
        if life.visible().await.is_err() {
            break 'answer refused(Blocked::Hidden);
        }
        if ask.reply.is_closed() {
            return Ok(());
        }
        // Missed typings spend too.
        if let Err(capped) = locked(&shared.budget).spend(Instant::now()) {
            break 'answer refused(capped);
        }
        *last = Some(Instant::now());
        let since = life.now_ms();
        match p.type_futures(chart, query, || life.visible_now()).await {
            Ok(()) => {
                let end = Instant::now() + BODY_WAIT;
                let at = loop {
                    if let Some((_, at)) = life.loaded_within(tap::SEARCH, query, since, LOADED_MS)
                    {
                        break Some(at);
                    }
                    if Instant::now() >= end {
                        break None;
                    }
                    sleep(BODY_POLL).await;
                };
                p.escape().await?;
                at.ok_or_else(|| {
                    format!("Robinhood Legend's search loaded nothing for {query} within 10 s")
                })
            }
            Err(Miss::NotThere(legend::VISIBLE)) => refused(Blocked::Hidden),
            Err(Miss::Cdp(e)) => return Err(e.into()),
            Err(m) => {
                log::warn!("robinhood: the futures search did not take {query}: {m:?}");
                Err(format!("Robinhood Legend's search did not take {query}"))
            }
        }
    };
    let _ = ask.reply.send(answer);
    Ok(())
}

/// What a live chain or statistics hold on an equity asks of the chain widget.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Want {
    Chain(String, NaiveDate),
    Statistics(String),
}

impl Want {
    fn underlying(&self) -> &str {
        match self {
            Want::Chain(underlying, _) | Want::Statistics(underlying) => underlying,
        }
    }
}

/// The wants held, in the order held, each by its id.
#[derive(Default)]
struct Wants {
    next: u64,
    held: Vec<(u64, Want)>,
}

/// One hold's want, which leaves when dropped; none for an index's.
pub(crate) struct ChainHold(Option<(Weak<Mutex<Wants>>, u64)>);

impl Drop for ChainHold {
    fn drop(&mut self) {
        if let Some((wants, id)) = &self.0
            && let Some(wants) = wants.upgrade()
        {
            locked(&wants).held.retain(|(held, _)| held != id);
        }
    }
}

impl Shared {
    /// `underlying`'s live chain on `expiry` wants the chain widget while the hold lives; an index's is the MCP's
    /// alone, as Legend's chain search takes no index.
    pub(crate) fn hold_chain(&self, underlying: &Subject, expiry: NaiveDate) -> ChainHold {
        self.want(underlying, |u| Want::Chain(u, expiry))
    }

    /// `underlying`'s live statistics want the chain widget on it while the hold lives; none for an index.
    pub(crate) fn hold_statistics(&self, underlying: &Subject) -> ChainHold {
        self.want(underlying, Want::Statistics)
    }

    fn want(&self, underlying: &Subject, want: impl FnOnce(String) -> Want) -> ChainHold {
        let Subject::Instrument(Instrument::Equity { .. }) = underlying else {
            return ChainHold(None);
        };
        let Ok(symbol) = stream::spell(underlying) else {
            return ChainHold(None);
        };
        let mut wants = locked(&self.wants);
        wants.next += 1;
        let id = wants.next;
        wants.held.push((id, want(symbol)));
        drop(wants);
        let _ = self.orders.send(Control);
        ChainHold(Some((Arc::downgrade(&self.wants), id)))
    }
}

impl Shared {
    /// Whether the option contract `item` is in the chain's view on `stream` within [`BODY_WAIT`]; one still out of it
    /// is refused ([`refusals::UNVIEWED`]) until it comes into view.
    pub(crate) async fn viewed(&self, stream: &WindowStream, item: &Subject) -> Result<(), String> {
        let end = Instant::now() + BODY_WAIT;
        while !stream.serves(item) {
            if Instant::now() >= end {
                if let Ok(spelled) = stream::spell(item) {
                    self.refusals.unviewed(spelled);
                }
                return Err(refusals::UNVIEWED.into());
            }
            sleep(BODY_POLL).await;
        }
        Ok(())
    }

    /// The wants held now, the first held first.
    fn wants(&self) -> Vec<Want> {
        (locked(&self.wants).held.iter())
            .map(|(_, want)| want.clone())
            .collect()
    }

    /// The live chains held now, each its underlying and expiry.
    #[cfg(test)]
    pub(crate) fn chains_wanted(&self) -> Vec<(String, NaiveDate)> {
        (self.wants().into_iter())
            .filter_map(|w| match w {
                Want::Chain(u, e) => Some((u, e)),
                Want::Statistics(_) => None,
            })
            .collect()
    }

    /// The live statistics held now, each its underlying.
    #[cfg(test)]
    pub(crate) fn statistics_wanted(&self) -> Vec<String> {
        (self.wants().into_iter())
            .filter_map(|w| match w {
                Want::Statistics(u) => Some(u),
                Want::Chain(..) => None,
            })
            .collect()
    }
}

/// The chain widget over one life: its target, whether the page showed it since its last reload, and the
/// option trades contracts in it the page does not draw.
#[derive(Default)]
struct ChainView {
    target: Option<ChainTarget>,
    /// The reload the page last confirmed `target` after.
    shown: Option<Option<u64>>,
    /// Each held contract in a shown target with no `Trade` subscribed, since when (the life's ms).
    unseen: BTreeMap<String, u64>,
    /// Those unseen [`SEEN`], refused until the page subscribes them or they leave the target.
    undrawn: BTreeSet<String>,
    /// Steers of `target` the tap did not confirm, in a row.
    misses: u32,
}

impl ChainView {
    /// The target kept while a chain want holds it; while a statistics want holds its underlying, that underlying on a
    /// chain want's expiry, else its own; else the first chain want's, else the first statistics want's underlying on
    /// its nearest expiry.
    fn retarget(&mut self, wants: &[Want]) {
        let chain = |u: &str| {
            wants.iter().find_map(|w| match w {
                Want::Chain(on, e) if u.is_empty() || on == u => Some(ChainTarget {
                    underlying: on.clone(),
                    expiry: Some(*e),
                }),
                _ => None,
            })
        };
        let held = |t: &ChainTarget| {
            (wants.iter()).any(
                |w| matches!(w, Want::Chain(u, e) if *u == t.underlying && t.expiry == Some(*e)),
            )
        };
        let stated = |t: &ChainTarget| {
            (wants.iter()).any(|w| matches!(w, Want::Statistics(u) if *u == t.underlying))
        };
        let next = match &self.target {
            Some(t) if held(t) => Some(t.clone()),
            Some(t) if stated(t) => chain(&t.underlying).or_else(|| Some(t.clone())),
            _ => chain("").or_else(|| {
                wants.iter().find_map(|w| match w {
                    Want::Statistics(u) => Some(ChainTarget {
                        underlying: u.clone(),
                        expiry: None,
                    }),
                    Want::Chain(..) => None,
                })
            }),
        };
        if next != self.target {
            *self = Self {
                target: next,
                ..Self::default()
            };
        }
    }

    /// One ready tick over the wants, the held option trades contracts as dxLink spells them and the page's
    /// subscriptions at `now` (the life's ms): the contracts to lapse, each in the shown target and unseen for
    /// [`SEEN`], which join `undrawn`.
    fn tick(
        &mut self,
        wants: &[Want],
        held: &BTreeSet<String>,
        subs: &Subscribed,
        now: u64,
    ) -> BTreeSet<String> {
        self.retarget(wants);
        let Some(target) = &self.target else {
            return BTreeSet::new();
        };
        let drawn = |c: &String| subs.since.contains_key(&(Kind::Trade, c.clone()));
        self.undrawn.retain(|c| !drawn(c));
        if self.shown.is_none() {
            self.unseen.clear();
            return BTreeSet::new();
        }
        self.unseen.retain(|c, _| held.contains(c) && !drawn(c));
        for c in held.iter().filter(|c| target.has(c) && !drawn(c)) {
            if !self.undrawn.contains(c) {
                self.unseen.entry(c.clone()).or_insert(now);
            }
        }
        let seen = u64::try_from(SEEN.as_millis()).unwrap_or(u64::MAX);
        let lapse: BTreeSet<String> = (self.unseen.iter())
            .filter(|(_, since)| now.saturating_sub(**since) >= seen)
            .map(|(c, _)| c.clone())
            .collect();
        self.unseen.retain(|c, _| !lapse.contains(c));
        self.undrawn.extend(lapse.iter().cloned());
        lapse
    }

    /// What to steer the chain to: its target, unless the page showed it since its reload `reloaded`.
    fn steer(&self, reloaded: Option<u64>) -> Option<&ChainTarget> {
        self.target.as_ref().filter(|_| !self.shows(reloaded))
    }

    /// Whether the page showed the target since its reload `reloaded`.
    fn shows(&self, reloaded: Option<u64>) -> bool {
        self.shown == Some(reloaded)
    }

    /// A steer's end since the reload `reloaded`: shown once confirmed; [`MISSES`] in a row is drift.
    fn steered(&mut self, confirmed: bool, reloaded: Option<u64>) -> Result<(), Health> {
        if confirmed {
            (self.shown, self.misses) = (Some(reloaded), 0);
            return Ok(());
        }
        self.misses += 1;
        match &self.target {
            Some(t) if self.misses >= MISSES => Err(Health::Drift(format!(
                "Taji's option chain did not switch to {}",
                t.underlying
            ))),
            _ => Ok(()),
        }
    }
}

/// One option chain steer to `target`, the page's other steers idle (`last` its last steer's time): after the steer gap,
/// on a visible page, spent from the chart's budget; whether the tap confirmed it within [`CONFIRM`]
/// ([`chain_confirmed`]), or the refusal of what blocked it, naming the chain, or of an underlying Legend's search does
/// not list. Never a steer-back: the chain is Taji's
/// alone.
async fn chain(
    shared: &Shared,
    life: &Life,
    p: &Page<'_>,
    target: &ChainTarget,
    last: &mut Option<Instant>,
) -> Result<Result<bool, String>, Health> {
    let blocked = |blocked: Blocked| {
        shared.refusals.block(Some(blocked));
        Ok(Err(blocked.sentence(refusals::CHAIN, Instant::now())))
    };
    if let Some(at) = *last {
        sleep(STEER_GAP.saturating_sub(at.elapsed())).await;
    }
    if life.visible().await.is_err() {
        return blocked(Blocked::Hidden);
    }
    // Missed steers spend too.
    if let Err(capped) = locked(&shared.budget).spend(Instant::now()) {
        return blocked(capped);
    }
    *last = Some(Instant::now());
    let since = life.now_ms();
    let ChainTarget { underlying, expiry } = target;
    let steered = match p
        .steer_chain(underlying, *expiry, || life.visible_now())
        .await
    {
        Ok(steered) => steered,
        Err(Miss::NotThere(legend::VISIBLE)) => return blocked(Blocked::Hidden),
        Err(Miss::Cdp(e)) => return Err(e.into()),
        Err(Miss::NotThere(legend::ROW)) if life.unlists(underlying) => {
            log::info!("robinhood: Legend's search does not list {underlying}");
            shared.refusals.unlist(underlying.clone());
            return Ok(Err(refusals::unlisted(underlying)));
        }
        Err(m) => {
            log::warn!(
                "robinhood: the option chain did not switch to {underlying} {expiry:?}: {m:?}"
            );
            return Ok(Ok(false));
        }
    };
    // When the widget already showed the underlying and expiry, no new subscription fires (and out of hours no Quote
    // ticks arrive), so an already-held subscription confirms it.
    let since = if steered { since } else { 0 };
    let end = Instant::now() + CONFIRM;
    loop {
        if chain_confirmed(&locked(&life.tap).subscribed(), target, since) {
            return Ok(Ok(true));
        }
        if Instant::now() >= end {
            return Ok(Ok(false));
        }
        sleep(Duration::from_millis(500)).await;
    }
}

/// Whether the page shows `target` in its chain as of `since` (the life's ms): a row of its `Underlying` received, and
/// a `Quote` of one of its contracts (`.SPY261224C500`) subscribed or received since, as the page may keep an earlier
/// view's subscriptions.
fn chain_confirmed(subs: &tap::Subscribed, target: &ChainTarget, since: u64) -> bool {
    let fresh = |key: &(Kind, String)| {
        subs.since.get(key).is_some_and(|t| *t >= since)
            || subs.last_row.get(key).is_some_and(|t| *t >= since)
    };
    subs.last_row
        .contains_key(&(Kind::Underlying, target.underlying.clone()))
        && (subs.since.keys()).any(|key| key.0 == Kind::Quote && target.has(&key.1) && fresh(key))
}

/// Whether a chart button's `name` is a dated future (`/MESH27`), the front contract it shows for its root.
fn dated(name: &str) -> bool {
    name.strip_prefix('/')
        .is_some_and(taji_plugin::vendor::brokerage::data_request::is_dated_future)
}

/// The slots whose list a widget shows by name: a slot a widget of another list stands in for (both opened on the
/// account's newest) is not, and `repick` puts its list back.
fn mounted(rows: &Rows, bound: [bool; 2]) -> [bool; 2] {
    [0, 1].map(|slot| rows.lists.kept()[slot].id.is_some() && bound[slot])
}

/// Taji's two watchlist widgets after the chart, while its layout holds fewer than 2 (`held` by the
/// MCP's count); once it holds 2, a slot whose list was never made and no widget shows is made and picked into a
/// widget on another list. A miss, a list not made or no session yet leaves them to the next run, the chart streaming
/// meanwhile. Which slots' lists a widget shows: those a widget is named for (`mounted`); a widget fallen to another
/// list is picked back by `repick`.
async fn watchlists(
    shared: &Shared,
    life: &Life,
    p: &Page<'_>,
    held: usize,
    rows: &mut Rows,
) -> Result<[bool; 2], Health> {
    let nodes = p.nodes().await?;
    let named = lists::NAMES.map(|list| legend::shows_list(&nodes, list));
    let two = held.max(named.iter().filter(|b| **b).count()) >= 2;
    let unmade = [0, 1].map(|slot| rows.lists.kept()[slot].id.is_none() && !named[slot]);
    if two && !unmade.contains(&true) {
        return Ok(mounted(rows, named));
    }
    let Some(session) = locked(&shared.mcp).upgrade() else {
        log::info!("robinhood: no session yet; Taji's watchlists wait for the next run");
        return Ok(mounted(rows, named));
    };
    life.visible().await?;
    let before = mounted(rows, named);
    let mut made = Made {
        rows: &mut *rows,
        session: &session,
    };
    if two {
        let picked = match pick_unmade(p, unmade, &mut made).await {
            Ok(picked) => picked,
            Err(e) => return Err(e.into()),
        };
        return Ok([0, 1].map(|slot| before[slot] || picked[slot]));
    }
    let bound = match add_watchlists(p, held, &mut made).await {
        Ok(bound) => bound,
        Err(Miss::Cdp(e)) => return Err(e.into()),
        Err(m) => {
            log::warn!("robinhood: Taji's watchlists were not added: {m:?}");
            named
        }
    };
    Ok(mounted(rows, bound))
}

/// Each `unmade` slot's list made, then picked into a watchlist widget on another list ([`Page::repick`]): the
/// layout holds 2 widgets, so none is added. Which slots were picked; only a client error is an error.
async fn pick_unmade(
    p: &Page<'_>,
    unmade: [bool; 2],
    make: &mut dyn MakeList,
) -> Result<[bool; 2], CdpError> {
    let mut picked = [false; 2];
    for (slot, list) in lists::NAMES.iter().enumerate() {
        if !unmade[slot] || !make.make(slot).await {
            continue;
        }
        match p.repick(list, &make.names().await).await {
            Ok(()) => picked[slot] = true,
            Err(Miss::Cdp(e)) => return Err(e),
            Err(m) => log::warn!("robinhood: {list} was not picked into a watchlist widget: {m:?}"),
        }
    }
    Ok(picked)
}

/// Taji's `what` widget, `add`ed unlinked or else the one shown unlinked: a miss leaves it to the next run, the chart
/// streaming meanwhile.
fn built(what: &str, add: bool, done: Result<(), Miss>) -> Result<(), CdpError> {
    match done {
        Ok(()) => log::info!("robinhood: Taji's {what} is set (added: {add})"),
        Err(Miss::Cdp(e)) => return Err(e),
        Err(m) => log::warn!("robinhood: Taji's {what} was not set (added: {add}): {m:?}"),
    }
    Ok(())
}

/// Taji's futures list in a watchlist widget of its own unless one shows it, built as the chain is: the list made
/// through the MCP first, so the new widget opens on it, else, adopted, picked into it by name. A miss or no
/// session yet leaves it to the next run, the chart streaming meanwhile.
async fn futures_widget(
    shared: &Shared,
    life: &Life,
    p: &Page<'_>,
    rows: &mut Rows,
) -> Result<(), Health> {
    if legend::shows_list(&p.nodes().await?, list_rows::NAME) {
        return Ok(());
    }
    let Some(session) = locked(&shared.mcp).upgrade() else {
        return Ok(());
    };
    if let Err(e) = rows.futures.make(&session).await {
        log::warn!("robinhood: {} was not made: {e:?}", list_rows::NAME);
        return Ok(());
    }
    life.visible().await?;
    let mut made = Made {
        rows,
        session: &session,
    };
    let done = add_futures(p, &mut made).await;
    Ok(built("futures watchlist", true, done)?)
}

/// The futures list's widget added: it opens on the account's newest list, the one just made; an adopted list,
/// not the newest, is picked into it by name.
async fn add_futures(p: &Page<'_>, lists: &mut dyn MakeList) -> Result<(), Miss> {
    match p.add_watchlist(list_rows::NAME).await {
        Err(Miss::NotThere(legend::BOUND)) => p.repick(list_rows::NAME, &lists.names().await).await,
        done => done,
    }
}

/// The futures list's row writes on Taji's page, each pressed only while the page is visible.
struct Rowing<'a> {
    p: &'a Page<'a>,
    life: &'a Life,
}

impl RowPage for Rowing<'_> {
    fn add_row<'a>(&'a self, root: &'a str) -> BoxFuture<'a, Result<(), Miss>> {
        Box::pin(self.p.add_row(root, || self.life.visible_now()))
    }

    fn remove_row<'a>(&'a self, root: &'a str) -> BoxFuture<'a, Result<(), Miss>> {
        Box::pin(self.p.remove_row(root))
    }
}

/// Where a slot's list is made before its widget is added.
trait MakeList: Send {
    /// Whether the slot's list exists now.
    fn make(&mut self, slot: usize) -> BoxFuture<'_, bool>;
    /// Every list's name on the account; none when they cannot be read.
    fn names(&mut self) -> BoxFuture<'_, Vec<String>>;
}

/// Taji's lists on the account: a slot's kept list, else one `Write::Create` makes.
struct Made<'a> {
    rows: &'a mut Rows,
    session: &'a McpSession,
}

impl MakeList for Made<'_> {
    fn names(&mut self) -> BoxFuture<'_, Vec<String>> {
        Box::pin(async move {
            match Lists::listed(self.session).await {
                Ok(listed) => listed.into_iter().map(|l| l.name).collect(),
                Err(e) => {
                    log::info!("robinhood: the account's list names were not read: {e:?}");
                    Vec::new()
                }
            }
        })
    }

    fn make(&mut self, slot: usize) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            if self.rows.lists.kept()[slot].id.is_some() {
                return true;
            }
            let now = self.rows.now_ms();
            if self.rows.live.capped(now) {
                return false;
            }
            match (self.rows.lists)
                .write(self.session, &Write::Create { slot })
                .await
            {
                Ok(Applied::Created(id)) => {
                    self.rows.live.spent(now);
                    let members = &self.rows.lists.kept()[slot].members;
                    self.rows.live.created(slot, id, members, now);
                    true
                }
                Ok(Applied::Unlisted) => {
                    self.rows.live.spent(now);
                    false
                }
                Ok(Applied::Changed) => true,
                Err(e) => {
                    log::warn!("robinhood: {} was not made: {e:?}", lists::NAMES[slot]);
                    false
                }
            }
        })
    }
}

/// Adds the watchlist widget of each slot whose list no widget shows, in slot order, until the layout holds 2 (the
/// MCP counted `in_body`): `make` first makes the slot's list, so the new widget opens on it, and the widget is
/// counted once it shows it. Which slots' lists a widget shows.
async fn add_watchlists(
    p: &Page<'_>,
    in_body: usize,
    make: &mut dyn MakeList,
) -> Result<[bool; 2], Miss> {
    let nodes = p.nodes().await?;
    let mut bound = lists::NAMES.map(|list| legend::shows_list(&nodes, list));
    let mut held = in_body.max(bound.iter().filter(|b| **b).count());
    for (slot, list) in lists::NAMES.iter().enumerate() {
        if held >= 2 {
            break;
        }
        if bound[slot] {
            continue;
        }
        if !make.make(slot).await {
            break;
        }
        match p.add_watchlist(list).await {
            Ok(()) => {}
            Err(Miss::NotThere(legend::BOUND)) => p.repick(list, &make.names().await).await?,
            Err(m) => return Err(m),
        }
        bound[slot] = true;
        held += 1;
    }
    Ok(bound)
}

/// The `Missing` re-mount: each slot whose list Taji made again but no widget shows is picked again in a watchlist
/// widget's list chooser by name, at most once a minute. Which slots a widget shows after.
async fn repick(
    p: &Page<'_>,
    s: &McpSession,
    rows: &mut Rows,
    mut shown: [bool; 2],
) -> Result<[bool; 2], Health> {
    let now = rows.now_ms();
    for slot in 0..2 {
        if shown[slot]
            || *rows.live.widget(slot) != Widget::Missing
            || rows.lists.kept()[slot].id.is_none()
            || now < rows.repick_after[slot]
        {
            continue;
        }
        rows.repick_after[slot] = now + READ_RETRY_MS;
        let listed = match Lists::listed(s).await {
            Ok(listed) => listed,
            Err(e) => {
                log::info!("robinhood: the account's list names were not read: {e:?}");
                continue;
            }
        };
        // A deleted list leaves its widget on no list, so no read-back is due for it: this read is the one that sees it.
        if !listed
            .iter()
            .any(|l| rows.lists.kept()[slot].id.as_ref() == Some(&l.id))
        {
            rows.lost(slot, now);
            continue;
        }
        let names = listed.into_iter().map(|l| l.name).collect::<Vec<_>>();
        match p.repick(lists::NAMES[slot], &names).await {
            Ok(()) => {
                log::info!(
                    "robinhood: {} was picked again in its widget",
                    lists::NAMES[slot]
                );
                shown[slot] = true;
            }
            Err(Miss::Cdp(e)) => return Err(e.into()),
            Err(m) => log::warn!(
                "robinhood: {} was not picked again in its widget: {m:?}",
                lists::NAMES[slot]
            ),
        }
    }
    Ok(shown)
}

/// The name `get_legend_layouts` lists for the layout `id`; `None` while it lists none, or cannot be read.
async fn listed_name(shared: &Shared, id: &str) -> Option<String> {
    let mcp = locked(&shared.legend).upgrade()?;
    match mcp.layouts().await {
        Ok(layouts) => layouts.into_iter().find(|l| l.id == id).map(|l| l.name),
        Err(e) => {
            log::info!("robinhood: Legend's layouts were not read: {e:?}");
            None
        }
    }
}

/// The page navigated to Taji's layout `id`; [`Health::LayoutMissing`] unless it lands within [`FRONT`].
async fn to_front(life: &Life, ids: &Ids, id: &str) -> Result<(), Health> {
    let url = format!("{LEGEND}/layout/{id}");
    life.call(
        Method::PageNavigate,
        json!({"url": url}),
        Some(&ids.session),
    )
    .await?;
    match life.layout(ids, FRONT, |front| front == id).await? {
        Some(_) => Ok(()),
        None => Err(Health::LayoutMissing),
    }
}

/// Taji's layout built from scratch, its id kept the moment the URL shows it; the account's `layouts` kept before,
/// so a build cut off between the two is adopted, not built again toward the cap.
async fn build(
    shared: &Shared,
    life: &Life,
    ids: &Ids,
    p: &Page<'_>,
    layouts: &[Layout],
) -> Result<String, Health> {
    let before = match at(&life.url(ids).await?) {
        At::Layout(id) => Some(id),
        _ => None,
    };
    life.visible().await?;
    let listed: String = layouts.iter().map(|l| format!("{}\n", l.id)).collect();
    std::fs::create_dir_all(&shared.dir)
        .and_then(|()| std::fs::write(shared.dir.join(BUILDING), listed))
        .map_err(|e| Health::Drift(format!("Taji could not keep its layout build: {e}")))?;
    p.begin_layout().await.map_err(|m| match m {
        Miss::NotThere(legend::OPEN_PRESETS) => {
            // Nothing was built, so a layout the person opens next is not Taji's.
            end_build(&shared.dir);
            Health::LayoutCap
        }
        m => m.into(),
    })?;
    let id = (life
        .layout(ids, NEW_LAYOUT, |id| before.as_deref() != Some(id))
        .await?)
        .ok_or_else(|| Health::Drift("no new layout opened".into()))?;
    // At once: a build that fails later must not leave a layout no one knows of, built again toward the cap.
    keep_layout(&shared.dir, &id)?;
    Ok(id)
}

/// The drift of chart `chart` showing `symbol` while the page streams it at other intervals than its `interval` alone.
fn off_interval(chart: usize, symbol: &str, interval: Interval) -> Health {
    let on = match interval {
        Interval::OneMinute => "1 minute",
        other => other.wire(),
    };
    Health::Drift(format!(
        "Taji's chart {} is not on {on}: the page streams {symbol} at another",
        chart + 1
    ))
}

/// How a chart step ended.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Landed,
    /// Tried again; [`MISSES`] in a row is drift.
    Missed,
    /// Legend's search answered without the step's symbol.
    Unlisted,
}

/// How a step on chart `chart` to `symbol` ended, read each 500 ms for up to [`CONFIRM`]: landed once the chart shows
/// it, as `shown` reads the tree, and the page streams it at the chart's `interval`, any where not known. Read off the
/// page's state, never off an add: the page adds each chart's series anew for a second or so after a reload, and an
/// add does not say which chart it is for. A chart showing a symbol the page still streams at other intervals alone is drift.
async fn confirmed(
    life: &Life,
    p: &Page<'_>,
    (chart, symbol): (usize, &str),
    interval: Option<Interval>,
    shown: impl Fn(&[legend::Node], Option<bool>) -> bool,
) -> Result<Outcome, Health> {
    let end = Instant::now() + CONFIRM;
    loop {
        let nodes = p.nodes().await?;
        let streams = locked(&life.tap).streams(symbol, interval);
        let shown = shown(&nodes, streams);
        if shown && streams != Some(false) {
            return Ok(Outcome::Landed);
        }
        if Instant::now() >= end {
            return match (shown, interval) {
                (true, Some(interval)) => Err(off_interval(chart, symbol, interval)),
                _ => Ok(Outcome::Missed),
            };
        }
        sleep(Duration::from_millis(500)).await;
    }
}

/// One steer of chart `chart` to `want`: landed once its symbol button shows it ([`confirmed`]). No row drawn for a
/// symbol its search does not answer without, a covered control or no confirmation is a miss.
async fn steer(
    life: &Life,
    p: &Page<'_>,
    chart: usize,
    want: &str,
    interval: Option<Interval>,
) -> Result<Outcome, Health> {
    match p.steer(chart, want, || life.visible_now()).await {
        Ok(()) => {}
        Err(Miss::NotThere(legend::ROW)) if life.unlists(want) => return Ok(Outcome::Unlisted),
        Err(Miss::NotThere(legend::ROW) | Miss::Covered(_)) => return Ok(Outcome::Missed),
        Err(m) => return Err(m.into()),
    }
    // Legend streams nothing for a symbol it cannot chart, which its button shows all the same.
    let shown = |nodes: &[legend::Node], _: Option<bool>| {
        legend::symbol_button(nodes, chart).is_ok_and(|(_, b)| legend::shows(&b.name, want))
    };
    let steered = confirmed(life, p, (chart, want), interval, shown).await?;
    if steered == Outcome::Missed {
        p.escape().await?;
    }
    Ok(steered)
}

/// `symbol` added to chart `chart`'s comparisons: landed once the chart lists it and the page streams it
/// ([`confirmed`]). A control or row not there or covered, or no such confirmation, is a miss.
async fn compare(
    life: &Life,
    p: &Page<'_>,
    chart: usize,
    symbol: &str,
    interval: Option<Interval>,
) -> Result<Outcome, Health> {
    match p.compare(chart, symbol, || life.visible_now()).await {
        Ok(()) => {}
        Err(Miss::NotThere(legend::ROW)) if life.unlists(symbol) => return Ok(Outcome::Unlisted),
        Err(m) => return missed(chart, symbol, m),
    }
    let only = BTreeSet::from([symbol.to_string()]);
    let shown = |nodes: &[legend::Node], streams: Option<bool>| {
        streams.is_some() && !legend::comparisons(nodes, chart, &only).is_empty()
    };
    let compared = confirmed(life, p, (chart, symbol), interval, shown).await?;
    if compared == Outcome::Missed {
        log::info!("robinhood: chart {} never listed {symbol}", chart + 1);
    }
    Ok(compared)
}

/// `symbol` removed from chart `chart`'s comparisons: landed once its entry left the chart. A control not there
/// or covered is a miss.
async fn uncompare(p: &Page<'_>, chart: usize, symbol: &str) -> Result<Outcome, Health> {
    match p.uncompare(chart, symbol).await {
        Ok(()) => Ok(Outcome::Landed),
        Err(m) => missed(chart, symbol, m),
    }
}

/// A comparison step's `m`: tried again, unless the page is hidden or the miss is no control's.
fn missed(chart: usize, symbol: &str, m: Miss) -> Result<Outcome, Health> {
    match m {
        Miss::NotThere(legend::VISIBLE) => Err(Health::Hidden),
        Miss::NotThere(_) | Miss::Covered(_) => {
            log::info!("robinhood: chart {} missed {symbol}: {m:?}", chart + 1);
            Ok(Outcome::Missed)
        }
        m => Err(m.into()),
    }
}

/// What a ready tick writes to and reads from: the seated login's session (none yet: nothing is written or read), the
/// seated stream and the refusals.
struct Facing<'a> {
    session: Option<&'a McpSession>,
    stream: &'a WindowStream,
    refusals: &'a Refusals,
}

/// Taji's two lists over the task's lives (`ROBINHOOD-UNIFIED.md` § The live-set algorithm): each ready tick places
/// the held trades symbols and equity quote symbols on them through the lane, serves the equity quotes whose rows the
/// page keeps sending, refuses and lapses the trades symbols they cannot carry, and reads each list back when due.
struct Rows {
    lists: Lists,
    live: LiveSet,
    t0: Instant,
    /// The page's clock, which its subscriptions' times are read on.
    page: Instant,
    /// Each item as the page spells it, as last held: a lapsed hold's refusal is still named.
    spelled: BTreeMap<Item, String>,
    /// When the page last loaded or reloaded.
    reloaded: Option<u64>,
    /// No read-back of a slot before this, after one failed.
    read_after: [u64; 2],
    /// No re-pick of a slot's list in a widget before this, after one.
    repick_after: [u64; 2],
    /// No making of a slot's list before this, after one try.
    make_after: [u64; 2],
    /// The rows each widget draws.
    drawn: usize,
    futures: FutureList,
}

impl Rows {
    /// Both lists as kept in `dir`, Taji's members its own, not the person's.
    fn load(dir: &Path) -> Self {
        Self::drawing(dir, ROWS)
    }

    /// As [`Rows::load`], each widget drawing `rows`.
    fn drawing(dir: &Path, rows: usize) -> Self {
        let lists = Lists::load(dir);
        let kept = lists.kept().clone().map(|k| (k.id, k.members));
        Rows {
            live: LiveSet::kept(kept, rows, 0),
            lists,
            t0: Instant::now(),
            page: Instant::now(),
            spelled: BTreeMap::new(),
            reloaded: None,
            read_after: [0; 2],
            repick_after: [0; 2],
            make_after: [0; 2],
            drawn: rows,
            futures: FutureList::load(dir),
        }
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.t0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// The page loaded now on a clock started at `page`, a widget showing each `mounted` slot's list.
    fn loaded(&mut self, mounted: [bool; 2], page: Instant) {
        self.page = page;
        self.reloaded();
        self.futures.loaded();
        let now = self.now_ms();
        for slot in (0..2).filter(|slot| mounted[*slot]) {
            self.live.mounted(slot, now);
        }
    }

    /// The page reloaded now: its subscriptions start over.
    fn reloaded(&mut self) {
        self.reloaded = Some(self.now_ms());
    }

    /// One ready tick over the page's subscriptions `subs`, a widget named for each `shown` slot's list: the health
    /// sentence, if any.
    async fn tick(
        &mut self,
        at: &Facing<'_>,
        subs: &Subscribed,
        visible: bool,
        shown: [bool; 2],
    ) -> Option<String> {
        let now = self.now_ms();
        // A recreated list shown again by its name.
        for slot in (0..2).filter(|slot| shown[*slot]) {
            if *self.live.widget(slot) == Widget::Missing && self.lists.kept()[slot].id.is_some() {
                self.live.mounted(slot, now);
            }
        }
        let trades = self
            .items(at.session, at.stream.held(DataProduct::Trades))
            .await;
        // A pair's and an index's quotes are not served from their rows (below), so no row is spent on them alone.
        let mut quotes = at.stream.held(DataProduct::Quotes);
        quotes.retain(|(class, _)| *class == InstrumentClass::Equity);
        let quotes = self.items(at.session, quotes).await;

        let served = (self.live).observe(&self.lists.serving(subs), self.reloaded, visible, now);
        // Served while its `Quote` row keeps arriving: a quiet one goes back to the poll. A pair's and an index's
        // bid and ask are the poll's.
        let page = self.page.elapsed().as_millis();
        let fresh = |symbol: &String| {
            (subs.last_row.get(&(Kind::Quote, symbol.clone())))
                .is_some_and(|t| page < u128::from(*t) + u128::from(FRESH_MS))
        };
        at.stream.serve(
            (served.iter())
                .filter_map(|item| match item {
                    Item::Equity(symbol) if fresh(symbol) => Some(symbol.clone()),
                    _ => None,
                })
                .collect(),
        );

        let tick = self.live.want(&trades, &quotes, now);
        let mut read = tick.read.clone();
        let mut paused = false;
        if let Some(w) = &tick.write {
            let done = match at.session {
                Some(s) => self.lists.write(s, w).await,
                None => Err(Lane::Busy),
            };
            match (&done, w) {
                (Ok(Applied::Created(id)), Write::Create { slot }) => {
                    let members = &self.lists.kept()[*slot].members;
                    self.live.created(*slot, id.clone(), members, now);
                }
                (Err(Lane::Paused(_)), _) => paused = true,
                (Err(Lane::Mcp(e)), w) => {
                    log::warn!("robinhood: a write to Taji's watchlists failed: {e:?}");
                    // Its list may be gone: read it back now.
                    if let Write::Add { list, .. } | Write::Remove { list, .. } = w
                        && let Some(slot) = (0..2)
                            .find(|s| self.lists.kept()[*s].id.as_deref() == Some(list.as_str()))
                    {
                        read.push(slot);
                    }
                }
                _ => {}
            }
            // The venue's refusal, unlike a failure to reach it, is not retried.
            if let Err(Lane::Mcp(McpError::Vendor(_) | McpError::NotFoundAlone { .. })) = &done {
                self.live.rejected(w);
            } else {
                self.live.acked(w, done.is_ok(), now);
            }
        }

        if tick.write.is_none()
            && let Some(s) = at.session
        {
            self.make_missing(s, now).await;
        }

        // Refused before lapsed, so the re-ask a lapse brings is routed elsewhere.
        at.refusals
            .rows(tick.refused.iter().filter_map(|(item, cause)| {
                let cause = match cause {
                    live_set::Cause::NoRoom => refusals::Cause::NoRoom,
                    live_set::Cause::Refused => refusals::Cause::Refused,
                    live_set::Cause::Unrendered => refusals::Cause::Unrendered,
                };
                Some((self.spelled.get(item)?.clone(), cause))
            }));
        let lapse = (tick.lapse.iter())
            .filter_map(|item| self.spelled.get(item).cloned())
            .collect();
        at.stream.lapse_trades(&lapse);

        if let Some(s) = at.session {
            read.dedup();
            for slot in read {
                self.read_back(s, slot, now).await;
            }
        }
        self.note(paused, now)
    }

    /// The first slot whose list was not made (a refused login, a busy lane), made again at most once a minute while
    /// the day's writes last.
    async fn make_missing(&mut self, s: &McpSession, now: u64) {
        if self.live.capped(now) {
            return;
        }
        let Some(slot) = (0..2).find(|&slot| {
            self.lists.kept()[slot].id.is_none()
                && *self.live.widget(slot) == Widget::Missing
                && !self.live.create_pending(slot)
                && now >= self.make_after[slot]
        }) else {
            return;
        };
        self.make_after[slot] = now + READ_RETRY_MS;
        match self.lists.write(s, &Write::Create { slot }).await {
            Ok(Applied::Created(id)) => {
                self.live.spent(now);
                let members = &self.lists.kept()[slot].members;
                self.live.created(slot, id, members, now);
            }
            Ok(Applied::Unlisted) => self.live.spent(now),
            Ok(Applied::Changed) => {}
            Err(e) => log::info!("robinhood: {} was not made: {e:?}", lists::NAMES[slot]),
        }
    }

    /// Each held `(class, spelling)` as a list item; a pair by its id, none until the session reads it.
    async fn items(
        &mut self,
        session: Option<&McpSession>,
        held: BTreeSet<(InstrumentClass, String)>,
    ) -> BTreeSet<Item> {
        let mut items = BTreeSet::new();
        for (class, spelled) in held {
            let item = match class {
                InstrumentClass::Equity => Item::Equity(spelled.clone()),
                InstrumentClass::Index => Item::Index(spelled.clone()),
                InstrumentClass::Crypto => {
                    let Some(s) = session else { continue };
                    match self.lists.pair_id(s, &spelled).await {
                        Ok(Some(pair_id)) => Item::Crypto { pair_id },
                        Ok(None) => continue,
                        Err(e) => {
                            log::info!("robinhood: the pair ids were not read: {e:?}");
                            continue;
                        }
                    }
                }
                _ => continue,
            };
            self.spelled.insert(item.clone(), spelled);
            items.insert(item);
        }
        items
    }

    /// The slot's list is gone from the account: forgotten, and made again as the live set allows.
    fn lost(&mut self, slot: usize, now: u64) {
        log::info!("robinhood: {} is gone from the account", lists::NAMES[slot]);
        self.lists.gone(slot);
        self.live.read_back(slot, None, now);
    }

    /// The slot's list read back; one the account no longer lists is gone.
    async fn read_back(&mut self, s: &McpSession, slot: usize, now: u64) {
        if now < self.read_after[slot] {
            return;
        }
        let Some(id) = self.lists.kept()[slot].id.clone() else {
            return;
        };
        let read = self.lists.read(s, slot).await;
        let gone = match read {
            Ok(items) => {
                self.live.read_back(slot, Some(items), now);
                return;
            }
            // A failed read alone could be a blip: the account's lists say whether the list is gone.
            Err(e) => match Lists::listed(s).await {
                Ok(listed) => !listed.iter().any(|l| l.id == id),
                Err(_) => {
                    log::info!("robinhood: {} was not read back: {e:?}", lists::NAMES[slot]);
                    false
                }
            },
        };
        if gone {
            self.lost(slot, now);
        } else {
            self.read_after[slot] = now + READ_RETRY_MS;
        }
    }

    /// What keeps the lists from carrying every held symbol: a list no widget shows, a widget drifted or drawing fewer
    /// rows, the lane paused, the day's writes spent.
    fn note(&self, paused: bool, now: u64) -> Option<String> {
        let mut said: Vec<String> = (0..2)
            .filter_map(|slot| match self.live.widget(slot) {
                Widget::Drift(why) => Some(format!(
                    "Robinhood Legend's watchlist {why}, so its symbols poll"
                )),
                Widget::Missing if self.lists.kept()[slot].id.is_some() => Some(format!(
                    "Robinhood Legend shows no watchlist on {}, so its symbols poll",
                    lists::NAMES[slot]
                )),
                Widget::Missing => Some(format!(
                    "Robinhood has not made Taji's watchlist {} yet, so its symbols poll until it is",
                    lists::NAMES[slot]
                )),
                Widget::Showing if self.live.cap(slot) < self.drawn => Some(format!(
                    "Robinhood Legend's watchlist {} draws only {} of its {} rows, so symbols past them poll",
                    lists::NAMES[slot],
                    self.live.cap(slot),
                    self.drawn
                )),
                _ => None,
            })
            .collect();
        if paused {
            said.push(
                "Robinhood paused Taji's watchlist writes, so new symbols poll for now".into(),
            );
        }
        if self.live.capped(now) {
            said.push("Taji wrote its Robinhood watchlists 200 times in 24 hours, its cap, so new symbols poll for now".into());
        }
        (!said.is_empty()).then(|| said.join("; "))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::AtomicUsize;

    use taji_plugin::BoxFuture;
    use taji_plugin::launch::{Ended, Launch};
    use taji_plugin::vendor::brokerage::traits::LiveStream;
    use taji_plugin::vendor::brokerage::{BarEvent, Subject};
    use taji_plugin::vendor::types::Timeframe;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, duplex};
    use tokio::sync::{broadcast, oneshot};
    use tokio::time::sleep_until;

    use super::*;

    const LOGIN: &str = "https://robinhood.com/login?redirect_to=%2Flegend";
    pub(crate) const LAYOUT: &str =
        "https://robinhood.com/legend/layout/0f6e1c2a-7b3d-4e5f-8a9b-0c1d2e3f4a5b";
    const CLOSED: &str = "Robinhood's window closed";
    const SIGNED_OUT: &str = "Sign in to Robinhood in Taji's Chrome window";

    const LAYOUT_ID: &str = "0f6e1c2a-7b3d-4e5f-8a9b-0c1d2e3f4a5b";

    /// Legend's tree with one unlinked chart on `symbol`, each of `more` another (its nodes from 30 + 10 × its number,
    /// each chart in a container of its own), chart 1 listing `compared`, and a dialog when `dialog`; no tree for an
    /// empty one.
    fn ax(
        symbol: &str,
        more: &[String],
        compared: &[String],
        dialog: bool,
        row: Option<&str>,
    ) -> Value {
        let of = |id: i64, role: &str, name: &str| {
            json!({"nodeId": id.to_string(), "ignored": false, "backendDOMNodeId": id,
                "role": {"type": "role", "value": role}, "name": {"type": "computedString", "value": name}})
        };
        let node = |id: i64, name: &str| of(id, "button", name);
        if symbol.is_empty() {
            return json!({"nodes": []});
        }
        let header = |at: i64, symbol: &str| {
            let mut ns = vec![
                node(at, "Secondary Foreground"),
                node(at + 1, symbol),
                node(at + 2, "Select an Interval"),
            ];
            if row.is_some() {
                ns.push(node(at + 3, "Comparisons Menu"));
            }
            ns
        };
        let mut nodes = header(10, symbol);
        nodes.extend(
            (200..)
                .zip(compared)
                .map(|(id, name)| of(id, "StaticText", name)),
        );
        if !more.is_empty() {
            let inside = |parent: &str, ns: Vec<Value>| -> Vec<Value> {
                (ns.into_iter())
                    .map(|mut n| {
                        n["parentId"] = parent.into();
                        n
                    })
                    .collect()
            };
            let box_of = |id: &str, parent: Option<&str>| {
                json!({"nodeId": id, "ignored": false, "role": {"type": "role", "value": "generic"},
                    "parentId": parent})
            };
            let mut nested = vec![box_of("r", None), box_of("c1", Some("r"))];
            nested.extend(inside("c1", nodes));
            for (k, symbol) in (2..).zip(more) {
                let id = format!("c{k}");
                nested.push(box_of(&id, Some("r")));
                nested.extend(inside(&id, header(30 + 10 * k, symbol)));
            }
            nodes = nested;
        }
        if let Some(row) = row {
            nodes.extend([
                of(14, "menuitem", "Add symbol"),
                of(15, "textbox", "Search symbols"),
                of(16, "menuitem", row),
            ]);
            let field = nodes.len() - 2;
            nodes[field]["properties"] = json!([{"name": "focused", "value": {"type": "booleanOrUndefined", "value": true}}]);
            nodes.extend(
                (17..)
                    .zip(["All", "Equities", "Futures", "Crypto"])
                    .map(|(i, c)| node(i, c)),
            );
        }
        if dialog {
            nodes.push(json!({"nodeId": "12", "ignored": false, "backendDOMNodeId": 12,
                "role": {"type": "role", "value": "dialog"}, "name": {"type": "computedString", "value": ""}}));
        }
        json!({"nodes": nodes})
    }

    /// A message to the fake Chrome: an event line to write, or its end (exit 3, as the helper's on Chrome's).
    pub(crate) enum Say {
        Event(Value),
        Quit,
    }

    /// The supervisor and Chrome behind it, faked: each start runs a page that answers by method, its URL `url`, which
    /// a navigation to a layout moves.
    #[derive(Default)]
    pub(crate) struct Chrome {
        url: Arc<Mutex<String>>,
        /// The window's `windowState`; a rectangle on one not `normal` is refused, as Chrome does.
        state: Arc<Mutex<String>>,
        refuse: Option<String>,
        sent: Arc<Mutex<Vec<Value>>>,
        say: Mutex<Option<mpsc::UnboundedSender<Say>>>,
        starts: AtomicUsize,
        /// Every start asked for, refused ones too.
        asked: AtomicUsize,
        anew: AtomicUsize,
        /// The chart's symbol button on the fake Legend page; none, no chart.
        pub(crate) symbol: Arc<Mutex<String>>,
        /// The symbol buttons of the page's further charts, each unlinked.
        pub(crate) more: Arc<Mutex<Vec<String>>>,
        /// The comparisons chart 1 lists.
        pub(crate) compared: Arc<Mutex<Vec<String>>>,
        /// The search row its comparisons menu lists, open at once; none, no menu.
        pub(crate) row: Arc<Mutex<Option<String>>>,
        /// Programs whose stdin or stdout closed.
        ended: Arc<AtomicUsize>,
        /// A dialog on the page: whether it survives Escape.
        dialog: Arc<Mutex<Option<bool>>>,
        /// The window's left and top as Chrome reports them: a park's clamped, as macOS does.
        at: Arc<Mutex<(i64, i64)>>,
        /// `Browser.getVersion`'s `product`.
        product: Arc<Mutex<String>>,
        /// How long Chrome takes to exit once its stdin closes, as it flushes its profile.
        linger: Arc<Mutex<Duration>>,
        /// A navigation to a layout does not land.
        pinned: Arc<AtomicBool>,
        /// What the page shows and answers when its widgets matter, in place of the one chart on `symbol`.
        pub(crate) look: Arc<Mutex<Option<legend::tests::Look>>>,
    }

    /// Where macOS leaves a window parked off every screen.
    const CLAMPED: (i64, i64) = (3000, 2000);

    impl Launch for Chrome {
        fn start(
            &self,
            sidecar: &str,
            args: Vec<String>,
        ) -> BoxFuture<'static, Result<Run, Refused>> {
            assert_eq!(sidecar, "window");
            assert_eq!(args.len(), 2, "the profile and the port");
            self.asked.fetch_add(1, Ordering::SeqCst);
            if let Some(why) = self.refuse.clone() {
                return Box::pin(async move { Err(Refused::Off(why)) });
            }
            self.starts.fetch_add(1, Ordering::SeqCst);
            let (stdin, program_in) = duplex(1 << 16);
            let (mut program_out, stdout) = duplex(1 << 16);
            let (exited, exit) = oneshot::channel();
            let (kill, mut killed) = oneshot::channel::<Duration>();
            let (say, mut said) = mpsc::unbounded_channel();
            *self.say.lock().unwrap() = Some(say);
            let url = self.url.clone();
            let sent = self.sent.clone();
            let state = self.state.clone();
            let symbol = self.symbol.clone();
            let more = self.more.clone();
            let compared = self.compared.clone();
            let row = self.row.clone();
            let ended = self.ended.clone();
            let dialog = self.dialog.clone();
            let at = self.at.clone();
            let product = self.product.clone();
            let linger = self.linger.clone();
            let pinned = self.pinned.clone();
            let look = self.look.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(program_in).lines();
                let mut asked = false;
                loop {
                    let reply = tokio::select! {
                        line = lines.next_line() => match line {
                            Ok(Some(line)) => serde_json::from_str::<Value>(&line).unwrap(),
                            _ => break,
                        },
                        // The supervisor closes the program's stdin itself for a run's end asked by its drop.
                        wait = &mut killed, if !asked => {
                            asked = true;
                            if wait.is_err() {
                                break;
                            }
                            continue;
                        }
                        say = said.recv() => match say {
                            Some(Say::Event(ev)) => ev,
                            Some(Say::Quit) | None => break,
                        },
                    };
                    let reply = if reply["id"].is_null() {
                        reply
                    } else {
                        let m = reply;
                        sent.lock().unwrap().push(m.clone());
                        let mut state = state.lock().unwrap();
                        let rectangle = m["params"]["bounds"]["left"].is_i64();
                        let normal = matches!(state.as_str(), "" | "normal");
                        if m["method"] == "Browser.setWindowBounds" && rectangle && !normal {
                            let refused = "To resize minimized/maximized/fullscreen window, \
                                           restore it to normal state first.";
                            json!({"id": m["id"], "error": {"code": -32000, "message": refused}})
                        } else {
                            if let Some(to) = m["params"]["bounds"]["windowState"].as_str() {
                                *state = to.to_string();
                            }
                            if let (Some(left), Some(top)) = (
                                m["params"]["bounds"]["left"].as_i64(),
                                m["params"]["bounds"]["top"].as_i64(),
                            ) {
                                *at.lock().unwrap() = (left.min(CLAMPED.0), top.min(CLAMPED.1));
                            }
                            let mut dialog = dialog.lock().unwrap();
                            if m["method"] == "Input.dispatchKeyEvent"
                                && m["params"]["key"] == "Escape"
                                && *dialog == Some(false)
                            {
                                *dialog = None;
                            }
                            let window_state = if normal { "normal" } else { state.as_str() };
                            let method = m["method"].as_str().unwrap();
                            let seen = look.lock().unwrap().as_ref().and_then(|look| {
                                look.answer(method, &m["params"], &sent.lock().unwrap())
                            });
                            let result = match method {
                                "Browser.getWindowBounds" => {
                                    let (left, top) = *at.lock().unwrap();
                                    json!({"bounds": {"windowState": window_state, "left": left, "top": top}})
                                }
                                "Browser.getVersion" => {
                                    json!({"product": *product.lock().unwrap()})
                                }
                                "Target.createTarget" => json!({"targetId": "T1"}),
                                "Target.attachToTarget" => json!({"sessionId": "S1"}),
                                "Browser.getWindowForTarget" => {
                                    json!({"windowId": 7, "bounds": {}})
                                }
                                "Target.getTargetInfo" => {
                                    let url = url.lock().unwrap().clone();
                                    json!({"targetInfo": {"targetId": "T1", "type": "page", "url": url}})
                                }
                                "Page.navigate" => {
                                    let to = m["params"]["url"].as_str().unwrap();
                                    if to.contains("/layout/") && !pinned.load(Ordering::SeqCst) {
                                        *url.lock().unwrap() = to.to_string();
                                    }
                                    json!({})
                                }
                                "Accessibility.getFullAXTree" => ax(
                                    &symbol.lock().unwrap(),
                                    &more.lock().unwrap(),
                                    &compared.lock().unwrap(),
                                    dialog.is_some(),
                                    row.lock().unwrap().as_deref(),
                                ),
                                "DOM.getBoxModel" => {
                                    json!({"model": {"border": [0, 0, 10, 0, 10, 10, 0, 10]}})
                                }
                                "Page.getLayoutMetrics" => json!({"cssVisualViewport":
                                    {"scale": 1.0, "zoom": 1.0, "clientWidth": 800.0, "clientHeight": 600.0}}),
                                "DOM.describeNode" => json!({"node": {"backendNodeId": 1000}}),
                                "DOM.getNodeForLocation" => json!({"backendNodeId": 1000}),
                                _ => json!({}),
                            };
                            json!({"id": m["id"], "result": seen.unwrap_or(result)})
                        }
                    };
                    let line = format!("{reply}\n");
                    if program_out.write_all(line.as_bytes()).await.is_err() {
                        break;
                    }
                }
                drop(program_out);
                ended.fetch_add(1, Ordering::SeqCst);
                let linger = *linger.lock().unwrap();
                sleep(linger).await;
                let _ = exited.send(Ended {
                    status: Some(3),
                    why: None,
                });
            });
            Box::pin(async move { Ok(Run::from_parts(stdin, stdout, exit, kill)) })
        }

        fn anew(&self, sidecar: &str) {
            assert_eq!(sidecar, "window");
            self.anew.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Chrome {
        pub(crate) fn at(url: &str) -> Arc<Self> {
            Arc::new(Chrome {
                url: Arc::new(Mutex::new(url.into())),
                ..Chrome::default()
            })
        }

        /// The `(params, sessionId)` of each `method` sent.
        pub(crate) fn of(&self, method: &str) -> Vec<(Value, Value)> {
            (self.sent.lock().unwrap().iter())
                .filter(|m| m["method"] == method)
                .map(|m| (m["params"].clone(), m["sessionId"].clone()))
                .collect()
        }

        /// Whether the page's last tree read was not let go of.
        pub(crate) fn keeps_tree(&self) -> bool {
            let methods = self.methods();
            let last = |m: &str| methods.iter().rposition(|x| x == m);
            last("Accessibility.getFullAXTree") > last("Accessibility.disable")
        }

        fn methods(&self) -> Vec<String> {
            (self.sent.lock().unwrap().iter())
                .map(|m| m["method"].as_str().unwrap().to_string())
                .collect()
        }

        pub(crate) fn say(&self, say: Say) {
            let _ = self.say.lock().unwrap().as_ref().unwrap().send(say);
        }
    }

    fn bounds((left, top, width, height): (i64, i64, i64, i64)) -> Value {
        json!({"windowId": 7, "bounds": {"left": left, "top": top, "width": width, "height": height}})
    }

    /// Legend's MCP, faked: the layouts it lists (`None`: the read refused), each chart's interval it set, the
    /// interval each chart shows before any write (1 minute where none is named), and whether `get_legend_charts`
    /// lists a chart's last set (else what it shows).
    #[derive(Default)]
    pub(crate) struct Legend {
        layouts: Mutex<Option<Vec<Layout>>>,
        pub(crate) set: Mutex<Vec<(String, Interval)>>,
        pub(crate) shown: Mutex<BTreeMap<String, Interval>>,
        pub(crate) stale: AtomicBool,
        /// `get_legend_indicators` lists no Level 2 on chart 1.
        pub(crate) bare: AtomicBool,
    }

    impl LegendMcp for Legend {
        fn layouts(&self) -> BoxFuture<'_, Result<Vec<Layout>, McpError>> {
            let listed = self.layouts.lock().unwrap().clone();
            Box::pin(async move { listed.ok_or_else(|| McpError::Shape("refused".into())) })
        }

        fn interval<'a>(
            &'a self,
            chart: &'a str,
            interval: Interval,
        ) -> BoxFuture<'a, Result<(), Lane>> {
            self.set.lock().unwrap().push((chart.to_string(), interval));
            Box::pin(async { Ok(()) })
        }

        fn chart_interval<'a>(
            &'a self,
            chart: &'a str,
        ) -> BoxFuture<'a, Result<Option<Interval>, McpError>> {
            let shown =
                (self.shown.lock().unwrap().get(chart).copied()).unwrap_or(Interval::OneMinute);
            let last = (self.set.lock().unwrap().iter().rev())
                .find(|(set, _)| set == chart)
                .map(|(_, interval)| *interval);
            let listed = match self.stale.load(Ordering::SeqCst) {
                true => shown,
                false => last.unwrap_or(shown),
            };
            Box::pin(async move { Ok(Some(listed)) })
        }

        fn level_two<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<bool, McpError>> {
            let listed = !self.bare.load(Ordering::SeqCst);
            Box::pin(async move { Ok(listed) })
        }

        fn add_level_two<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<(), Lane>> {
            Box::pin(async { Ok(()) })
        }
    }

    /// Taji's layout as the MCP lists it, named `name`, its charts `chart-1` to `chart-3` and its option chain.
    pub(super) fn tajis(name: &str) -> Layout {
        Layout {
            id: LAYOUT_ID.into(),
            name: name.into(),
            widgets: vec![
                ("chart-1".into(), "CHART".into()),
                ("chart-2".into(), "CHART".into()),
                ("chart-3".into(), "CHART".into()),
                ("chain-1".into(), "OPTION_CHAIN".into()),
                ("snap-1".into(), "SNAPSHOT".into()),
            ],
        }
    }

    /// `shared`'s Legend MCP a fake listing `layouts`, for the test's life.
    pub(super) fn faked(shared: &Shared, layouts: Option<Vec<Layout>>) -> &'static Legend {
        let legend: &'static Arc<Legend> = Box::leak(Box::new(Arc::new(Legend {
            layouts: Mutex::new(layouts),
            ..Legend::default()
        })));
        let as_mcp: Arc<dyn LegendMcp> = legend.clone();
        *locked(&shared.legend) = Arc::downgrade(&as_mcp);
        legend
    }

    /// The window over `chrome`, not started, its Legend MCP listing Taji's layout; the directory lives as long as the
    /// test.
    pub(crate) fn window(chrome: &Arc<Chrome>) -> (Arc<Shared>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let sidecar = Sidecar::new("window", chrome.clone());
        let shared = Arc::new(Shared {
            refusals: Box::leak(Box::default()),
            ..Shared::new(sidecar, dir.path().join("robinhood-window"))
        });
        faked(&shared, Some(vec![tajis(TAJI)]));
        (shared, dir)
    }

    /// `shared` started on the test's runtime, each "moved" counted in `moved`.
    pub(crate) fn start(shared: &Arc<Shared>, moved: &Arc<AtomicUsize>) {
        let moved = moved.clone();
        shared.start(
            |task| tokio::spawn(task).abort_handle(),
            move || {
                moved.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        );
    }

    /// Ready is told under the task's lock, so a stop racing a ready is told after it: the plan is never left seated
    /// ready on a stopped window.
    #[tokio::test]
    async fn ready_is_told_under_the_tasks_lock() {
        let (shared, _dir) = window(&Arc::default());
        let told = Arc::new(Mutex::new(Vec::new()));
        let (weak, seen) = (Arc::downgrade(&shared), told.clone());
        shared.start(
            |_| tokio::spawn(std::future::pending::<()>()).abort_handle(),
            || {},
            move |ready| {
                let locked = weak.upgrade().unwrap().task.try_lock().is_err();
                seen.lock().unwrap().push((ready, locked));
            },
        );
        shared.set(Health::Ready);
        shared.stop();
        assert_eq!(*told.lock().unwrap(), [(true, true), (false, true)]);
    }

    #[test]
    fn signed_in_is_whether_the_window_profile_exists() {
        let (shared, dir) = window(&Arc::default());
        assert!(!shared.signed_in());
        std::fs::create_dir_all(dir.path().join("robinhood-window/profile")).unwrap();
        assert!(shared.signed_in());
    }

    /// A profile holding Chrome's `SingletonLock`, and a layout.
    fn locked_profile(dir: &tempfile::TempDir) -> PathBuf {
        keep_layout(dir);
        let root = dir.path().join("robinhood-window");
        std::fs::create_dir_all(root.join("profile")).unwrap();
        std::fs::write(root.join("profile/SingletonLock"), "").unwrap();
        root
    }

    /// The window on and signed in over a Chrome that takes `linger` to exit, then switched off as the kernel does
    /// before a sign-out: its task stopped at once, its helper still ending.
    async fn switched_off(
        linger: Duration,
    ) -> (Arc<Chrome>, Arc<Shared>, tempfile::TempDir, PathBuf) {
        let chrome = Chrome::at(LOGIN);
        *chrome.linger.lock().unwrap() = linger;
        let (shared, dir) = window(&chrome);
        let root = locked_profile(&dir);
        start(&shared, &Arc::default());
        sleep(Duration::from_secs(1)).await;
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 1);
        shared.stop();
        assert!(!shared.running());
        (chrome, shared, dir, root)
    }

    #[tokio::test(start_paused = true)]
    async fn sign_out_removes_the_profile_once_chrome_has_exited_and_keeps_the_layout() {
        let (chrome, shared, _dir, root) = switched_off(Duration::from_secs(3)).await;
        let signing_out = tokio::spawn({
            let shared = shared.clone();
            async move { shared.sign_out().await }
        });
        sleep(Duration::from_secs(2)).await;
        assert_eq!(chrome.ended.load(Ordering::SeqCst), 1, "its stdin closed");
        assert!(
            root.join("profile").exists() && root.join("layout").exists(),
            "removed while Chrome was still exiting"
        );
        signing_out.await.unwrap().unwrap();
        assert!(!root.join("profile").exists());
        assert_eq!(
            stored_layout(&root).as_deref(),
            Some(LAYOUT_ID),
            "the next sign-in finds the same layout"
        );
        assert!(!shared.signed_in());
    }

    #[tokio::test(start_paused = true)]
    async fn sign_out_while_chrome_still_runs_at_10_s_removes_nothing() {
        let (_chrome, shared, _dir, root) = switched_off(Duration::from_secs(30)).await;
        let err = shared.sign_out().await.unwrap_err();
        assert_eq!(
            err,
            "Chrome still holds the Legend profile; quit it and sign out again"
        );
        assert!(root.join("profile").exists() && root.join("layout").exists());
    }

    #[tokio::test(start_paused = true)]
    async fn sign_out_while_the_window_still_runs_removes_nothing() {
        let (shared, dir) = window(&Arc::default());
        let root = locked_profile(&dir);
        *locked(&shared.task) = Some(tokio::spawn(std::future::pending::<()>()).abort_handle());
        let err = shared.sign_out().await.unwrap_err();
        assert_eq!(
            err,
            "Chrome still holds the Legend profile; quit it and sign out again"
        );
        assert!(root.join("profile").exists() && root.join("layout").exists());
    }

    #[tokio::test(start_paused = true)]
    async fn a_stale_lock_with_no_chrome_alive_is_removed() {
        let (shared, dir) = window(&Arc::default());
        let root = locked_profile(&dir);
        shared.sign_out().await.unwrap();
        assert!(!root.join("profile").exists() && root.join("layout").exists());

        let (_chrome, shared, _dir, root) = switched_off(Duration::ZERO).await;
        shared.sign_out().await.unwrap();
        assert!(!root.join("profile").exists() && root.join("layout").exists());
    }

    /// The window on, over `chrome`, its task running.
    fn rig(chrome: &Arc<Chrome>) -> (Arc<Shared>, tempfile::TempDir) {
        let (shared, dir) = window(chrome);
        start(&shared, &Arc::default());
        (shared, dir)
    }

    /// Taji's layout as stored by an earlier build.
    pub(crate) fn keep_layout(dir: &tempfile::TempDir) {
        std::fs::create_dir_all(dir.path().join("robinhood-window")).unwrap();
        std::fs::write(
            dir.path().join("robinhood-window/layout"),
            format!("{LAYOUT_ID}\n"),
        )
        .unwrap();
    }

    fn event(chrome: &Chrome, method: &str, params: Value) {
        chrome.say(Say::Event(json!({"method": method, "params": params})));
    }

    /// One poll of Legend's groups, the page's sign of being visible, then 5.1 s.
    pub(crate) async fn poll(chrome: &Chrome, n: usize) {
        let poll = json!({"requestId": format!("G{n}"), "request": {"method": "GET",
            "url": "https://api.robinhood.com/hippo/bw/groups/?x=1"}});
        event(chrome, "Network.requestWillBeSent", poll);
        sleep(Duration::from_millis(5_100)).await;
    }

    /// A page on Taji's layout read to ready: polled.
    pub(crate) async fn to_ready(chrome: &Chrome) {
        sleep(Duration::from_secs(1)).await;
        for n in 0..5 {
            poll(chrome, n).await;
        }
    }

    pub(crate) fn clicks(chrome: &Chrome) -> usize {
        (chrome.of("Input.dispatchMouseEvent").iter())
            .filter(|(p, _)| p["type"] == "mousePressed")
            .count()
    }

    /// A window stream seated on `shared`, holding AAPL's bars.
    async fn seated(shared: &Shared) -> (Arc<WindowStream>, broadcast::Receiver<BarEvent>) {
        let stream = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&stream);
        let rx = (stream
            .subscribe_bars(&aapl(), Timeframe::OneMinute, None)
            .await)
            .unwrap();
        (stream, rx)
    }

    /// The words of `shared`'s `down`.
    fn reason(shared: &Shared) -> Option<String> {
        shared.down().map(|down| down.reason)
    }

    /// Every info line the process logged since its first call, every test's: the first call takes the log.
    fn logged() -> Vec<String> {
        struct Lines(Mutex<Vec<String>>);
        impl log::Log for Lines {
            fn enabled(&self, _: &log::Metadata) -> bool {
                true
            }
            fn log(&self, record: &log::Record) {
                locked(&self.0).push(record.args().to_string());
            }
            fn flush(&self) {}
        }
        static LINES: Lines = Lines(Mutex::new(Vec::new()));
        if log::set_logger(&LINES).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
        locked(&LINES.0).clone()
    }

    #[tokio::test]
    async fn the_drift_line_names_its_cause() {
        logged();
        let (shared, _dir) = rig(&Chrome::at(LAYOUT));
        let why = "Taji's chart 2 did not switch to AAPL";
        shared.set(Health::Drift(why.into()));
        let line = format!("robinhood: window drift: {why}");
        assert!(logged().contains(&line), "{line}");
    }

    fn aapl() -> Subject {
        "equity:AAPL".parse().unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn a_login_url_is_signed_out_and_shows_the_window_within_2_s() {
        let chrome = Chrome::at(LOGIN);
        let (shared, _dir) = rig(&chrome);
        assert_eq!(
            reason(&shared).as_deref(),
            Some("Robinhood's window is starting")
        );
        sleep(Duration::from_secs(2)).await;
        assert_eq!(reason(&shared).as_deref(), Some(SIGNED_OUT));
        let set = chrome.of("Browser.setWindowBounds");
        assert_eq!(set.first().map(|s| &s.0), Some(&bounds(PARKED)));
        assert_eq!(set.last().map(|s| &s.0), Some(&bounds(SHOWN)));
        assert_eq!(chrome.of("Page.navigate")[0].0, json!({"url": LEGEND}));
        assert!(chrome.of("Network.enable").is_empty(), "the tap stays off");
    }

    #[test]
    fn each_health_says_who_acts() {
        let state = |health: Health| health.downed().map(|down| down.state);
        assert_eq!(state(Health::Starting), Some(DownState::Starting));
        assert_eq!(state(Health::SignedOut), Some(DownState::SignIn));
        assert_eq!(state(Health::SteeredBack), Some(DownState::Stopped));
        assert_eq!(state(Health::NeedsYou), Some(DownState::Stopped));
        for health in [
            Health::Hidden,
            Health::LayoutCap,
            Health::Silent,
            Health::LayoutMissing,
            Health::Drift("x".into()),
            Health::Closed(None),
            Health::Closed(Some("off".into())),
        ] {
            assert_eq!(
                state(health.clone()),
                Some(DownState::Retrying),
                "{health:?}"
            );
        }
        assert_eq!(state(Health::Ready), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_signed_out_reopen_brings_the_shown_window_forward_once() {
        let chrome = Chrome::at(LOGIN);
        let (shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(2)).await;
        assert_eq!(
            shared.down().map(|down| down.state),
            Some(DownState::SignIn)
        );
        let navigated = chrome.of("Page.navigate").len();
        shared.reopen();
        sleep(Duration::from_secs(1)).await;
        assert_eq!(chrome.of("Page.bringToFront"), [(json!({}), json!("S1"))]);
        assert_eq!(chrome.of("Page.navigate").len(), navigated, "not run again");
        assert_eq!(
            chrome.of("Browser.setWindowBounds").last().map(|s| &s.0),
            Some(&bounds(SHOWN))
        );
        assert_eq!(chrome.anew.load(Ordering::SeqCst), 0);
        assert_eq!(reason(&shared).as_deref(), Some(SIGNED_OUT));
    }

    #[tokio::test(start_paused = true)]
    async fn a_layout_url_turns_the_tap_on_reloads_and_parks() {
        let chrome = Chrome::at(LAYOUT);
        let (shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(3)).await;
        let methods = chrome.methods();
        let after = |m: &str, from: usize| {
            from + methods[from..]
                .iter()
                .position(|x| x == m)
                .unwrap_or_else(|| panic!("no {m} in {methods:?}"))
        };
        let enable = after("Network.enable", 0);
        let reload = after("Page.reload", enable);
        let park = after("Browser.setWindowBounds", reload);
        assert_eq!(chrome.sent.lock().unwrap()[park]["params"], bounds(PARKED));
        assert_eq!(
            chrome.of("Network.enable"),
            [(
                json!({"maxPostDataSize": 1, "maxTotalBufferSize": 32 << 20}),
                json!("S1")
            )]
        );
        assert_eq!(chrome.of("Page.reload")[0].1, json!("S1"));
        assert!(
            !chrome
                .of("Browser.setWindowBounds")
                .contains(&(bounds(SHOWN), Value::Null)),
            "a signed-in page is never shown"
        );

        chrome.say(Say::Event(json!({"method": "Target.attachedToTarget", "sessionId": "S1",
            "params": {"sessionId": "S2", "targetInfo": {"targetId": "W1", "type": "worker", "url": ""}}})));
        sleep(Duration::from_secs(1)).await;
        assert_eq!(
            chrome.of("Network.enable").last(),
            Some(&(
                json!({"maxPostDataSize": 1, "maxTotalBufferSize": 32 << 20}),
                json!("S2")
            )),
            "a child attached once the tap is on is enabled too"
        );
        assert_eq!(
            reason(&shared).as_deref(),
            Some("Robinhood's window is starting")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn chrome_exiting_is_window_closed_and_lapses_the_stream() {
        let chrome = Chrome::at(LOGIN);
        let (shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(2)).await;
        let (stream, mut rx) = seated(&shared).await;
        chrome.say(Say::Quit);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(reason(&shared).as_deref(), Some(CLOSED));
        assert!(matches!(
            rx.recv().await,
            Err(broadcast::error::RecvError::Closed)
        ));
        assert_eq!(stream.ended(&aapl()).as_deref(), Some(CLOSED));
        assert!(stream.chart_holds().bars.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_closed_life_relaunches_5_s_later_with_no_reopen() {
        let chrome = Chrome::at(LOGIN);
        let (shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(2)).await;
        chrome.say(Say::Quit);
        sleep(Duration::from_millis(4900)).await;
        assert_eq!(
            reason(&shared).as_deref(),
            Some(CLOSED),
            "down while waiting"
        );
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 1);
        sleep(Duration::from_millis(200)).await;
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 2);
        assert_eq!(chrome.anew.load(Ordering::SeqCst), 0, "no Reopen");
        assert_eq!(reason(&shared).as_deref(), Some(SIGNED_OUT));
    }

    #[tokio::test(start_paused = true)]
    async fn drift_reruns_the_page_after_its_wait() {
        let chrome = Chrome::at(LAYOUT);
        let (shared, _dir) = rig(&chrome);
        faked(&shared, None);
        sleep(Duration::from_millis(4_500)).await;
        assert_eq!(
            reason(&shared).as_deref(),
            Some("Robinhood Legend changed: no layouts were read")
        );
        assert_eq!(chrome.of("Page.navigate").len(), 1);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(chrome.of("Page.navigate").len(), 2, "the page again");
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 1, "on the same life");
    }

    /// A refused start, asked again after each wait.
    fn refusing() -> Arc<Chrome> {
        Arc::new(Chrome {
            refuse: Some("off".into()),
            ..Chrome::default()
        })
    }

    #[tokio::test(start_paused = true)]
    async fn the_waits_grow_5_15_60_s() {
        let chrome = refusing();
        let t0 = Instant::now();
        let (shared, _dir) = rig(&chrome);
        for (at_ms, asked) in [
            (4_900, 1),
            (5_100, 2),
            (19_900, 2),
            (20_100, 3),
            (79_900, 3),
            (80_100, 4),
        ] {
            tokio::time::sleep_until(t0 + Duration::from_millis(at_ms)).await;
            assert_eq!(chrome.asked.load(Ordering::SeqCst), asked, "at {at_ms} ms");
        }
        assert_eq!(
            reason(&shared).as_deref(),
            Some("Robinhood's window closed: off")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn reopen_during_a_wait_starts_at_once() {
        let chrome = refusing();
        let (shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(6)).await;
        assert_eq!(chrome.asked.load(Ordering::SeqCst), 2, "in the 15 s wait");
        shared.reopen();
        sleep(Duration::from_millis(100)).await;
        assert_eq!(chrome.asked.load(Ordering::SeqCst), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn layout_cap_retries_on_the_waits_without_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let sidecar = Sidecar::new("window", Chrome::at(LOGIN));
        let shared = Shared::new(sidecar, dir.path().to_path_buf());
        let mut tries = 0;
        for wait in &WAITS[..3] {
            let rested = rest(&shared, &Health::LayoutCap, &mut tries);
            tokio::pin!(rested);
            assert!(
                timeout(*wait - Duration::from_millis(100), &mut rested)
                    .await
                    .is_err(),
                "not before {wait:?}"
            );
            assert!(timeout(Duration::from_millis(200), rested).await.is_ok());
        }
        assert_eq!(
            Health::LayoutCap.downed(),
            Some(Downed {
                state: DownState::Retrying,
                reason: "Robinhood Legend holds 8 layouts: delete one; Taji will retry".into()
            })
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_page_detaching_is_window_closed() {
        let chrome = Chrome::at(LOGIN);
        let (shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(2)).await;
        chrome.say(Say::Event(json!({"method": "Target.detachedFromTarget",
            "params": {"sessionId": "S1", "targetId": "T1"}})));
        sleep(Duration::from_secs(1)).await;
        assert_eq!(reason(&shared).as_deref(), Some(CLOSED));
        sleep(Duration::from_secs(5)).await;
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 1, "the same Chrome");
        assert_eq!(
            chrome.of("Target.createTarget").len(),
            2,
            "a new page in it, not the closed one's sign-in wait"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_page_target_is_handed_over_and_ours_is_not() {
        let chrome = Chrome::at(LOGIN);
        let (_shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(2)).await;
        assert_eq!(
            chrome.of("Target.setDiscoverTargets"),
            [(json!({"discover": true}), Value::Null)]
        );
        for (id, kind) in [("T1", "page"), ("T2", "page"), ("W1", "service_worker")] {
            let info = json!({"targetInfo": {"targetId": id, "type": kind, "url": ""}});
            event(&chrome, "Target.targetCreated", info);
        }
        sleep(Duration::from_millis(900)).await;
        assert!(chrome.of("Taji.handOver").is_empty(), "not before 1 s");
        sleep(Duration::from_millis(200)).await;
        assert_eq!(
            chrome.of("Taji.handOver"),
            [(json!({"targetId": "T2"}), Value::Null)]
        );
    }

    #[test]
    fn a_page_the_helper_did_not_open_is_told_as_closed() {
        assert_eq!(
            handed_over(&json!({"opened": true})),
            "a page Taji did not open went to your Chrome"
        );
        for answer in [json!({"opened": false}), json!({})] {
            assert_eq!(
                handed_over(&answer),
                "a page Taji did not open was closed",
                "{answer}"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_minimized_window_is_restored_then_parked() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.state.lock().unwrap() = "minimized".into();
        let (shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(3)).await;
        assert_eq!(
            chrome.of("Browser.getWindowBounds").first().map(|s| &s.0),
            Some(&json!({"windowId": 7}))
        );
        let set: Vec<Value> = (chrome.of("Browser.setWindowBounds").into_iter())
            .map(|s| s.0)
            .collect();
        assert_eq!(
            set.get(..2),
            Some(
                &[
                    json!({"windowId": 7, "bounds": {"windowState": "normal"}}),
                    bounds(PARKED)
                ][..]
            ),
            "{set:?}"
        );
        assert_eq!(
            reason(&shared).as_deref(),
            Some("Robinhood's window is starting"),
            "not drift"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_crashed_page_is_window_closed_and_reopen_makes_a_new_page() {
        let chrome = Chrome::at(LOGIN);
        let (shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(2)).await;
        chrome.say(Say::Event(
            json!({"method": "Inspector.targetCrashed", "params": {}, "sessionId": "S1"}),
        ));
        sleep(Duration::from_secs(1)).await;
        assert_eq!(reason(&shared).as_deref(), Some(CLOSED));
        shared.reopen();
        sleep(Duration::from_secs(1)).await;
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 1, "the same Chrome");
        assert_eq!(
            chrome.of("Target.createTarget").len(),
            2,
            "a new page in it"
        );
        assert_eq!(reason(&shared).as_deref(), Some(SIGNED_OUT));
    }

    #[tokio::test(start_paused = true)]
    async fn reopen_calls_anew_and_starts_again() {
        let chrome = Chrome::at(LOGIN);
        let (shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(2)).await;
        chrome.say(Say::Quit);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(reason(&shared).as_deref(), Some(CLOSED));
        shared.reopen();
        sleep(Duration::from_secs(1)).await;
        assert_eq!(chrome.anew.load(Ordering::SeqCst), 1);
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 2);
        assert_eq!(reason(&shared).as_deref(), Some(SIGNED_OUT));
        assert_eq!(
            chrome.of("Target.createTarget").len(),
            2,
            "a new page in the new Chrome"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_start_is_window_closed_with_the_supervisors_words() {
        let off = "window is off after its 5th exit in 10 minutes, until you start it again";
        let chrome = Arc::new(Chrome {
            refuse: Some(off.into()),
            ..Chrome::default()
        });
        let (shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(
            reason(&shared),
            Some(format!("Robinhood's window closed: {off}"))
        );
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_stored_port_127_0_0_1_cannot_bind_is_replaced_and_stored() {
        let dir = tempfile::tempdir().unwrap();
        let (held, listener) = PORTS
            .clone()
            .find_map(|p| {
                std::net::TcpListener::bind(("127.0.0.1", p))
                    .ok()
                    .map(|l| (p, l))
            })
            .unwrap();
        std::fs::write(dir.path().join("port"), format!("{held}\n")).unwrap();
        let got = port(dir.path()).unwrap();
        assert_ne!(got, held, "a held port is not handed on");
        assert!(PORTS.contains(&got));
        let stored = std::fs::read_to_string(dir.path().join("port")).unwrap();
        assert_eq!(stored.trim(), got.to_string());
        drop(listener);
    }

    #[test]
    fn tajis_layout_is_the_kept_id_else_the_accounts_layout_named_taji() {
        let dir = tempfile::tempdir().unwrap();
        let other = "1a2b3c4d-0000-4000-8000-000000000001";
        let layout = |id: &str, name: &str| Layout {
            id: id.into(),
            name: name.into(),
            widgets: Vec::new(),
        };
        let found = |layouts: &[Layout]| taji_layout(dir.path(), layouts).unwrap().map(|l| l.id);
        assert_eq!(
            found(&[layout(LAYOUT_ID, "taji")]),
            None,
            "none kept or named Taji"
        );
        assert_eq!(
            found(&[layout(LAYOUT_ID, "Untitled layout"), layout(other, TAJI)]).as_deref(),
            Some(other),
            "the account's layout named Taji, adopted"
        );
        assert_eq!(
            stored_layout(dir.path()).as_deref(),
            Some(other),
            "and kept"
        );
        std::fs::write(dir.path().join("layout"), format!("{LAYOUT_ID}\n")).unwrap();
        assert_eq!(
            found(&[layout(other, TAJI), layout(LAYOUT_ID, "my own name")]).as_deref(),
            Some(LAYOUT_ID),
            "the kept id first, whatever it is named"
        );
        assert_eq!(
            found(&[layout(other, "spx")]),
            None,
            "a deleted layout is built anew"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_chart_someone_else_switched_is_steered_back_within_a_tick() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let (_stream, _rx) = seated(&shared).await;
        poll(&chrome, 5).await;
        assert_eq!(
            clicks(&chrome),
            0,
            "a chart on the wanted symbol is left alone"
        );
        *chrome.symbol.lock().unwrap() = "MSFT".into();
        poll(&chrome, 6).await;
        sleep(Duration::from_secs(1)).await;
        assert!(clicks(&chrome) > 0, "the switched chart was steered back");
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_bars_symbol_rides_a_comparison_the_chart_lists_and_streams_at_1m() {
        use taji_plugin::vendor::brokerage::DataProduct;

        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "/MESH27".into();
        *chrome.row.lock().unwrap() = Some("BTC Bitcoin".into());
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let stream = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&stream);
        let bars = |text: &str| {
            let item: Subject = text.parse().unwrap();
            let stream = stream.clone();
            async move {
                (stream
                    .subscribe_bars(&item, Timeframe::OneMinute, None)
                    .await)
                    .unwrap()
            }
        };
        let _mes = bars("continuous:@MES").await;
        poll(&chrome, 5).await;
        assert_eq!(clicks(&chrome), 0, "the chart shows /MES's front contract");
        assert_eq!(shared.front_contract("/MES").as_deref(), Some("/MESH27"));

        let _btc = bars("crypto:BTC/USD").await;
        md_open(&chrome);
        poll(&chrome, 6).await;
        assert_eq!(
            clicks(&chrome),
            4,
            "Comparisons Menu, Add symbol, the class, the search row"
        );
        // Another chart's own series, added anew just after a reload, says nothing of this chart.
        md_add(&chrome, "BTC/USD:CXBITS{=5m,a=m}");
        chrome.compared.lock().unwrap().push("BTC".into());
        sleep(Duration::from_secs(1)).await;
        md_add(&chrome, "BTC/USD:CXBITS{=m,a=m}");
        poll(&chrome, 7).await;
        poll(&chrome, 8).await;
        assert!(shared.ready(), "{:?}", shared.down());
        assert_eq!(clicks(&chrome), 4, "confirmed: compared once");
        let why = |symbol: &str| shared.refusals.why(DataProduct::Bars, symbol);
        assert_eq!(why("/MES"), None);
        assert_eq!(why("BTC/USD:CXBITS"), None);
        shared.refusals.block(Some(Blocked::Hidden));
        assert_eq!(
            why("BTC/USD:CXBITS"),
            None,
            "a comparison streams on hidden"
        );
    }

    /// A chart that lists a comparison the page streams at another interval alone is not on the interval it was read on.
    #[tokio::test(start_paused = true)]
    async fn a_comparison_streamed_at_another_interval_alone_is_drift() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "/MESH27".into();
        *chrome.row.lock().unwrap() = Some("BTC Bitcoin".into());
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        let stream = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&stream);
        md_open(&chrome);
        let mut held = Vec::new();
        for (n, text) in (5..).zip(["continuous:@MES", "crypto:BTC/USD"]) {
            let item: Subject = text.parse().unwrap();
            held.push(
                (stream
                    .subscribe_bars(&item, Timeframe::OneMinute, None)
                    .await)
                    .unwrap(),
            );
            poll(&chrome, n).await;
        }
        md_add(&chrome, "BTC/USD:CXBITS{=5m,a=m}");
        chrome.compared.lock().unwrap().push("BTC".into());
        let mut n = 7;
        while reason(&shared).is_none() && n < 12 {
            poll(&chrome, n).await;
            n += 1;
        }
        assert_eq!(
            reason(&shared).as_deref(),
            Some(
                "Robinhood Legend changed: Taji's chart 1 is not on 1 minute: the page streams BTC/USD:CXBITS at another"
            )
        );
    }

    /// The layout saves comparisons, so a run can start on a page that lists and streams one an earlier run added: its
    /// hold rides it with no click. Adding it again brings no add from the page, which read as drift.
    #[tokio::test(start_paused = true)]
    async fn a_comparison_an_earlier_run_left_streams_with_no_click() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "/MESH27".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        *chrome.look.lock().unwrap() = Some(legend::tests::compared_page());
        md_open(&chrome);
        md_add(&chrome, "BTC/USD:CXBITS{=m,a=m}");
        let stream = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&stream);
        let mut held = Vec::new();
        for text in ["continuous:@MES", "crypto:BTC/USD"] {
            let item: Subject = text.parse().unwrap();
            held.push(
                (stream
                    .subscribe_bars(&item, Timeframe::OneMinute, None)
                    .await)
                    .unwrap(),
            );
        }
        for n in 5..12 {
            poll(&chrome, n).await;
        }
        assert!(shared.ready(), "{:?}", shared.down());
        assert_eq!(clicks(&chrome), 0);
    }

    /// A future's statistics hold rides chart 1's main: once the main moves off its symbol, it lapses, refused first.
    #[tokio::test(start_paused = true)]
    async fn a_futures_statistics_hold_lapses_when_chart_1s_main_moves_off_it() {
        use taji_plugin::vendor::brokerage::DataProduct;

        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "/MESH27".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        let stream = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&stream);
        let bars = |text: &str| {
            let item: Subject = text.parse().unwrap();
            let stream = stream.clone();
            async move {
                (stream
                    .subscribe_bars(&item, Timeframe::OneMinute, None)
                    .await)
                    .unwrap()
            }
        };
        let mes = bars("continuous:@MES").await;
        poll(&chrome, 5).await;
        let (mut stats, _) = (stream.hold_statistics(&"future:MESH27".parse().unwrap())).unwrap();
        poll(&chrome, 6).await;
        assert_eq!(
            stats.try_recv(),
            Err(broadcast::error::TryRecvError::Empty),
            "held"
        );

        drop(mes);
        stream.sweep();
        poll(&chrome, 7).await;
        assert_eq!(
            shared
                .refusals
                .main_why(DataProduct::Quotes, "/MESH27")
                .as_deref(),
            Some(refusals::NOT_CHARTED)
        );
        assert!(shared.ready(), "{:?}", shared.down());
        assert_eq!(
            stats.try_recv(),
            Err(broadcast::error::TryRecvError::Closed),
            "lapsed"
        );
    }

    /// A book hold taken before the charts chose lapses once chart 1's main is another symbol's, refused first.
    #[tokio::test(start_paused = true)]
    async fn a_book_hold_chart_1_does_not_show_lapses_and_the_mains_is_kept() {
        use taji_plugin::vendor::brokerage::DataProduct;

        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "/MESH27".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        let stream = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&stream);
        let book = |text: &str| stream.hold_depth(&text.parse().unwrap()).unwrap();
        let mut mes = book("continuous:@MES");
        poll(&chrome, 5).await;
        let (mut nq, mut btc) = (book("continuous:@NQ"), book("crypto:BTC/USD"));
        let (mut front, mut back) = (book("future:MESH27"), book("future:MESM27"));
        let mut aapl = book("equity:AAPL");
        poll(&chrome, 6).await;
        assert_eq!(
            (shared.refusals.why(DataProduct::Depth, "BTC/USD:CXBITS")).as_deref(),
            Some("Robinhood Legend's chart is showing /MES for another pane")
        );
        assert!(shared.ready(), "{:?}", shared.down());
        let closed = Err(broadcast::error::TryRecvError::Closed);
        assert_eq!(nq.try_recv(), closed, "another future's lapsed");
        assert_eq!(btc.try_recv(), closed, "a pair's lapsed");
        let held = Err(broadcast::error::TryRecvError::Empty);
        assert_eq!(back.try_recv(), closed, "a back month's lapsed");
        assert_eq!(mes.try_recv(), held, "the main's is kept");
        assert_eq!(front.try_recv(), held, "its front contract's is kept");
        assert_eq!(aapl.try_recv(), held, "an equity's is the poll's meanwhile");
    }

    #[tokio::test(start_paused = true)]
    async fn a_comparison_never_added_is_drift_after_three_tries() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "/MESH27".into();
        *chrome.row.lock().unwrap() = Some("BTC Bitcoin".into());
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        let stream = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&stream);
        let mut held = Vec::new();
        for text in ["continuous:@MES", "crypto:BTC/USD"] {
            let item: Subject = text.parse().unwrap();
            held.push(
                (stream
                    .subscribe_bars(&item, Timeframe::OneMinute, None)
                    .await)
                    .unwrap(),
            );
        }
        md_open(&chrome);
        let mut n = 5;
        while reason(&shared).is_none() && n < 30 {
            poll(&chrome, n).await;
            n += 1;
        }
        assert_eq!(clicks(&chrome), 12, "three tries of four clicks");
        assert_eq!(
            reason(&shared).as_deref(),
            Some("Robinhood Legend changed: Taji's chart 1 did not compare BTC/USD:CXBITS")
        );
    }

    /// The ready tick clears a contract's out-of-view refusal once its `Quote` rows put it in the chain's view.
    #[tokio::test(start_paused = true)]
    async fn the_ready_tick_clears_a_contracts_unviewed_refusal_once_it_comes_into_view() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let stream = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&stream);
        let _spy = shared.hold_statistics(&"equity:SPY".parse().unwrap());
        let call = ".SPY261224C500";
        shared.refusals.unviewed(call.into());
        // The page draws no chain, so each tick's chain steer misses and the third is drift: one tick apart.
        sleep(Duration::from_secs(1)).await;
        let why = || shared.why(DataProduct::Statistics, call);
        assert_eq!(why().as_deref(), Some(refusals::UNVIEWED), "out of view");

        md_open(&chrome);
        let row =
            json!({"eventType": "Quote", "eventSymbol": call, "bidPrice": 1.3, "askPrice": 1.5});
        let frame = json!({"type": "FEED_DATA", "channel": 3, "data": [row]});
        let got =
            json!({"requestId": "WS", "response": {"opcode": 1, "payloadData": frame.to_string()}});
        event(&chrome, "Network.webSocketFrameReceived", got);
        sleep(READY_TICK).await;
        assert!(shared.ready(), "{:?}", shared.down());
        assert_eq!(why(), None, "in view");
    }

    /// A Level 2 reload with the day's steers spent waits out the cap, and the starting window says when it resumes.
    #[tokio::test(start_paused = true)]
    async fn a_level_two_reload_on_a_spent_day_says_when_it_resumes() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = window(&chrome);
        let legend = faked(&shared, Some(vec![tajis(TAJI)]));
        legend.bare.store(true, Ordering::SeqCst);
        keep_layout(&dir);
        let t0 = Instant::now();
        for i in 0..1000 {
            locked(&shared.budget)
                .spend(t0 + Duration::from_secs(3 * i))
                .unwrap();
        }
        let moved = Arc::new(AtomicUsize::new(0));
        start(&shared, &moved);
        let told = moved.load(Ordering::SeqCst);
        to_ready(&chrome).await;
        assert_eq!(chrome.of("Page.reload").len(), 1, "the flow's alone");
        assert_eq!(
            reason(&shared).as_deref(),
            Some(
                "Robinhood's window is starting; Robinhood Legend switched symbols 1000 times in 24 hours, Taji's cap; its chart can switch again in 24 h 0 min"
            )
        );
        assert!(moved.load(Ordering::SeqCst) > told, "told");
    }

    #[tokio::test(start_paused = true)]
    async fn a_capped_window_sends_no_click_and_refuses_with_the_reset_time() {
        use taji_plugin::vendor::brokerage::DataProduct;

        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "MSFT".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let spent = Instant::now();
        for _ in 0..20 {
            locked(&shared.budget).spend(spent).unwrap();
        }
        let (_stream, _rx) = seated(&shared).await;
        for n in 5..10 {
            poll(&chrome, n).await;
        }
        assert_eq!(clicks(&chrome), 0, "capped");
        assert!(shared.ready(), "streams on");
        let left = (spent + Duration::from_secs(60)).saturating_duration_since(Instant::now());
        let secs = left.as_secs() + u64::from(left.subsec_nanos() > 0);
        assert_eq!(
            shared.refusals.why(DataProduct::Bars, "/MES"),
            Some(format!(
                "Robinhood Legend switched symbols 20 times in a minute, Taji's cap; its chart can switch again in {secs} s"
            ))
        );
        for n in 10..18 {
            poll(&chrome, n).await;
        }
        assert!(clicks(&chrome) > 0, "steered once the first aged out");
    }

    const OTHER: &str = "https://robinhood.com/legend/layout/1a2b3c4d-0000-4000-8000-000000000001";

    #[tokio::test(start_paused = true)]
    async fn another_layout_in_front_is_steered_back_and_ten_in_30_minutes_stop_until_reopen() {
        const STOPPED: &str = "Taji steered Robinhood Legend's chart back 10 times in 30 minutes and stopped: reopen to steer again";
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let leave = || *chrome.url.lock().unwrap() = OTHER.into();
        let url = || chrome.url.lock().unwrap().clone();

        locked(&shared.backs).back(Instant::now());
        md_open(&chrome);
        for _ in 0..31 {
            keepalive(&chrome);
            sleep(Duration::from_secs(60)).await;
        }
        for _ in 0..8 {
            locked(&shared.backs).back(Instant::now());
        }
        let navigated = chrome.of("Page.navigate").len();
        let started = chrome.starts.load(Ordering::SeqCst);
        leave();
        sleep(READY_TICK).await;
        assert_eq!(
            url(),
            LAYOUT,
            "steered back, the tenth 31 min after the first"
        );
        assert_eq!(chrome.of("Page.navigate").len(), navigated + 1);
        assert!(shared.ready(), "{:?}", shared.down());
        assert_eq!(chrome.starts.load(Ordering::SeqCst), started, "no restart");

        leave();
        sleep(READY_TICK).await;
        let down = shared.down().unwrap();
        assert_eq!(
            (down.state, down.reason.as_str()),
            (DownState::Stopped, STOPPED)
        );
        let navigated = chrome.of("Page.navigate").len();
        sleep(Duration::from_secs(3600)).await;
        assert_eq!(
            chrome.of("Page.navigate").len(),
            navigated,
            "no retry in an hour"
        );
        assert_eq!(reason(&shared).as_deref(), Some(STOPPED));

        shared.reopen();
        to_ready(&chrome).await;
        assert!(shared.ready(), "reopened: {:?}", shared.down());
        leave();
        sleep(READY_TICK).await;
        assert_eq!(url(), LAYOUT, "Reopen cleared the ring");
        assert!(shared.ready(), "{:?}", shared.down());
    }

    #[tokio::test(start_paused = true)]
    async fn the_accounts_layout_named_taji_is_adopted_and_its_charts_intervals_read_not_written() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = rig(&chrome);
        let legend = faked(&shared, Some(vec![tajis(TAJI)]));
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let root = dir.path().join("robinhood-window");
        assert_eq!(stored_layout(&root).as_deref(), Some(LAYOUT_ID), "kept");
        poll(&chrome, 5).await;
        assert_eq!(*legend.set.lock().unwrap(), [], "no interval written");
        assert!(
            chrome.of("Input.dispatchMouseEvent").is_empty(),
            "no interval menu, no rename"
        );
    }

    /// The link button's name unlinked, and the menu item that unlinks.
    const UNLINKED: &str = "Secondary Foreground";
    const UNLINK: &str = "Secondary Foreground Unlinked";

    /// A page on Taji's layout, which the MCP lists with its charts and `kinds`, shown as `look` until ready: the
    /// backend nodes pressed, in order.
    async fn built_on(kinds: &[&str], look: legend::tests::Look) -> (Arc<Shared>, Vec<Value>) {
        let chrome = Chrome::at(LAYOUT);
        *chrome.look.lock().unwrap() = Some(look);
        let (shared, _dir) = rig(&chrome);
        let widgets = std::iter::repeat_n("CHART", CHARTS).chain(kinds.iter().copied());
        let widgets = (widgets.enumerate())
            .map(|(i, kind)| (format!("w{i}"), kind.to_string()))
            .collect();
        faked(
            &shared,
            Some(vec![Layout {
                widgets,
                ..tajis(TAJI)
            }]),
        );
        to_ready(&chrome).await;
        let pressed = (chrome.of("DOM.getBoxModel").iter())
            .map(|(p, _)| p["backendNodeId"].clone())
            .collect();
        (shared, pressed)
    }

    #[tokio::test(start_paused = true)]
    async fn an_empty_layout_is_built_with_the_chain_then_the_asset_insights_widget() {
        let look = legend::tests::chain_build().then(9, legend::tests::snapshot_build());
        let (shared, pressed) = built_on(&[], look).await;
        assert!(shared.ready(), "{:?}", shared.down());
        // The chain's build, then Add Widgets, the asset insights entry, its link button, the unlink item.
        let ids = [5, 6, 40, 9, 43, 63, 64, 42, 70, 5, 7, 80, 9];
        assert_eq!(pressed, ids.map(Value::from));
    }

    #[tokio::test(start_paused = true)]
    async fn an_asset_insights_widget_the_layout_lists_adds_none() {
        let look = legend::tests::Look::of(|_| legend::tests::snapshotted(Some(UNLINKED)));
        let (shared, pressed) = built_on(&[CHAIN, SNAPSHOT], look).await;
        assert!(shared.ready(), "{:?}", shared.down());
        assert!(pressed.is_empty(), "{pressed:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_linked_asset_insights_widget_is_unlinked() {
        use legend::tests::{node, snapshotted};
        let look = legend::tests::Look::of(|sent| {
            let presses = (sent.iter())
                .filter(|m| m["params"]["type"] == "mousePressed")
                .count();
            let mut ns = snapshotted(Some(if presses < 2 { "Green" } else { UNLINKED }));
            if presses == 1 {
                ns.push(node("menuitem", UNLINK, 9));
            }
            ns
        });
        let (shared, pressed) = built_on(&[CHAIN, SNAPSHOT], look).await;
        assert!(shared.ready(), "{:?}", shared.down());
        assert_eq!(
            pressed,
            [80, 9].map(Value::from),
            "its link button, then the item"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_asset_insights_widget_that_is_not_added_still_reaches_ready() {
        let look = legend::tests::Look::of(|_| {
            legend::tests::chained(true, UNLINKED, legend::tests::EXPIRY_IV)
        });
        let (shared, pressed) = built_on(&[CHAIN], look).await;
        assert!(shared.ready(), "{:?}", shared.down());
        assert_eq!(
            pressed,
            [5].map(Value::from),
            "Add Widgets, whose entry never shows"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_rename_that_misses_still_streams() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        faked(&shared, Some(vec![tajis("Untitled layout 2")]));
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        assert!(
            chrome.of("Input.insertText").is_empty(),
            "no control, no name put in"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_steer_back_that_does_not_land_is_layout_missing() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        chrome.pinned.store(true, Ordering::SeqCst);
        *chrome.url.lock().unwrap() = OTHER.into();
        sleep(FRONT - Duration::from_secs(1)).await;
        assert!(shared.ready(), "still landing: {:?}", shared.down());
        sleep(READY_TICK + Duration::from_secs(2)).await;
        assert_eq!(
            reason(&shared).as_deref(),
            Some("Taji's Robinhood Legend layout is not in front")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_launch_logs_and_keeps_the_chrome_version_and_legend_build() {
        let script = |chrome: &Chrome, rid: &str, url: &str| {
            let sent = json!({"requestId": rid, "request": {"method": "GET", "url": url}, "type": "Script"});
            event(chrome, "Network.requestWillBeSent", sent);
        };
        // The chart draws once the page's scripts are in, as Legend's does.
        let chrome = Chrome::at(LAYOUT);
        *chrome.product.lock().unwrap() = "Chrome/131.0.6778.86".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        let seen = dir.path().join("robinhood-window/seen");
        sleep(Duration::from_secs(1)).await;
        script(&chrome, "J1", "https://cdn.robinhood.com/legend/main.js");
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        assert_eq!(chrome.of("Browser.getVersion"), [(json!({}), Value::Null)]);
        let mut tap = Tap::default();
        let main = json!({"requestId": "J1", "request": {"method": "GET",
            "url": "https://cdn.robinhood.com/legend/main.js"}, "type": "Script"});
        tap.event(
            &Event {
                method: "Network.requestWillBeSent".into(),
                params: main,
                session: None,
            },
            0,
        );
        let first = tap.legend_build().unwrap();
        assert_eq!(
            std::fs::read_to_string(&seen).unwrap(),
            format!("Chrome/131.0.6778.86\n{first}\n")
        );

        *chrome.product.lock().unwrap() = "Chrome/132.0.6834.57".into();
        chrome.symbol.lock().unwrap().clear();
        shared.reopen();
        sleep(Duration::from_secs(1)).await;
        script(&chrome, "J2", "https://cdn.robinhood.com/legend/main.2.js");
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let kept = std::fs::read_to_string(&seen).unwrap();
        assert!(kept.starts_with("Chrome/132.0.6834.57\n"), "{kept}");
        assert_ne!(
            kept,
            format!("Chrome/132.0.6834.57\n{first}\n"),
            "the build changed"
        );

        let dir = dir.path().join("robinhood-window");
        let (chrome, build) = ("Chrome/132.0.6834.57", "00000000000000aa");
        assert_eq!(
            seen_line(&dir, chrome, build),
            format!(
                "the window's Chrome is {chrome}, Legend build {build} (was {})",
                kept.trim().replace('\n', ", ")
            )
        );
        assert_eq!(
            seen_line(&dir, chrome, build),
            format!("the window's Chrome is {chrome}, Legend build {build}")
        );
    }

    /// Legend's md socket with `symbol`'s deep 1m series live: opened, added, its snapshot ended.
    fn md_live(chrome: &Chrome, symbol: &str) {
        event(
            chrome,
            "Network.webSocketCreated",
            json!({"requestId": "WS",
            "url": "wss://api.robinhood.com/marketdata/streaming/legend/"}),
        );
        let add = json!({"type": "FEED_SUBSCRIPTION", "channel": 2,
            "add": [{"type": "Candle", "symbol": symbol, "fromTime": 10_000_000_000_i64}]});
        let sent =
            json!({"requestId": "WS", "response": {"opcode": 1, "payloadData": add.to_string()}});
        event(chrome, "Network.webSocketFrameSent", sent);
        md_row(chrome, symbol, 0, 0x04 | 0x08);
    }

    /// The page's deep add of `symbol`'s candle, as a comparison's pick sends.
    pub(crate) fn md_add(chrome: &Chrome, symbol: &str) {
        let add = json!({"type": "FEED_SUBSCRIPTION", "channel": 2,
            "add": [{"type": "Candle", "symbol": symbol, "fromTime": 10_000_000_000_i64}]});
        let sent =
            json!({"requestId": "WS", "response": {"opcode": 1, "payloadData": add.to_string()}});
        event(chrome, "Network.webSocketFrameSent", sent);
    }

    /// One md frame of `symbol`'s candle at `time_ms`.
    pub(crate) fn md_row(chrome: &Chrome, symbol: &str, time_ms: i64, flags: u64) {
        md_row_iv(chrome, symbol, time_ms, flags, &Value::Null);
    }

    /// [`md_row`] stating `impVolatility` (null: none).
    pub(crate) fn md_row_iv(chrome: &Chrome, symbol: &str, time_ms: i64, flags: u64, iv: &Value) {
        let mut row = json!({"eventType": "Candle", "eventSymbol": symbol, "eventFlags": flags, "time": time_ms,
            "open": 1.0, "high": 1.0, "low": 1.0, "close": 1.0, "volume": 100.0});
        if !iv.is_null() {
            row["impVolatility"] = iv.clone();
        }
        let frame = json!({"type": "FEED_DATA", "channel": 2, "data": [row]});
        let got =
            json!({"requestId": "WS", "response": {"opcode": 1, "payloadData": frame.to_string()}});
        event(chrome, "Network.webSocketFrameReceived", got);
    }

    /// One groups poll 6 s apart, as a hidden page polls.
    async fn hidden_poll(chrome: &Chrome, n: usize) {
        let poll = json!({"requestId": format!("H{n}"), "request": {"method": "GET",
            "url": "https://api.robinhood.com/hippo/bw/groups/?x=1"}});
        event(chrome, "Network.requestWillBeSent", poll);
        sleep(Duration::from_secs(6)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_hidden_window_streams_on_and_refuses_a_new_symbol_with_its_sentence() {
        use taji_plugin::vendor::brokerage::DataProduct;

        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "BTC".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        let stream = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&stream);
        let btc: Subject = "crypto:BTC/USD".parse().unwrap();
        let mut rx = (stream
            .subscribe_bars(&btc, Timeframe::OneMinute, None)
            .await)
            .unwrap();
        md_live(&chrome, "BTC/USD:CXBITS{=m,a=m}");
        for n in 0..6 {
            hidden_poll(&chrome, n).await;
        }
        let why = |symbol: &str| shared.refusals.why(DataProduct::Bars, symbol);
        assert_eq!(
            why("/MES").as_deref(),
            Some("Robinhood Legend is hidden and cannot switch symbols")
        );
        assert_eq!(why("BTC/USD:CXBITS"), None, "the held symbol");
        assert!(shared.ready(), "{:?}", shared.down());
        md_row(&chrome, "BTC/USD:CXBITS{=m,a=m}", 60_000, 0);
        let Ok(BarEvent::Live(bar)) = timeout(Duration::from_secs(1), rx.recv()).await.unwrap()
        else {
            panic!("no live bar");
        };
        assert_eq!(bar.bar.time, 60, "the minute after the snapshot");
        assert_eq!(chrome.of("Page.reload").len(), 1, "flow's reload alone");
        assert_eq!(clicks(&chrome), 0);
        for n in 6..12 {
            poll(&chrome, n).await;
        }
        assert_eq!(why("/MES"), None, "visible again: it rides a comparison");
    }

    #[tokio::test(start_paused = true)]
    async fn stop_drops_the_helpers_run_and_clears_down() {
        let chrome = Chrome::at(LOGIN);
        let (shared, _dir) = rig(&chrome);
        sleep(Duration::from_secs(2)).await;
        assert!(shared.down().is_some());
        shared.stop();
        sleep(Duration::from_secs(1)).await;
        assert_eq!(chrome.ended.load(Ordering::SeqCst), 1, "the helper ended");
        assert_eq!(shared.down(), None);
        sleep(Duration::from_secs(60)).await;
        assert_eq!(chrome.asked.load(Ordering::SeqCst), 1, "no start while off");
    }

    #[tokio::test(start_paused = true)]
    async fn start_after_stop_launches_a_new_helper_and_reaches_ready() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        shared.stop();
        sleep(Duration::from_secs(1)).await;
        start(&shared, &Arc::default());
        assert_eq!(
            reason(&shared).as_deref(),
            Some("Robinhood's window is starting")
        );
        to_ready(&chrome).await;
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 2);
        assert!(shared.ready(), "{:?}", shared.down());
    }

    #[tokio::test(start_paused = true)]
    async fn start_twice_launches_one_helper() {
        let chrome = Chrome::at(LOGIN);
        let (shared, _dir) = rig(&chrome);
        start(&shared, &Arc::default());
        sleep(Duration::from_secs(2)).await;
        start(&shared, &Arc::default());
        sleep(Duration::from_secs(2)).await;
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_subscription_ordered_after_a_restart_is_steered() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "MSFT".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        shared.stop();
        start(&shared, &Arc::default());
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let before = clicks(&chrome);
        let (_stream, _rx) = seated(&shared).await;
        sleep(Duration::from_secs(1)).await;
        assert!(
            clicks(&chrome) > before,
            "steered within a second, before the ready tick: the order was read"
        );
    }

    /// The source's plan, seated not ready, is seated again at each change of ready: Refused, Realtime, Refused.
    #[tokio::test(start_paused = true)]
    async fn ready_reseats_the_plan() {
        use taji_plugin::vendor::Source;
        use taji_plugin::vendor::brokerage::data_request::Access;
        use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};

        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = window(&chrome);
        keep_layout(&dir);
        let source = Arc::new(crate::source::RobinhoodAgentic::with_window(shared.clone()));
        let hub = taji_trading::hub::Hub::sourced(
            Vec::new(),
            vec![source.clone()],
            tokio::runtime::Handle::current(),
            taji_trading::hub::store::Store::temp(),
        );
        let p = crate::provider();
        let cx = taji_trading::hub::fake::cx(&hub, p);
        let access = || {
            [InstrumentClass::Future, InstrumentClass::Crypto]
                .map(|class| hub.grants().access(p, class, Some(DataProduct::Bars)))
        };
        let _ = source.seat(&cx);
        assert_eq!(access(), [Some(Access::Refused); 2], "seated not ready");
        source.option(&cx, "window", true);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        assert_eq!(access(), [Some(Access::Realtime); 2], "ready");
        chrome.say(Say::Quit);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(access(), [Some(Access::Refused); 2], "closed");
    }

    /// A control something covers is a miss, tried again, not drift that restarts the window.
    #[tokio::test(start_paused = true)]
    async fn a_covered_comparison_is_a_miss() {
        let mut look = legend::tests::compared_page();
        look.hit = Box::new(|_| 77);
        let (cdp, _log) = legend::tests::rig(look).await;
        assert_eq!(
            uncompare(&legend::tests::page(&cdp), 0, "QQQ").await,
            Ok(Outcome::Missed)
        );
    }

    /// A continuous future's `instrument` row trades as the dated contract the chart's button shows, through no stated
    /// date, while the window is ready and holds it; before it holds it, another future, or the window off, refused.
    #[tokio::test(start_paused = true)]
    async fn the_window_states_the_front_contract_a_continuous_trades_as() {
        use taji_plugin::vendor::Unit;
        use taji_plugin::vendor::brokerage::reference::instrument::Row;
        use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};

        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "/MESH27".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let source = Arc::new(crate::source::RobinhoodAgentic::with_window(shared.clone()));
        let hub = taji_trading::hub::Hub::sourced(
            Vec::new(),
            vec![source.clone()],
            tokio::runtime::Handle::current(),
            taji_trading::hub::store::Store::temp(),
        );
        let cx = taji_trading::hub::fake::cx(&hub, crate::provider());
        let instrument = |item: &str| Unit {
            product: DataProduct::Instrument,
            class: InstrumentClass::Future,
            asked: Some(item.parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: std::collections::BTreeMap::new(),
            refresh: false,
        };
        let (mes, es) = (instrument("continuous:@MES"), instrument("continuous:@ES"));
        let read = |ask| crate::source::read(&source, &cx, ask);
        assert!(read(&mes).await.is_err(), "not held");

        let stream = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&stream);
        let _rx = (stream.subscribe_bars(
            &"continuous:@MES".parse().unwrap(),
            Timeframe::OneMinute,
            None,
        ))
        .await
        .unwrap();
        poll(&chrome, 5).await;
        let body = read(&mes).await.expect("stated");
        let stated = &body["rows"][0];
        assert_eq!(
            (&stated["trades_as"], &stated["until"]),
            (&json!("future:MESH27"), &Value::Null)
        );
        let facts = &crate::source::FACTS;
        let rows: Vec<Row> = ((facts.inputs)(DataProduct::Instrument, &body).iter())
            .flat_map(|raw| match (facts.rows)(DataProduct::Instrument, raw, 7) {
                taji_plugin::vendor::Rows::Instrument(rows) => rows,
                _ => Vec::new(),
            })
            .collect();
        assert_eq!(
            rows.iter()
                .map(|row| (&row.symbol, &row.item))
                .collect::<Vec<_>>(),
            [(
                &stated["symbol"].as_str().unwrap().to_string(),
                &"continuous:@MES".to_string()
            )]
        );
        // The page subscribes no dxLink spelling of `/MES` here (`bodies`' tests do).
        crate::source::tests::holds_but(
            InstrumentClass::Future,
            DataProduct::Instrument,
            &rows,
            &["exchange"],
        );
        assert!(read(&es).await.is_err(), "another future");
        // The hub asks Robinhood for the contract only where it can name it.
        let held = |item: &str| {
            let ask =
                crate::source::tests::tick_ask(InstrumentClass::Future, DataProduct::Quotes, item);
            let (tx, _rx) = taji_plugin::vendor::tick_channel(16);
            crate::source::open_ticks(&source, &cx, &ask, tx).map(drop)
        };
        use taji_plugin::vendor::VendorError;
        assert!(matches!(
            held("continuous:@MES"),
            Err(VendorError::NoContinuous(_))
        ));
        assert!(matches!(
            held("continuous:@ES"),
            Err(VendorError::NoSource(_))
        ));
        shared.stop();
        assert!(read(&mes).await.is_err(), "the window off");
    }

    /// With its option off the window does not reopen, and an asked reopen leaves no permit: the first start's wait
    /// runs whole.
    #[tokio::test(start_paused = true)]
    async fn reopen_is_refused_while_the_window_is_off() {
        use taji_plugin::vendor::Source;

        let chrome = refusing();
        let (shared, _dir) = window(&chrome);
        let source = crate::source::RobinhoodAgentic::with_window(shared.clone());
        assert!(!source.reopens(), "off");
        source.reopen();
        shared.reopen();
        start(&shared, &Arc::default());
        sleep(Duration::from_secs(1)).await;
        assert_eq!(chrome.asked.load(Ordering::SeqCst), 1, "in the 5 s wait");
        assert!(source.reopens(), "on and down");
    }

    #[tokio::test(start_paused = true)]
    async fn each_health_change_calls_moved_once() {
        let chrome = Chrome::at(LOGIN);
        let (shared, _dir) = window(&chrome);
        let moved = Arc::new(AtomicUsize::new(0));
        start(&shared, &moved);
        sleep(Duration::from_secs(2)).await;
        assert_eq!(moved.load(Ordering::SeqCst), 2, "starting, then signed out");
        chrome.say(Say::Quit);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(moved.load(Ordering::SeqCst), 3, "closed");
        sleep(Duration::from_secs(5)).await;
        assert_eq!(
            moved.load(Ordering::SeqCst),
            5,
            "starting, then signed out again"
        );
    }

    /// Legend's md socket opened.
    pub(crate) fn md_open(chrome: &Chrome) {
        event(
            chrome,
            "Network.webSocketCreated",
            json!({"requestId": "WS",
            "url": "wss://api.robinhood.com/marketdata/streaming/legend/"}),
        );
    }

    /// One md keepalive frame.
    fn keepalive(chrome: &Chrome) {
        let frame = json!({"type": "KEEPALIVE", "channel": 0});
        let got =
            json!({"requestId": "WS", "response": {"opcode": 1, "payloadData": frame.to_string()}});
        event(chrome, "Network.webSocketFrameReceived", got);
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_tap_reloads_once_then_is_not_ready() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        md_open(&chrome);
        for _ in 0..10 {
            keepalive(&chrome);
            sleep(Duration::from_secs(60)).await;
        }
        assert!(shared.ready(), "keepalives alone: {:?}", shared.down());
        assert_eq!(chrome.of("Page.reload").len(), 1, "flow's reload alone");
        keepalive(&chrome);
        let quiet = Instant::now();
        sleep_until(quiet + SILENCE - Duration::from_secs(1)).await;
        assert_eq!(chrome.of("Page.reload").len(), 1, "not before 120 s");
        sleep_until(quiet + SILENCE + READY_TICK + Duration::from_secs(1)).await;
        assert_eq!(chrome.of("Page.reload").len(), 2);
        assert_eq!(chrome.of("Page.reload")[1], (json!({}), json!("S1")));
        assert!(shared.ready(), "{:?}", shared.down());
        let collected = chrome.of("HeapProfiler.collectGarbage").len();
        sleep(2 * READY_TICK).await;
        assert_eq!(
            chrome.of("HeapProfiler.collectGarbage").len(),
            collected + 1
        );
        let at = quiet + SILENCE + SILENCE_AFTER_RELOAD;
        sleep_until(at - Duration::from_secs(1)).await;
        assert!(shared.ready(), "not before 60 s more: {:?}", shared.down());
        let navigated = chrome.of("Page.navigate").len();
        while shared.ready() && Instant::now() < at + 2 * READY_TICK {
            sleep(Duration::from_secs(1)).await;
        }
        let down = shared.down().unwrap();
        assert_eq!(
            (down.state, down.reason.as_str()),
            (
                DownState::Retrying,
                "Robinhood Legend's market data went silent"
            )
        );
        assert_eq!(chrome.of("Page.reload").len(), 2, "reloaded once");
        sleep(WAITS[0]).await;
        assert!(
            chrome.of("Page.navigate").len() > navigated,
            "the page again"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_login_url_in_the_ready_loop_is_signed_out_and_shows_the_window_once() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = window(&chrome);
        keep_layout(&dir);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (weak, told) = (Arc::downgrade(&shared), seen.clone());
        shared.start(
            |task| tokio::spawn(task).abort_handle(),
            move || {
                if let Some(shared) = weak.upgrade() {
                    told.lock().unwrap().push(reason(&shared));
                }
            },
            |_| {},
        );
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        *chrome.url.lock().unwrap() = LOGIN.into();
        sleep(READY_TICK + Duration::from_secs(2)).await;
        assert_eq!(
            shared.down().map(|down| down.state),
            Some(DownState::SignIn)
        );
        let shown = || {
            (chrome.of("Browser.setWindowBounds").iter())
                .filter(|s| s.0 == bounds(SHOWN))
                .count()
        };
        assert_eq!(shown(), 1);
        sleep(Duration::from_secs(600)).await;
        assert_eq!(shown(), 1, "shown once, then waits");
        assert_eq!(reason(&shared).as_deref(), Some(SIGNED_OUT));
        let missing = Some("Taji's Robinhood Legend layout is not in front".to_string());
        assert!(!seen.lock().unwrap().contains(&missing), "{seen:?}");
        let mut backs = locked(&shared.backs);
        assert!((0..9).all(|_| !backs.back(Instant::now())), "no steer-back");
    }

    #[tokio::test(start_paused = true)]
    async fn leaving_ready_clears_the_block() {
        use taji_plugin::vendor::brokerage::DataProduct;

        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let why = || shared.refusals.why(DataProduct::Bars, "/MES");
        shared.refusals.block(Some(Blocked::Hidden));
        assert!(why().is_some());
        chrome.say(Say::Quit);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(reason(&shared).as_deref(), Some(CLOSED));
        assert_eq!(why(), None, "closed");

        sleep(WAITS[0]).await;
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        shared.refusals.block(Some(Blocked::Hidden));
        shared.stop();
        assert_eq!(why(), None, "stopped");
    }

    fn escapes(chrome: &Chrome) -> usize {
        (chrome.of("Input.dispatchKeyEvent").iter())
            .filter(|(p, _)| p["key"] == "Escape" && p["type"] == "rawKeyDown")
            .count()
    }

    #[tokio::test(start_paused = true)]
    async fn a_dialog_that_survives_escape_needs_you_and_shows_the_window() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let fronted = || chrome.of("Page.bringToFront").len();

        *chrome.dialog.lock().unwrap() = Some(false);
        sleep(READY_TICK * 3).await;
        assert_eq!(escapes(&chrome), 1);
        assert!(shared.ready(), "gone after Escape: {:?}", shared.down());
        assert!(!chrome.keeps_tree(), "while ready");
        assert_eq!(fronted(), 0);

        *chrome.dialog.lock().unwrap() = Some(true);
        sleep(READY_TICK * 3).await;
        assert_eq!(escapes(&chrome), 2, "one Escape");
        let down = shared.down().unwrap();
        assert_eq!(down.state, DownState::Stopped, "{down:?}");
        assert_eq!(fronted(), 1);
        let set = chrome.of("Browser.setWindowBounds");
        assert_eq!(set.last().map(|s| &s.0), Some(&bounds(SHOWN)));
        assert!(!chrome.keeps_tree(), "while it needs you");
        let navigated = chrome.of("Page.navigate").len();
        sleep(Duration::from_secs(600)).await;
        assert_eq!(fronted(), 1, "brought to the front once");
        assert_eq!(
            chrome.of("Page.navigate").len(),
            navigated,
            "no retry in 10 min"
        );
        assert_eq!(shared.down().map(|d| d.state), Some(DownState::Stopped));

        *chrome.dialog.lock().unwrap() = None;
        shared.reopen();
        to_ready(&chrome).await;
        assert!(shared.ready(), "reopened: {:?}", shared.down());
        let set = chrome.of("Browser.setWindowBounds");
        assert_eq!(set.last().map(|s| &s.0), Some(&bounds(PARKED)), "parked");
    }

    #[tokio::test(start_paused = true)]
    async fn a_window_moved_between_ticks_is_parked_again_and_an_unmoved_one_is_left_alone() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        let set = || chrome.of("Browser.setWindowBounds");
        let parks = set().len();
        sleep(READY_TICK * 3).await;
        assert_eq!(set().len(), parks, "an unmoved window is left alone");

        *chrome.at.lock().unwrap() = (80, 80);
        sleep(READY_TICK + Duration::from_secs(1)).await;
        assert_eq!(set().len(), parks + 1);
        assert_eq!(set().last().map(|s| &s.0), Some(&bounds(PARKED)));
        assert!(chrome.of("Page.bringToFront").is_empty(), "never activated");
        assert!(shared.ready(), "{:?}", shared.down());
        sleep(READY_TICK * 3).await;
        assert_eq!(set().len(), parks + 1, "parked once");
    }

    /// Lists made by a test: each slot's name as it is made, with the presses sent by then.
    struct Making {
        made: Arc<Mutex<Vec<String>>>,
        log: legend::tests::Log,
        at: Vec<usize>,
        ok: bool,
    }

    impl MakeList for Making {
        fn names(&mut self) -> BoxFuture<'_, Vec<String>> {
            Box::pin(async { ["foo", "My First List", "Taji"].map(String::from).to_vec() })
        }

        fn make(&mut self, slot: usize) -> BoxFuture<'_, bool> {
            Box::pin(async move {
                if self.ok {
                    let presses = (legend::tests::of(&self.log, "Input.dispatchMouseEvent").iter())
                        .filter(|p| p["type"] == "mousePressed")
                        .count();
                    self.at.push(presses);
                    self.made
                        .lock()
                        .unwrap()
                        .push(lists::NAMES[slot].to_string());
                }
                self.ok
            })
        }
    }

    /// Taji's layout: the chart, Add Widgets, its watchlist entry while the menu is open, and a watchlist widget on
    /// each list in `shown`, then one more each time the entry is pressed, on the newest list made.
    fn legend_page(made: Arc<Mutex<Vec<String>>>, shown: &[&str]) -> legend::tests::Look {
        use legend::tests::{chart, node, within};
        let first = shown.len();
        let mounted = Mutex::new(shown.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        legend::tests::Look::of(move |sent| {
            let presses = (sent.iter())
                .filter(|m| m["params"]["type"] == "mousePressed")
                .count();
            let mut mounted = mounted.lock().unwrap();
            while mounted.len() - first < presses / 2 {
                let newest = made.lock().unwrap().last().cloned();
                mounted.push(newest.unwrap_or_else(|| "My First List".into()));
            }
            let mut ns = within(&["root", "chart"], chart("Secondary Foreground", "SPY"));
            ns.push(node("button", "Add Widgets", 5));
            if presses % 2 == 1 {
                ns.push(node("button", "Add watchlist table", 6));
            }
            for (k, list) in (0..).zip(mounted.iter()) {
                let id = 100 + 10 * k;
                ns.extend(within(
                    &["root", &format!("watchlist {k}")],
                    vec![
                        node("button", "Secondary Foreground", id),
                        node("button", "AAPL", id + 1),
                        node("button", list, id + 2),
                        node("button", "Add symbol", id + 3),
                    ],
                ));
            }
            ns
        })
    }

    /// `add_watchlists` on a page showing `shown`, its body counting `in_body`: what it bound, the lists made with
    /// the presses sent before each, and the controls pressed.
    async fn add_on(
        shown: &[&str],
        in_body: usize,
        ok: bool,
    ) -> ([bool; 2], Vec<String>, Vec<usize>, Vec<Value>) {
        let made = Arc::new(Mutex::new(Vec::new()));
        let (cdp, log) = legend::tests::rig(legend_page(made.clone(), shown)).await;
        let p = legend::tests::page(&cdp);
        let mut making = Making {
            made: made.clone(),
            log: log.clone(),
            at: Vec::new(),
            ok,
        };
        let bound = add_watchlists(&p, in_body, &mut making).await.unwrap();
        let nodes = p.nodes().await.unwrap();
        assert_eq!(legend::symbol_button(&nodes, 0).unwrap().1.name, "SPY");
        assert_eq!(
            legend::check(&nodes, 0),
            Ok(()),
            "the watchlists' rows are not charts"
        );
        let pressed = (legend::tests::of(&log, "DOM.getBoxModel").iter())
            .map(|p| p["backendNodeId"].clone())
            .collect();
        let made = made.lock().unwrap().clone();
        (bound, made, making.at, pressed)
    }

    #[tokio::test(start_paused = true)]
    async fn the_build_adds_two_watchlist_widgets_in_order_each_on_its_list() {
        let (bound, made, at, pressed) = add_on(&[], 0, true).await;
        assert_eq!(bound, [true, true]);
        assert_eq!(made, ["Taji", "Taji 2"]);
        assert_eq!(at, [0, 2], "each list made before its widget's first press");
        assert_eq!(pressed, [json!(5), json!(6), json!(5), json!(6)]);
    }

    /// The futures list's widget is added beside Taji's two, opening on the list just made.
    #[tokio::test(start_paused = true)]
    async fn the_futures_widget_opens_on_its_list_just_made() {
        let made = Arc::new(Mutex::new(vec![list_rows::NAME.to_string()]));
        let (cdp, log) = legend::tests::rig(legend_page(made.clone(), &["Taji", "Taji 2"])).await;
        let p = legend::tests::page(&cdp);
        let mut making = Making {
            made,
            log: log.clone(),
            at: Vec::new(),
            ok: true,
        };
        add_futures(&p, &mut making).await.unwrap();
        assert!(legend::shows_list(
            &p.nodes().await.unwrap(),
            list_rows::NAME
        ));
        let pressed: Vec<Value> = (legend::tests::of(&log, "DOM.getBoxModel").iter())
            .map(|p| p["backendNodeId"].clone())
            .collect();
        assert_eq!(
            pressed,
            [json!(5), json!(6)],
            "Add Widgets, its watchlist entry"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_layout_that_already_has_them_adds_nothing() {
        // Both lists shown, whatever the body reads.
        let (bound, made, _, pressed) = add_on(&["Taji", "Taji 2"], 0, true).await;
        assert_eq!(bound, [true, true]);
        assert!(made.is_empty() && pressed.is_empty());
        // Two watchlist widgets in the body.
        let (bound, made, _, pressed) = add_on(&[], 2, true).await;
        assert_eq!(bound, [false, false]);
        assert!(made.is_empty() && pressed.is_empty());
        // One on Taji's first list: only the second is added.
        let (bound, made, _, pressed) = add_on(&["Taji"], 1, true).await;
        assert_eq!(bound, [true, true]);
        assert_eq!(made, ["Taji 2"]);
        assert_eq!(pressed, [json!(5), json!(6)]);
    }

    /// Taji's layout with one widget in its body: Add Widgets, its entry, then a widget on the person's newest list,
    /// "foo"; that widget's chooser lists each list as Legend does (`menuitemradio`), and the item pressed is what it
    /// shows.
    fn newest_page() -> legend::tests::Look {
        use legend::tests::{chart, node, within};
        legend::tests::Look::of(move |sent| {
            let presses = (sent.iter())
                .filter(|m| m["params"]["type"] == "mousePressed")
                .count();
            let mut ns = within(&["root", "chart"], chart("Secondary Foreground", "SPY"));
            ns.push(node("button", "Add Widgets", 5));
            if presses == 1 {
                ns.push(node("button", "Add watchlist table", 6));
            }
            if presses >= 2 {
                let list = if presses >= 4 { "Taji" } else { "foo" };
                ns.extend(within(
                    &["root", "watchlist"],
                    vec![
                        node("button", "Secondary Foreground", 100),
                        node("button", "AAPL", 101),
                        node("button", list, 102),
                        node("button", "Add symbol", 103),
                    ],
                ));
            }
            if presses == 3 {
                ns.extend(within(
                    &["root", "menu"],
                    vec![
                        node("menuitem", "New watchlist", 200),
                        node("menuitemradio", "foo", 201),
                        node("menuitemradio", "Taji", 203),
                    ],
                ));
            }
            ns
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_widget_on_another_list_is_put_on_its_list_through_the_chooser() {
        let made = Arc::new(Mutex::new(Vec::new()));
        let (cdp, log) = legend::tests::rig(newest_page()).await;
        let p = legend::tests::page(&cdp);
        let mut making = Making {
            made,
            log: log.clone(),
            at: Vec::new(),
            ok: true,
        };
        let bound = add_watchlists(&p, 1, &mut making).await.unwrap();
        assert_eq!(bound, [true, false]);
        let pressed: Vec<Value> = (legend::tests::of(&log, "DOM.getBoxModel").iter())
            .map(|p| p["backendNodeId"].clone())
            .collect();
        assert_eq!(
            pressed,
            [json!(5), json!(6), json!(102), json!(203)],
            "Add Widgets, its entry, the new widget's chooser, then Taji"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn no_widget_is_added_unless_its_list_is_made() {
        let (bound, made, _, pressed) = add_on(&[], 0, false).await;
        assert_eq!(bound, [false, false]);
        assert!(made.is_empty() && pressed.is_empty());
    }

    /// Taji's layout after "Taji 2" was deleted and made again: widget A on "Taji", widget B fallen to the person's
    /// `fell_to`; B's chooser, once pressed, lists every list, and the item pressed is what B shows.
    fn fallen_page(fell_to: &'static str) -> legend::tests::Look {
        use legend::tests::{chart, node, within};
        legend::tests::Look::of(move |sent| {
            let presses = (sent.iter())
                .filter(|m| m["params"]["type"] == "mousePressed")
                .count();
            let mut ns = within(&["root", "chart"], chart("Secondary Foreground", "SPY"));
            let b = match presses {
                0 | 1 => fell_to,
                _ => "Taji 2",
            };
            for (k, list) in [(0, "Taji"), (1, b)] {
                let id = 100 + 10 * k;
                ns.extend(within(
                    &["root", &format!("watchlist {k}")],
                    vec![
                        node("button", "Secondary Foreground", id),
                        node("button", "AAPL", id + 1),
                        node("button", list, id + 2),
                        node("button", "Add symbol", id + 3),
                    ],
                ));
            }
            if presses == 1 {
                ns.extend(within(
                    &["root", "menu"],
                    vec![
                        node("menuitem", "New watchlist", 200),
                        node("menuitemradio", "foo", 201),
                        node("menuitemradio", "Taji 2", 202),
                        node("menuitemradio", "Taji", 203),
                    ],
                ));
            }
            ns
        })
    }

    /// Taji's layout holding two watchlist widgets, both on the person's "My First List"; a widget's chooser, once
    /// pressed, lists Taji's lists, and the item pressed is what that widget shows.
    fn unmade_page() -> legend::tests::Look {
        use legend::tests::{chart, node, within};
        legend::tests::Look::of(move |sent| {
            let mut lists = ["My First List", "My First List"];
            let mut menu = None;
            let mut boxed = None;
            for m in sent {
                if m["method"] == "DOM.getBoxModel" {
                    boxed = m["params"]["backendNodeId"].as_i64();
                }
                if m["params"]["type"] != "mousePressed" {
                    continue;
                }
                match boxed {
                    Some(102) => menu = Some(0),
                    Some(112) => menu = Some(1),
                    Some(item @ (201 | 202)) => {
                        if let Some(w) = menu.take() {
                            lists[w] = lists::NAMES[usize::try_from(item - 201).unwrap()];
                        }
                    }
                    _ => {}
                }
            }
            let mut ns = within(&["root", "chart"], chart("Secondary Foreground", "SPY"));
            for (k, list) in lists.iter().enumerate() {
                let id = 100 + 10 * i64::try_from(k).unwrap();
                ns.extend(within(
                    &["root", &format!("watchlist {k}")],
                    vec![
                        node("button", "Secondary Foreground", id),
                        node("button", "AAPL", id + 1),
                        node("button", list, id + 2),
                        node("button", "Add symbol", id + 3),
                    ],
                ));
            }
            if menu.is_some() {
                ns.extend(within(
                    &["root", "menu"],
                    vec![
                        node("menuitemradio", "My First List", 200),
                        node("menuitemradio", "Taji", 201),
                        node("menuitemradio", "Taji 2", 202),
                    ],
                ));
            }
            ns
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_list_never_made_is_made_and_picked_into_a_widget_once_the_layout_holds_two() {
        let made = Arc::new(Mutex::new(Vec::new()));
        let (cdp, log) = legend::tests::rig(unmade_page()).await;
        let p = legend::tests::page(&cdp);
        let mut making = Making {
            made: made.clone(),
            log: log.clone(),
            at: Vec::new(),
            ok: true,
        };
        let picked = pick_unmade(&p, [true, true], &mut making).await.unwrap();
        assert_eq!(picked, [true, true]);
        assert_eq!(*made.lock().unwrap(), ["Taji", "Taji 2"]);
        let pressed: Vec<Value> = (legend::tests::of(&log, "DOM.getBoxModel").iter())
            .map(|p| p["backendNodeId"].clone())
            .collect();
        assert_eq!(
            pressed,
            [json!(102), json!(201), json!(112), json!(202)],
            "the first widget on the person's list takes Taji, the other Taji 2"
        );
        let nodes = p.nodes().await.unwrap();
        assert_eq!(
            lists::NAMES.map(|l| legend::shows_list(&nodes, l)),
            [true, true]
        );

        // A slot already made, or one whose list is not made: nothing is pressed.
        let (cdp, log) = legend::tests::rig(unmade_page()).await;
        let p = legend::tests::page(&cdp);
        let mut refused = Making {
            made: Arc::default(),
            log: log.clone(),
            at: Vec::new(),
            ok: false,
        };
        assert_eq!(
            pick_unmade(&p, [false, true], &mut refused).await.unwrap(),
            [false, false]
        );
        assert!(legend::tests::of(&log, "Input.dispatchMouseEvent").is_empty());
    }

    #[tokio::test]
    async fn a_recreated_list_is_picked_again_in_the_widget_that_fell_off_it_and_noted_until() {
        use wiremock::matchers::{body_partial_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let lists = json!({"data": {"watchlists": [
            {"id": "list-1", "display_name": "Taji", "owner_type": "custom"},
            {"id": "mine", "display_name": "foo", "owner_type": "custom"},
            {"id": "list-9", "display_name": "Taji 2", "owner_type": "custom"},
        ]}});
        Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                json!({"method": "tools/call", "params": {"name": "get_watchlists"}}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"jsonrpc": "2.0", "id": 1, "result": {"structuredContent": lists}}),
            ))
            .mount(&server)
            .await;
        let s = crate::mcp::session::tests::session_primed(server.uri(), Duration::from_secs(5));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lists"), "list-1\nlist-9\n").unwrap();
        let mut rows = Rows::drawing(dir.path(), 2);
        rows.loaded([true, false], Instant::now());
        assert_eq!(
            rows.note(false, rows.now_ms()).as_deref(),
            Some("Robinhood Legend shows no watchlist on Taji 2, so its symbols poll")
        );

        logged();
        let (cdp, log) = legend::tests::rig(fallen_page("foo")).await;
        let p = legend::tests::page(&cdp);
        let shown = |ns: &[legend::Node]| lists::NAMES.map(|l| legend::shows_list(ns, l));
        let before = shown(&p.nodes().await.unwrap());
        assert_eq!(before, [true, false]);
        assert_eq!(
            repick(&p, &s, &mut rows, before).await.unwrap(),
            [true, true]
        );
        let pressed: Vec<Value> = (legend::tests::of(&log, "DOM.getBoxModel").iter())
            .map(|p| p["backendNodeId"].clone())
            .collect();
        assert_eq!(
            pressed,
            [json!(112), json!(202)],
            "B's chooser, then Taji 2"
        );
        assert!(legend::tests::keys(&log).is_empty());
        let line = "robinhood: Taji 2 was picked again in its widget".to_string();
        assert!(logged().contains(&line), "{line}");
        assert_eq!(shown(&p.nodes().await.unwrap()), [true, true]);
        rows.loaded([true, true], Instant::now());
        assert_eq!(rows.note(false, rows.now_ms()), None);
    }

    /// A list deleted from the account leaves its widget on no list, so no read-back is due for it: the re-pick, which
    /// reads the account's lists, forgets it and it is made again, with no click on a list that is not there.
    #[tokio::test]
    async fn a_re_pick_of_a_list_the_account_no_longer_lists_makes_it_again() {
        use wiremock::matchers::{body_partial_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let lists = json!({"data": {"watchlists": [
            {"id": "list-1", "display_name": "Taji", "owner_type": "custom"},
            {"id": "mine", "display_name": "foo", "owner_type": "custom"},
        ]}});
        Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                json!({"method": "tools/call", "params": {"name": "get_watchlists"}}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"jsonrpc": "2.0", "id": 1, "result": {"structuredContent": lists}}),
            ))
            .mount(&server)
            .await;
        let s = crate::mcp::session::tests::session_primed(server.uri(), Duration::from_secs(5));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lists"), "list-1\nlist-9\n").unwrap();
        let mut rows = Rows::drawing(dir.path(), 2);
        rows.loaded([true, false], Instant::now());
        let (cdp, log) = legend::tests::rig(fallen_page("foo")).await;
        let p = legend::tests::page(&cdp);

        assert_eq!(
            repick(&p, &s, &mut rows, [true, false]).await.unwrap(),
            [true, false]
        );
        assert!(legend::tests::of(&log, "Input.dispatchMouseEvent").is_empty());
        assert_eq!(rows.lists.kept()[1].id, None, "forgotten");
        assert!(rows.live.create_pending(1), "made again");
        assert_eq!(*rows.live.widget(1), Widget::Missing);
    }

    #[tokio::test]
    async fn a_missed_re_pick_waits_a_minute_and_a_shown_or_unmade_list_is_never_re_picked() {
        use wiremock::MockServer;
        let server = MockServer::start().await;
        let s = crate::mcp::session::tests::session_primed(server.uri(), Duration::from_secs(5));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lists"), "list-1\nlist-9\n").unwrap();
        let mut rows = Rows::drawing(dir.path(), 2);
        rows.loaded([true, false], Instant::now());
        let (cdp, log) = legend::tests::rig(fallen_page("foo")).await;
        let p = legend::tests::page(&cdp);

        // No list names read: no click, and none again within the minute.
        assert_eq!(
            repick(&p, &s, &mut rows, [true, false]).await.unwrap(),
            [true, false]
        );
        let asked = server.received_requests().await.unwrap().len();
        assert_eq!(
            repick(&p, &s, &mut rows, [true, false]).await.unwrap(),
            [true, false]
        );
        assert_eq!(server.received_requests().await.unwrap().len(), asked);
        assert!(legend::tests::of(&log, "Input.dispatchMouseEvent").is_empty());

        // Both shown, or the slot's list not made: nothing is read or clicked.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lists"), "list-1\n-\n").unwrap();
        let mut unmade = Rows::drawing(dir.path(), 2);
        unmade.loaded([true, false], Instant::now());
        assert_eq!(
            repick(&p, &s, &mut unmade, [true, false]).await.unwrap(),
            [true, false]
        );
        let mut both = Rows::drawing(dir.path(), 2);
        both.loaded([true, true], Instant::now());
        assert_eq!(
            repick(&p, &s, &mut both, [true, true]).await.unwrap(),
            [true, true]
        );
        assert_eq!(server.received_requests().await.unwrap().len(), asked);
    }

    #[test]
    fn a_slot_is_mounted_by_its_lists_name_not_by_the_layouts_widget_count() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lists"), "list-1\nlist-9\n").unwrap();
        let rows = Rows::drawing(dir.path(), 2);
        assert_eq!(mounted(&rows, [false, true]), [false, true]);
        assert_eq!(mounted(&rows, [true, true]), [true, true]);
        std::fs::write(dir.path().join("lists"), "-\nlist-9\n").unwrap();
        let rows = Rows::drawing(dir.path(), 2);
        assert_eq!(mounted(&rows, [true, true]), [false, true], "no list");
    }

    #[test]
    fn the_layouts_read_counts_watchlists_and_lists_the_charts() {
        let frame = |layouts: Value| json!({"result": {"structuredContent": {"data": {"layouts": layouts}}}});
        let widget = |id: &str, kind: &str| {
            json!({"widget_id": id, "widget_type": kind, "position": {"x": 0, "y": 0},
                "size": {"width": 8, "height": 24}})
        };
        let read = decode_layouts(&frame(json!([
            {"layout_id": "other", "name": "spx", "icon": "",
                "widgets": [widget("w1", "WATCHLIST"), widget("w2", "WATCHLIST")]},
            {"layout_id": LAYOUT_ID, "name": TAJI, "icon": "",
                "widgets": [widget("chart-1", "CHART"), widget("w3", "WATCHLIST")]},
        ])))
        .unwrap();
        assert_eq!(read[1].id, LAYOUT_ID);
        assert_eq!((read[0].count(WATCHLIST), read[1].count(WATCHLIST)), (2, 1));
        assert_eq!(read[1].count("CHART"), 1);
        assert_eq!(
            (read[0].charts(), read[1].charts()),
            (vec![], vec!["chart-1"])
        );
        assert_eq!(read[1].count(CHAIN), 0);
        let chained = Layout {
            widgets: vec![("c".into(), "OPTION_CHAIN".into())],
            ..read[1].clone()
        };
        assert_eq!(chained.count(CHAIN), 1);
        let two = Layout {
            widgets: vec![("a".into(), "CHART".into()), ("b".into(), "CHART".into())],
            ..read[1].clone()
        };
        assert_eq!(two.charts(), ["a", "b"], "in the order listed");
        assert!(decode_layouts(&frame(json!([{"name": TAJI}]))).is_err());
    }

    /// Each chart's interval is read back by its listed id at life start: one not listed, or on no hub interval, is
    /// none; nothing is written.
    #[tokio::test]
    async fn the_session_reads_each_charts_interval_back() {
        use wiremock::matchers::{body_partial_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        for (tool, data) in [
            (
                "get_legend_layouts",
                json!({"layouts": [{"layout_id": LAYOUT_ID, "name": TAJI, "widgets": [
                    {"widget_id": "chart-1", "widget_type": "CHART"},
                    {"widget_id": "chart-2", "widget_type": "CHART"},
                    {"widget_id": "chart-3", "widget_type": "CHART"}]}]}),
            ),
            (
                "get_legend_charts",
                json!({"charts": [
                    {"chart_id": "chart-1", "interval": {"amount": 1, "unit": "hour"}},
                    {"chart_id": "chart-2", "interval": {"amount": 3, "unit": "minute"}}]}),
            ),
        ] {
            Mock::given(method("POST"))
                .and(path("/mcp/trading"))
                .and(body_partial_json(
                    json!({"method": "tools/call", "params": {"name": tool}}),
                ))
                .respond_with(ResponseTemplate::new(200).set_body_json(
                    json!({"jsonrpc": "2.0", "id": 1, "result": {"structuredContent": {"data": data}}}),
                ))
                .mount(&server)
                .await;
        }
        let s = crate::mcp::session::tests::session_primed(server.uri(), Duration::from_secs(5));
        assert_eq!(
            listed_intervals(&s, LAYOUT_ID, 3).await,
            [Some(Interval::Hour), None, None]
        );
        let sent: Vec<String> = (server.received_requests().await.unwrap().iter())
            .filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok())
            .filter(|b| b["method"] == "tools/call")
            .filter_map(|b| b["params"]["name"].as_str().map(str::to_string))
            .collect();
        assert_eq!(
            sent,
            [
                "get_legend_layouts",
                "get_legend_charts",
                "get_legend_charts",
                "get_legend_charts"
            ]
        );
        assert_eq!(
            listed_intervals(&s, "1a2b3c4d-0000-4000-8000-000000000001", 3).await,
            [None; CHARTS],
            "not listed"
        );
    }

    /// What Taji's page lists in its search, each `{SYM} Example` at backend 100 on.
    const LISTED: [&str; 12] = [
        "AAPL", "MSFT", "NVDA", "AMD", "META", "AMZN", "TSLA", "INTC", "ORCL", "CSCO", "IBM",
        "QCOM",
    ];
    const ROW0: i64 = 100;

    fn insight_id(symbol: &str) -> String {
        format!("id-{symbol}")
    }

    /// Taji's page with its unlinked chart (on `SPY`) and asset insights widget: a press of either's symbol button (11,
    /// 81) opens the search, its classes and, once typed, every [`LISTED`] row; a row's click puts the chart on it when
    /// the chart's search is open, and closes the search, as Escape does. When `fickle`, someone puts the chart back on `SPY` after one tree read past the row's press.
    fn insights_page(fickle: bool) -> legend::tests::Look {
        use legend::tests::{node, search_box, snapshotted};
        legend::tests::Look::of(move |sent| {
            let (mut chart, mut open, mut typed) = ("SPY".to_string(), None, String::new());
            let (mut reads, mut row) = (0, false);
            for m in sent {
                let p = &m["params"];
                match (m["method"].as_str(), p["type"].as_str(), p["key"].as_str()) {
                    (Some("Accessibility.getFullAXTree"), ..) => reads += 1,
                    (Some("DOM.getBoxModel"), ..) => match p["backendNodeId"].as_i64() {
                        Some(b @ (11 | 81)) => (open, typed) = (Some(b), String::new()),
                        Some(b) if b >= ROW0 => {
                            if open == Some(11) {
                                (chart, row) = (LISTED[(b - ROW0) as usize].to_string(), true);
                            }
                            open = None;
                        }
                        _ => {}
                    },
                    (_, Some("mousePressed"), _) if row => (reads, row) = (0, false),
                    (_, Some("rawKeyDown"), Some("Escape")) => open = None,
                    (_, Some("keyDown"), Some(key)) => typed.push_str(key),
                    _ => {}
                }
            }
            if fickle && reads > 1 {
                chart = "SPY".into();
            }
            let mut ns = snapshotted(Some(UNLINKED));
            for n in ns.iter_mut().filter(|n| n.backend == 11) {
                n.name.clone_from(&chart);
            }
            if open.is_some() {
                ns.push(search_box(90));
                let classes = ["All", "Equities", "Futures", "Crypto", "Indexes"];
                ns.extend((classes.iter().zip(92..)).map(|(c, b)| node("button", c, b)));
                if !typed.is_empty() {
                    let rows = LISTED.iter().zip(ROW0..);
                    ns.extend(rows.map(|(s, b)| node("menuitem", &format!("{s} Example"), b)));
                }
            }
            ns
        })
    }

    /// The window ready on [`insights_page`], each listed symbol's id kept; Legend polls every `gap` with md
    /// keepalives, and each asset insights row clicked loads its symbol's feed body 300 ms later when `loads`.
    async fn insights(gap: Duration, loads: bool) -> (Arc<Chrome>, Arc<Shared>, tempfile::TempDir) {
        let chrome = Chrome::at(LAYOUT);
        *chrome.look.lock().unwrap() = Some(insights_page(false));
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        to_ready(&chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        for symbol in LISTED {
            locked(&shared.instrument_ids).insert(symbol.into(), insight_id(symbol));
        }
        md_open(&chrome);
        tokio::spawn({
            let chrome = chrome.clone();
            async move {
                let mut n = 100;
                loop {
                    let poll = json!({"requestId": format!("G{n}"), "request": {"method": "GET",
                        "url": "https://api.robinhood.com/hippo/bw/groups/?x=1"}});
                    event(&chrome, "Network.requestWillBeSent", poll);
                    keepalive(&chrome);
                    n += 1;
                    sleep(gap).await;
                }
            }
        });
        if loads {
            let (chrome, shared) = (chrome.clone(), shared.clone());
            tokio::spawn(async move {
                let mut seen = 0;
                loop {
                    sleep(Duration::from_millis(300)).await;
                    let rows: Vec<i64> = pressed(&chrome)
                        .into_iter()
                        .filter(|b| *b >= ROW0)
                        .collect();
                    let life = locked(&shared.snapshots)
                        .as_ref()
                        .and_then(|(_, life)| life.upgrade());
                    for row in rows.iter().skip(seen) {
                        let symbol = LISTED[usize::try_from(row - ROW0).unwrap()];
                        if let Some(life) = &life {
                            let now = life.now_ms();
                            locked(&life.tap).body(
                                tap::FEED,
                                insight_id(symbol),
                                0,
                                feed(symbol),
                                now,
                            );
                        }
                    }
                    seen = rows.len();
                }
            });
        }
        (chrome, shared, dir)
    }

    /// The backend nodes pressed, in order.
    fn pressed(chrome: &Chrome) -> Vec<i64> {
        (chrome.of("DOM.getBoxModel").iter())
            .filter_map(|(p, _)| p["backendNodeId"].as_i64())
            .collect()
    }

    fn feed(symbol: &str) -> String {
        format!("{{\"feed\":\"{symbol}\"}}")
    }

    /// `symbol`'s news body asked of `shared` on its own task.
    fn ask(shared: &Arc<Shared>, symbol: &str) -> tokio::task::JoinHandle<Result<String, String>> {
        let (shared, symbol) = (shared.clone(), symbol.to_string());
        tokio::spawn(async move {
            shared
                .snapshot_body(InstrumentClass::Equity, &symbol, tap::FEED)
                .await
        })
    }

    /// The asset insights steer for `row`: its symbol button, Equities, the row.
    fn steered(row: i64) -> [i64; 3] {
        [81, 93, row]
    }

    #[tokio::test(start_paused = true)]
    async fn a_body_loaded_within_5_minutes_answers_with_no_steer() {
        let (chrome, shared, _dir) = insights(Duration::from_millis(5_100), true).await;
        let life = locked(&shared.snapshots)
            .as_ref()
            .unwrap()
            .1
            .upgrade()
            .unwrap();
        locked(&life.tap).body(
            tap::FEED,
            insight_id("AAPL"),
            0,
            feed("AAPL"),
            life.now_ms(),
        );
        let asked = Instant::now();
        assert_eq!(ask(&shared, "AAPL").await.unwrap(), Ok(feed("AAPL")));
        assert_eq!(asked.elapsed(), Duration::ZERO);
        assert!(pressed(&chrome).is_empty(), "no steer");

        sleep(Duration::from_secs(300)).await;
        assert_eq!(ask(&shared, "AAPL").await.unwrap(), Ok(feed("AAPL")));
        assert_eq!(
            pressed(&chrome),
            steered(ROW0),
            "5 minutes old: steered once"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn two_asks_steer_the_asset_insights_widget_one_after_the_other() {
        let (chrome, shared, _dir) = insights(Duration::from_millis(5_100), true).await;
        let asked = Instant::now();
        let first = ask(&shared, "AAPL");
        sleep(Duration::from_millis(1)).await;
        let second = ask(&shared, "MSFT");
        assert_eq!(first.await.unwrap(), Ok(feed("AAPL")));
        assert_eq!(second.await.unwrap(), Ok(feed("MSFT")));
        assert!(asked.elapsed() >= STEER_GAP, "{:?}", asked.elapsed());
        assert_eq!(
            pressed(&chrome),
            [steered(ROW0), steered(ROW0 + 1)].concat()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_chart_steer_goes_before_a_queued_asset_insights_ask() {
        let (chrome, shared, _dir) = insights(Duration::from_millis(5_100), true).await;
        assert_eq!(ask(&shared, "NVDA").await.unwrap(), Ok(feed("NVDA")));
        // Waiting out the steer gap after NVDA's, the loop finds MSFT's ask queued and the chart wanting AAPL.
        let aapl = ask(&shared, "AAPL");
        sleep(Duration::from_secs(1)).await;
        let (_stream, _rx) = seated(&shared).await;
        let msft = ask(&shared, "MSFT");
        assert_eq!(aapl.await.unwrap(), Ok(feed("AAPL")));
        assert_eq!(msft.await.unwrap(), Ok(feed("MSFT")));
        // The chart's steer: its symbol button, Equities, AAPL's row.
        let chart = [11, 93, ROW0];
        let order = [steered(ROW0 + 2), steered(ROW0)].concat();
        assert_eq!(
            pressed(&chrome),
            [order.as_slice(), &chart, &steered(ROW0 + 1)].concat()
        );
        assert!(shared.ready(), "{:?}", shared.down());
    }

    #[tokio::test(start_paused = true)]
    async fn an_ask_behind_a_chart_that_keeps_steering_is_refused_after_30_s_and_never_steered() {
        let (chrome, shared, _dir) = insights(Duration::from_millis(5_100), true).await;
        *chrome.look.lock().unwrap() = Some(insights_page(true));
        let (_stream, _rx) = seated(&shared).await;
        sleep(Duration::from_secs(1)).await;
        let asked = Instant::now();
        assert_eq!(
            ask(&shared, "MSFT").await.unwrap(),
            Err("Robinhood Legend's chart kept steering, so the asset insights widget could not switch to MSFT within 30 s".into())
        );
        assert_eq!(asked.elapsed(), QUEUE_WAIT);
        // The chart left alone: a tick with no chart steer, which would have served the ask.
        *chrome.look.lock().unwrap() = Some(insights_page(false));
        sleep(Duration::from_secs(15)).await;
        let presses = pressed(&chrome);
        assert!(!presses.contains(&81), "{presses:?}");
        let chart_steers = presses.iter().filter(|b| **b == 11).count();
        let now = Instant::now();
        let free = (0..20)
            .take_while(|_| locked(&shared.budget).spend(now).is_ok())
            .count();
        assert_eq!(free, 20 - chart_steers, "the chart's steers alone spent");
        assert!(shared.ready(), "{:?}", shared.down());
    }

    #[tokio::test(start_paused = true)]
    async fn a_hidden_window_refuses_an_asset_insights_ask_naming_it() {
        let (chrome, shared, _dir) = insights(Duration::from_secs(6), true).await;
        sleep(Duration::from_secs(36)).await;
        assert_eq!(
            ask(&shared, "AAPL").await.unwrap(),
            Err("Robinhood Legend is hidden and cannot switch symbols".into())
        );
        assert!(pressed(&chrome).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn the_21st_steer_in_a_minute_refuses_an_asset_insights_ask_naming_the_cap() {
        let (chrome, shared, _dir) = insights(Duration::from_millis(5_100), true).await;
        for _ in 0..20 {
            locked(&shared.budget).spend(Instant::now()).unwrap();
        }
        let refused = ask(&shared, "AAPL").await.unwrap().unwrap_err();
        assert!(
            refused.starts_with(
                "Robinhood Legend switched symbols 20 times in a minute, Taji's cap; its asset insights widget can switch again in "
            ),
            "{refused}"
        );
        assert!(pressed(&chrome).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn ten_asset_insights_steers_do_not_trip_the_steer_backs() {
        let (chrome, shared, _dir) = insights(Duration::from_millis(5_100), true).await;
        let asks: Vec<_> = LISTED[..10].iter().map(|s| ask(&shared, s)).collect();
        for (asked, symbol) in asks.into_iter().zip(LISTED) {
            assert_eq!(asked.await.unwrap(), Ok(feed(symbol)));
        }
        assert_eq!(pressed(&chrome).len(), 30, "ten steers");
        let now = Instant::now();
        for n in 1..10 {
            assert!(
                !locked(&shared.backs).back(now),
                "steer-back {n} of an empty ring"
            );
        }
        assert!(shared.ready(), "{:?}", shared.down());
    }

    #[tokio::test(start_paused = true)]
    async fn an_ask_whose_body_never_loads_is_refused_after_10_s() {
        let (chrome, shared, _dir) = insights(Duration::from_millis(5_100), false).await;
        assert_eq!(
            ask(&shared, "AAPL").await.unwrap(),
            Err(
                "Robinhood Legend's asset insights widget loaded nothing for AAPL within 10 s"
                    .into()
            )
        );
        assert_eq!(pressed(&chrome), steered(ROW0));
    }

    #[tokio::test(start_paused = true)]
    async fn an_asset_insights_steer_clicks_no_headline() {
        let (chrome, shared, _dir) = insights(Duration::from_millis(5_100), true).await;
        assert_eq!(ask(&shared, "AAPL").await.unwrap(), Ok(feed("AAPL")));
        let presses = pressed(&chrome);
        assert_eq!(presses, steered(ROW0));
        // `snapshotted`'s headline as a link (86) and a button (87), and its related symbol's chip (88).
        assert!(
            presses.iter().all(|b| ![86, 87, 88].contains(b)),
            "{presses:?}"
        );
        assert_eq!(clicks(&chrome), 3);
    }

    #[tokio::test]
    async fn an_equity_is_searched_once_and_a_pair_read_from_the_catalog_the_lists_share() {
        use wiremock::matchers::{body_partial_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        for (tool, data) in [
            (
                "search",
                json!({"results": [
                    {"symbol": "AAPLW", "instrument_id": "id-other"},
                    {"symbol": "AAPL", "instrument_id": "id-AAPL"},
                ]}),
            ),
            (
                "get_currency_pairs",
                json!({"next": null, "results": [{"id": "pair-btc", "symbol": "BTC-USD"}]}),
            ),
        ] {
            Mock::given(method("POST"))
                .and(path("/mcp/trading"))
                .and(body_partial_json(
                    json!({"method": "tools/call", "params": {"name": tool}}),
                ))
                .respond_with(ResponseTemplate::new(200).set_body_json(
                    json!({"jsonrpc": "2.0", "id": 1, "result": {"structuredContent": {"data": data}}}),
                ))
                .mount(&server)
                .await;
        }
        let (shared, dir) = window(&Arc::default());
        let s = Arc::new(crate::mcp::session::tests::session_primed(
            server.uri(),
            Duration::from_secs(5),
        ));
        shared.mcp(&s);
        let id = |class, symbol: &'static str| {
            let shared = shared.clone();
            async move { shared.snapshot_id(class, symbol).await }
        };
        assert_eq!(
            id(InstrumentClass::Equity, "AAPL").await,
            Ok("id-AAPL".into())
        );
        assert_eq!(
            id(InstrumentClass::Equity, "AAPL").await,
            Ok("id-AAPL".into())
        );
        assert_eq!(
            id(InstrumentClass::Equity, "MSFT").await,
            Err("Robinhood lists no MSFT".into())
        );
        assert_eq!(
            id(InstrumentClass::Crypto, "BTC/USD:CXBITS").await,
            Ok("pair-btc".into())
        );
        let mut lists = Lists::load(dir.path());
        lists.share(shared.pairs.clone());
        assert_eq!(
            lists.pair_id(&s, "BTC-USD").await.unwrap().as_deref(),
            Some("pair-btc")
        );
        let tools: Vec<String> = (server.received_requests().await.unwrap().iter())
            .filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok())
            .filter(|b| b["method"] == "tools/call")
            .map(|b| b["params"]["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(tools, ["search", "search", "get_currency_pairs"]);
        assert_eq!(
            id(InstrumentClass::Future, "/MES").await,
            Err(
                "Robinhood Legend's asset insights widget shows an equity or a pair, not /MES"
                    .into()
            )
        );
    }

    /// A life over `cdp`, its page `S1`, polled every 5.1 s as a visible page when `polled`.
    fn chain_life(cdp: Cdp, polled: bool) -> Arc<Life> {
        let life = Arc::new(Life {
            cdp,
            t0: Instant::now(),
            tap: Mutex::default(),
            page: Mutex::default(),
            detached: watch::Sender::new(false),
            gone: watch::Sender::new(false),
            net: AtomicBool::new(false),
            parked_at: Mutex::default(),
        });
        let tapped = life.clone();
        tokio::spawn(async move {
            tap_event(
                &tapped,
                "Network.webSocketCreated",
                json!({"requestId": "WS",
                "url": "wss://api.robinhood.com/marketdata/streaming/legend/"}),
            );
            for n in (0..).take_while(|_| polled) {
                let poll = json!({"requestId": format!("G{n}"), "request": {"method": "GET",
                    "url": "https://api.robinhood.com/hippo/bw/groups/?x=1"}});
                tap_event(&tapped, "Network.requestWillBeSent", poll);
                sleep(Duration::from_millis(5_100)).await;
            }
        });
        life
    }

    fn tap_event(life: &Life, method: &str, params: Value) {
        let ev = Event {
            method: method.into(),
            params,
            session: None,
        };
        locked(&life.tap).event(&ev, life.now_ms());
    }

    /// One md text frame on the page's socket, `sent` by the page or received.
    fn tap_frame(life: &Life, sent: bool, frame: &Value) {
        let method = if sent {
            "Network.webSocketFrameSent"
        } else {
            "Network.webSocketFrameReceived"
        };
        let params =
            json!({"requestId": "WS", "response": {"opcode": 1, "payloadData": frame.to_string()}});
        tap_event(life, method, params);
    }

    /// `underlying`'s Dec 24 view as the page subscribes it: a call's and a put's `Quote` and its `Underlying`, whose
    /// row arrives.
    fn chain_subscribed(life: &Life, underlying: &str) {
        let (call, put) = (
            format!(".{underlying}261224C500"),
            format!(".{underlying}261224P500"),
        );
        let add = json!({"type": "FEED_SUBSCRIPTION", "channel": 3, "add": [
            {"type": "Quote", "symbol": call}, {"type": "Quote", "symbol": put},
            {"type": "Underlying", "symbol": underlying}]});
        tap_frame(life, true, &add);
        let row = json!({"eventType": "Underlying", "eventSymbol": underlying, "volatility": 0.2});
        tap_frame(
            life,
            false,
            &json!({"type": "FEED_DATA", "channel": 3, "data": [row]}),
        );
    }

    /// The page answering each press of Dec 24's accordion (48) with the next of `underlyings`' view.
    fn chain_feed(
        life: &Arc<Life>,
        log: &legend::tests::Log,
        underlyings: &'static [&'static str],
    ) {
        let (life, log) = (life.clone(), log.clone());
        tokio::spawn(async move {
            let mut fed = 0;
            loop {
                sleep(Duration::from_millis(100)).await;
                let opened = (legend::tests::presses_on(&log).iter())
                    .filter(|(_, b)| *b == 48)
                    .count();
                for underlying in &underlyings[fed..opened] {
                    chain_subscribed(&life, underlying);
                }
                fed = opened;
            }
        });
    }

    fn dec24() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn a_chain_steer_is_confirmed_and_a_second_underlying_waits_for_it_and_the_gap() {
        let (cdp, log) = legend::tests::rig(legend::tests::chain_steer("AAPL", None)).await;
        let life = chain_life(cdp, true);
        chain_feed(&life, &log, &["SPY", "QQQ"]);
        let (shared, _dir) = window(&Arc::default());
        sleep(Duration::from_secs(16)).await;
        let p = Page {
            cdp: &life.cdp,
            session: "S1",
        };
        let mut last = None;
        let spy = chain(&shared, &life, &p, &spy_dec24(), &mut last).await;
        assert_eq!(spy, Ok(Ok(true)));
        let (spent, first) = (last.unwrap(), legend::tests::presses_on(&log).len());
        let qqq = chain(
            &shared,
            &life,
            &p,
            &target("QQQ", Some(dec24())).unwrap(),
            &mut last,
        )
        .await;
        assert_eq!(qqq, Ok(Ok(true)));
        let presses = legend::tests::presses_on(&log);
        let ids: Vec<i64> = presses.iter().map(|(_, b)| *b).collect();
        // Each: the chain's symbol button, Equities, the row, Dec 24.
        assert_eq!(ids, [41, 93, 98, 48, 41, 93, 98, 48]);
        assert!(
            presses[first].0 >= spent + STEER_GAP,
            "QQQ began after the gap"
        );
        let now = Instant::now();
        let free = (0..20)
            .take_while(|_| locked(&shared.budget).spend(now).is_ok())
            .count();
        assert_eq!(free, 18, "both spent from the chart's budget");
        assert!(!locked(&shared.backs).back(now), "no steer-back");
    }

    #[tokio::test(start_paused = true)]
    async fn a_chain_steer_the_tap_never_confirms_is_a_miss_after_6_s() {
        let (cdp, log) = legend::tests::rig(legend::tests::chain_steer("SPY", None)).await;
        let life = chain_life(cdp, true);
        let (shared, _dir) = window(&Arc::default());
        sleep(Duration::from_secs(16)).await;
        // An earlier view's subscriptions the page kept, and its Underlying row.
        chain_subscribed(&life, "SPY");
        sleep(Duration::from_secs(1)).await;
        let p = Page {
            cdp: &life.cdp,
            session: "S1",
        };
        let started = Instant::now();
        let r = chain(&shared, &life, &p, &spy_dec24(), &mut None).await;
        assert_eq!(r, Ok(Ok(false)));
        assert!(started.elapsed() >= CONFIRM);
        let ids: Vec<i64> = legend::tests::presses_on(&log)
            .iter()
            .map(|(_, b)| *b)
            .collect();
        assert_eq!(ids, [48]);
    }

    /// An underlying Legend's search answers without is refused, no miss; one it never answered for is a miss.
    #[tokio::test(start_paused = true)]
    async fn a_chain_steer_to_an_unlisted_underlying_is_refused_naming_it() {
        // The fake search draws a row for whatever is typed: here, none.
        let mut look = legend::tests::chain_steer("AAPL", None);
        let drawn = look.tree;
        look.tree = Box::new(move |sent: &[Value]| {
            let mut ns = drawn(sent);
            ns.retain(|n| n.backend != 98);
            ns
        });
        let (cdp, _log) = legend::tests::rig(look).await;
        let life = chain_life(cdp, true);
        let (shared, _dir) = window(&Arc::default());
        sleep(Duration::from_secs(16)).await;
        let p = Page {
            cdp: &life.cdp,
            session: "S1",
        };
        let zzzz = target("ZZZZ", Some(dec24())).unwrap();
        let r = chain(&shared, &life, &p, &zzzz, &mut None).await;
        assert_eq!(r, Ok(Ok(false)), "no answer");
        let answer = futures_search::answer("zzzz");
        let now = life.now_ms();
        locked(&life.tap).body(tap::SEARCH, "zzzz".into(), 0, answer, now);
        let refused = "Robinhood Legend does not list ZZZZ";
        let r = chain(&shared, &life, &p, &zzzz, &mut None).await;
        assert_eq!(r, Ok(Err(refused.into())));
        assert_eq!(
            (shared.refusals.why(DataProduct::Statistics, "ZZZZ")).as_deref(),
            Some(refused)
        );
        let add = json!({"type": "FEED_SUBSCRIPTION", "channel": 2,
            "add": [{"type": "Candle", "symbol": "ZZZZ{=m}", "fromTime": 10_000_000_000_i64}]});
        tap_frame(&life, true, &add);
        assert!(!life.unlists("ZZZZ"), "the page streams it");
    }

    #[tokio::test(start_paused = true)]
    async fn a_capped_or_hidden_chain_steer_clicks_nothing_and_its_refusal_names_the_chain() {
        let (cdp, log) = legend::tests::rig(legend::tests::chain_steer("AAPL", None)).await;
        let life = chain_life(cdp, true);
        let (shared, _dir) = window(&Arc::default());
        sleep(Duration::from_secs(16)).await;
        for _ in 0..20 {
            locked(&shared.budget).spend(Instant::now()).unwrap();
        }
        let p = Page {
            cdp: &life.cdp,
            session: "S1",
        };
        let refused = chain(&shared, &life, &p, &spy_dec24(), &mut None).await;
        let refused = refused.unwrap().unwrap_err();
        assert!(
            refused.starts_with(
                "Robinhood Legend switched symbols 20 times in a minute, Taji's cap; its chain can switch again in "
            ),
            "{refused}"
        );
        assert!(legend::tests::presses_on(&log).is_empty());

        let (cdp, log) = legend::tests::rig(legend::tests::chain_steer("AAPL", None)).await;
        let life = chain_life(cdp, false);
        let (shared, _dir) = window(&Arc::default());
        let p = Page {
            cdp: &life.cdp,
            session: "S1",
        };
        let hidden = chain(&shared, &life, &p, &spy_dec24(), &mut None).await;
        assert_eq!(
            hidden,
            Ok(Err(
                "Robinhood Legend is hidden and cannot switch symbols".into()
            ))
        );
        assert!(legend::tests::presses_on(&log).is_empty());
    }

    #[test]
    fn a_chain_is_confirmed_by_its_underlyings_row_and_a_fresh_contract_of_its_expiry() {
        let key = |kind, symbol: &str| (kind, symbol.to_string());
        let subs = |rows: &[((Kind, String), u64)]| tap::Subscribed {
            since: rows.iter().cloned().collect(),
            last_row: rows.iter().cloned().collect(),
        };
        let underlying = key(Kind::Underlying, "SPY");
        let call = key(Kind::Quote, ".SPY261224C500");
        assert!(chain_confirmed(
            &subs(&[(underlying.clone(), 5), (call.clone(), 10)]),
            &spy_dec24(),
            10
        ));
        assert!(
            !chain_confirmed(&subs(&[(call.clone(), 10)]), &spy_dec24(), 10),
            "no Underlying row"
        );
        assert!(
            !chain_confirmed(
                &subs(&[(underlying.clone(), 5), (call.clone(), 9)]),
                &spy_dec24(),
                10
            ),
            "an earlier view's"
        );
        for other in [".SPY261221C500", ".SPYG261224C50", ".QQQ261224C500"] {
            let rows = [(underlying.clone(), 5), (key(Kind::Quote, other), 10)];
            assert!(!chain_confirmed(&subs(&rows), &spy_dec24(), 10), "{other}");
        }
        let greeks = key(Kind::Greeks, ".SPY261224C500");
        assert!(
            !chain_confirmed(
                &subs(&[(underlying.clone(), 5), (greeks, 10)]),
                &spy_dec24(),
                10
            ),
            "a quote's"
        );
        let nearest = target("SPY", None).unwrap();
        let dec31 = key(Kind::Quote, ".SPY261231P480");
        assert!(chain_confirmed(
            &subs(&[(underlying.clone(), 5), (dec31.clone(), 10)]),
            &nearest,
            10
        ));
        assert!(
            chain_confirmed(&subs(&[(underlying.clone(), 5), (dec31, 4)]), &nearest, 0),
            "already-shown target confirms off its held subscription out of hours"
        );
        let qqq = key(Kind::Quote, ".QQQ261224C500");
        assert!(!chain_confirmed(
            &subs(&[(underlying, 5), (qqq, 10)]),
            &nearest,
            10
        ));
    }

    fn spy_dec24() -> ChainTarget {
        target("SPY", Some(dec24())).unwrap()
    }

    fn target(underlying: &str, expiry: Option<NaiveDate>) -> Option<ChainTarget> {
        Some(ChainTarget {
            underlying: underlying.into(),
            expiry,
        })
    }

    #[test]
    fn the_chains_target_is_the_first_chain_hold_else_a_statistics_holds_and_kept_while_held() {
        let (spy, qqq) = (
            Want::Chain("SPY".into(), dec24()),
            Want::Chain("QQQ".into(), dec24()),
        );
        let qqq_stats = Want::Statistics("QQQ".into());
        let mut view = ChainView::default();
        view.retarget(std::slice::from_ref(&qqq_stats));
        assert_eq!(view.target, target("QQQ", None), "its nearest expiry");
        view.retarget(&[qqq_stats.clone(), spy.clone()]);
        assert_eq!(
            view.target,
            target("QQQ", None),
            "kept: a second chain is the MCP's"
        );
        view.retarget(&[qqq_stats.clone(), spy.clone(), qqq.clone()]);
        assert_eq!(
            view.target,
            target("QQQ", Some(dec24())),
            "a chain of its underlying"
        );
        view.retarget(&[spy.clone(), qqq_stats.clone()]);
        assert_eq!(
            view.target,
            target("QQQ", Some(dec24())),
            "kept for the statistics"
        );
        let dec31 = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        view.retarget(&[qqq_stats.clone(), Want::Chain("QQQ".into(), dec31)]);
        assert_eq!(
            view.target,
            target("QQQ", Some(dec31)),
            "no chain holds the last expiry"
        );
        view.retarget(std::slice::from_ref(&spy));
        assert_eq!(view.target, target("SPY", Some(dec24())));
        view.retarget(&[Want::Chain("SPY".into(), dec31), spy.clone()]);
        assert_eq!(view.target, target("SPY", Some(dec24())), "kept");
        view.retarget(&[]);
        assert_eq!(view.target, None);
    }

    #[tokio::test]
    async fn a_hold_on_an_index_never_targets_the_chain_and_each_leaves_when_dropped() {
        let (shared, _dir) = window(&Arc::default());
        let spx = shared.hold_chain(&"index:$SPX".parse().unwrap(), dec24());
        let vix = shared.hold_statistics(&"index:$VIX".parse().unwrap());
        assert!(shared.wants().is_empty());
        let spy = shared.hold_statistics(&"equity:SPY".parse().unwrap());
        let qqq = shared.hold_chain(&"equity:QQQ".parse().unwrap(), dec24());
        assert_eq!(
            shared.wants(),
            [
                Want::Statistics("SPY".into()),
                Want::Chain("QQQ".into(), dec24())
            ]
        );
        drop(spy);
        assert_eq!(shared.wants(), [Want::Chain("QQQ".into(), dec24())]);
        drop((qqq, spx, vix));
        assert!(shared.wants().is_empty());
    }

    #[test]
    fn a_contract_in_the_target_undrawn_30_s_is_refused_then_lapsed_once_until_drawn() {
        let wants = [Want::Chain("SPY".into(), dec24())];
        let (c500, c505) = (".SPY261224C500".to_string(), ".SPY261224C505".to_string());
        let held = BTreeSet::from([c500.clone(), c505.clone()]);
        let trade = |symbols: &[&String]| tap::Subscribed {
            since: (symbols.iter())
                .map(|s| ((Kind::Trade, (*s).clone()), 0))
                .collect(),
            last_row: std::collections::HashMap::new(),
        };
        let mut view = ChainView::default();
        assert!(view.tick(&wants, &held, &trade(&[]), 0).is_empty());
        assert!(
            view.tick(&wants, &held, &trade(&[]), 60_000).is_empty(),
            "not counted before the page shows the target"
        );
        assert!(view.steer(None).is_some());
        view.steered(true, None).unwrap();
        assert!(view.shows(None));
        let some = trade(&[&c505]);
        assert!(view.tick(&wants, &held, &some, 60_000).is_empty());
        assert!(view.tick(&wants, &held, &some, 89_999).is_empty());
        assert_eq!(
            view.tick(&wants, &held, &some, 90_000),
            BTreeSet::from([c500.clone()])
        );
        assert_eq!(view.undrawn, BTreeSet::from([c500.clone()]));
        let lapsed = BTreeSet::from([c505.clone()]);
        assert!(
            view.tick(&wants, &lapsed, &some, 200_000).is_empty(),
            "lapsed once"
        );
        assert_eq!(
            view.undrawn,
            BTreeSet::from([c500.clone()]),
            "its re-ask stays refused"
        );
        view.tick(&wants, &lapsed, &trade(&[&c500, &c505]), 200_000);
        assert!(view.undrawn.is_empty(), "drawn again");
        view.tick(&wants, &held, &some, 300_000);
        view.tick(&[], &held, &some, 400_000);
        assert!(
            view.undrawn.is_empty() && view.unseen.is_empty(),
            "no target"
        );
    }

    #[test]
    fn a_reload_steers_the_chain_again_and_three_misses_of_one_target_are_drift() {
        let wants = [Want::Chain("SPY".into(), dec24())];
        let mut view = ChainView::default();
        assert_eq!(view.steer(None), None, "no target yet");
        view.retarget(&wants);
        assert_eq!(view.steer(None), target("SPY", Some(dec24())).as_ref());
        view.steered(true, Some(7)).unwrap();
        assert_eq!(view.steer(Some(7)), None);
        assert!(view.shows(Some(7)));
        assert!(!view.shows(Some(9)));
        assert_eq!(
            view.steer(Some(9)),
            target("SPY", Some(dec24())).as_ref(),
            "reloaded"
        );
        view.steered(false, Some(9)).unwrap();
        view.steered(false, Some(9)).unwrap();
        assert_eq!(
            view.steered(false, Some(9)),
            Err(Health::Drift(
                "Taji's option chain did not switch to SPY".into()
            ))
        );
    }

    /// A launcher that records each port barred and each start, refusing every start.
    #[derive(Default)]
    struct Barring(Mutex<Vec<String>>);

    impl Launch for Barring {
        fn start(&self, _: &str, _: Vec<String>) -> BoxFuture<'static, Result<Run, Refused>> {
            self.0.lock().unwrap().push("start".into());
            Box::pin(async { Err(Refused::Off("off".into())) })
        }

        fn anew(&self, _: &str) {}

        fn bar_port(&self, port: u16) {
            self.0.lock().unwrap().push(format!("bar {port}"));
        }
    }

    /// The install's DevTools port is barred from the plugins' proxies at boot where one is stored, and before each
    /// start, as Chrome's DevTools answers any local caller.
    #[tokio::test]
    async fn the_devtools_port_is_barred_at_boot_and_before_each_start() {
        let dir = tempfile::tempdir().unwrap();
        let free = PORTS
            .clone()
            .find(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok())
            .unwrap();
        std::fs::write(dir.path().join("port"), format!("{free}\n")).unwrap();
        let launch = Arc::new(Barring::default());
        let shared = Shared::new(Sidecar::new("window", launch.clone()), dir.path().into());
        assert_eq!(*launch.0.lock().unwrap(), [format!("bar {free}")]);

        assert!(shared.launch().await.is_err());
        assert_eq!(
            *launch.0.lock().unwrap(),
            [format!("bar {free}"), format!("bar {free}"), "start".into()]
        );

        let fresh = tempfile::tempdir().unwrap();
        let launch = Arc::new(Barring::default());
        let shared = Shared::new(Sidecar::new("window", launch.clone()), fresh.path().into());
        assert!(launch.0.lock().unwrap().is_empty(), "none stored");
        assert!(shared.launch().await.is_err());
        let picked = port(fresh.path()).unwrap();
        assert_eq!(
            *launch.0.lock().unwrap(),
            [format!("bar {picked}"), "start".into()]
        );
    }

    /// An `optstat` row and the underlying's other stated rows that come before ready are replayed to the first
    /// statistics hold after it, as the page subscribes each.
    #[test]
    fn stated_rows_before_ready_are_kept_with_the_optstat_row() {
        let stream = WindowStream::window(stream::tests::end());
        let subs = tap::Subscribed {
            since: [
                (Kind::Underlying, "SPY"),
                (Kind::Series, "SPY"),
                (Kind::Summary, "SPY"),
                (Kind::Configuration, "SPY{type=optstat}"),
                (Kind::Order, "/MESH27:XCME"),
            ]
            .map(|(kind, symbol)| ((kind, symbol.to_string()), 0))
            .into(),
            last_row: Default::default(),
        };
        stream.lapse();
        stream.feed_ticks(stream::tests::statistics_rows("SPY"), false);
        stream.keep_stated(&stated(&subs));
        stream.up();
        let (_, first) = stream
            .hold_statistics(&"equity:SPY".parse().unwrap())
            .unwrap();
        let Some(taji_plugin::vendor::TickEvent::Batch(batch)) = first else {
            panic!("{first:?}");
        };
        assert_eq!(
            batch.num_rows(),
            27,
            "the 7 measured words and optstat's 20"
        );
        assert_eq!(
            ordered(&subs),
            ["/MESH27".to_string()].into(),
            "keyed as its rows are"
        );
    }

    /// A list made but not read back still spends a write: the 200th of a day is the last, made after a miss or not.
    #[tokio::test]
    async fn a_list_made_but_not_listed_counts_toward_the_days_200_writes() {
        use wiremock::matchers::{body_partial_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        for (tool, data) in [
            ("get_watchlists", json!({"watchlists": []})),
            ("create_watchlist", json!({})),
        ] {
            Mock::given(method("POST"))
                .and(path("/mcp/trading"))
                .and(body_partial_json(
                    json!({"method": "tools/call", "params": {"name": tool}}),
                ))
                .respond_with(ResponseTemplate::new(200).set_body_json(
                    json!({"jsonrpc": "2.0", "id": 1, "result": {"structuredContent": {"data": data}}}),
                ))
                .mount(&server)
                .await;
        }
        let s = crate::mcp::session::tests::session_primed(server.uri(), Duration::from_secs(5));
        let dir = tempfile::tempdir().unwrap();
        let mut rows = Rows::drawing(dir.path(), 2);
        let other = Write::Add {
            list: "list-1".into(),
            items: Vec::new(),
        };
        for _ in 0..199 {
            rows.live.acked(&other, true, 0);
        }
        rows.make_missing(&s, 0).await;
        assert!(rows.live.capped(0), "the 200th");
        rows.make_missing(&s, READ_RETRY_MS).await;
        let made = (server.received_requests().await.unwrap().iter())
            .filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok())
            .filter(|b| b["params"]["name"] == "create_watchlist")
            .count();
        assert_eq!(made, 1, "none past the cap");
    }

    /// A page whose tree holds a dialog alone, which Escape closes when `closes`.
    fn a_dialog(closes: bool) -> legend::tests::Look {
        legend::tests::Look::of(move |sent| {
            let escaped = sent.iter().any(|m| m["params"]["key"] == "Escape");
            match closes && escaped {
                true => Vec::new(),
                false => vec![legend::tests::node("dialog", "", 12)],
            }
        })
    }

    /// A dialog that opens while the layout is built is escaped once; one still open shows the window and waits for
    /// Reopen, and one gone is drift, retried.
    #[tokio::test(start_paused = true)]
    async fn a_dialog_during_the_build_is_escaped_once_then_needs_you() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.look.lock().unwrap() = Some(a_dialog(false));
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        sleep(Duration::from_secs(10)).await;
        let down = shared.down().unwrap();
        assert_eq!(down.state, DownState::Stopped, "{down:?}");
        assert_eq!(escapes(&chrome), 1);
        assert_eq!(chrome.of("Page.bringToFront").len(), 1);
        let set = chrome.of("Browser.setWindowBounds");
        assert_eq!(set.last().map(|s| &s.0), Some(&bounds(SHOWN)));

        let chrome = Chrome::at(LAYOUT);
        *chrome.look.lock().unwrap() = Some(a_dialog(true));
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        sleep(Duration::from_secs(4)).await;
        let down = shared.down().unwrap();
        assert_eq!(
            (down.state, down.reason.as_str()),
            (
                DownState::Retrying,
                "Robinhood Legend changed: a dialog opened"
            )
        );
        assert_eq!(escapes(&chrome), 1);
        assert!(chrome.of("Page.bringToFront").is_empty());
    }

    /// The person closing the window while it waits for them leaves it closed until Reopen, which starts it again.
    #[tokio::test(start_paused = true)]
    async fn a_window_closed_while_it_needs_you_waits_for_reopen() {
        let chrome = Chrome::at(LAYOUT);
        *chrome.look.lock().unwrap() = Some(a_dialog(false));
        let (shared, dir) = rig(&chrome);
        keep_layout(&dir);
        sleep(Duration::from_secs(10)).await;
        assert_eq!(shared.down().map(|d| d.state), Some(DownState::Stopped));
        chrome.say(Say::Quit);
        sleep(Duration::from_secs(600)).await;
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 1, "no restart");
        assert_eq!(shared.down().map(|d| d.state), Some(DownState::Stopped));
        shared.reopen();
        sleep(Duration::from_millis(100)).await;
        assert_eq!(chrome.starts.load(Ordering::SeqCst), 2);
    }

    /// A build cut off after Legend made its layout, before its id was kept, leaves that layout to adopt: the one
    /// Legend names untitled that the account did not list before the build.
    #[test]
    fn a_layout_made_by_a_cut_off_build_is_adopted() {
        let dir = tempfile::tempdir().unwrap();
        let other = "1a2b3c4d-0000-4000-8000-000000000001";
        let made = "1a2b3c4d-0000-4000-8000-000000000003";
        let layout = |id: &str, name: &str| Layout {
            id: id.into(),
            name: name.into(),
            widgets: Vec::new(),
        };
        let found = |layouts: &[Layout]| taji_layout(dir.path(), layouts).unwrap().map(|l| l.id);
        let listed = [
            layout(other, "Untitled layout"),
            layout(made, "Untitled layout 2"),
        ];
        assert_eq!(found(&listed), None, "no build was cut off");

        std::fs::write(dir.path().join("building"), format!("{other}\n")).unwrap();
        assert_eq!(
            found(&[layout(other, "Untitled layout"), layout(made, "spx")]),
            None
        );
        assert_eq!(found(&listed).as_deref(), Some(made));
        assert_eq!(stored_layout(dir.path()).as_deref(), Some(made), "kept");
        assert!(!dir.path().join("building").exists());
    }
}
