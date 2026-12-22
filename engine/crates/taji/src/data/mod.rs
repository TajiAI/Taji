//! The chart's data pipeline with runtime symbol/timeframe switching.
//!
//! A subscription is one hub series ([`hub::series::Series`]): its history, then the
//! hub's live 1m bars for the symbol, each folded to the
//! key's timeframe, and its gaps, which the series fills itself. One
//! subscription per key (symbol, timeframe, adjustment, session, pin) holds its
//! history in memory for every listener on it: a pane or a `/ws/market`
//! subscription joining later is served from memory, and one reaching further
//! back extends the held history for all. Each listener's messages carry its
//! own `request_id` to its [`Sink`]; the main thread hands one to the pane
//! holding that `request_id`.

/// The device's `data_budget`, read for `fetch`.
pub mod budget;
pub mod chart_types;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;

use rust_decimal::Decimal;
use taji_brokerage::calendar::{self, SessionCalendar};
use taji_brokerage::data_request::Access;
use taji_brokerage::{
    DataProduct, EquitySession, InstrumentClass, Policy, ProviderId, ReadError, Segment, Subject,
};
use taji_trading::hub::series::{Day, SeriesAsk, SeriesEvent};
use taji_trading::hub::{self, FeedEvent, HistoryPlane};
use taji_types::{BarSnapshot, LivenessState, OHLCV, Timeframe, bar_start};
use tokio::sync::broadcast;

// ── Subscription identity ───────────────────────────────────────────────────

/// User-facing identity for a chart-data subscription: the item with the
/// user's display timeframe, basis and session, compared and hashed by value.
#[derive(Clone, Debug, Hash, Eq, PartialEq)]
pub struct SubscriptionKey {
    pub symbol: Subject,
    pub timeframe: Timeframe,
    /// The price basis asked, stored apart per basis; `None` the provider's own.
    pub adjustment: Option<taji_types::Adjustment>,
    /// The sessions the bars cover: the class's default
    /// ([`EquitySession::default_for`]) unless asked otherwise.
    pub session: EquitySession,
    /// The provider every read and the stream are pinned to; `None` the
    /// hub's ranking.
    pub provider: Option<ProviderId>,
}

impl SubscriptionKey {
    /// `item`'s key on `timeframe`, its basis the provider's own and its
    /// session the class's fixed default, never the user's last choice: a
    /// chart holds its own session once stamped (`App::stamp_session`).
    pub fn new(item: Subject, timeframe: Timeframe) -> Self {
        let session = item.class().map_or(EquitySession::Regular, |class| {
            EquitySession::default_for(class, timeframe)
        });
        Self {
            symbol: item,
            timeframe,
            adjustment: None,
            session,
            provider: None,
        }
    }

    /// This key over `session`, as its item's bars view it
    /// ([`EquitySession::for_bars`]).
    #[must_use]
    pub fn session(self, session: EquitySession) -> Self {
        let session = (self.symbol.class()).map_or(EquitySession::Regular, |class| {
            session.for_bars(class, self.timeframe)
        });
        Self { session, ..self }
    }

    /// This key on `adjustment`, `None` the provider's own basis.
    #[must_use]
    pub fn adjustment(self, adjustment: Option<taji_types::Adjustment>) -> Self {
        Self { adjustment, ..self }
    }

    /// This key pinned to `provider`, `None` the hub's ranking.
    #[must_use]
    pub fn pin(self, provider: Option<ProviderId>) -> Self {
        Self { provider, ..self }
    }

    /// This key with a pane's ADJ: the dividend-adjusted basis for a stock
    /// (ADJ is a stock's; nothing else pays dividends), else
    /// the provider's own.
    #[must_use]
    pub fn adj(self, on: bool) -> Self {
        let stock = self.symbol.class() == Some(InstrumentClass::Equity);
        self.adjustment((on && stock).then_some(taji_types::Adjustment::SplitDividendSpinoff))
    }

    /// The key a pane holding `view` subscribes: its ADJ, session and
    /// provider picks.
    #[must_use]
    pub fn for_pane(
        item: &Subject,
        tf: Timeframe,
        view: Option<&taji_pane_layout::PaneView>,
    ) -> Self {
        let key = (Self::new(item.clone(), tf))
            .adj(view.is_some_and(|view| view.adjust_dividends))
            .pin(view.and_then(|view| view.provider));
        match view.and_then(|view| view.session) {
            Some(session) => key.session(session),
            None => key,
        }
    }

    pub fn symbol(&self) -> &Subject {
        &self.symbol
    }
}

/// What a listener's holders keep alive. The pipeline holds a `Weak` to it
/// and drops the listener on the first tick none is held, and a subscription
/// with no listener left once it lingered [`LINGER_S`]: derived, never counted.
pub struct Hold;

/// A listener on its key's subscription, until this and every clone of its [`Hold`] drop.
#[must_use = "dropping a SubscriptionHandle ends its listening at the pipeline's next tick; \
              hold it for the lifetime you need the bars"]
pub struct SubscriptionHandle {
    key: SubscriptionKey,
    request_id: u64,
    _hold: Arc<Hold>,
    /// A recording's sink, held open as the pipeline holds a live one's.
    _recorded: Option<Sink>,
}

impl SubscriptionHandle {
    pub fn key(&self) -> &SubscriptionKey {
        &self.key
    }

    pub fn request_id(&self) -> u64 {
        self.request_id
    }
}

impl taji_chart::PipelineSubscription for SubscriptionHandle {
    fn request_id(&self) -> u64 {
        self.request_id
    }
}

/// Where a subscription's [`DataMessage`]s go: the main thread, or one
/// `/ws/market` subscription. Unbounded because the socket drains it at once
/// into its conflation map.
pub enum Sink {
    Main,
    Socket(tokio::sync::mpsc::UnboundedSender<DataMessage>),
}

impl Sink {
    fn send(&self, main: &MessageSender, msg: DataMessage) {
        match self {
            Self::Main => {
                let _ = main.send(msg);
            }
            Self::Socket(socket) => {
                let _ = socket.send(msg);
            }
        }
    }
}

// ── Cross-session UI wake-up ─────────────────────────────────────────────────

/// What the kernel's main thread is woken with; see `kernel.rs`'s loop.
#[derive(Debug)]
pub enum UserEvent {
    PipelineReady,
    /// A user-lane event waits on [`Lanes::users`]: the marker that wakes the
    /// loop for it.
    Asked,
    /// A node of the trading tree changed, or the act on it failed. Posted by
    /// the bridge's forwarder task; the handler seats the venue's word and
    /// rebuilds the symbol's lines.
    Trading(taji_trading::ModelEvent),
    /// A plugin's held verb returned ([`crate::plugin::Registry::answered`]):
    /// the next held one may run.
    HeldAnswered,
    /// A plugin's own event, posted through its [`taji_plugin::Post`]; the
    /// loop hands it to that plugin's `on_event` and frames what it emits.
    Plugin(crate::plugin::PluginId, crate::plugin::Event),
    /// [`crate::plugin::Registry::seat`] or `unseat` changed the plugins
    /// while Taji runs, or a seated plugin's process turned off: the skill is
    /// laid again, `plugins` and `link` framed, and the strategies held to
    /// their plugins as they run now.
    PluginsMoved {
        /// Whether the plugin moved serves bars or quotes, which a chart's
        /// series opens on: the charts load afresh.
        charts: bool,
    },
    /// A write's check began or ended on an id
    /// ([`crate::plugin::Registry::checking`]): `link` framed, its products'
    /// readiness read again.
    ReadinessMoved,
    /// A wire request (`TAJI_WIRE`), answered on the main thread where the tree
    /// lives. The listener's connection thread blocks on `reply` until the
    /// kernel loop drains this.
    Wire {
        request: crate::wire::Request,
        reply: std::sync::mpsc::SyncSender<crate::wire::Reply>,
    },
    /// The gate's advisory verdict on `account`'s ticket draft, with the
    /// facts its venue serves on the traded item, under the render token it
    /// was asked for. Posted by the spawn `evaluate_ticket` starts.
    TicketVerdict {
        account: String,
        token: u64,
        verdict: Result<taji_trading::Verdict, String>,
        preview: Option<Box<Result<taji_brokerage::Preview, String>>>,
        asset: taji_trading::route::AssetFacts,
    },
    /// A frozen historical-window pane's one-shot range
    /// load completed (or failed) on the `spawn_blocking` worker. Routed by
    /// PANE id + full-binding equality, NOT by the pipeline's `(symbol, tf)`
    /// topic — frozen panes hold no pipeline subscription, and a sibling
    /// live pane on the same pair must not collide with the exhibit. The
    /// handler verifies the pane's binding still equals
    /// `payload.binding` (the staleness filter — a user ticker/tf switch
    /// mid-load constructs a different binding and the late result drops),
    /// then applies set_data → reveal-anchor → Ready in one step
    /// (no-stale-reveal / no-viewport-snap).
    FrozenWindowLoaded(FrozenWindowLoadedPayload),
    /// A link ceremony (any venue's link, sign-in or re-detect) completed on
    /// `App.tokio_handle`. `outcome` carries ONLY the ceremony result — never
    /// the pasted secret (consumed inside the spawned task and dropped; see
    /// `taji::entitlements::Credentials`). The handler drops a result
    /// whose `token` no longer holds `App.link_slots` (a cancel took it).
    LinkCeremonyResult {
        outcome: crate::entitlements::CeremonyOutcome,
        token: u64,
    },
    /// The sign-in URL of the link in flight, once the ceremony knows it.
    LinkUrl(String),
    /// A vault verb's derive finished on its blocking thread (`App::vault_derive`).
    /// The handler lands it only while `token` still holds `App.vaulting`;
    /// what it opened is dropped when a lock took the session meanwhile.
    VaultDerived {
        derived: crate::entitlements::vault::Derived,
        token: u64,
    },
    /// An `indicators/write`'s compile and check ended on its blocking thread
    /// (`App::indicator_write_by`): stored on the turn, then `answer`ed.
    IndicatorChecked {
        desk: taji_types::DeskId,
        name: String,
        source: String,
        note: String,
        passed: Result<
            (
                crate::customs::Scratch,
                taji_indicators::manifest::Manifest,
                taji_script::Report,
            ),
            crate::wire::Reply,
        >,
        answer: mpsc::SyncSender<crate::wire::Reply>,
    },
    /// A `desks/new` recipe's check ended on its blocking thread
    /// (`App::new_desk_by`): the Desk built on the turn, then `answer`ed.
    RecipeChecked {
        founding: Box<crate::kernel::Founding>,
        checked: Result<crate::recipe::Checked, Vec<crate::recipe::Refusal>>,
        answer: mpsc::SyncSender<crate::wire::Reply>,
    },
    /// The re-lock thread probed the device at boot
    /// (`entitlements::device::probe`) or ended the vault session
    /// (`entitlements::vault::tick`): `link` reads again.
    VaultChanged,
    /// A `data.<provider>` setting switched a provider's data on or off, on a
    /// connection thread (`wire::settings::switches_data`): the charts load
    /// again through the providers still on.
    DataSwitched,
    /// A trading flight landed or a rate-limited row's wait passed
    /// (`TradingState::woke`).
    TradingWake(crate::trading::Wake),
    /// A request held under this number for a trading flight waited
    /// [`crate::wire::EXIT_WAIT`]: answered as the root stands.
    Outlasted(u64),
    /// A renew moved a Desk off chat `left` onto `chat`
    /// ([`crate::agent::Agent::renewed`]): the takeaways `left` posted name `chat`.
    Renewed {
        left: String,
        chat: crate::agent::ChatRef,
    },
    /// A strategy verb answered off the loop, finished on it
    /// ([`crate::trading::TradingState::strategies_answered`]), then answered.
    StrategyAnswered {
        answered: Box<crate::strategies::Answered>,
        answer: std::sync::mpsc::SyncSender<crate::wire::Reply>,
    },
    /// SIGTERM, SIGHUP or SIGINT reached the process: the loop quits as
    /// `ui/quit` has it, with the held exits stopped ([`crate::exit_trace::quit_on_signal`]).
    Signaled,
}

/// Which of the loop's two lanes an event waits in: the user's is served
/// first, between the pipeline's messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    User,
    Background,
}

impl UserEvent {
    /// A caller blocked on an answer rides the user lane; whatever can reboot
    /// or resubscribe on the loop stays in the background.
    #[must_use]
    pub fn lane(&self) -> Lane {
        match self {
            Self::Wire { .. }
            | Self::Outlasted(_)
            | Self::Renewed { .. }
            | Self::VaultChanged
            | Self::VaultDerived { .. }
            | Self::IndicatorChecked { .. }
            | Self::RecipeChecked { .. }
            | Self::StrategyAnswered { .. } => Lane::User,
            Self::PipelineReady
            | Self::Asked
            | Self::Trading(_)
            | Self::HeldAnswered
            | Self::Plugin(..)
            | Self::PluginsMoved { .. }
            | Self::ReadinessMoved
            | Self::TicketVerdict { .. }
            | Self::FrozenWindowLoaded(_)
            | Self::LinkCeremonyResult { .. }
            | Self::LinkUrl(_)
            | Self::DataSwitched
            | Self::Signaled
            | Self::TradingWake(_) => Lane::Background,
        }
    }
}

/// Payload for [`UserEvent::FrozenWindowLoaded`]. One
/// per `App::apply_frozen_window` spawn; `bars` is empty on a load error
/// (`error` carries the message — the handler warn-logs and leaves the
/// skeleton up rather than revealing anything stale or empty).
#[derive(Debug, Clone)]
pub struct FrozenWindowLoadedPayload {
    pub desk_id: taji_types::DeskId,
    pub pane_id: u32,
    /// The FROZEN binding this load was spawned for (window included) — the
    /// staleness filter compares it against the pane's CURRENT binding.
    pub binding: taji_chart::ChartBinding,
    pub bars: Vec<OHLCV>,
    pub error: Option<String>,
}

/// The kernel's wake: every thread that posts a `UserEvent` holds one.
#[derive(Clone)]
pub struct Wake {
    events: mpsc::Sender<UserEvent>,
    users: mpsc::Sender<UserEvent>,
    asked: Arc<AtomicUsize>,
    /// User events on the user lane, counted once sent ([`Wake::users_sent`]).
    #[cfg(test)]
    sent: Arc<AtomicUsize>,
}

impl Wake {
    /// Into the event's [`Lane`]; a user event also posts [`UserEvent::Asked`]
    /// on the background lane, the one the loop sleeps on. `Err` means the
    /// loop has ended; every caller ignores it.
    pub fn send_event(&self, event: UserEvent) -> Result<(), Box<mpsc::SendError<UserEvent>>> {
        match event.lane() {
            Lane::Background => self.events.send(event).map_err(Box::new),
            Lane::User => {
                // Counted before it is sent, so a count of 0 never hides one.
                self.asked.fetch_add(1, Ordering::SeqCst);
                self.users.send(event).map_err(Box::new)?;
                #[cfg(test)]
                self.sent.fetch_add(1, Ordering::SeqCst);
                // Always sent: the loop may sleep past a user event served early.
                self.events.send(UserEvent::Asked).map_err(Box::new)
            }
        }
    }

    /// How many user events were ever sent on the user lane: `asked` is counted before
    /// the send, so it alone does not say the loop can take one yet.
    #[cfg(test)]
    pub fn users_sent(&self) -> usize {
        self.sent.load(Ordering::SeqCst)
    }
}

/// The loop's ends of a [`Wake`]: `events` it sleeps on, `users` it serves
/// first, `asked` how many user events are posted and not yet served.
pub struct Lanes {
    pub events: mpsc::Receiver<UserEvent>,
    pub users: mpsc::Receiver<UserEvent>,
    pub asked: Arc<AtomicUsize>,
}

pub fn wake_lanes() -> (Wake, Lanes) {
    let (events_tx, events) = mpsc::channel();
    let (users_tx, users) = mpsc::channel();
    let asked = Arc::new(AtomicUsize::new(0));
    (
        Wake {
            events: events_tx,
            users: users_tx,
            asked: asked.clone(),
            #[cfg(test)]
            sent: Arc::default(),
        },
        Lanes {
            events,
            users,
            asked,
        },
    )
}

/// Wraps an mpsc sender with an optional [`Wake`] so a push wakes the kernel
/// loop, once per drain. `send_event` failures (loop gone) are ignored: we
/// are shutting down. `None` lets tests drive the pipeline over pure mpsc.
#[derive(Clone)]
pub struct MessageSender {
    tx: mpsc::Sender<DataMessage>,
    wake: Option<Wake>,
    /// A `PipelineReady` is posted and its drain has not begun: one wake per
    /// drain, not per message ([`PipelineHandle::intake`] clears it).
    ready: Arc<AtomicBool>,
}

impl MessageSender {
    pub fn new(tx: mpsc::Sender<DataMessage>, wake: Option<Wake>) -> Self {
        Self {
            tx,
            wake,
            ready: Arc::default(),
        }
    }

    /// Send a DataMessage and wake the kernel loop, unless a wake is already
    /// posted for a drain not yet begun. Mirrors `mpsc::Sender::send`.
    #[allow(clippy::result_large_err)] // The unsent message comes back, as `mpsc::Sender::send` hands it.
    pub fn send(&self, msg: DataMessage) -> Result<(), mpsc::SendError<DataMessage>> {
        let result = self.tx.send(msg);
        if result.is_ok()
            && let Some(wake) = &self.wake
            && !self.ready.swap(true, Ordering::SeqCst)
        {
            let _ = wake.send_event(UserEvent::PipelineReady);
        }
        result
    }

    pub fn wake(&self) -> Option<Wake> {
        self.wake.clone()
    }
}

// ── Commands sent from the main thread to the pipeline ──────────────────────

/// Commands sent to the data pipeline thread.
pub enum DataCommand {
    /// Listen to `key`, until the first tick `hold` is gone: joining the
    /// key's subscription, or opening one.
    Subscribe {
        key: SubscriptionKey,
        request_id: u64,
        /// The earliest time the history reaches back to, beside its own
        /// span: the history a pane held before a timeframe switch.
        from: Option<i64>,
        /// What an opened subscription's first paint covers.
        paint: Paint,
        hold: std::sync::Weak<Hold>,
        sink: Sink,
        /// Load the key afresh, for every listener on it: what a relink or an
        /// opened vault may now answer.
        fresh: bool,
    },
    /// Extend `key`'s held history `count` session bars past `at` or its
    /// first bar, whichever is older, in chunks read at once and answered
    /// newest first, each by a `DeepHistory { scroll: true }` to every
    /// listener on it, all but the last with `more`. `seen` is the oldest bar
    /// the asker held: bars landing older than it first (a reach queued ahead)
    /// answer the ask empty, for the asker to look again. With no subscription
    /// on `key`, or no task left to take it, it is answered at once, empty, to
    /// `request_id`, the asker's ([`scroll_ended`]).
    LoadDeepHistory {
        key: SubscriptionKey,
        request_id: u64,
        at: Option<i64>,
        count: usize,
        seen: Option<i64>,
    },
    Shutdown,
}

// ── Messages sent from the pipeline back to the main thread ─────────────────

/// Messages from the data pipeline to the main thread.
pub enum DataMessage {
    /// A view's rows ([`crate::views::Host::watch`]), never a pane's.
    Rows {
        request_id: u64,
        rows: Vec<crate::views::Row>,
    },
    /// Complete dataset for atomic display (store window + gap backfill + current live bar).
    AtomicLoad {
        bars: Vec<OHLCV>,
        /// Where the bars came from. The title bar renders the two
        /// provenances differently and only the consumer knows the symbol and
        /// timeframe to render them with.
        source: BarSource,
        request_id: u64,
        /// The subscription's key, which keys the provenance record;
        /// `request_id` routes the message to its pane.
        key: SubscriptionKey,
    },
    /// Older history: a scroll-back's chunk, or a reach's.
    /// Routes to `ChartEngine::merge_historical`.
    /// `exhausted = true` when the hub has no bars before the asked edge;
    /// `refused` the hub's words when it refused the ask, which is not exhaustion.
    DeepHistory {
        bars: Vec<OHLCV>,
        exhausted: bool,
        refused: Option<String>,
        /// An answer to a scroll ask; `false` a reach's.
        scroll: bool,
        /// More chunks of the scroll ask follow.
        more: bool,
        /// Where the bars came from, as [`DataMessage::AtomicLoad`]'s.
        source: BarSource,
        request_id: u64,
        key: SubscriptionKey,
    },
    /// Bars before the held tail ([`Sub::send_bars`]): a gap's fill, or a
    /// re-opened series' history bars new to it. Routes
    /// to `ChartEngine::merge_historical` (its bar replaces a held one at its time),
    /// one indicator recompute over the merged bars, and on the wire to
    /// history a client merges by bucket.
    ///
    /// Distinct from `DeepHistory`: not a pan-back. Main thread does NOT touch
    /// `deep_history_in_flight` / `deep_history_exhausted` state (those are
    /// scroll-back-only).
    HistoricalExtension {
        bars: Vec<OHLCV>,
        request_id: u64,
        key: SubscriptionKey,
    },
    /// Real-time streaming bar(s) (after AtomicLoad). `snapshots` is non-empty
    /// and chronologically ordered — multi-element envelopes carry atomic
    /// period transitions (`[close_old, open_new]`) so the main thread's
    /// `turn` drain delivers both into the chart engine in one
    /// iteration. The pipeline sends one snapshot per envelope ([`Sub::send_bars`]).
    BarUpdate {
        snapshots: Vec<BarSnapshot>,
        request_id: u64,
        key: SubscriptionKey,
        /// The live upstream's provider.
        provider: ProviderId,
    },
    /// A subscription's liveness ([`synthetic_liveness_update`] says when):
    /// the tree's series node serves it. `last_event_wall_secs` is `-1`: the
    /// age of its last event is the REST `data/liveness` read's `last_tick_utc`.
    LivenessUpdate {
        state: taji_types::LivenessState,
        /// How late a `Delayed` feed's bars arrive, in seconds ([`hub::delay_s`]).
        delay_s: Option<i64>,
        last_event_wall_secs: i64,
        /// The market session when it was classified.
        session: taji_types::Session,
        request_id: u64,
        key: SubscriptionKey,
    },
    /// A subscription's gaps: the spans `[from, to)` its series misses
    /// inside its history, in time order, which it fills itself; empty once
    /// filled. Sent where they change, and to a joiner while any are held.
    Gaps {
        gaps: Vec<(i64, i64)>,
        request_id: u64,
        key: SubscriptionKey,
    },
    /// Which provider answers each stretch of a composed history
    /// (`hub::compose`), in time order. Sent where they change, and to a
    /// joiner while any are held.
    Segments {
        segments: Vec<Segment>,
        request_id: u64,
        key: SubscriptionKey,
    },
    /// Whether a daily equity's forming day carries no vendor day bar, its
    /// volume the sum of the session minutes streamed ([`Fold::partial`]).
    /// Sent where it changes, and to a joiner while true.
    Partial {
        partial: bool,
        request_id: u64,
        key: SubscriptionKey,
    },
    /// An intraday series' previous close ([`taji_trading::quotes::close_before`]
    /// its newest bar's trading day), `None` where none is served. Sent where
    /// it changes, and to a joiner while held.
    PrevClose {
        prev_close: Option<Decimal>,
        request_id: u64,
        key: SubscriptionKey,
    },
    /// A subscription's load or stream failed.
    Error {
        error: ReadError,
        request_id: u64,
        key: SubscriptionKey,
    },
}

impl DataMessage {
    /// The subscription this message answers.
    #[must_use]
    pub fn request_id(&self) -> Option<u64> {
        match self {
            Self::AtomicLoad { request_id, .. }
            | Self::DeepHistory { request_id, .. }
            | Self::HistoricalExtension { request_id, .. }
            | Self::BarUpdate { request_id, .. }
            | Self::LivenessUpdate { request_id, .. }
            | Self::Gaps { request_id, .. }
            | Self::Segments { request_id, .. }
            | Self::Partial { request_id, .. }
            | Self::PrevClose { request_id, .. }
            | Self::Error { request_id, .. }
            | Self::Rows { request_id, .. } => Some(*request_id),
        }
    }

    /// The bar time of a `BarUpdate` holding one forming snapshot, which
    /// [`conflate_into`] replaces.
    fn forming(&self) -> Option<i64> {
        match self {
            Self::BarUpdate { snapshots, .. } => match snapshots.as_slice() {
                [only] if !only.is_closed => Some(only.bar.time),
                _ => None,
            },
            _ => None,
        }
    }
}

/// How far back [`conflate_into`] looks for its subscription's last message.
const CONFLATE_SCAN: usize = 64;

/// `msg` onto the back of `backlog`, or into the last message of its
/// subscription: one forming snapshot over one of the same bar, the later
/// replacing the earlier's bar whole, so no close and no interleave is lost;
/// an older chunk of a reach or scroll-back onto the newer one before it,
/// off the same source, neither refused, so the chunks landed by a turn cost
/// one apply and one indicator recompute. Whether it merged.
pub fn conflate_into(backlog: &mut VecDeque<DataMessage>, msg: DataMessage) -> bool {
    if let DataMessage::DeepHistory {
        bars: older,
        exhausted: ends,
        refused: None,
        scroll: asked,
        more: follows,
        source: off,
        request_id,
        ..
    } = &msg
        && let Some(DataMessage::DeepHistory {
            bars,
            exhausted,
            refused: None,
            scroll,
            more,
            source,
            ..
        }) = (backlog.iter_mut().rev().take(CONFLATE_SCAN))
            .find(|held| held.request_id() == Some(*request_id))
        && (*scroll, *source) == (*asked, *off)
    {
        bars.splice(0..0, older.iter().copied());
        (*exhausted, *more) = (*ends, *follows);
        return true;
    }
    if let Some(time) = msg.forming()
        && let Some(last) = backlog
            .iter_mut()
            .rev()
            .take(CONFLATE_SCAN)
            .find(|held| held.request_id() == msg.request_id())
        && last.forming() == Some(time)
    {
        *last = msg;
        return true;
    }
    backlog.push_back(msg);
    false
}

// ── Data source tracking ────────────────────────────────────────────────────

/// Provenance of an [`DataMessage::AtomicLoad`]'s bars: this device's store,
/// or the provider the hub read them off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarSource {
    Store,
    Provider(ProviderId),
}

impl BarSource {
    pub(crate) fn provider(self) -> Option<ProviderId> {
        match self {
            Self::Provider(provider) => Some(provider),
            Self::Store => None,
        }
    }
}

// ── Pipeline handle (main thread API) ───────────────────────────────────────

/// Opens subscriptions: cloned to every thread that does, the main thread's
/// [`PipelineHandle`] and `/ws/market`.
#[derive(Clone)]
pub struct Subscriber {
    /// Unbounded, so a send never fails but for a pipeline already gone.
    cmd_tx: tokio::sync::mpsc::UnboundedSender<DataCommand>,
    /// One counter for every subscriber, so a `request_id` names one subscription.
    next_request_id: Arc<AtomicU64>,
    /// A snapshot boot's recorded rows, which a socket's subscription on their pair is answered from.
    recorded: Option<Arc<Recorded>>,
}

/// A recording's rows by each pane's subscription.
pub type Recorded = std::collections::HashMap<SubscriptionKey, Vec<OHLCV>>;

impl Subscriber {
    /// This subscriber answering `recorded`'s pairs from the recording.
    #[must_use]
    pub fn recorded(self, recorded: Recorded) -> Self {
        Self {
            recorded: Some(Arc::new(recorded)),
            ..self
        }
    }

    /// The recorded rows of `key`, on a snapshot boot.
    pub fn recording(&self, key: &SubscriptionKey) -> Option<&[OHLCV]> {
        self.recorded.as_ref()?.get(key).map(Vec::as_slice)
    }

    /// [`DataCommand::LoadDeepHistory`].
    pub fn load_deep_history(
        &self,
        key: &SubscriptionKey,
        request_id: u64,
        at: Option<i64>,
        count: usize,
        seen: Option<i64>,
    ) {
        let _ = self.cmd_tx.send(DataCommand::LoadDeepHistory {
            key: key.clone(),
            request_id,
            at,
            count,
            seen,
        });
    }

    /// Subscribe to `key`, its first load reaching back to `from` too and
    /// its first paint covering `paint`, its messages to `sink`.
    pub fn subscribe_to(
        &self,
        key: SubscriptionKey,
        from: Option<i64>,
        paint: Paint,
        sink: Sink,
    ) -> SubscriptionHandle {
        self.open(key, from, paint, sink, false)
    }

    fn open(
        &self,
        key: SubscriptionKey,
        from: Option<i64>,
        paint: Paint,
        sink: Sink,
        fresh: bool,
    ) -> SubscriptionHandle {
        let request_id = self.next_request_id.fetch_add(1, Ordering::Relaxed);
        let hold = Arc::new(Hold);
        if let (Sink::Socket(socket), Some(rows)) = (&sink, self.recording(&key)) {
            // As `TAJI_SNAPSHOT`'s panes stamp it: a store read, connected to nothing.
            for msg in [
                DataMessage::LivenessUpdate {
                    state: LivenessState::NotConnected,
                    delay_s: None,
                    last_event_wall_secs: 0,
                    session: taji_types::Session::Closed,
                    request_id,
                    key: key.clone(),
                },
                DataMessage::AtomicLoad {
                    bars: rows.to_vec(),
                    source: BarSource::Store,
                    request_id,
                    key: key.clone(),
                },
            ] {
                let _ = socket.send(msg);
            }
            return SubscriptionHandle {
                key,
                request_id,
                _hold: hold,
                _recorded: Some(sink),
            };
        }
        let _ = self.cmd_tx.send(DataCommand::Subscribe {
            key: key.clone(),
            request_id,
            from,
            paint,
            hold: Arc::downgrade(&hold),
            sink,
            fresh,
        });
        SubscriptionHandle {
            key,
            request_id,
            _hold: hold,
            _recorded: None,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Subscriber {
    /// One whose subscriptions go nowhere.
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        Self::capturing().0
    }

    /// One whose commands land on the receiver.
    pub(crate) fn capturing() -> (Self, tokio::sync::mpsc::UnboundedReceiver<DataCommand>) {
        let (cmd_tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let subscriber = Self {
            cmd_tx,
            next_request_id: Arc::new(AtomicU64::new(0)),
            recorded: None,
        };
        (subscriber, rx)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PipelineHandle {
    /// A handle with no pipeline behind it: its messages are what the test
    /// sends on the sender, its subscriptions go nowhere.
    #[cfg(test)]
    pub(crate) fn fed(wake: Option<Wake>) -> (Self, MessageSender) {
        let (handle, sender, _) = Self::fed_capturing(wake);
        (handle, sender)
    }

    /// [`Self::fed`], its subscription commands landing on the receiver.
    pub(crate) fn fed_capturing(
        wake: Option<Wake>,
    ) -> (
        Self,
        MessageSender,
        tokio::sync::mpsc::UnboundedReceiver<DataCommand>,
    ) {
        let (tx, msg_rx) = mpsc::channel();
        let sender = MessageSender::new(tx, wake);
        let (subscriber, commands) = Subscriber::capturing();
        let handle = Self {
            subscriber,
            msg_rx,
            ready: sender.ready.clone(),
            thread_handle: None,
        };
        (handle, sender, commands)
    }
}

/// The main thread's handle on the background data pipeline: its
/// subscriptions and the messages they send to [`Sink::Main`].
/// `PipelineHandle::Drop` sends `Shutdown`, which ends the pipeline's loop.
pub struct PipelineHandle {
    subscriber: Subscriber,
    msg_rx: mpsc::Receiver<DataMessage>,
    /// The [`MessageSender`]'s wake flag, cleared where a drain begins.
    ready: Arc<AtomicBool>,
    thread_handle: Option<std::thread::JoinHandle<()>>,
}

/// Whether a switch from `prior` to `next` carries the pane's reach: only
/// within a tier, since a daily reach is years of 1m pages to an intraday load.
pub fn carries_reach(prior: Timeframe, next: Timeframe) -> bool {
    prior.is_intraday() == next.is_intraday()
}

impl PipelineHandle {
    /// A subscriber for another thread.
    pub fn subscriber(&self) -> Subscriber {
        self.subscriber.clone()
    }

    /// Subscribe a chart pane to `(item, timeframe)` for the main thread.
    pub fn subscribe(&self, item: &Subject, timeframe: Timeframe) -> SubscriptionHandle {
        let key = SubscriptionKey::new(item.clone(), timeframe);
        self.subscribe_from(key, None, Paint::default())
    }

    /// [`Self::subscribe`] of `key`, whose first load reaches back to `from`
    /// too, its first paint covering `paint`.
    pub fn subscribe_from(
        &self,
        key: SubscriptionKey,
        from: Option<i64>,
        paint: Paint,
    ) -> SubscriptionHandle {
        self.subscribe_to(key, from, paint, Sink::Main)
    }

    /// [`Self::subscribe_from`] with `key` loaded afresh for every listener on it.
    pub fn reload(&self, key: SubscriptionKey, paint: Paint) -> SubscriptionHandle {
        self.subscriber.open(key, None, paint, Sink::Main, true)
    }

    /// [`Subscriber::subscribe_to`].
    pub fn subscribe_to(
        &self,
        key: SubscriptionKey,
        from: Option<i64>,
        paint: Paint,
        sink: Sink,
    ) -> SubscriptionHandle {
        self.subscriber.subscribe_to(key, from, paint, sink)
    }

    /// [`Subscriber::load_deep_history`].
    pub fn load_deep_history(
        &self,
        key: &SubscriptionKey,
        request_id: u64,
        at: Option<i64>,
        count: usize,
        seen: Option<i64>,
    ) {
        self.subscriber
            .load_deep_history(key, request_id, at, count, seen);
    }

    /// Non-blocking receive — returns `None` if no message is available.
    pub fn try_recv(&self) -> Option<DataMessage> {
        self.msg_rx.try_recv().ok()
    }

    /// Every message sent so far, each into `put`: the sender's next message
    /// wakes the loop again.
    pub fn intake(&self, mut put: impl FnMut(DataMessage)) {
        // Cleared before the drain: cleared after it, a message sent between
        // the last `try_recv` and the clear would wait with no wake posted.
        self.ready.store(false, Ordering::SeqCst);
        while let Ok(msg) = self.msg_rx.try_recv() {
            put(msg);
        }
    }

    /// Blocking receive — returns `None` only when the pipeline is shut down.
    pub fn recv_blocking(&self) -> Option<DataMessage> {
        self.msg_rx.recv().ok()
    }
}

impl Drop for PipelineHandle {
    fn drop(&mut self) {
        // Subscribers elsewhere still hold senders, so the loop ends on
        // Shutdown, not on the channel closing.
        let _ = self.subscriber.cmd_tx.send(DataCommand::Shutdown);
        if let Some(handle) = self.thread_handle.take() {
            let _ = handle.join();
        }
    }
}

// ── Public entry point ──────────────────────────────────────────────────────

/// Spawn the data pipeline. Returns a handle for sending commands and receiving
/// messages.
///
/// `plane` is the app's hub, re-seated on every relink. `wake` wakes the
/// main thread after each `DataMessage` push.
pub fn spawn_data_pipeline(
    plane: Arc<crate::trading::Plane>,
    wake: Option<Wake>,
) -> PipelineHandle {
    let history: Arc<dyn HistoryPlane> = plane.clone();
    let hubs: Hubs = Arc::new(move || plane.held());
    spawn_clocked(history, hubs, wake, None)
}

/// The hub a key's series opens on, as seated now; `None` with none.
type Hubs = Arc<dyn Fn() -> Option<Arc<hub::Hub>> + Send + Sync>;

/// A spread's live side: its `spread:` quotes stream's newest net mid,
/// sampled at each minute's end as that minute's closed bar.
struct Sampled {
    provider: ProviderId,
    tx: broadcast::Sender<FeedEvent>,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Sampled {
    /// Refused as the stream's open is, so a spread nothing prices has no live side.
    fn open(plane: Arc<dyn HistoryPlane>, item: &Subject) -> Result<Self, String> {
        let Subject::Spread(legs) = item else {
            return Err(format!("{item} is no spread"));
        };
        let ask = taji_brokerage::StreamAsk {
            product: DataProduct::Quotes,
            symbols: vec![item.clone()],
            timeframe: None,
            since_utc: None,
            session: Some(EquitySession::H24),
            words: BTreeMap::new(),
        };
        let open = move || plane.stream(&ask, &hub::quote_policy());
        let feed = open().map_err(|e| format!("{e:?}"))?;
        let provider = feed.provider();
        let (tx, _) = broadcast::channel(64);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (sender, stopped) = (tx.clone(), stop.clone());
        let first = legs
            .first()
            .map(|leg| (leg.instrument.id(), leg.instrument.class()))
            .unwrap_or((String::new(), InstrumentClass::Option));
        std::thread::spawn(move || {
            let (mut feed, mut mid) = (Some(feed), None);
            loop {
                let now = now_secs();
                let end = bar_start(now, Timeframe::OneMinute) + 60;
                std::thread::sleep(std::time::Duration::from_secs(
                    u64::try_from(end - now).unwrap_or(60),
                ));
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                // An ended stream reopens at the next minute's end.
                let Some(held) = &mut feed else {
                    feed = open().ok();
                    continue;
                };
                for update in held.drain() {
                    match update {
                        taji_brokerage::Update::Quote(row) => {
                            mid = hub::net_quote(&row).map(|net| net.mid);
                        }
                        taji_brokerage::Update::Shut { .. } => mid = None,
                        taji_brokerage::Update::Lapsed { .. }
                        | taji_brokerage::Update::Refused(_) => (feed, mid) = (None, None),
                        _ => {}
                    }
                }
                // Shut, the mid is the close's quote held over: no bar.
                if !hub::trade_live(&first.0, first.1, end - 60) {
                    continue;
                }
                let Some(mid) = mid else {
                    continue;
                };
                let _ = sender.send(FeedEvent::closed(OHLCV {
                    time: end - 60,
                    open: mid,
                    high: mid,
                    low: mid,
                    close: mid,
                    volume: Decimal::ZERO,
                    vwap: None,
                    ..OHLCV::default()
                }));
            }
        });
        Ok(Self { provider, tx, stop })
    }
}

impl Drop for Sampled {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The viewports of bars a first intraday load reads behind its first paint,
/// and a scroll-back reads past the oldest held.
pub const HELD_VIEWPORTS: usize = 3;
/// How far back a scroll-back that read nothing looks before its history
/// counts as over: a thin option or a long halt reads empty for days.
const QUIET_DAYS: i64 = 45;
/// A first intraday paint's bars before its warm-up where no pane is sized.
const FIRST_PAINT_BARS: usize = 300;
/// The bars a first intraday paint reads past what it shows, so most
/// indicators are settled on screen; a longer one fills when the reach lands.
const WARM_BARS: usize = 100;
/// A first intraday paint's bars with its warm-up at most.
const FIRST_PAINT_MAX: usize = 1_000;

/// What a subscription's first paint covers: the `visible` bars its pane's
/// first viewport holds (0 where no window has sized it, [`FIRST_PAINT_BARS`])
/// and the `warm` sessions its indicators warm up over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Paint {
    pub visible: usize,
    pub warm: u32,
}

impl Paint {
    /// The bars a plot `width` px wide holds at `spacing` px a bar, as the
    /// window draws its default frame; 0 (unsized) where either is not a
    /// positive number.
    #[must_use]
    pub fn visible(width: f64, spacing: f64) -> usize {
        if width > 0.0 && spacing > 0.0 {
            (width / spacing).ceil() as usize
        } else {
            0
        }
    }

    /// The bars the first paint shows.
    #[must_use]
    pub fn shown(self) -> usize {
        match self.visible {
            0 => FIRST_PAINT_BARS,
            n => n,
        }
    }
}
/// ≈250 daily bars.
const DAILY_HISTORY_DAYS: i64 = 365;

/// The open of `item`'s newest `sessions` (at least 1) sessions at `at`, its
/// extended hours, UTC seconds (UTC days with no calendar).
#[must_use]
pub fn sessions_open(item: &Subject, sessions: u32, at: i64) -> Option<i64> {
    let sessions = sessions.max(1);
    let Some(cal) = SessionCalendar::of_item(item) else {
        let today = at.div_euclid(86_400);
        return Some((today - i64::from(sessions - 1)) * 86_400);
    };
    let at = jiff::Timestamp::from_second(at).ok()?;
    // A Globex session opening tonight is tomorrow's.
    let last = at.in_tz("America/New_York").ok()?.date().tomorrow().ok()?;
    last.series(jiff::Span::new().days(-1))
        .take(sessions as usize * 2 + 14)
        .filter_map(|date| calendar::hours(cal, date))
        .filter(|(open, _)| *open <= at)
        .nth(sessions as usize - 1)
        .map(|(open, _)| open.as_second())
}

/// Whether a chart's bars ask names a session: an intraday equity's or
/// future's but a future of one session ([`SessionCalendar::one_session`]);
/// every other read is the instrument's own.
#[must_use]
pub fn chart_named(item: &Subject, tf: Timeframe) -> bool {
    tf.is_intraday()
        && match item.class() {
            Some(InstrumentClass::Equity) => true,
            Some(InstrumentClass::Future) => {
                !SessionCalendar::of_item(item).is_some_and(SessionCalendar::one_session)
            }
            _ => false,
        }
}

/// The session a new chart of `item` opens on, and an alert naming none on a
/// symbol with no chart: on an intraday equity or future the last session the
/// user chose on a chart of its class (`chart.session.<class>` in the
/// settings), else the class's own default; every other chart the regular
/// session. A chart takes it once (`App::stamp_session`).
#[must_use]
pub fn chart_default_session(
    item: &Subject,
    tf: Timeframe,
    settings: Option<&crate::wire::settings::Settings>,
) -> EquitySession {
    let Some(class) = item.class().filter(|_| chart_named(item, tf)) else {
        return EquitySession::Regular;
    };
    class_default_session(class, settings)
}

/// The session an intraday chart of `class` is born on and an alert naming
/// none reads, `data/coverage/<class>`'s `default_session`.
#[must_use]
pub fn class_default_session(
    class: InstrumentClass,
    settings: Option<&crate::wire::settings::Settings>,
) -> EquitySession {
    session_default(
        class,
        Timeframe::OneMinute,
        settings.and_then(|s| s.chosen_session(class)),
    )
}

fn session_default(
    class: InstrumentClass,
    tf: Timeframe,
    chosen: Option<EquitySession>,
) -> EquitySession {
    chosen.map_or_else(
        || EquitySession::default_for(class, tf),
        |chosen| chosen.for_bars(class, tf),
    )
}

/// Whether `minute` of `item` is inside `session`, as the hub cuts its
/// intraday tape ([`hub::store::cut`]).
fn in_session(item: &Subject, session: EquitySession, minute: &OHLCV) -> bool {
    item.class()
        .is_none_or(|class| !hub::store::cut(vec![*minute], &item.key(), class, session).is_empty())
}

/// One pane's or socket's place on a [`Sub`]: messages go to `sink` under
/// `request_id` while `hold` lives.
struct Listener {
    request_id: u64,
    hold: std::sync::Weak<Hold>,
    sink: Sink,
}

/// One key's subscription, shared by every listener on it: one series off the
/// hub ([`run`]), folded to the key's timeframe, and the history it holds in
/// memory, which a listener joining later is served from.
struct Sub {
    key: SubscriptionKey,
    /// Its load's number: a message off an older load of the key is dropped.
    seat: u64,
    listeners: Vec<Listener>,
    /// The loaded bars, each live bar folded in; `None` while the load runs.
    history: Option<Result<(Vec<OHLCV>, BarSource), ReadError>>,
    /// The liveness last sent, for a joiner and so the tick sends only a change.
    liveness: Option<(LivenessState, Option<i64>)>,
    /// Its live side as its series last said; `None` before it said.
    feed: Option<Feed>,
    fold: Fold,
    /// The series' gaps as it last said.
    gaps: Vec<(i64, i64)>,
    /// Its history's segments as it last said.
    segments: Vec<Segment>,
    /// [`Fold::partial`] as last sent.
    partial: bool,
    /// The previous close as last sent ([`PrevRead`]).
    prev_close: Option<Decimal>,
    /// Reaches and scroll-backs, for its series' task.
    asks: tokio::sync::mpsc::UnboundedSender<Ask>,
    /// Scroll-backs its task took and has not answered at their last chunk:
    /// a load afresh answers them ([`scroll_ended`]), as their asks go with
    /// the task.
    scrolls: usize,
    /// Its series' task, then a spread's sampled side.
    tasks: Vec<tokio::task::AbortHandle>,
    /// When its last listener left, wall-clock seconds; `None` while held.
    idle: Option<i64>,
    /// When its live side last delivered (a bar, or its feed's being held),
    /// wall-clock seconds: [`SILENT_S`] past it, [`liveness`] reads `Stale`.
    heard_at: i64,
    /// The trade day it was opened on, if it has one.
    day: Option<jiff::civil::Date>,
}

/// The trade day `key`'s symbol is in at `now`, whatever its timeframe.
fn trade_day(key: &SubscriptionKey, now: i64) -> Option<jiff::civil::Date> {
    taji_trading::quotes::trading_day(&key.symbol, Timeframe::OneMinute, key.session, now)
}

impl Drop for Sub {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl Sub {
    /// Whether its live side holds a slot of a provider streaming a capped
    /// number of symbols at once: idle, it lets go at once, since lingering
    /// would refuse the next symbol a chart switches to.
    fn capped(&self) -> bool {
        matches!(self.feed, Some(Feed::Held(p, _) | Feed::Dialing(p))
            if self.key.symbol.class()
                .is_some_and(|class| hub::capacity(p, class, DataProduct::Bars).is_some()))
    }

    /// `key`'s subscription for `listeners`, its series' task started, its
    /// first paint covering `paint`, its history reaching back to `reach`
    /// once loaded.
    fn open(
        key: SubscriptionKey,
        (seat, paint): (u64, Paint),
        listeners: Vec<Listener>,
        reach: Option<i64>,
        sources: (Arc<dyn HistoryPlane>, Hubs),
        loaded: tokio::sync::mpsc::UnboundedSender<Loaded>,
    ) -> Self {
        let (asks, asked) = tokio::sync::mpsc::unbounded_channel();
        if let Some(from) = reach {
            let _ = asks.send(Ask::Reach(from));
        }
        let task =
            tokio::spawn(run(key.clone(), (seat, paint), sources, asked, loaded)).abort_handle();
        let fold = Fold::new(key.session);
        let day = trade_day(&key, now_secs());
        Self {
            key,
            seat,
            listeners,
            history: None,
            liveness: None,
            feed: None,
            fold,
            gaps: Vec::new(),
            segments: Vec::new(),
            partial: false,
            prev_close: None,
            asks,
            scrolls: 0,
            tasks: vec![task],
            idle: None,
            heard_at: now_secs(),
            day,
        }
    }

    /// Whether a trade day began since it was opened, on a key whose bars a
    /// corporate action restates: its held bars are on the old basis.
    fn rolled(&self, now: i64) -> bool {
        self.key.adjustment.is_some()
            && self.idle.is_none()
            && matches!(self.history, Some(Ok(_)))
            && self
                .day
                .is_some_and(|day| trade_day(&self.key, now) != Some(day))
    }

    /// `message` to every listener still held, under its own `request_id`.
    fn send(&self, sender: &MessageSender, message: impl Fn(u64) -> DataMessage) {
        for listener in self.listeners.iter().filter(|l| l.hold.strong_count() > 0) {
            listener.sink.send(sender, message(listener.request_id));
        }
    }

    fn send_liveness(&mut self, sender: &MessageSender, state: LivenessState, lag: Option<i64>) {
        self.liveness = Some((state, lag));
        self.send(sender, |id| {
            synthetic_liveness_update(state, lag, id, &self.key)
        });
    }

    /// The liveness of its feed at `now`, sent where it changed.
    fn heed(&mut self, sender: &MessageSender, plane: &dyn HistoryPlane, now: i64) {
        let Some(feed) = self.feed else {
            return;
        };
        let quiet = now - self.heard_at;
        let state = liveness(&self.key.symbol, self.key.session, feed, (now, quiet));
        if self.liveness.map(|(sent, _)| sent) != Some(state) {
            self.send_liveness(sender, state, lag(feed, state, &self.key.symbol, plane));
        }
    }

    /// `bars` folded into the history and sent: those before its last bar,
    /// a fill's, as one `HistoricalExtension` (a pane drops a live bar older
    /// than its tail), the rest each as its own `BarUpdate`.
    fn send_bars(
        &mut self,
        sender: &MessageSender,
        provider: ProviderId,
        bars: Vec<(OHLCV, bool)>,
    ) {
        let Some(Ok((history, _))) = &mut self.history else {
            return;
        };
        let tail = history.last().map_or(i64::MIN, |bar| bar.time);
        let (older, live): (Vec<_>, Vec<_>) =
            bars.into_iter().partition(|(bar, _)| bar.time < tail);
        for &(bar, _) in older.iter().chain(&live) {
            match history.binary_search_by_key(&bar.time, |held| held.time) {
                Ok(at) => history[at] = bar,
                Err(at) => history.insert(at, bar),
            }
        }
        if !older.is_empty() {
            let older: Vec<OHLCV> = older.into_iter().map(|(bar, _)| bar).collect();
            self.send(sender, |request_id| DataMessage::HistoricalExtension {
                bars: older.clone(),
                request_id,
                key: self.key.clone(),
            });
        }
        for (bar, is_closed) in live {
            self.send(sender, |request_id| DataMessage::BarUpdate {
                snapshots: vec![BarSnapshot {
                    symbol: self.key.symbol.to_string(),
                    timeframe: self.key.timeframe,
                    bar,
                    is_closed,
                }],
                request_id,
                key: self.key.clone(),
                provider,
            });
        }
    }

    /// The series' gaps, sent where they changed.
    fn send_gaps(&mut self, sender: &MessageSender, gaps: Vec<(i64, i64)>) {
        if gaps == self.gaps {
            return;
        }
        self.gaps = gaps;
        self.send(sender, |request_id| DataMessage::Gaps {
            gaps: self.gaps.clone(),
            request_id,
            key: self.key.clone(),
        });
    }

    /// The history's segments, sent where they changed.
    fn send_segments(&mut self, sender: &MessageSender, segments: Vec<Segment>) {
        if segments == self.segments {
            return;
        }
        self.segments = segments;
        self.send(sender, |request_id| DataMessage::Segments {
            segments: self.segments.clone(),
            request_id,
            key: self.key.clone(),
        });
    }

    /// A joiner's first messages, off what the subscription holds: its history,
    /// forming tail as it stands, then its liveness, gaps and segments. Before the load
    /// lands it gets the load's own.
    fn greet(&self, sender: &MessageSender, listener: &Listener) {
        let Some(Ok((bars, source))) = &self.history else {
            return;
        };
        listener.sink.send(
            sender,
            DataMessage::AtomicLoad {
                bars: bars.clone(),
                source: *source,
                request_id: listener.request_id,
                key: self.key.clone(),
            },
        );
        if let Some((state, lag)) = self.liveness {
            listener.sink.send(
                sender,
                synthetic_liveness_update(state, lag, listener.request_id, &self.key),
            );
        }
        if !self.gaps.is_empty() {
            listener.sink.send(
                sender,
                DataMessage::Gaps {
                    gaps: self.gaps.clone(),
                    request_id: listener.request_id,
                    key: self.key.clone(),
                },
            );
        }
        if !self.segments.is_empty() {
            listener.sink.send(
                sender,
                DataMessage::Segments {
                    segments: self.segments.clone(),
                    request_id: listener.request_id,
                    key: self.key.clone(),
                },
            );
        }
        if self.partial {
            listener.sink.send(
                sender,
                DataMessage::Partial {
                    partial: true,
                    request_id: listener.request_id,
                    key: self.key.clone(),
                },
            );
        }
        if self.prev_close.is_some() {
            listener.sink.send(
                sender,
                DataMessage::PrevClose {
                    prev_close: self.prev_close,
                    request_id: listener.request_id,
                    key: self.key.clone(),
                },
            );
        }
    }

    /// [`Fold::partial`], sent where it changed; a daily equity's only.
    fn send_partial(&mut self, sender: &MessageSender) {
        let partial = self.key.symbol.class() == Some(InstrumentClass::Equity)
            && self.fold.partial(self.key.timeframe);
        if partial == self.partial {
            return;
        }
        self.partial = partial;
        self.send(sender, |request_id| DataMessage::Partial {
            partial,
            request_id,
            key: self.key.clone(),
        });
    }

    /// Its series' previous close, sent where it changed.
    fn prev_closed(&mut self, sender: &MessageSender, close: Option<Decimal>) {
        if close == self.prev_close {
            return;
        }
        self.prev_close = close;
        self.send(sender, |request_id| DataMessage::PrevClose {
            prev_close: close,
            request_id,
            key: self.key.clone(),
        });
    }

    /// Its series' word: the history (a load, or above intraday a re-read),
    /// a 1m bar folded, its gaps, or a refusal: of the load, else of its live
    /// side, which a spread samples instead.
    fn heard(
        &mut self,
        sender: &MessageSender,
        event: SeriesEvent,
        (provider, stream): (Option<ProviderId>, Option<ProviderId>),
        (plane, loaded): (
            &Arc<dyn HistoryPlane>,
            &tokio::sync::mpsc::UnboundedSender<Loaded>,
        ),
    ) {
        match event {
            SeriesEvent::History {
                bars,
                minutes,
                gaps,
                segments,
            } => {
                let source = provider.map_or(BarSource::Store, BarSource::Provider);
                let (fold, seeded) = Fold::over(&self.key, &bars, minutes, now_secs());
                match &mut self.history {
                    Some(Ok((held, _))) => {
                        // The vendor moved its last bar on: from the fold's
                        // last on as live bars, any older one new to the held
                        // history (a filled gap) or changed (a repair) merged in.
                        let since = self.fold.last.map_or(i64::MIN, |last| last.time);
                        let older: Vec<OHLCV> = (bars.iter())
                            .filter(|bar| bar.time < since)
                            .filter(|bar| {
                                !(held.binary_search_by_key(&bar.time, |b| b.time))
                                    .is_ok_and(|at| held[at] == **bar)
                            })
                            .copied()
                            .collect();
                        let now = now_secs();
                        let (key, newer) = (
                            self.key.clone(),
                            bars.iter().filter(|bar| bar.time >= since),
                        );
                        let newer: Vec<(OHLCV, bool)> = newer
                            .map(|bar| {
                                let closed = !forming(
                                    &key.symbol,
                                    key.timeframe,
                                    key.session,
                                    bar.time,
                                    now,
                                );
                                (*bar, closed)
                            })
                            .collect();
                        let older: Vec<(OHLCV, bool)> =
                            older.into_iter().map(|bar| (bar, true)).collect();
                        self.fold = fold;
                        if let Some(provider) = stream.or(provider) {
                            self.send_bars(
                                sender,
                                provider,
                                older.into_iter().chain(newer).chain(seeded).collect(),
                            );
                        }
                    }
                    _ => {
                        self.send(sender, |request_id| DataMessage::AtomicLoad {
                            bars: bars.clone(),
                            source,
                            request_id,
                            key: self.key.clone(),
                        });
                        self.history = Some(Ok((bars, source)));
                        self.fold = fold;
                        if let Some(provider) = stream.or(provider) {
                            self.send_bars(sender, provider, seeded);
                        }
                    }
                }
                self.send_gaps(sender, gaps);
                self.send_segments(sender, segments);
            }
            SeriesEvent::Closed(bar) | SeriesEvent::Forming(bar) => {
                self.heard_at = now_secs();
                let closed = matches!(event, SeriesEvent::Closed(_));
                let minute = if closed {
                    FeedEvent::closed(bar)
                } else {
                    FeedEvent::Forming(bar)
                };
                let bars = step(
                    self.key.timeframe,
                    &mut self.fold,
                    vec![minute],
                    &self.key.symbol,
                    now_secs(),
                );
                if let Some(provider) = stream.or(provider) {
                    self.send_bars(sender, provider, bars);
                }
                if closed {
                    self.send_partial(sender);
                }
            }
            SeriesEvent::Day(day) => {
                let (item, now) = (&self.key.symbol, now_secs());
                self.heard_at = now;
                let bar = match &day {
                    Some(day) => (self.fold.rebase(day, item, now)).map(|bar| (day.provider, bar)),
                    None => (self.fold.close(item, now))
                        .zip(stream.or(provider))
                        .map(|(bar, p)| (p, bar)),
                };
                if let Some((provider, bar)) = bar {
                    self.send_bars(sender, provider, vec![bar]);
                }
                self.send_partial(sender);
            }
            SeriesEvent::Gaps(gaps) => self.send_gaps(sender, gaps),
            SeriesEvent::Segments(segments) => self.send_segments(sender, segments),
            SeriesEvent::Refused(error) if !matches!(self.history, Some(Ok(_))) => {
                self.send(sender, |request_id| DataMessage::Error {
                    error: error.clone(),
                    request_id,
                    key: self.key.clone(),
                });
                self.history = Some(Err(error));
                self.send_liveness(sender, LivenessState::Disconnected, None);
            }
            SeriesEvent::Refused(error) => {
                log::info!(
                    "chart {}: no live bars: {}",
                    self.key.symbol,
                    hub::reason(&error)
                );
                if matches!(self.key.symbol, Subject::Spread(_)) && self.tasks.len() == 1 {
                    self.tasks.push(sample(
                        self.key.clone(),
                        self.seat,
                        plane.clone(),
                        loaded.clone(),
                    ));
                }
            }
        }
    }
}

/// A spread's [`Sampled`] side, its minutes handed to the loop as its
/// series' closes are.
fn sample(
    key: SubscriptionKey,
    seat: u64,
    plane: Arc<dyn HistoryPlane>,
    loaded: tokio::sync::mpsc::UnboundedSender<Loaded>,
) -> tokio::task::AbortHandle {
    tokio::spawn(async move {
        let (item, opened) = (key.symbol.clone(), plane.clone());
        let sampled = match tokio::task::spawn_blocking(move || Sampled::open(opened, &item)).await
        {
            Ok(Ok(sampled)) => sampled,
            Ok(Err(e)) => return log::info!("chart {}: no live bars: {e}", key.symbol),
            Err(e) => return log::warn!("chart {}: sampling panicked: {e}", key.symbol),
        };
        let (provider, mut minutes) = (sampled.provider, sampled.tx.subscribe());
        let send = |got| {
            loaded
                .send(Loaded {
                    key: key.clone(),
                    seat,
                    got,
                })
                .is_ok()
        };
        if !send(Got::Feed(Some((provider, false, None)))) {
            return;
        }
        let mut prev = PrevRead::default();
        while let Ok(FeedEvent::Closed { bar, .. }) = minutes.recv().await {
            let event = Got::Event(SeriesEvent::Closed(bar), (None, Some(provider)));
            if !prev.send(&*plane, &key, event, &send).await {
                return;
            }
        }
    })
    .abort_handle()
}

/// A series' previous close ([`taji_trading::quotes::close_before`] the
/// trading day of its newest bar, a load's or a session minute's), read on
/// the series' own task: where a later trading day began, or
/// [`taji_trading::quotes::PREV_REREAD_S`] after a read found none.
#[derive(Default)]
struct PrevRead {
    /// The trading day last read, when, and whether a close was served.
    asked: Option<(jiff::civil::Date, i64, bool)>,
}

impl PrevRead {
    /// `got` through `send`, with the read it makes due: before it once a
    /// day was read, so no word after a roll says the day before's close,
    /// and after the first, so a first paint never waits on it. Whether the
    /// loop still listens.
    async fn send(
        &mut self,
        plane: &dyn HistoryPlane,
        key: &SubscriptionKey,
        got: Got,
        send: &impl Fn(Got) -> bool,
    ) -> bool {
        let newest = match &got {
            Got::Event(SeriesEvent::History { bars, .. }, _) => bars.last().map(|bar| bar.time),
            Got::Event(SeriesEvent::Closed(bar) | SeriesEvent::Forming(bar), _)
                if in_session(&key.symbol, key.session, bar) =>
            {
                Some(bar.time)
            }
            _ => None,
        };
        let Some(newest) = newest else {
            return send(got);
        };
        if self.asked.is_some() {
            if let Some(read) = self.read(plane, key, newest).await
                && !send(read)
            {
                return false;
            }
            return send(got);
        }
        if !send(got) {
            return false;
        }
        match self.read(plane, key, newest).await {
            Some(read) => send(read),
            None => true,
        }
    }

    async fn read(
        &mut self,
        plane: &dyn HistoryPlane,
        key: &SubscriptionKey,
        newest: i64,
    ) -> Option<Got> {
        use taji_trading::quotes;
        let day = quotes::trading_day(&key.symbol, key.timeframe, key.session, newest)?;
        let now = now_secs();
        if self.asked.is_some_and(|(asked, at, served)| {
            day < asked || (day == asked && (served || now - at < quotes::PREV_REREAD_S))
        }) {
            return None;
        }
        let close = quotes::close_before(plane, &key.symbol, day)
            .await
            .unwrap_or_else(|error| {
                log::info!(
                    "chart {}: no previous close: {}",
                    key.symbol,
                    hub::reason(&error)
                );
                None
            });
        self.asked = Some((day, now, close.is_some()));
        Some(Got::PrevClose(close))
    }
}

/// The minutes of a key's display bars being built ([`Fold::over`], [`step`]).
#[derive(Debug)]
pub struct Fold {
    /// Each bucket's minutes, every one since the load: a minute's close may
    /// land after the next bucket's first forming frame, and a fill's in any
    /// older bucket, each replacing its own minute there and re-folding the
    /// bucket whole.
    buckets: BTreeMap<i64, BTreeMap<i64, OHLCV>>,
    /// The bar today's minutes are laid onto: the history's last, else a
    /// vendor's forming day ([`Fold::rebase`]).
    base: Option<OHLCV>,
    loaded_at: i64,
    /// The series' daily stamp as an offset from its UTC midnight, off the
    /// history's last bar: 04:00Z, 05:00Z or 00:00Z by vendor.
    stamp: i64,
    /// The newest final display bar, else the history's last: where a
    /// re-read history's live bars start.
    last: Option<OHLCV>,
    /// Intraday above 1m, the history's last bar's bucket and the newest
    /// minute that bar counts: no minute folds into a bucket before it, and
    /// it stands until its minutes reach that one.
    held: Option<(i64, i64)>,
    /// Intraday above 1m, the buckets the history holds whole: a minute
    /// into one before `held` is no news, a hole's is.
    whole: BTreeSet<i64>,
    /// The newest minute a daily base already counts, with every earlier
    /// one: the history's minutes' last, else the minute of a vendor day's
    /// `as_of`.
    seeded: i64,
    /// The session whose minutes it folds, and whose open intraday buckets
    /// count from.
    session: EquitySession,
    /// The newest daily bucket sent final at its session's end.
    ended: i64,
    /// The daily buckets a vendor's day sent final: no fill re-folds them.
    given: BTreeSet<i64>,
}

impl Fold {
    /// An empty fold of `session`'s minutes.
    #[must_use]
    pub fn new(session: EquitySession) -> Self {
        Self {
            buckets: BTreeMap::new(),
            base: None,
            loaded_at: 0,
            stamp: 0,
            last: None,
            held: None,
            whole: BTreeSet::new(),
            seeded: 0,
            session,
            ended: 0,
            given: BTreeSet::new(),
        }
    }

    /// A fold on `key` over `history`'s last bar at `now`, and the display
    /// bars `minutes` (today's, above intraday) close or re-form, each once.
    /// An intraday bar wider than 1m starts off the history's own, which the
    /// first live close's fill replaces once its minutes reach the newest one
    /// that bar counts.
    #[must_use]
    pub fn over(
        key: &SubscriptionKey,
        history: &[OHLCV],
        minutes: Vec<OHLCV>,
        now: i64,
    ) -> (Self, Vec<(OHLCV, bool)>) {
        let base = history.last().copied();
        let mut fold = Self {
            base,
            last: base,
            loaded_at: now,
            stamp: base.map_or(0, |base| base.time - bar_start(base.time, Timeframe::Daily)),
            seeded: minutes.last().map_or(0, |minute| minute.time),
            ..Self::new(key.session)
        };
        let tf = key.timeframe;
        let wire = hub::base(tf);
        if let Some(base) = base.filter(|_| tf.is_intraday() && tf != wire)
            && let Some(at) = bucket(tf, base.time, &key.symbol, key.session)
        {
            fold.buckets.entry(at).or_default().insert(base.time, base);
            let through = bar_start(now, wire).min(at + tf.seconds() - wire.seconds());
            fold.held = Some((at, through));
            fold.whole = (history.iter())
                .filter_map(|bar| bucket(tf, bar.time, &key.symbol, key.session))
                .collect();
        }
        // A daily bucket whose session ended unheld by the history folds
        // unsent: its day ([`Fold::rebase`], else [`Fold::close`]) sends it final.
        let ended = |minute: &OHLCV| {
            (tf == Timeframe::Daily)
                .then(|| bucket(tf, minute.time, &key.symbol, key.session))
                .flatten()
                .filter(|at| now >= session_end(&key.symbol, *at))
        };
        let mut events = Vec::new();
        for minute in minutes {
            match ended(&minute) {
                Some(at) if base.is_none_or(|base| bar_start(base.time, Timeframe::Daily) < at) => {
                    fold.buckets
                        .entry(at)
                        .or_default()
                        .insert(minute.time, minute);
                }
                Some(_) => {}
                None => events.push(FeedEvent::closed(minute)),
            }
        }
        let mut bars = step(tf, &mut fold, events, &key.symbol, now);
        bars.reverse();
        bars.dedup_by_key(|(bar, _)| bar.time);
        bars.reverse();
        (fold, bars)
    }

    /// Live `events` folded at `now` as the pipeline folds them: the display
    /// bars, each with whether it is final.
    pub fn step(
        &mut self,
        tf: Timeframe,
        events: Vec<FeedEvent>,
        item: &Subject,
        now: i64,
    ) -> Vec<(OHLCV, bool)> {
        step(tf, self, events, item, now)
    }

    /// A vendor's forming `day` of `item` at `now` as the daily base,
    /// restamped to the series' daily stamp: its display bar, forming with the
    /// minutes after its `as_of` minute laid on, else past its
    /// [`hub::session_end`] the vendor's alone, final.
    pub fn rebase(&mut self, day: &Day, item: &Subject, now: i64) -> Option<(OHLCV, bool)> {
        let bucket = bar_start(day.bar.time, Timeframe::Daily);
        let base = OHLCV {
            time: bucket + self.stamp,
            ..day.bar
        };
        self.base = Some(base);
        self.seeded = bar_start(day.as_of, Timeframe::OneMinute);
        if now >= session_end(item, bucket) {
            self.ended = self.ended.max(bucket);
            self.given.insert(bucket);
            return Some((base, true));
        }
        let bar = match self.buckets.get(&bucket) {
            Some(minutes) => self.bar(Timeframe::Daily, bucket, minutes)?,
            None => base,
        };
        Some((bar, false))
    }

    /// The newest daily bar of `item` whose session ended by `now`, as it
    /// stands, final, once: where no vendor day was served for it.
    pub fn close(&mut self, item: &Subject, now: i64) -> Option<(OHLCV, bool)> {
        let (&bucket, minutes) = (self.buckets.range(self.ended + 1..).rev())
            .find(|(bucket, _)| now >= session_end(item, **bucket))?;
        let bar = self.bar(Timeframe::Daily, bucket, minutes)?;
        self.ended = bucket;
        Some((bar, true))
    }

    /// Whether today's `tf` bar carries no vendor day: a daily fold whose
    /// newest bucket is not its base's.
    #[must_use]
    pub fn partial(&self, tf: Timeframe) -> bool {
        tf == Timeframe::Daily
            && self.buckets.last_key_value().is_some_and(|(&newest, _)| {
                self.base
                    .is_none_or(|base| bar_start(base.time, Timeframe::Daily) != newest)
            })
    }

    /// The fold of `minutes` (the bucket's own) as the display bar of `bucket`;
    /// above daily, of every minute of the bucket's period.
    fn bar(&self, tf: Timeframe, bucket: i64, minutes: &BTreeMap<i64, OHLCV>) -> Option<OHLCV> {
        let period;
        let all = if tf.is_intraday() || tf == Timeframe::Daily {
            minutes
        } else {
            let start = bar_start(bucket, tf);
            period = (self.buckets.range(start..))
                .take_while(|(at, _)| bar_start(**at, tf) == start)
                .flat_map(|(_, minutes)| minutes.iter().map(|(&time, &minute)| (time, minute)))
                .collect::<BTreeMap<_, _>>();
            &period
        };
        let mut minutes = all.values();
        let first = *minutes.next()?;
        let day = minutes.fold(
            OHLCV {
                time: bucket,
                vwap: None,
                ..first
            },
            merged,
        );
        if tf.is_intraday() {
            // A fill's first minutes alone would undercount the history's bar.
            return match (self.held, self.base) {
                (Some((held, through)), Some(base))
                    if held == bucket && all.keys().next_back() < Some(&through) =>
                {
                    Some(base)
                }
                _ => Some(day),
            };
        }
        if tf == Timeframe::Daily {
            return Some(
                match self
                    .base
                    .filter(|base| bar_start(base.time, Timeframe::Daily) == bucket)
                {
                    // The vendor's day, which counts its extended hours and
                    // the seed minutes, with the minutes since laid on.
                    Some(base) => OHLCV {
                        time: base.time,
                        open: base.open,
                        high: base.high.max(day.high),
                        low: base.low.min(day.low),
                        volume: base.volume
                            + all
                                .range(self.seeded + 1..)
                                .map(|(_, minute)| minute.volume)
                                .sum::<Decimal>(),
                        ..day
                    },
                    None => OHLCV {
                        time: bucket + self.stamp,
                        ..day
                    },
                },
            );
        }
        Some(
            match self
                .base
                .filter(|base| bar_start(base.time, tf) == bar_start(bucket, tf))
            {
                // The base already counts the volume traded before it loaded.
                Some(base) => OHLCV {
                    time: base.time,
                    open: base.open,
                    high: base.high.max(day.high),
                    low: base.low.min(day.low),
                    close: day.close,
                    volume: base.volume
                        + all
                            .range(bar_start(self.loaded_at, Timeframe::OneMinute) + 1..)
                            .map(|(_, minute)| minute.volume)
                            .sum::<Decimal>(),
                    vwap: None,
                    ..OHLCV::default()
                },
                None => OHLCV {
                    time: bar_start(bucket, tf) + self.stamp,
                    ..day
                },
            },
        )
    }
}

/// `bar` with `minute` folded on after it.
fn merged(mut bar: OHLCV, minute: &OHLCV) -> OHLCV {
    bar.high = bar.high.max(minute.high);
    bar.low = bar.low.min(minute.low);
    bar.close = minute.close;
    bar.volume += minute.volume;
    bar
}

/// The start of `symbol`'s `tf` bar `time` falls in, an intraday one counted
/// from the open of `session` ([`hub::bar_start`]); a series has no session.
pub(crate) fn chart_bar_start(
    item: &Subject,
    session: EquitySession,
    time: i64,
    tf: Timeframe,
) -> i64 {
    match item.class() {
        Some(class) => hub::bar_start(&item.key(), class, session, time, tf),
        None => bar_start(time, tf),
    }
}

/// Whether `item`'s `tf` bar stamped `bar_time` shows forming at `now`
/// ([`hub::shown_forming`]); a series has no session, so none of its bars forms.
pub(crate) fn forming(
    item: &Subject,
    tf: Timeframe,
    session: EquitySession,
    bar_time: i64,
    now: i64,
) -> bool {
    item.class()
        .is_some_and(|class| hub::shown_forming(&item.key(), class, tf, session, bar_time, now))
}

/// [`hub::session_end`] of `item`'s daily bar stamped `time`; a series'
/// bars have no session, so it is past.
fn session_end(item: &Subject, time: i64) -> i64 {
    item.class()
        .map_or(i64::MIN, |class| hub::session_end(&item.key(), class, time))
}

/// The bucket a minute folds into: its bar start intraday; above, the UTC
/// midnight of its class's trade date, `None` outside the trade session (a
/// vendor's daily OHLC is that session's only). [`Fold::bar`] adds the
/// series' stamp.
fn bucket(tf: Timeframe, time: i64, item: &Subject, session: EquitySession) -> Option<i64> {
    if tf.is_intraday() {
        return Some(chart_bar_start(item, session, time, tf));
    }
    hub::trade_session(&item.key(), item.class()?, time)
        .filter(|session| (session.open..session.close).contains(&time))
        .map(|session| session.date)
}

/// `symbol`'s 1m `events` at `now` as display bars, each with whether it is
/// final. Intraday, a minute outside the fold's session is dropped, and one
/// above 1m not [`hub::counted`].
///
/// An intraday bar is final when a closed minute ends its bucket or the
/// session that cuts it short, or once a later bucket began; a daily one
/// only past its [`hub::session_end`], where a late or filled minute re-folds
/// a day the minutes built, never a vendor's day ([`Fold::rebase`]); a weekly
/// or monthly bar only once a later period began, the next period's first bar
/// closing it in the engine. A
/// closed minute of an older bucket, late or a fill's, re-folds that bucket;
/// a forming one there is no news, nor intraday any before the history's last
/// bar.
fn step(
    tf: Timeframe,
    fold: &mut Fold,
    events: Vec<FeedEvent>,
    item: &Subject,
    now: i64,
) -> Vec<(OHLCV, bool)> {
    let mut out = Vec::new();
    for event in events {
        let (minute, closed) = match event {
            FeedEvent::Closed { bar, .. } => (bar, true),
            FeedEvent::Forming(bar) => (bar, false),
            FeedEvent::Lapsed(_) | FeedEvent::Refused(_) | FeedEvent::PlanRefused(_) => continue,
        };
        if tf.is_intraday() && !in_session(item, fold.session, &minute) {
            continue;
        }
        if tf == hub::base(tf) {
            out.push((minute, closed));
            continue;
        }
        if tf.is_intraday()
            && item
                .class()
                .is_some_and(|class| !hub::counted(&item.key(), class, fold.session, minute.time))
        {
            continue;
        }
        let Some(at) = bucket(tf, minute.time, item, fold.session) else {
            continue;
        };
        // A delayed feed's minutes reach back past the history's last bar
        // into buckets it holds whole; refolded they would count only the
        // minutes seen (the live side moves only the newest bar).
        if fold.held.is_some_and(|(held, _)| at < held) && fold.whole.contains(&at) {
            continue;
        }
        // Past its session a day's bar is final: a fill re-folds one the
        // minutes built, never a vendor's day.
        let past = tf == Timeframe::Daily && now >= session_end(item, at);
        if past && (!closed || !fold.buckets.contains_key(&at) || fold.given.contains(&at)) {
            continue;
        }
        let newest = fold.buckets.last_key_value().map(|(&newest, _)| newest);
        if newest.is_some_and(|newest| at < newest) && !closed {
            continue;
        }
        // Above daily a bucket is a day: a fill into the forming period's is not final.
        let period = |at: i64| {
            if tf.is_intraday() || tf == Timeframe::Daily {
                at
            } else {
                bar_start(at, tf)
            }
        };
        let older = newest.is_some_and(|newest| period(at) < period(newest));
        let ends = tf.is_intraday() && {
            let close = item
                .class()
                .and_then(|class| hub::chart_session(&item.key(), class, fold.session, minute.time))
                .map_or(i64::MAX, |(_, close)| close);
            minute.time + hub::base(tf).seconds() >= (at + tf.seconds()).min(close)
        };
        fold.buckets
            .entry(at)
            .or_default()
            .insert(minute.time, minute);
        out.extend(
            fold.bar(tf, at, &fold.buckets[&at])
                .map(|bar| (bar, older || past || closed && ends)),
        );
    }
    if let Some(&(bar, _)) = out.iter().rev().find(|(_, closed)| *closed)
        && fold.last.is_none_or(|last| last.time <= bar.time)
    {
        fold.last = Some(bar);
    }
    out
}

/// How long, in wall-clock seconds, a subscription no one holds is kept, its
/// history and series with it, so coming back to the key asks the hub nothing;
/// never one holding a capped provider's slot ([`Sub::capped`]).
const LINGER_S: i64 = 60;

/// The most subscriptions no one holds kept at once; the longest idle goes first.
const IDLE_MAX: usize = 8;

#[cfg(test)]
thread_local! {
    /// How many calendar reads this thread made through [`session_at`].
    pub(crate) static SESSION_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// [`hub::chart_session`], counted under test.
pub(crate) fn session_at(item: &Subject, session: EquitySession, at: i64) -> Option<(i64, i64)> {
    #[cfg(test)]
    SESSION_READS.with(|reads| reads.set(reads.get() + 1));
    hub::chart_session(&item.key(), item.class()?, session, at)
}

/// What a pane's live side has: an upstream and how late its bars arrive,
/// or none because the hub refused the named provider's bars as delayed, or
/// none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Feed {
    Held(ProviderId, Option<i64>),
    /// Held, while the provider re-dials.
    Dialing(ProviderId),
    Delayed(ProviderId),
    None,
}

/// Seconds a held feed may deliver nothing, past its lag, before its pane
/// reads `Stale`: position marks' bound, so a pane and its mark agree.
const SILENT_S: i64 = 300;

/// While `symbol` trades ([`hub::trade_live`]), or overnight on a `24h`
/// equity pane whose upstream's provider streams the night
/// ([`hub::products::overnight_live`]), `Live` on a held upstream, `Delayed`
/// on one [`hub::DELAYED_S`] or more late or a refused delayed one,
/// `Disconnected` on a re-dialing one; `Historical` otherwise. A held upstream
/// that delivered nothing for `quiet` seconds, [`SILENT_S`] past its lag, is
/// `Stale` whatever it is called.
fn liveness(
    item: &Subject,
    session: EquitySession,
    feed: Feed,
    (now, quiet): (i64, i64),
) -> LivenessState {
    let trades = item
        .class()
        .is_some_and(|class| hub::trade_live(&item.key(), class, now));
    let night = |provider| {
        session == EquitySession::H24
            && item.class() == Some(InstrumentClass::Equity)
            && hub::products::overnight_live(provider)
            && hub::overnight(now)
    };
    let open = match feed {
        Feed::Held(provider, _) | Feed::Dialing(provider) => trades || night(provider),
        _ => trades,
    };
    match feed {
        _ if !open => LivenessState::Historical,
        Feed::Held(_, late) if quiet > late.unwrap_or(0) + SILENT_S => LivenessState::Stale,
        Feed::Held(_, Some(late)) if late >= hub::DELAYED_S => LivenessState::Delayed,
        Feed::Held(..) => LivenessState::Live,
        Feed::Dialing(_) => LivenessState::Disconnected,
        Feed::Delayed(_) => LivenessState::Delayed,
        Feed::None => LivenessState::Historical,
    }
}

/// How many seconds late a `Delayed` pane's bars arrive; `None` otherwise.
fn lag(feed: Feed, state: LivenessState, item: &Subject, plane: &dyn HistoryPlane) -> Option<i64> {
    match feed {
        _ if state != LivenessState::Delayed => None,
        Feed::Held(_, late) => late,
        Feed::Delayed(provider) => hub::delay_s(
            provider,
            item.class()?,
            Some(DataProduct::Bars),
            &plane.grants(),
        ),
        _ => None,
    }
}

/// The feed of a pane no provider opened live bars for: `Delayed` of the first
/// linked provider whose plan streams `class` late, else none.
fn refused_feed(plane: &dyn HistoryPlane, class: InstrumentClass) -> Feed {
    let grants = plane.grants();
    plane
        .linked()
        .into_iter()
        .find(|p| matches!(grants.access(*p, class, None), Some(Access::Delayed { .. })))
        .map_or(Feed::None, Feed::Delayed)
}

/// What a subscription asks of its series' task.
enum Ask {
    /// The history back to this instant, exactly, in chunks all read at once
    /// ([`Series::reach`]).
    Reach(i64),
    /// A scroll-back: [`DataCommand::LoadDeepHistory`]'s `at`, `count` and `seen`.
    Scroll(Option<i64>, usize, Option<i64>),
}

/// What a subscription's tasks hand the loop, under its key and the seat of
/// the load they serve.
struct Loaded {
    key: SubscriptionKey,
    seat: u64,
    got: Got,
}

enum Got {
    /// A series event, with the providers of its history and of its stream.
    Event(SeriesEvent, (Option<ProviderId>, Option<ProviderId>)),
    /// Its stream's provider, whether it re-dials and how late its bars
    /// arrive; `None` with none open.
    Feed(Option<(ProviderId, bool, Option<i64>)>),
    /// An older chunk and the provider that answered it: a scroll-back's, or
    /// a reach's; with the history's segments after it. `more` while chunks
    /// of the scroll-back follow, `exhausted` its last when none held bars.
    Older {
        bars: Result<(Vec<OHLCV>, Option<ProviderId>), ReadError>,
        scroll: bool,
        more: bool,
        exhausted: bool,
        segments: Vec<Segment>,
    },
    /// Its series' previous close ([`PrevRead`]).
    PrevClose(Option<Decimal>),
}

/// A scroll-back's last answer, empty and not the history's end, to
/// `request_id` on `key`: an ask that will get no other, for its asker to
/// look again.
fn scroll_ended(key: &SubscriptionKey, request_id: u64) -> DataMessage {
    DataMessage::DeepHistory {
        bars: Vec::new(),
        exhausted: false,
        refused: None,
        scroll: true,
        more: false,
        source: BarSource::Store,
        request_id,
        key: key.clone(),
    }
}

/// The start of the `bars` bars of `item`'s session calendar before `at`.
fn bars_back(item: &Subject, tf: Timeframe, session: EquitySession, bars: usize, at: i64) -> i64 {
    item.class().map_or_else(
        || at - bars as i64 * tf.seconds(),
        |class| hub::tail_start(&item.key(), class, tf, session, bars, at),
    )
}

/// Where an intraday first paint of `item` reads from at `now`: its newest
/// `paint.visible` bars off its session calendar, [`WARM_BARS`] past them and
/// the `paint.warm` sessions ending at the first of those
/// ([`sessions_open`]), [`FIRST_PAINT_MAX`] bars at most.
fn first_paint_from(
    item: &Subject,
    tf: Timeframe,
    session: EquitySession,
    paint: Paint,
    now: i64,
) -> i64 {
    let bars = (paint.shown() + WARM_BARS).min(FIRST_PAINT_MAX);
    let back = |bars| bars_back(item, tf, session, bars, now);
    let first = back(bars);
    if paint.warm == 0 || item.class().is_none() {
        return first;
    }
    let warmed = sessions_open(item, paint.warm, first).map_or(first, |open| open.min(first));
    warmed.max(back(FIRST_PAINT_MAX))
}

/// Where an intraday load's reach ends: [`HELD_VIEWPORTS`] of `paint`'s bars
/// behind its first paint.
fn reach_from(
    item: &Subject,
    tf: Timeframe,
    session: EquitySession,
    paint: Paint,
    now: i64,
) -> i64 {
    let first = first_paint_from(item, tf, session, paint, now);
    bars_back(item, tf, session, HELD_VIEWPORTS * paint.shown(), first)
}

/// Where a scroll-back of `count` session bars past `edge` reads from; a daily
/// or coarser one reads as far as a first load does at least.
fn scroll_from(key: &SubscriptionKey, count: usize, edge: i64) -> i64 {
    let tf = key.timeframe;
    if tf.is_intraday() {
        return bars_back(&key.symbol, tf, key.session, count, edge);
    }
    let span = i64::try_from(count)
        .unwrap_or(i64::MAX)
        .saturating_mul(tf.seconds());
    let from = edge - span.max(DAILY_HISTORY_DAYS * 86_400);
    chart_bar_start(&key.symbol, key.session, from, tf)
}

/// `key`'s series, off the loop: opened on the hub seated now, its first read
/// named where the class streams ([`first_named`]), intraday from
/// [`first_paint_from`] covering `paint` so neither the first paint nor
/// the live seam waits on the reach. Each event goes to the loop, then the
/// feed where it changed, read once a second too; `asks` are answered between
/// events.
async fn run(
    key: SubscriptionKey,
    (seat, paint): (u64, Paint),
    (plane, hubs): (Arc<dyn HistoryPlane>, Hubs),
    mut asks: tokio::sync::mpsc::UnboundedReceiver<Ask>,
    loaded: tokio::sync::mpsc::UnboundedSender<Loaded>,
) {
    let send = |got| {
        loaded
            .send(Loaded {
                key: key.clone(),
                seat,
                got,
            })
            .is_ok()
    };
    let Some(hub) = hubs() else {
        let refused = hub::source::not_served(DataProduct::Bars, key.symbol.class(), Vec::new());
        send(Got::Event(SeriesEvent::Refused(refused), (None, None)));
        return;
    };
    let named = {
        let (state_dir, item, plane) =
            (taji_persist::state_dir(), key.symbol.clone(), plane.clone());
        tokio::task::spawn_blocking(move || first_named(&state_dir, &*plane, &item))
            .await
            .ok()
            .flatten()
    };
    let tf = key.timeframe;
    let now = now_secs();
    let from = if tf.is_intraday() {
        first_paint_from(&key.symbol, tf, key.session, paint, now)
    } else {
        // A read from inside a bar serves none of it, nor does the one back from there.
        let from = now - DAILY_HISTORY_DAYS * 86_400;
        chart_bar_start(&key.symbol, key.session, from, tf)
    };
    let ask = SeriesAsk {
        symbol: key.symbol.clone(),
        timeframe: tf,
        adjustment: key.adjustment,
        session: key.session,
        from,
    };
    // The streamer ranks first among the providers the history is composed
    // of (`hub::compose`).
    let policy = Policy {
        provider: key.provider,
        prefer: named,
        ..Policy::default()
    };
    let mut series = hub.series(&ask, &policy);
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // The first bar held, which a scroll-back counts back from.
    let mut first: Option<i64> = None;
    let earliest = |first: Option<i64>, bars: &[OHLCV]| {
        (bars.first().map(|bar| bar.time).into_iter())
            .chain(first)
            .min()
    };
    let mut waved: Option<i64> = None;
    let mut said = None;
    let mut prev = PrevRead::default();
    loop {
        let other = async {
            tokio::select! {
                ask = asks.recv() => Some(ask),
                _ = tick.tick() => None,
            }
        };
        let got = match series.recv_or(other).await {
            Ok(event) => {
                if let SeriesEvent::History { bars, .. } = &event {
                    first = earliest(first, bars);
                }
                let stream = series.feed().map(hub::Feed::provider);
                let event = Got::Event(event, (series.provider(), stream));
                if !prev.send(&*plane, &key, event, &send).await {
                    return;
                }
                None
            }
            Err(Some(Some(ask))) => {
                // The bars a scroll-back's newer chunks held.
                let mut held = 0;
                let mut stale = false;
                // A chunk with more behind it, to the loop as it lands.
                let sent = |bars: Vec<OHLCV>,
                            provider,
                            segments: &[Segment],
                            scroll,
                            held: &mut usize,
                            first: &mut Option<i64>| {
                    if bars.is_empty() {
                        return;
                    }
                    *held += bars.len();
                    *first = earliest(*first, &bars);
                    send(Got::Older {
                        bars: Ok((bars, provider)),
                        scroll,
                        more: true,
                        exhausted: false,
                        segments: segments.to_vec(),
                    });
                };
                let (scroll, bars) = match ask {
                    Ask::Reach(from) => {
                        let newer = |bars, provider, segments: &[Segment]| {
                            sent(bars, provider, segments, false, &mut held, &mut first);
                        };
                        (false, series.reach(from, newer).await)
                    }
                    Ask::Scroll(at, count, seen) => {
                        let bars = match first {
                            // A reach queued ahead landed since the chart asked: it looks
                            // again on those bars. Once per `seen`, so an engine that
                            // never holds them cannot spin.
                            Some(oldest)
                                if seen.is_some_and(|seen| oldest < seen) && waved != seen =>
                            {
                                waved = seen;
                                stale = true;
                                Ok((Vec::new(), None))
                            }
                            Some(oldest) => {
                                let edge = oldest.min(series.start());
                                let edge = at.map_or(edge, |at| at.min(edge));
                                let from = scroll_from(&key, count, edge);
                                let newer = |bars, provider, segments: &[Segment]| {
                                    sent(bars, provider, segments, true, &mut held, &mut first);
                                };
                                match series.scroll(from, newer).await {
                                    // Empty past a long weekend is a holiday or a store
                                    // gap, not the start of the history.
                                    Ok((bars, _))
                                        if bars.is_empty() && held == 0 && tf.is_intraday() =>
                                    {
                                        let newer = |bars, provider, segments: &[Segment]| {
                                            sent(
                                                bars, provider, segments, true, &mut held,
                                                &mut first,
                                            );
                                        };
                                        let quiet = edge - QUIET_DAYS * 86_400;
                                        series.reach(quiet, newer).await
                                    }
                                    got => got,
                                }
                            }
                            None => Ok((Vec::new(), None)),
                        };
                        (true, bars)
                    }
                };
                if let Ok((bars, _)) = &bars {
                    first = earliest(first, bars);
                }
                let exhausted = scroll
                    && !stale
                    && held == 0
                    && matches!(&bars, Ok((bars, _)) if bars.is_empty());
                let segments = series.segments();
                Some(Got::Older {
                    bars,
                    scroll,
                    more: false,
                    exhausted,
                    segments,
                })
            }
            Err(Some(None)) => return,
            Err(None) => {
                series.at_session_end().await;
                series.at_overnight_edge().await;
                None
            }
        };
        if let Some(got) = got
            && !send(got)
        {
            return;
        }
        if first.is_some() {
            let feed = series
                .feed()
                .map(|feed| (feed.provider(), feed.dialing(), feed.delay_s()));
            if said != Some(feed) {
                said = Some(feed);
                if !send(Got::Feed(feed)) {
                    return;
                }
            }
        }
    }
}

/// The pipeline: one [`run`] per key, each event folded through [`step`]; a
/// 1 s tick reads liveness and ends a subscription no one held for
/// [`LINGER_S`], or beyond [`IDLE_MAX`] such. Each key loads on its own task,
/// so one pane's fetch never holds another's live tail.
fn spawn_clocked(
    plane: Arc<dyn HistoryPlane>,
    hubs: Hubs,
    wake: Option<Wake>,
    clock: Option<Clock>,
) -> PipelineHandle {
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<DataCommand>();
    let (msg_tx, msg_rx) = mpsc::channel();
    let sender = MessageSender::new(msg_tx, wake);
    let ready = sender.ready.clone();

    let thread_handle = std::thread::spawn(move || {
        // Dropped last: a panic ends the process, not just this thread.
        let _ends = crate::exit_trace::EndsOnPanic("taji", "the data pipeline");
        CLOCK.with(|held| *held.borrow_mut() = clock);
        // Bounded: a quit must not wait out a `spawn_blocking` vendor call.
        let runtime = crate::exit_trace::BoundedRuntime::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("invariant: a current-thread tokio runtime builds on a fresh thread"),
        );
        runtime.block_on(async move {
            let (loaded_tx, mut loaded_rx) = tokio::sync::mpsc::unbounded_channel::<Loaded>();
            let mut subs: std::collections::HashMap<SubscriptionKey, Sub> =
                std::collections::HashMap::new();
            let mut seats = 0u64;
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    cmd = cmd_rx.recv() => {
                        let Some(cmd) = cmd else { break };
                        match cmd {
                            DataCommand::Subscribe { key, request_id, from, paint, hold, sink, fresh } => {
                                let listener = Listener { request_id, hold, sink };
                                let from = from.map(|t| chart_bar_start(&key.symbol, key.session, t, key.timeframe));
                                match subs.get_mut(&key) {
                                    // A refused load is asked again, as a relink asks.
                                    Some(sub) if !fresh && !matches!(sub.history, Some(Err(_))) => {
                                        sub.idle = None;
                                        sub.greet(&sender, &listener);
                                        sub.listeners.push(listener);
                                        if let Some(from) = from {
                                            let _ = sub.asks.send(Ask::Reach(from));
                                        }
                                    }
                                    _ => reload(&mut subs, &mut seats, (key, Some(listener)), (from, paint), (&plane, &hubs, &loaded_tx, &sender)),
                                }
                            }
                            DataCommand::LoadDeepHistory { key, request_id, at, count, seen } => {
                                match subs.get_mut(&key) {
                                    Some(sub) if sub.asks.send(Ask::Scroll(at, count, seen)).is_ok() => sub.scrolls += 1,
                                    _ => {
                                        let _ = sender.send(scroll_ended(&key, request_id));
                                    }
                                }
                            }
                            DataCommand::Shutdown => break,
                        }
                    }
                    Some(Loaded { key, seat, got }) = loaded_rx.recv() => {
                        // A message off an older load of the key, or one that ended.
                        let Some(sub) = subs.get_mut(&key).filter(|sub| sub.seat == seat) else {
                            continue;
                        };
                        match got {
                            Got::Event(event, providers) => sub.heard(&sender, event, providers, (&plane, &loaded_tx)),
                            Got::Feed(feed) => {
                                if !matches!(sub.history, Some(Ok(_))) {
                                    continue;
                                }
                                sub.feed = Some(match feed {
                                    Some((provider, true, _)) => Feed::Dialing(provider),
                                    Some((provider, false, late)) => Feed::Held(provider, late),
                                    None => sub.key.symbol.class().map_or(Feed::None, |class| refused_feed(&*plane, class)),
                                });
                                sub.heard_at = now_secs();
                                sub.heed(&sender, &*plane, sub.heard_at);
                            }
                            Got::Older { bars, scroll, more, exhausted, segments } => {
                                let (older, source, refused) = match bars {
                                    Ok((bars, provider)) => (bars, provider.map_or(BarSource::Store, BarSource::Provider), None),
                                    Err(why) => (Vec::new(), BarSource::Store, Some(hub::reason(&why).to_string())),
                                };
                                if let Some(Ok((held, _))) = &mut sub.history {
                                    held.splice(0..0, older.iter().copied());
                                }
                                if scroll && !more {
                                    sub.scrolls = sub.scrolls.saturating_sub(1);
                                }
                                // A scroll-back's chunk is answered empty or refused
                                // too: the asking pane holds one in flight.
                                if scroll || !older.is_empty() {
                                    sub.send(&sender, |request_id| DataMessage::DeepHistory {
                                        bars: older.clone(),
                                        exhausted,
                                        refused: refused.clone(),
                                        scroll,
                                        more,
                                        source,
                                        request_id,
                                        key: sub.key.clone(),
                                    });
                                }
                                sub.send_segments(&sender, segments);
                            }
                            Got::PrevClose(close) => sub.prev_closed(&sender, close),
                        }
                    },
                    _ = tick.tick() => {
                        let now = now_secs();
                        for sub in subs.values_mut() {
                            sub.listeners.retain(|listener| listener.hold.strong_count() > 0);
                            if sub.listeners.is_empty() {
                                sub.idle.get_or_insert(now);
                            }
                        }
                        subs.retain(|_, sub| sub.idle.is_none_or(|at| now - at < LINGER_S && !sub.capped()));
                        let rolled: Vec<SubscriptionKey> =
                            subs.values().filter(|sub| sub.rolled(now)).map(|sub| sub.key.clone()).collect();
                        for key in rolled {
                            reload(&mut subs, &mut seats, (key, None), (None, Paint::default()), (&plane, &hubs, &loaded_tx, &sender));
                        }
                        let mut idle: Vec<(i64, SubscriptionKey)> =
                            subs.values().filter_map(|sub| Some((sub.idle?, sub.key.clone()))).collect();
                        idle.sort_unstable_by_key(|(at, _)| *at);
                        for (_, key) in idle.iter().take(idle.len().saturating_sub(IDLE_MAX)) {
                            subs.remove(key);
                        }
                        for sub in subs.values_mut() {
                            sub.heed(&sender, &*plane, now);
                        }
                    }
                }
            }
        });
    });

    PipelineHandle {
        subscriber: Subscriber {
            cmd_tx,
            next_request_id: Arc::new(AtomicU64::new(0)),
            recorded: None,
        },
        msg_rx,
        ready,
        thread_handle: Some(thread_handle),
    }
}

/// `key` loaded afresh for the listeners on it and `joining`, a held
/// subscription's ask for a scroll-back answered.
fn reload(
    subs: &mut std::collections::HashMap<SubscriptionKey, Sub>,
    seats: &mut u64,
    (key, joining): (SubscriptionKey, Option<Listener>),
    (from, paint): (Option<i64>, Paint),
    (plane, hubs, loaded, sender): (
        &Arc<dyn HistoryPlane>,
        &Hubs,
        &tokio::sync::mpsc::UnboundedSender<Loaded>,
        &MessageSender,
    ),
) {
    let held = subs.get_mut(&key);
    if let Some(sub) = held.as_deref().filter(|sub| sub.scrolls > 0) {
        sub.send(sender, |request_id| scroll_ended(&sub.key, request_id));
    }
    let mut listeners = held
        .map(|sub| std::mem::take(&mut sub.listeners))
        .unwrap_or_default();
    listeners.extend(joining);
    *seats += 1;
    let tf = key.timeframe;
    let reach = tf
        .is_intraday()
        .then(|| reach_from(&key.symbol, tf, key.session, paint, now_secs()));
    let reach = from.into_iter().chain(reach).min();
    let sources = (plane.clone(), hubs.clone());
    let sub = Sub::open(
        key.clone(),
        (*seats, paint),
        listeners,
        reach,
        sources,
        loaded.clone(),
    );
    subs.insert(key, sub);
}

/// A pipeline's wall clock in Unix seconds, a test's own over the system's.
type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

thread_local! {
    /// The pipeline thread's [`Clock`], `None` the system's.
    static CLOCK: std::cell::RefCell<Option<Clock>> = const { std::cell::RefCell::new(None) };
}

/// Wall clock in Unix seconds: the thread's [`Clock`], else the system's.
pub(crate) fn now_secs() -> i64 {
    if let Some(now) = CLOCK.with(|clock| clock.borrow().as_ref().map(|clock| clock())) {
        return now;
    }
    taji_types::clock::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Whether a pipeline error is only "no source serves it", which logs at
/// info: a fresh user's expected state, not a failure.
pub fn no_source(error: &ReadError) -> bool {
    matches!(error, ReadError::NotServed { .. })
}

/// The provider a first load names: the one the class streams on, so history
/// and live are one vendor's prints, unless the class's `link/prefer` list
/// names a source; a drawing alert's bars read names it too. An equity
/// streaming nowhere names its first history provider where that one streams
/// no equity at all: unnamed, the read is on split-spinoff, a basis a
/// split-only one never states.
pub fn first_named(
    state_dir: &std::path::Path,
    plane: &dyn HistoryPlane,
    item: &Subject,
) -> Option<ProviderId> {
    use hub::products::Span;
    use taji_brokerage::DataProduct;
    let class = item.class()?;
    if !hub::preferred(state_dir, class).is_empty() {
        return None;
    }
    let ask = taji_brokerage::Get::new(
        DataProduct::Bars,
        vec![item.clone()],
        taji_types::clock::now().as_second(),
    );
    let first = |span| {
        plane
            .source(&ask, span, class, &taji_brokerage::Policy::default())
            .ok()?
            .first()
            .copied()
    };
    if let Some(streams) = first(Span::Live) {
        return Some(streams);
    }
    let history = first(Span::History).filter(|_| class == InstrumentClass::Equity)?;
    (!hub::products::reads(history).contains(&(class, DataProduct::Bars, Span::Live)))
        .then_some(history)
}

// ── Liveness synthesis ─────────────────────────────────────────────────────

/// Best-effort session classification for a synthetic `LivenessUpdate`.
/// There is no brokerage to source a per-symbol `exchange_tz` from, so this
/// falls back to the same US-equities default (`America/New_York`)
/// the cold-boot path uses (`kernel.rs`).
fn detached_session_now() -> taji_types::Session {
    let now_utc_secs = taji_types::clock::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let ny = jiff::tz::TimeZone::get("America/New_York").expect("tzdb has America/New_York");
    taji_types::classify_session(now_utc_secs, &ny)
}

/// Builds a synthetic `LivenessUpdate`, which is every `LivenessUpdate` this
/// pipeline sends: whenever its series' feed or the tick moves [`liveness`],
/// and `Disconnected` after a refused load.
/// `last_event_wall_secs: -1` is the never-yet-seen sentinel — there
/// genuinely is no authoritative event to report an age for, so -1 is the honest
/// value, not a fabricated one.
fn synthetic_liveness_update(
    state: LivenessState,
    delay_s: Option<i64>,
    request_id: u64,
    key: &SubscriptionKey,
) -> DataMessage {
    DataMessage::LivenessUpdate {
        state,
        delay_s,
        last_event_wall_secs: -1,
        session: detached_session_now(),
        request_id,
        key: key.clone(),
    }
}

/// Coverage for the fold, and for the pipeline over a hub series.
#[cfg(test)]
pub(crate) mod static_pipeline_tests {
    use super::*;
    use std::fs;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicI64;
    use std::time::Duration;
    use taji_brokerage::traits::HistoricalData;
    use taji_brokerage::{BrokerageError, Get, StreamStatus};
    use taji_trading::hub::fake::FakeStream;
    use taji_types::testing::{HANG, until};
    use tempfile::TempDir;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    #[test]
    fn a_charts_default_session_is_the_last_chosen_else_regular_or_extended() {
        let tf = Timeframe::FiveMinute;
        let (equity, future) = (InstrumentClass::Equity, InstrumentClass::Future);
        assert_eq!(session_default(equity, tf, None), EquitySession::Regular);
        assert_eq!(session_default(future, tf, None), EquitySession::Extended);
        assert_eq!(
            session_default(equity, tf, Some(EquitySession::H24)),
            EquitySession::H24
        );
        assert_eq!(
            session_default(future, tf, Some(EquitySession::Regular)),
            EquitySession::Regular
        );
        // A future takes no 24h: an equity's choice cannot leak in as one.
        assert_eq!(
            session_default(future, tf, Some(EquitySession::H24)),
            EquitySession::Extended
        );
        assert_eq!(
            chart_default_session(&crate::it("equity:AAPL"), Timeframe::Daily, None),
            EquitySession::Regular
        );
        // The last choice is a new chart's, never a key's: a fresh key is the class's fixed default.
        let state = tempfile::tempdir().unwrap();
        let settings = crate::wire::settings::Settings::load(state.path());
        settings.choose_session(
            InstrumentClass::Equity,
            EquitySession::H24,
            &crate::wire::ws::Stamper::booted(),
        );
        let aapl = crate::it("equity:AAPL");
        assert_eq!(
            chart_default_session(&aapl, tf, Some(&settings)),
            EquitySession::H24
        );
        assert_eq!(
            SubscriptionKey::new(aapl, tf).session,
            EquitySession::Regular
        );
    }

    /// A future whose calendar is one session (LE) names none, as an index: no RTH/ETH to pick.
    #[test]
    fn a_one_session_future_names_no_session() {
        let tf = Timeframe::FiveMinute;
        assert!(chart_named(&crate::it("future:ESZ26"), tf));
        assert!(!chart_named(&crate::it("future:LEZ26"), tf));
        assert!(!chart_named(&crate::it("index:$SPX"), tf));
    }

    /// A plane that reads nothing: `streams` the provider the class streams
    /// on, `history` its first history source where nothing streams.
    #[derive(Default)]
    struct Fake {
        streams: Option<ProviderId>,
        history: Option<ProviderId>,
        linked: Vec<ProviderId>,
        grants: hub::grants::Grants,
    }

    impl Fake {
        /// Over a class streaming on TradeStation.
        fn streaming() -> Arc<Self> {
            Arc::new(Self {
                streams: Some(taji_tradestation::provider()),
                ..Self::default()
            })
        }
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Fake {
        fn linked(&self) -> Vec<ProviderId> {
            self.linked.clone()
        }

        fn grants(&self) -> hub::grants::Grants {
            self.grants.clone()
        }

        fn source(
            &self,
            ask: &Get,
            span: hub::products::Span,
            class: InstrumentClass,
            _policy: &Policy,
        ) -> Result<Vec<ProviderId>, ReadError> {
            let history = span == hub::products::Span::History;
            self.streams
                .or(self.history.filter(|_| history))
                .map(|p| vec![p])
                .ok_or_else(|| hub::source::not_served(ask.product, Some(class), Vec::new()))
        }
    }

    /// A `link/prefer` list names the class's provider itself, and a class
    /// streaming nowhere names none.
    #[test]
    fn a_pin_or_no_streamer_names_no_first_load_provider() {
        let _vendors = crate::wire::fixture::composed();
        let dir = TempDir::new().unwrap();
        let streaming = Fake::streaming();
        assert_eq!(
            first_named(dir.path(), &*streaming, &crate::it("equity:AAPL")),
            Some(taji_tradestation::provider())
        );
        assert_eq!(
            first_named(dir.path(), &Fake::default(), &crate::it("equity:AAPL")),
            None
        );
        fs::write(
            dir.path().join(hub::PREFER_FILE),
            r#"{"data": {"equity": ["alpaca"]}}"#,
        )
        .unwrap();
        assert_eq!(
            hub::preferred(dir.path(), InstrumentClass::Equity),
            vec![taji_alpaca::provider()]
        );
        assert_eq!(
            first_named(dir.path(), &*streaming, &crate::it("equity:AAPL")),
            None
        );
    }

    /// Where no equity streams, a history provider that streams no equity
    /// is named, so its own basis is read; one that does stream, and any
    /// other class, stays unnamed.
    #[test]
    fn a_streamless_equity_names_a_history_only_provider() {
        let _vendors = crate::wire::fixture::composed();
        let dir = TempDir::new().unwrap();
        let only = |history| Fake {
            history: Some(history),
            ..Fake::default()
        };
        let yahoo = only(taji_yahoo::provider());
        assert_eq!(
            first_named(dir.path(), &yahoo, &crate::it("equity:AAPL")),
            Some(taji_yahoo::provider())
        );
        assert_eq!(
            first_named(dir.path(), &yahoo, &crate::it("future:ESZ26")),
            None
        );
        assert_eq!(
            first_named(
                dir.path(),
                &only(taji_massive::provider()),
                &crate::it("equity:AAPL")
            ),
            None
        );
    }

    /// A plane whose provider pick waits inside a vendor call until `release`.
    #[derive(Default)]
    struct Blocked {
        entered: AtomicBool,
        release: AtomicBool,
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Blocked {
        fn linked(&self) -> Vec<ProviderId> {
            Vec::new()
        }

        fn grants(&self) -> hub::grants::Grants {
            hub::grants::Grants::default()
        }

        fn source(
            &self,
            ask: &Get,
            _span: hub::products::Span,
            class: InstrumentClass,
            _policy: &Policy,
        ) -> Result<Vec<ProviderId>, ReadError> {
            self.entered.store(true, Ordering::SeqCst);
            until("released", || self.release.load(Ordering::SeqCst));
            Err(hub::source::not_served(
                ask.product,
                Some(class),
                Vec::new(),
            ))
        }
    }

    /// A quit does not wait out a vendor call: the pipeline's runtime drop
    /// waits on its `spawn_blocking` work for a bounded time only.
    #[test]
    fn a_quit_does_not_wait_out_a_vendor_call() {
        let vendors = crate::wire::fixture::composed();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let hub = hub::Hub::sourced(
            vec![(taji_alpaca::provider(), FakeStream::new() as _)],
            vendors.vendors().seat().0,
            tokio::runtime::Handle::current(),
            hub::store::Store::temp(),
        );
        let plane = Arc::new(Blocked::default());
        let pipeline = spawn_clocked(
            plane.clone(),
            Arc::new(move || Some(hub.clone())),
            None,
            None,
        );
        let _held = pipeline.subscribe(&crate::it("equity:AAPL"), Timeframe::OneMinute);
        until("provider pick", || plane.entered.load(Ordering::SeqCst));
        let (done, dropped) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop(pipeline);
            let _ = done.send(());
        });
        let answered = dropped.recv_timeout(HANG);
        plane.release.store(true, Ordering::SeqCst);
        assert!(answered.is_ok(), "the drop waited on the vendor call");
    }

    pub(crate) fn minute(time: i64, close: f64, volume: f64) -> OHLCV {
        OHLCV {
            time,
            open: d(close),
            high: d(close),
            low: d(close),
            close: d(close),
            volume: d(volume),
            vwap: None,
            ..OHLCV::default()
        }
    }

    /// A clock an intraday fold never reads.
    const ANY: i64 = 0;

    /// [`step`] at `now` without the finality flags.
    fn fold_step(
        tf: Timeframe,
        fold: &mut Fold,
        events: Vec<FeedEvent>,
        symbol: &str,
        now: i64,
    ) -> Vec<OHLCV> {
        let out = step(tf, fold, events, &crate::it(symbol), now);
        out.into_iter().map(|(bar, _)| bar).collect()
    }

    /// 09:30 ET on Thursday 2026-09-24.
    const RTH_OPEN: i64 = 1_790_256_600;

    fn closed(times: &[i64]) -> Vec<FeedEvent> {
        times
            .iter()
            .map(|&t| FeedEvent::closed(minute(t, 1.0, 1.0)))
            .collect()
    }

    fn on(session: EquitySession) -> Fold {
        Fold::new(session)
    }

    /// A `regular` 1m stream draws no pre-market minute; an `extended` one
    /// does.
    #[test]
    fn a_regular_1m_stream_draws_no_extended_minute() {
        let now = RTH_OPEN - 90 * 60; // 08:00 ET
        let drawn = |session| {
            fold_step(
                Timeframe::OneMinute,
                &mut on(session),
                closed(&[now]),
                "equity:AAPL",
                ANY,
            )
            .len()
        };
        assert_eq!(drawn(EquitySession::Regular), 0);
        assert_eq!(drawn(EquitySession::Extended), 1);
    }
    /// A session's last intraday bucket, cut short by the close (a regular
    /// 1h 15:30, a half day's 12:30), goes final on its last minute.
    #[test]
    fn a_sessions_last_short_bucket_closes_at_the_close() {
        let last_minute_final = |at: i64, minutes: i64| {
            let times: Vec<i64> = (0..minutes).map(|m| at + m * 60).collect();
            let out = step(
                Timeframe::OneHour,
                &mut on(EquitySession::Regular),
                closed(&times),
                &crate::it("equity:AAPL"),
                ANY,
            );
            out.last().map(|(bar, fin)| (bar.time, *fin))
        };
        let close_bucket = RTH_OPEN + 6 * 3600; // 15:30 ET
        assert_eq!(
            last_minute_final(close_bucket, 30),
            Some((close_bucket, true))
        );
        let half_day = 1_795_800_600; // Fri 2026-11-27 12:30 ET, a 13:00 close
        assert_eq!(last_minute_final(half_day, 30), Some((half_day, true)));
        assert_eq!(
            last_minute_final(RTH_OPEN, 30),
            Some((RTH_OPEN, false)),
            "a bucket the session runs past is not final at its half"
        );
    }

    /// A future's `regular` 30m chart folds a 10:05 minute into its 10:00
    /// bar and forms no bar off a 20:30 one; `extended` folds 20:30 into its
    /// 20:30 bar (Thursday 2026-09-24, ET).
    #[test]
    fn a_futures_rth_chart_folds_rth_minutes_alone() {
        let thirty = Timeframe::ThirtyMinute;
        let (ten, evening) = (RTH_OPEN + 35 * 60, RTH_OPEN + 11 * 3_600);
        let folded = |session, at| {
            fold_step(thirty, &mut on(session), closed(&[at]), "future:ESZ26", ANY)
                .iter()
                .map(|bar| bar.time)
                .collect::<Vec<_>>()
        };
        assert_eq!(folded(EquitySession::Regular, ten), [RTH_OPEN + 30 * 60]);
        assert_eq!(folded(EquitySession::Regular, evening), Vec::<i64>::new());
        assert_eq!(folded(EquitySession::Extended, evening), [evening]);
    }

    /// A `pre` stream's last 1h bucket (09:00..09:29) closes at the regular
    /// open, its session's close; a `post` stream's 7m buckets count from
    /// 16:00, its open, not on the extended session's 04:00 grid.
    #[test]
    fn a_pre_streams_last_bucket_closes_at_the_regular_open() {
        let close = RTH_OPEN + 390 * 60;
        let seven = Timeframe::Multi {
            count: 7,
            unit: taji_types::BaseUnit::Minute,
        };
        let out = step(
            seven,
            &mut on(EquitySession::Post),
            closed(&[close + 5 * 60]),
            &crate::it("equity:AAPL"),
            ANY,
        );
        assert_eq!(out.first().map(|(bar, _)| bar.time), Some(close), "post");
        let nine = RTH_OPEN - 30 * 60;
        let times: Vec<i64> = (0..30).map(|m| nine + m * 60).collect();
        let out = step(
            Timeframe::OneHour,
            &mut on(EquitySession::Pre),
            closed(&times),
            &crate::it("equity:AAPL"),
            ANY,
        );
        assert_eq!(
            out.last().map(|(bar, fin)| (bar.time, *fin)),
            Some((nine, true)),
            "pre"
        );
    }

    /// An option's 16:05 ET print and an index's 16:12 one fold into no bar,
    /// 1m included: each is cut to its regular session (an index's to 16:10),
    /// as the hub cuts its tape. An index's 16:05 print is its 15:30 2h bar's.
    #[test]
    fn an_after_close_print_folds_into_no_option_bar() {
        let two_hours = Timeframe::Multi {
            count: 2,
            unit: taji_types::BaseUnit::Hour,
        };
        let jan2_1605 = 1_704_229_500; // 2024-01-02 16:05 EST
        let fold = |tf, symbol, at| {
            step(
                tf,
                &mut on(EquitySession::Regular),
                closed(&[at]),
                &crate::it(symbol),
                ANY,
            )
        };
        for (symbol, at) in [
            ("option:AAPL240119C00190000", jan2_1605),
            ("index:$SPX", jan2_1605 + 7 * 60),
        ] {
            for tf in [Timeframe::OneMinute, two_hours] {
                let out = fold(tf, symbol, at);
                assert!(out.is_empty(), "{symbol} {tf:?}: {out:?}");
            }
        }
        let out = fold(two_hours, "index:$SPX", jan2_1605);
        assert_eq!(
            out.first().map(|(bar, _)| bar.time),
            Some(jan2_1605 - 35 * 60)
        );
    }

    /// A `regular` 1h stream buckets from 09:30, as its history does; an
    /// `extended` one from 04:00 (09:00, 10:00).
    #[test]
    fn an_hour_bucket_counts_from_its_sessions_open() {
        let at = RTH_OPEN + 35 * 60; // 10:05 ET
        let bucket = |session| {
            fold_step(
                Timeframe::OneHour,
                &mut on(session),
                closed(&[at]),
                "equity:AAPL",
                ANY,
            )[0]
            .time
        };
        assert_eq!(bucket(EquitySession::Regular), RTH_OPEN);
        assert_eq!(bucket(EquitySession::Extended), RTH_OPEN + 30 * 60);
        let pre = RTH_OPEN - 25 * 60; // 09:05 ET
        assert!(
            fold_step(
                Timeframe::OneHour,
                &mut on(EquitySession::Regular),
                closed(&[pre]),
                "equity:AAPL",
                ANY
            )
            .is_empty(),
            "a pre-market minute is no regular bar"
        );
        assert_eq!(
            fold_step(
                Timeframe::OneHour,
                &mut on(EquitySession::Extended),
                closed(&[pre]),
                "equity:AAPL",
                ANY
            )[0]
            .time,
            RTH_OPEN - 30 * 60
        );
    }

    /// A folded intraday bar is final only once a closed minute ends its
    /// bucket; a daily one never, its last minute closing at the session's end.
    #[test]
    fn a_folded_bar_closes_with_its_last_minute() {
        let t0 = 1_790_279_700; // 15:55 ET, a 5m bucket start
        let flags = |tf, events: Vec<FeedEvent>| {
            step(
                tf,
                &mut on(EquitySession::Regular),
                events,
                &crate::it("equity:AAPL"),
                t0 + 240,
            )
            .into_iter()
            .map(|(_, closed)| closed)
            .collect::<Vec<_>>()
        };
        assert_eq!(
            flags(
                Timeframe::FiveMinute,
                vec![
                    FeedEvent::closed(minute(t0 + 180, 1.0, 1.0)),
                    FeedEvent::Forming(minute(t0 + 240, 1.0, 1.0)),
                    FeedEvent::closed(minute(t0 + 240, 1.0, 1.0)),
                ],
            ),
            [false, false, true]
        );
        assert_eq!(
            flags(
                Timeframe::Daily,
                vec![
                    FeedEvent::closed(minute(t0 + 180, 1.0, 1.0)),
                    FeedEvent::closed(minute(t0 + 240, 1.0, 1.0)),
                ],
            ),
            [false, false],
            "the vendor's day, not 15:59's close, is the final bar"
        );
    }

    #[test]
    fn one_minute_forwards_closed_and_forming() {
        let (closed, forming) = (
            minute(1_790_279_700, 1.0, 10.0),
            minute(1_790_279_760, 2.0, 5.0),
        );
        let out = step(
            Timeframe::OneMinute,
            &mut on(EquitySession::Regular),
            vec![FeedEvent::closed(closed), FeedEvent::Forming(forming)],
            &crate::it("equity:AAPL"),
            ANY,
        );
        assert_eq!(out, vec![(closed, true), (forming, false)]);
    }

    /// A 5 s chart folds the 1 s wire's closes: its bar closes on its fifth
    /// second, not its first; a 1 s chart forwards each second as it is.
    #[test]
    fn a_seconds_chart_closes_its_bar_on_its_last_second() {
        let t0 = 1_790_279_700; // 15:55 ET
        let five = Timeframe::from_word("5s").expect("a seconds word");
        let seconds: Vec<FeedEvent> = (0..6)
            .map(|s| FeedEvent::closed(minute(t0 + s, 1.0, 1.0)))
            .collect();
        let out = step(
            five,
            &mut on(EquitySession::Regular),
            seconds.clone(),
            &crate::it("equity:AAPL"),
            ANY,
        );
        let closed: Vec<(i64, bool)> = out.iter().map(|(bar, c)| (bar.time, *c)).collect();
        assert_eq!(
            closed,
            [
                (t0, false),
                (t0, false),
                (t0, false),
                (t0, false),
                (t0, true),
                (t0 + 5, false)
            ]
        );
        let one = Timeframe::from_word("1s").expect("a seconds word");
        let out = step(
            one,
            &mut on(EquitySession::Regular),
            seconds,
            &crate::it("equity:AAPL"),
            ANY,
        );
        assert!(out.iter().all(|(_, closed)| *closed), "{out:?}");
    }

    #[test]
    fn a_five_minute_fold_counts_a_republished_minute_once_and_resets_on_a_new_bucket() {
        let t0 = 1_790_279_700; // 15:55 ET, a 5m bucket start
        // Extended, a chart's own: the new bucket is 16:00's.
        let mut fold = on(EquitySession::Extended);
        let out = fold_step(
            Timeframe::FiveMinute,
            &mut fold,
            vec![
                FeedEvent::closed(minute(t0, 10.0, 100.0)),
                FeedEvent::Forming(minute(t0 + 60, 12.0, 50.0)),
                FeedEvent::closed(minute(t0 + 60, 11.0, 70.0)),
                FeedEvent::Forming(minute(t0 + 120, 9.0, 30.0)),
            ],
            "equity:AAPL",
            ANY,
        );
        let last = *out.last().expect("a fold per minute");
        assert_eq!(out.len(), 4);
        assert_eq!(
            (
                last.time,
                last.open,
                last.high,
                last.low,
                last.close,
                last.volume
            ),
            (t0, d(10.0), d(11.0), d(9.0), d(9.0), d(200.0)),
            "the republished minute's volume counts once"
        );

        let out = fold_step(
            Timeframe::FiveMinute,
            &mut fold,
            vec![FeedEvent::closed(minute(t0 + 300, 20.0, 5.0))],
            "equity:AAPL",
            ANY,
        );
        assert_eq!(
            out,
            vec![minute(t0 + 300, 20.0, 5.0)],
            "a new bucket starts over"
        );
        assert_eq!(fold.buckets[&(t0 + 300)].len(), 1);
    }

    /// A minute's close landing after the next bucket's first forming frame
    /// replaces that minute in its own bucket, which
    /// re-folds to the vendor's numbers and goes out final; the bucket
    /// forming goes on untouched.
    #[test]
    fn a_late_close_refolds_the_bucket_before_the_one_forming() {
        let t0 = 1_790_279_700; // 15:55 ET, a 5m bucket start
        let mut fold = on(EquitySession::Extended);
        let mut events: Vec<FeedEvent> = (0..4)
            .map(|m| FeedEvent::closed(minute(t0 + m * 60, 10.0, 10.0)))
            .collect();
        events.push(FeedEvent::Forming(minute(t0 + 240, 9.0, 5.0)));
        let _ = step(
            Timeframe::FiveMinute,
            &mut fold,
            events,
            &crate::it("equity:AAPL"),
            ANY,
        );
        let out = step(
            Timeframe::FiveMinute,
            &mut fold,
            vec![FeedEvent::Forming(minute(t0 + 300, 12.0, 3.0))],
            &crate::it("equity:AAPL"),
            ANY,
        );
        assert_eq!(out, vec![(minute(t0 + 300, 12.0, 3.0), false)]);
        let out = step(
            Timeframe::FiveMinute,
            &mut fold,
            vec![FeedEvent::closed(minute(t0 + 240, 8.0, 7.0))],
            &crate::it("equity:AAPL"),
            ANY,
        );
        assert_eq!(
            out,
            vec![(
                OHLCV {
                    time: t0,
                    open: d(10.0),
                    high: d(10.0),
                    low: d(8.0),
                    close: d(8.0),
                    volume: d(47.0),
                    vwap: None,
                    ..OHLCV::default()
                },
                true
            )],
            "15:55's bucket re-folded on 15:59's late close, final"
        );
        let out = step(
            Timeframe::FiveMinute,
            &mut fold,
            vec![FeedEvent::Forming(minute(t0 + 300, 13.0, 4.0))],
            &crate::it("equity:AAPL"),
            ANY,
        );
        assert_eq!(out, vec![(minute(t0 + 300, 13.0, 4.0), false)]);
        assert_eq!(fold.last.map(|bar| bar.time), Some(t0));
    }

    #[test]
    fn a_daily_fold_takes_regular_hours_only() {
        let at_1558 = 1_790_279_880; // 2026-09-24 15:58 ET
        let events = (0..5)
            .map(|i| FeedEvent::closed(minute(at_1558 + i * 60, 100.0 + i as f64, 10.0)))
            .collect();
        let out = fold_step(
            Timeframe::Daily,
            &mut on(EquitySession::Regular),
            events,
            "equity:AAPL",
            at_1558 + 60,
        );
        assert_eq!(
            out.len(),
            2,
            "15:58 and 15:59 emit; 16:00 on do not: {out:?}"
        );
        assert_eq!(out[1].close, d(101.0), "the close is 15:59's");
        assert_eq!(out[1].time, bar_start(at_1558, Timeframe::Daily));
    }

    /// A future's intraday chart with no pick is its Globex tape, `extended`;
    /// its daily chart has one session.
    #[test]
    fn a_futures_chart_with_no_pick_is_extended() {
        let es = crate::it("future:ESZ26");
        for key in [
            SubscriptionKey::new(es.clone(), Timeframe::FiveMinute),
            SubscriptionKey::for_pane(&es, Timeframe::OneMinute, None),
        ] {
            assert_eq!(key.session, EquitySession::Extended, "{key:?}");
        }
        assert_eq!(
            SubscriptionKey::new(es, Timeframe::Daily).session,
            EquitySession::Regular
        );
    }

    /// A future's day opens 18:00 ET the day before and dates by its 17:00
    /// close; crypto's is the UTC day, weekend included.
    #[test]
    fn a_daily_fold_takes_the_classs_own_session() {
        let tuesday = 1_789_430_400; // 2026-09-15 00:00Z
        let at_1759 = tuesday + 79_140; // 17:59 EDT
        let out = fold_step(
            Timeframe::Daily,
            &mut on(EquitySession::Regular),
            (0..3)
                .map(|i| FeedEvent::closed(minute(at_1759 + i * 60, 1.0 + i as f64, 1.0)))
                .collect(),
            "future:ESZ26",
            at_1759 + 180,
        );
        assert_eq!(out.len(), 2, "17:59 is the break; 18:00 and 18:01 emit");
        assert!(
            out.iter().all(|bar| bar.time == tuesday + 86_400),
            "Wednesday's"
        );
        assert_eq!(out[1].close, d(3.0));

        let sunday_0200 = tuesday + 5 * 86_400 + 7_200;
        let out = fold_step(
            Timeframe::Daily,
            &mut on(EquitySession::Regular),
            vec![FeedEvent::closed(minute(sunday_0200, 1.0, 1.0))],
            "crypto:BTC/USD",
            sunday_0200 + 60,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].time, sunday_0200 - 7_200);
    }

    /// The new day's first bar takes the history's stamp, not UTC midnight.
    #[test]
    fn a_daily_fold_stamps_the_new_day_the_series_way() {
        let at_1558 = 1_790_279_880; // 2026-09-24 15:58 ET
        let midnight = bar_start(at_1558, Timeframe::Daily);
        let fold_on = |base: i64| {
            let mut fold = Fold {
                base: Some(minute(base, 1.0, 1.0)),
                stamp: 14_400,
                ..on(EquitySession::Regular)
            };
            fold_step(
                Timeframe::Daily,
                &mut fold,
                vec![FeedEvent::closed(minute(at_1558, 2.0, 1.0))],
                "equity:AAPL",
                at_1558 + 60,
            )[0]
            .time
        };
        assert_eq!(fold_on(midnight - 86_400 + 14_400), midnight + 14_400);
        assert_eq!(
            fold_on(midnight + 18_000),
            midnight + 18_000,
            "the base's own"
        );
    }

    /// A fill's closed minute in an older bucket re-folds that bucket, final;
    /// a forming one there is no news.
    #[test]
    fn a_fills_minute_refolds_its_older_bucket_final() {
        let t0 = 1_790_279_400; // 15:50 ET, a 5m bucket start
        let mut fold = on(EquitySession::Extended);
        let _ = step(
            Timeframe::FiveMinute,
            &mut fold,
            closed(&[t0, t0 + 60, t0 + 240, t0 + 300]),
            &crate::it("equity:AAPL"),
            ANY,
        );
        let mut fill = |event| {
            step(
                Timeframe::FiveMinute,
                &mut fold,
                vec![event],
                &crate::it("equity:AAPL"),
                ANY,
            )
        };
        assert_eq!(fill(FeedEvent::Forming(minute(t0 + 120, 5.0, 1.0))), []);
        assert_eq!(
            fill(FeedEvent::closed(minute(t0 + 120, 5.0, 2.0))),
            [(
                OHLCV {
                    time: t0,
                    open: d(1.0),
                    high: d(5.0),
                    low: d(1.0),
                    close: d(1.0),
                    volume: d(5.0),
                    vwap: None,
                    ..OHLCV::default()
                },
                true
            )]
        );
    }

    /// Above 1m an intraday bucket starts off the history's own last bar,
    /// which a live minute in it adds to.
    #[test]
    fn a_live_minute_adds_to_the_historys_last_bucket() {
        let t0 = 1_790_279_400; // 15:50 ET, a 5m bucket start
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        let (mut fold, seeded) = Fold::over(&key, &[minute(t0, 2.0, 30.0)], Vec::new(), t0 + 150);
        assert_eq!(seeded, []);
        let out = fold_step(
            Timeframe::FiveMinute,
            &mut fold,
            closed(&[t0 + 180]),
            "equity:AAPL",
            ANY,
        );
        assert_eq!(
            (out[0].time, out[0].open, out[0].close, out[0].volume),
            (t0, d(2.0), d(1.0), d(31.0))
        );
    }

    /// A delayed feed's minutes reach buckets before the history's last bar,
    /// which the history holds whole: they never re-fold one to the minutes
    /// seen (SPY 5m on Alpaca's 15m-delayed SIP, 2026-11-02: 14:55 served
    /// 496,435 from history, then 88,632 off its stream minutes).
    #[test]
    fn a_delayed_minute_never_refolds_a_bucket_the_history_holds() {
        let t0 = 1_790_279_100; // 15:45 ET, a 5m bucket start
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        let history = [
            minute(t0, 2.0, 500.0),
            minute(t0 + 300, 2.0, 400.0),
            minute(t0 + 600, 2.0, 30.0),
        ];
        let (mut fold, _) = Fold::over(&key, &history, Vec::new(), t0 + 630);
        let out = fold_step(
            Timeframe::FiveMinute,
            &mut fold,
            closed(&[t0 + 60, t0 + 120, t0 + 300]),
            "equity:AAPL",
            ANY,
        );
        assert_eq!(out, [], "15:45 and 15:50 stay the history's");
        let out = fold_step(
            Timeframe::FiveMinute,
            &mut fold,
            closed(&[t0 + 660]),
            "equity:AAPL",
            ANY,
        );
        assert_eq!((out[0].time, out[0].volume), (t0 + 600, d(31.0)));
    }

    /// A bucket the history lacks (a hole before its last bar) folds from a
    /// fill's minutes, though older than the last.
    #[test]
    fn a_fill_folds_a_bucket_the_history_lacks() {
        let t0 = 1_790_279_100; // 15:45 ET, a 5m bucket start
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        let history = [minute(t0, 2.0, 500.0), minute(t0 + 600, 2.0, 30.0)];
        let (mut fold, _) = Fold::over(&key, &history, Vec::new(), t0 + 630);
        let out = fold_step(
            Timeframe::FiveMinute,
            &mut fold,
            closed(&[t0 + 300, t0 + 360]),
            "equity:AAPL",
            ANY,
        );
        assert_eq!(
            (out.last().map(|bar| (bar.time, bar.volume)), out.len()),
            (Some((t0 + 300, d(2.0))), 2)
        );
    }

    /// The history's last bar, whole, stands while a fill's minutes from its
    /// start fold in, until one reaches its last minute (SPY 5m, Alpaca
    /// delayed, 2026-11-02: 17:05 served 6,503, then 833, its first minute
    /// alone, then 6,503).
    #[test]
    fn a_fills_first_minutes_never_undercount_the_historys_last_bar() {
        let t0 = 1_790_279_400; // 15:50 ET, a 5m bucket start
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        let (mut fold, _) = Fold::over(&key, &[minute(t0, 2.0, 500.0)], Vec::new(), t0 + 900);
        let volumes: Vec<Decimal> = (0..5)
            .flat_map(|m| {
                let minute = minute(t0 + m * 60, 1.0, 100.0 + m as f64);
                fold_step(
                    Timeframe::FiveMinute,
                    &mut fold,
                    vec![FeedEvent::closed(minute)],
                    "equity:AAPL",
                    ANY,
                )
            })
            .map(|bar| bar.volume)
            .collect();
        assert_eq!(
            volumes,
            [d(500.0), d(500.0), d(500.0), d(500.0), d(510.0)],
            "the history's until the bucket's last minute"
        );
    }

    /// Today's daily bar keeps the history's volume, extended hours and all,
    /// and adds only the minutes after the seed's (7.02M read
    /// 6.0M once live).
    #[test]
    fn a_live_daily_bar_adds_to_the_historys_volume() {
        let at_1558 = 1_790_279_880; // 2026-09-24 15:58 ET
        let open = at_1558 - 23_280; // 09:30 ET
        let today = bar_start(at_1558, Timeframe::Daily) + 14_400;
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::Daily);
        let history = [OHLCV {
            volume: d(1_000.0),
            ..minute(today, 2.0, 0.0)
        }];
        let minutes = vec![minute(open, 1.0, 10.0), minute(open + 60, 2.0, 20.0)];
        let (mut fold, seeded) = Fold::over(&key, &history, minutes, at_1558);
        let seeded = seeded.last().expect("today's bar").0;
        assert_eq!((seeded.time, seeded.volume), (today, d(1_000.0)));
        let out = fold_step(
            Timeframe::Daily,
            &mut fold,
            vec![FeedEvent::closed(minute(at_1558, 3.0, 5.0))],
            "equity:AAPL",
            at_1558 + 60,
        );
        assert_eq!((out[0].close, out[0].volume), (d(3.0), d(1_005.0)));
    }

    /// With no seed minutes (a refused seed read), today's daily bar keeps the
    /// history's open and range: a live minute adds to it, never stands in
    /// for the day.
    #[test]
    fn a_daily_bar_with_no_seed_minutes_is_never_a_lone_minute() {
        let at_1558 = 1_790_279_880; // 2026-09-24 15:58 ET
        let today = bar_start(at_1558, Timeframe::Daily) + 14_400;
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::Daily);
        let history = [OHLCV {
            open: d(1.0),
            high: d(9.0),
            low: d(0.5),
            ..minute(today, 2.0, 1_000.0)
        }];
        let (mut fold, seeded) = Fold::over(&key, &history, Vec::new(), at_1558);
        assert_eq!(seeded, []);
        let out = fold_step(
            Timeframe::Daily,
            &mut fold,
            vec![FeedEvent::closed(minute(at_1558, 3.0, 5.0))],
            "equity:AAPL",
            at_1558 + 60,
        );
        let bar = out[0];
        assert_eq!(
            (bar.time, bar.open, bar.high, bar.low, bar.close, bar.volume),
            (today, d(1.0), d(9.0), d(0.5), d(3.0), d(1_005.0))
        );
    }

    /// AAPL D at 15:58 off yesterday's history and today's seed minutes.
    fn seeded_day() -> (Fold, i64, i64) {
        let at_1558 = 1_790_279_880; // 2026-09-24 15:58 ET
        let open = at_1558 - 23_280; // 09:30 ET
        let today = bar_start(at_1558, Timeframe::Daily);
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::Daily);
        let history = [minute(today - 86_400 + 14_400, 1.0, 900.0)];
        let minutes = vec![minute(open, 1.0, 10.0), minute(open + 60, 2.0, 20.0)];
        let (fold, _) = Fold::over(&key, &history, minutes, at_1558);
        (fold, open, today)
    }

    /// `rows` folded in time order as the bar stamped `time`.
    fn folded(time: i64, rows: &[OHLCV]) -> OHLCV {
        let mut rows = rows.to_vec();
        rows.sort_by_key(|row| row.time);
        let first = OHLCV { time, ..rows[0] };
        rows[1..].iter().fold(first, merged)
    }

    /// A fill minute into a 5m bucket of an earlier day re-folds it with the
    /// minutes it already counted, wherever in the bucket it lands.
    #[test]
    fn a_fill_a_day_later_re_folds_its_whole_bucket() {
        let tf = Timeframe::FiveMinute;
        let at = RTH_OPEN;
        let next_day = RTH_OPEN + 86_400 + 1_800; // Friday 10:00 ET
        let event = |(t, close): (i64, f64)| FeedEvent::closed(minute(t, close, close));
        let live = [(at, 10.0), (at + 240, 14.0)];
        let fills = [(at + 60, 11.0), (at + 180, 16.0), (at + 120, 9.0)];
        let mut fold = on(EquitySession::Regular);
        fold_step(tf, &mut fold, live.map(event).into(), "equity:AAPL", ANY);
        fold_step(
            tf,
            &mut fold,
            vec![event((next_day, 1.0))],
            "equity:AAPL",
            ANY,
        );
        let mut filled = None;
        for fill in fills {
            filled = fold_step(tf, &mut fold, vec![event(fill)], "equity:AAPL", ANY).pop();
        }
        let rows: Vec<OHLCV> = (live.into_iter().chain(fills))
            .map(|(t, close)| minute(t, close, close))
            .collect();
        assert_eq!(filled, Some(folded(at, &rows)));
    }

    /// A minute a fill re-sends replaces the one its bucket counted, a day
    /// later too: the first, a middle one and the last, as sent or corrected.
    #[test]
    fn a_re_sent_minute_replaces_its_own_in_the_bucket() {
        let tf = Timeframe::FiveMinute;
        let at = RTH_OPEN;
        let next_day = RTH_OPEN + 86_400 + 1_800; // Friday 10:00 ET
        let mut rows: Vec<OHLCV> = (0..5)
            .map(|m| minute(at + m * 60, 10.0 + m as f64, 100.0))
            .collect();
        let mut fold = on(EquitySession::Regular);
        let live = rows.iter().copied().map(FeedEvent::closed).collect();
        fold_step(tf, &mut fold, live, "equity:AAPL", ANY);
        fold_step(tf, &mut fold, closed(&[next_day]), "equity:AAPL", ANY);
        let re_sent = [
            rows[0],
            rows[2],
            rows[4],
            minute(at, 9.0, 70.0),
            minute(at + 120, 20.0, 130.0),
            minute(at + 240, 8.0, 90.0),
        ];
        for row in re_sent {
            rows[((row.time - at) / 60) as usize] = row;
            let out = step(
                tf,
                &mut fold,
                vec![FeedEvent::closed(row)],
                &crate::it("equity:AAPL"),
                ANY,
            );
            assert_eq!(out, [(folded(at, &rows), true)], "re-sent {row:?}");
        }
    }

    /// A fill minute into a day the minutes built days ago re-folds it with
    /// the minutes it already counted, final.
    #[test]
    fn a_daily_fill_days_later_re_folds_its_whole_day() {
        let aapl = crate::it("equity:AAPL");
        let (mut fold, open, today) = seeded_day();
        let monday = open + 4 * 86_400;
        let _ = step(
            Timeframe::Daily,
            &mut fold,
            closed(&[monday]),
            &aapl,
            monday + 60,
        );
        let fill = minute(open + 120, 3.0, 5.0);
        let out = step(
            Timeframe::Daily,
            &mut fold,
            vec![FeedEvent::closed(fill)],
            &aapl,
            monday + 120,
        );
        let rows = [minute(open, 1.0, 10.0), minute(open + 60, 2.0, 20.0), fill];
        assert_eq!(out, [(folded(today + 14_400, &rows), true)]);
    }

    /// A fill minute into a week or month before the one forming re-folds it
    /// with every day of it the minutes built, final.
    #[test]
    fn a_weekly_or_monthly_fill_re_folds_its_whole_period() {
        let aapl = crate::it("equity:AAPL");
        let day = |days: i64, close: f64| minute(RTH_OPEN + days * 86_400, close, close);
        for tf in [Timeframe::Weekly, Timeframe::Monthly] {
            let mut fold = on(EquitySession::Regular);
            // Monday 09-21, Wednesday 09-23, then Thursday 10-01.
            let live = [day(-3, 7.0), day(-1, 4.0), day(7, 1.0)];
            for row in live {
                let _ = step(tf, &mut fold, vec![FeedEvent::closed(row)], &aapl, row.time);
            }
            let fill = day(-2, 9.0);
            let out = step(
                tf,
                &mut fold,
                vec![FeedEvent::closed(fill)],
                &aapl,
                live[2].time,
            );
            let period = bar_start(RTH_OPEN, tf);
            assert_eq!(
                out,
                [(folded(period, &[live[0], live[1], fill]), true)],
                "{tf:?}"
            );
        }
    }

    /// A fill minute into an earlier day of the week or month still forming
    /// re-folds it, not final.
    #[test]
    fn a_fill_into_the_forming_week_or_month_is_not_final() {
        let aapl = crate::it("equity:AAPL");
        let day = |days: i64, close: f64| minute(RTH_OPEN + days * 86_400, close, close);
        for tf in [Timeframe::Weekly, Timeframe::Monthly] {
            let mut fold = on(EquitySession::Regular);
            // Monday 09-21 and Wednesday 09-23, then the Tuesday between.
            let live = [day(-3, 7.0), day(-1, 4.0)];
            for row in live {
                let _ = step(tf, &mut fold, vec![FeedEvent::closed(row)], &aapl, row.time);
            }
            let fill = day(-2, 9.0);
            let out = step(
                tf,
                &mut fold,
                vec![FeedEvent::closed(fill)],
                &aapl,
                live[1].time + 60,
            );
            let period = bar_start(RTH_OPEN, tf);
            assert_eq!(
                out,
                [(folded(period, &[live[0], live[1], fill]), false)],
                "{tf:?}"
            );
        }
    }

    /// A week or month a fill builds day by day folds the days it has, and
    /// again, in their order, as a missing day lands.
    #[test]
    fn a_partial_week_or_month_re_folds_as_a_missing_day_lands() {
        let aapl = crate::it("equity:AAPL");
        let day = |days: i64, close: f64| minute(RTH_OPEN + days * 86_400, close, close);
        for tf in [Timeframe::Weekly, Timeframe::Monthly] {
            let mut fold = on(EquitySession::Regular);
            let now = day(7, 1.0).time;
            let _ = step(
                tf,
                &mut fold,
                vec![FeedEvent::closed(day(7, 1.0))],
                &aapl,
                now,
            );
            let period = bar_start(RTH_OPEN, tf);
            // Monday 09-21, Wednesday 09-23, then the Tuesday between.
            let fills = [day(-3, 7.0), day(-1, 4.0), day(-2, 9.0)];
            for (n, fill) in fills.into_iter().enumerate() {
                let out = step(tf, &mut fold, vec![FeedEvent::closed(fill)], &aapl, now);
                assert_eq!(
                    out,
                    [(folded(period, &fills[..=n]), true)],
                    "{tf:?} after {fill:?}"
                );
            }
        }
    }

    /// A fill minute landing after the session's end re-folds a day the
    /// minutes built, final; a vendor's day sent final stays as given.
    #[test]
    fn a_daily_fill_after_the_close_re_folds_a_minute_built_day() {
        let aapl = crate::it("equity:AAPL");
        let (mut fold, open, today) = seeded_day();
        let close = open + 390 * 60;
        let out = step(
            Timeframe::Daily,
            &mut fold,
            closed_at(&[(open + 120, 5.0)]),
            &aapl,
            close + 600,
        );
        let said: Vec<_> = (out.iter())
            .map(|(bar, closed)| (bar.time, bar.close, bar.volume, *closed))
            .collect();
        assert_eq!(said, [(today + 14_400, d(3.0), d(35.0), true)]);
        let day = Day {
            bar: minute(today, 4.0, 2_000.0),
            provider: taji_alpaca::provider(),
            as_of: close - 1,
        };
        fold.rebase(&day, &aapl, close + 600)
            .expect("the vendor's day");
        let out = step(
            Timeframe::Daily,
            &mut fold,
            closed_at(&[(open + 180, 5.0)]),
            &aapl,
            close + 660,
        );
        assert!(out.is_empty(), "{out:?}");
    }

    /// A vendor's day, stamped midnight, becomes today's bar at the series'
    /// stamp; only the minutes after its `as_of` minute add to it (SPY read
    /// the RTH minutes' sum, ~0.79 of the day, 2026-10-30).
    #[test]
    fn a_vendor_forming_day_lays_on_only_the_minutes_after_it() {
        let (mut fold, open, today) = seeded_day();
        let day = Day {
            bar: OHLCV {
                open: d(1.5),
                high: d(9.0),
                low: d(0.5),
                ..minute(today, 1.5, 1_000.0)
            },
            provider: taji_alpaca::provider(),
            as_of: open + 90,
        };
        let (bar, closed) =
            (fold.rebase(&day, &crate::it("equity:AAPL"), open + 90)).expect("today's bar");
        assert_eq!(
            (
                bar.time, bar.open, bar.high, bar.low, bar.close, bar.volume, closed
            ),
            (
                today + 14_400,
                d(1.5),
                d(9.0),
                d(0.5),
                d(2.0),
                d(1_000.0),
                false
            )
        );
        let out = fold_step(
            Timeframe::Daily,
            &mut fold,
            closed_at(&[(open + 60, 20.0), (open + 120, 5.0)]),
            "equity:AAPL",
            open + 180,
        );
        let bar = *out.last().expect("today's bar");
        assert_eq!((bar.time, bar.volume), (today + 14_400, d(1_005.0)));
    }

    fn closed_at(minutes: &[(i64, f64)]) -> Vec<FeedEvent> {
        (minutes.iter())
            .map(|&(t, volume)| FeedEvent::closed(minute(t, 3.0, volume)))
            .collect()
    }

    /// Today's daily bar off the minutes alone is partial until a vendor's
    /// day is its base; no other timeframe is.
    #[test]
    fn a_day_with_no_vendor_day_is_partial() {
        let (mut fold, open, today) = seeded_day();
        assert!(fold.partial(Timeframe::Daily));
        assert!(!fold.partial(Timeframe::Weekly));
        let day = Day {
            bar: minute(today + 14_400, 1.0, 1_000.0),
            provider: taji_robinhood::provider(),
            as_of: open + 60,
        };
        (fold.rebase(&day, &crate::it("equity:AAPL"), open + 60)).expect("today's bar");
        assert!(!fold.partial(Timeframe::Daily));
    }

    /// A weekly bar keeps every post-load day of its week: the second day's
    /// minutes lay onto the first's, not alone onto the history's bar.
    #[test]
    fn a_weekly_bar_counts_the_earlier_days_minutes() {
        let monday = bar_start(RTH_OPEN, Timeframe::Weekly);
        let week = OHLCV {
            open: d(2.0),
            high: d(5.0),
            low: d(1.0),
            close: d(2.0),
            volume: d(1_000.0),
            ..minute(monday, 2.0, 0.0)
        };
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::Weekly);
        let (mut fold, _) = Fold::over(&key, &[week], Vec::new(), RTH_OPEN);
        let mut bar = |time, close, volume| {
            let event = vec![FeedEvent::closed(minute(time, close, volume))];
            let out = fold_step(Timeframe::Weekly, &mut fold, event, "equity:AAPL", time);
            *out.last().expect("the week's bar")
        };
        bar(RTH_OPEN + 60, 9.0, 10.0);
        let friday = bar(RTH_OPEN + 86_400, 3.0, 20.0);
        assert_eq!(
            (
                friday.time,
                friday.high,
                friday.low,
                friday.close,
                friday.volume
            ),
            (monday, d(9.0), d(1.0), d(3.0), d(1_030.0))
        );
    }

    /// Today's equity daily bar is final at 16:00:00 ET with no closing
    /// minute: the vendor's day read for the ended session alone, else the
    /// fold as it stands, sent once.
    #[test]
    fn an_equity_daily_is_final_at_the_close_with_no_closing_minute() {
        let aapl = crate::it("equity:AAPL");
        let (mut fold, open, today) = seeded_day();
        let close = open + 390 * 60;
        assert_eq!(fold.close(&aapl, close - 1), None);
        let (bar, closed) = fold.close(&aapl, close).expect("today's bar");
        assert_eq!(
            (bar.time, bar.close, closed),
            (today + 14_400, d(2.0), true)
        );
        assert_eq!(fold.close(&aapl, close + 60), None, "sent once");
        let day = Day {
            bar: minute(today, 4.0, 2_000.0),
            provider: taji_alpaca::provider(),
            as_of: close - 1,
        };
        let closed = |fold: &mut Fold, now| fold.rebase(&day, &aapl, now).map(|(_, c)| c);
        assert_eq!(closed(&mut fold, close - 1), Some(false));
        assert_eq!(
            fold.rebase(&day, &aapl, close),
            Some((minute(today + 14_400, 4.0, 2_000.0), true))
        );
    }

    /// The day after Thanksgiving's daily bar is final at its 13:00 ET close.
    #[test]
    fn an_early_close_daily_is_final_at_1300() {
        let aapl = crate::it("equity:AAPL");
        let (noon, close) = (1_795_798_800, 1_795_802_400); // 12:00, 13:00 EST
        let key = SubscriptionKey::new(aapl.clone(), Timeframe::Daily);
        let (mut fold, seeded) = Fold::over(&key, &[], vec![minute(noon, 1.0, 1.0)], noon + 60);
        assert_eq!(seeded.last().map(|(_, closed)| *closed), Some(false));
        assert_eq!(fold.close(&aapl, close - 1), None);
        assert_eq!(fold.close(&aapl, close).map(|(_, c)| c), Some(true));
        assert!(forming(
            &aapl,
            Timeframe::Daily,
            EquitySession::Regular,
            noon,
            close - 1
        ));
        assert!(!forming(
            &aapl,
            Timeframe::Daily,
            EquitySession::Regular,
            noon,
            close
        ));
    }

    /// A future's daily bar is final at its Globex session's 17:00 ET end,
    /// where a read knows it too; 16:59's close, landing after, folds into
    /// the minutes' day final.
    #[test]
    fn a_futures_daily_is_final_at_the_globex_end() {
        let es = crate::it("future:ESZ26");
        let tuesday = 1_789_430_400; // 2026-09-15 00:00Z
        let (ten, end) = (1_789_480_800, 1_789_506_000); // 10:00, 17:00 EDT
        let key = SubscriptionKey::new(es.clone(), Timeframe::Daily);
        let (mut fold, _) = Fold::over(&key, &[], vec![minute(ten, 1.0, 1.0)], ten + 60);
        let late = vec![FeedEvent::closed(minute(end - 60, 9.0, 9.0))];
        let out = step(Timeframe::Daily, &mut fold, late, &es, end + 1);
        let said: Vec<_> = (out.iter())
            .map(|(bar, closed)| (bar.time, bar.close, *closed))
            .collect();
        assert_eq!(said, [(tuesday, d(9.0), true)]);
        assert_eq!(fold.close(&es, end - 1), None);
        let (bar, closed) = fold.close(&es, end).expect("Tuesday's bar");
        assert_eq!((bar.time, bar.close, closed), (tuesday, d(9.0), true));
        let shown = |now| forming(&es, Timeframe::Daily, EquitySession::Regular, tuesday, now);
        assert!(shown(end - 1));
        assert!(!shown(end));
        assert_eq!(
            hub::store::knowable::bar(
                Timeframe::Daily,
                "ESZ26",
                InstrumentClass::Future,
                EquitySession::Regular,
                tuesday
            ),
            end,
            "a read knows it at the end"
        );
    }

    /// A pair's daily bar is final at 00:00 UTC.
    #[test]
    fn a_crypto_daily_is_final_at_utc_midnight() {
        let btc = crate::it("crypto:BTC/USD");
        let (sunday, noon, midnight) = (1_789_862_400, 1_789_905_600, 1_789_948_800);
        let key = SubscriptionKey::new(btc.clone(), Timeframe::Daily);
        let (mut fold, _) = Fold::over(&key, &[], vec![minute(noon, 1.0, 1.0)], noon + 60);
        assert_eq!(fold.close(&btc, midnight - 1), None);
        assert_eq!(
            fold.close(&btc, midnight).map(|(bar, c)| (bar.time, c)),
            Some((sunday, true))
        );
        assert!(!forming(
            &btc,
            Timeframe::Daily,
            EquitySession::Regular,
            sunday,
            midnight
        ));
    }

    /// A 16:05 ET post-market minute, and 15:59's close landing late, leave
    /// the final equity bar the vendor's: its close and volume unmoved.
    #[test]
    fn an_extended_minute_leaves_the_final_equity_daily() {
        let aapl = crate::it("equity:AAPL");
        let (mut fold, open, today) = seeded_day();
        let close = open + 390 * 60;
        let day = Day {
            bar: minute(today, 4.0, 2_000.0),
            provider: taji_alpaca::provider(),
            as_of: close,
        };
        let (bar, closed) = fold.rebase(&day, &aapl, close + 1).expect("today's bar");
        assert_eq!((bar.close, bar.volume, closed), (d(4.0), d(2_000.0), true));
        for (at, now) in [(close + 300, close + 360), (close - 60, close + 2)] {
            let minute = vec![FeedEvent::closed(minute(at, 9.0, 50.0))];
            assert_eq!(step(Timeframe::Daily, &mut fold, minute, &aapl, now), []);
        }
        assert_eq!(fold.close(&aapl, close + 360), None);
    }

    /// A D chart opened after Tuesday 2026-09-15's session ended (AAPL at
    /// 16:30 ET, ESZ26 at 18:00 ET, before 00:00Z) shows Tuesday's bar: a
    /// history holding it as it is, else its minutes' bar, sent final once
    /// its day comes with none ([`Fold::close`]); ES's 18:00 minute forms Wednesday's.
    #[test]
    fn a_daily_chart_opened_after_the_close_shows_the_ended_session() {
        let (monday, tuesday, wednesday) = (1_789_344_000, 1_789_430_400, 1_789_516_800);
        for (symbol, stamp, minutes, now, running) in [
            // 09:30 and 15:59 EDT; 16:30 EDT.
            (
                "equity:AAPL",
                14_400,
                vec![
                    minute(1_789_479_000, 1.0, 10.0),
                    minute(1_789_502_340, 2.0, 20.0),
                ],
                1_789_504_200,
                vec![],
            ),
            // Monday 18:00 and Tuesday 16:59 EDT, then Tuesday 18:00; 18:00:30 EDT.
            (
                "future:ESZ26",
                0,
                vec![
                    minute(1_789_423_200, 1.0, 10.0),
                    minute(1_789_505_940, 2.0, 20.0),
                    minute(1_789_509_600, 3.0, 30.0),
                ],
                1_789_509_630,
                vec![(wednesday, false)],
            ),
        ] {
            let item = crate::it(symbol);
            let key = SubscriptionKey::new(item.clone(), Timeframe::Daily);
            let mut held = vec![minute(monday + stamp, 1.0, 900.0)];
            let (mut fold, seeded) = Fold::over(&key, &held, minutes.clone(), now);
            let seeded: Vec<(i64, bool)> = (seeded.iter())
                .map(|(bar, closed)| (bar.time, *closed))
                .collect();
            assert_eq!(seeded, running, "{symbol}: Tuesday's minutes send no bar");
            let (bar, closed) = fold.close(&item, now).expect("Tuesday's bar");
            assert_eq!(
                (bar.time, bar.open, bar.close, bar.volume, closed),
                (tuesday + stamp, d(1.0), d(2.0), d(30.0), true),
                "{symbol}"
            );
            assert!(!forming(
                &item,
                Timeframe::Daily,
                EquitySession::Regular,
                bar.time,
                now
            ));
            held.push(minute(tuesday + stamp, 4.0, 2_000.0));
            let (mut fold, _) = Fold::over(&key, &held, minutes, now);
            assert_eq!(
                fold.close(&item, now),
                None,
                "{symbol}: the history's bar stands"
            );
        }
    }

    /// A seed sends each display bar once, as its last minute leaves it: a
    /// day's minutes re-forming one daily bar 380 times were 380 bar frames
    /// and a page re-read per frame.
    #[test]
    fn a_seed_sends_each_bar_once() {
        let at_1558 = 1_790_279_880; // 2026-09-24 15:58 ET
        let open = at_1558 - 23_280; // 09:30 ET
        let minutes: Vec<OHLCV> = (0..380)
            .map(|i| minute(open + i * 60, 1.0 + i as f64, 1.0))
            .collect();
        for (tf, bars) in [(Timeframe::Daily, 1), (Timeframe::FifteenMinute, 26)] {
            let key =
                SubscriptionKey::new(crate::it("equity:AAPL"), tf).session(EquitySession::Regular);
            let (_, seeded) = Fold::over(&key, &[], minutes.clone(), at_1558);
            assert_eq!(seeded.len(), bars, "{tf:?}");
            assert_eq!(seeded.last().expect("a bar").0.close, d(380.0), "{tf:?}");
        }
    }

    /// A feed 15 minutes late reads delayed in trading hours, by its lag, and
    /// historical out of them.
    #[test]
    fn a_late_feed_reads_delayed_in_hours_only() {
        let at_1558 = 1_790_279_880; // 2026-09-24 15:58 ET
        let feed = Feed::Held(taji_alpaca::provider(), Some(900));
        let aapl = crate::it("equity:AAPL");
        let extended = EquitySession::Extended;
        assert_eq!(
            liveness(&aapl, extended, feed, (at_1558, 0)),
            LivenessState::Delayed
        );
        assert_eq!(
            lag(feed, LivenessState::Delayed, &aapl, &Fake::default()),
            Some(900)
        );
        assert_eq!(
            liveness(&aapl, extended, feed, (at_1558 + 6 * 3600, 0)),
            LivenessState::Historical
        );
    }

    /// A held feed reads stale only once its silence passes [`SILENT_S`] past
    /// its lag.
    #[test]
    fn a_held_feed_is_stale_only_past_its_silence() {
        use LivenessState::{Live, Stale};
        let aapl = crate::it("equity:AAPL");
        for late in [None, Some(1)] {
            let feed = Feed::Held(taji_alpaca::provider(), late);
            let edge = late.unwrap_or(0) + SILENT_S;
            let read = |quiet| liveness(&aapl, EquitySession::Extended, feed, (T0, quiet));
            assert_eq!(read(edge), Live, "{late:?}");
            assert_eq!(read(edge + 1), Stale, "{late:?}");
        }
    }

    /// Overnight a `24h` pane reads live only where its provider streams the
    /// night: Robinhood live, Alpaca's `overnight` tape delayed 900 s,
    /// TradeStation historical. A Saturday, a Friday night, a Sunday before
    /// 20:00 ET, a holiday's eve and an `extended` pane read historical.
    #[test]
    fn a_24h_pane_reads_live_overnight_only_where_its_provider_has_the_night() {
        let _vendors = crate::wire::fixture::composed();
        use LivenessState::{Delayed, Historical, Live};
        let tue_2200 = 1_793_761_200; // 2026-11-03 22:00 ET
        let aapl = crate::it("equity:AAPL");
        let h24 = EquitySession::H24;
        let robinhood = Feed::Held(taji_robinhood::provider(), Some(1));
        let alpaca = Feed::Held(taji_alpaca::provider(), Some(900));
        assert_eq!(liveness(&aapl, h24, robinhood, (tue_2200, 0)), Live);
        assert_eq!(liveness(&aapl, h24, alpaca, (tue_2200, 0)), Delayed);
        assert_eq!(lag(alpaca, Delayed, &aapl, &Fake::default()), Some(900));
        let tradestation = Feed::Held(taji_tradestation::provider(), None);
        assert_eq!(
            liveness(&aapl, h24, tradestation, (tue_2200, 0)),
            Historical
        );
        for (at, et) in [
            (1_794_070_800, "Sat 12:00"),
            (1_794_016_800, "Fri 21:00"),
            (1_794_182_400, "Sun 19:00"),
            (1_795_662_000, "2026-11-25 22:00"),
        ] {
            for feed in [robinhood, alpaca] {
                assert_eq!(
                    liveness(&aapl, h24, feed, (at, 0)),
                    Historical,
                    "{et} ET {feed:?}"
                );
            }
        }
        let extended = EquitySession::Extended;
        assert_eq!(
            liveness(&aapl, extended, robinhood, (tue_2200, 0)),
            Historical
        );
    }

    /// A refused bars stream on a linked IBKR granted delayed equity reads
    /// delayed in hours, 15 minutes late.
    #[tokio::test]
    async fn an_ibkr_delayed_refusal_in_hours_reads_delayed() {
        let at_1558 = 1_790_279_880; // 2026-09-24 15:58 ET
        let hub = hub::Hub::quiet(tokio::runtime::Handle::current());
        hub.seat_grants(
            taji_ibkr::provider(),
            BTreeMap::from([(
                InstrumentClass::Equity,
                Some(hub::grants::ClassGrant {
                    access: Some(Access::Delayed { late_s: 900 }),
                    ..hub::grants::ClassGrant::default()
                }),
            )]),
        );
        let plane = Fake {
            linked: vec![taji_tradestation::provider(), taji_ibkr::provider()],
            grants: hub.grants(),
            ..Fake::default()
        };
        let feed = refused_feed(&plane, InstrumentClass::Equity);
        assert_eq!(feed, Feed::Delayed(taji_ibkr::provider()));
        let aapl = crate::it("equity:AAPL");
        assert_eq!(
            liveness(&aapl, EquitySession::Extended, feed, (at_1558, 0)),
            LivenessState::Delayed
        );
        assert_eq!(lag(feed, LivenessState::Delayed, &aapl, &plane), Some(900));
    }

    /// A refused bars stream reads delayed of the first linked provider granted
    /// delayed equity, in the order Alpaca, TradeStation, IBKR and Schwab rows
    /// link in, however they were minted.
    #[test]
    fn a_refused_feed_is_the_first_linked_delayed_provider() {
        let _vendors = crate::wire::fixture::composed();
        use taji_trading::accounts::{Brokerage, mint};
        let dir = TempDir::new().expect("a state dir");
        let rows: Vec<_> = [
            (Brokerage::of(taji_schwab::venue()), true),
            (Brokerage::of(taji_ibkr::venue()), false),
            (Brokerage::of(taji_tradestation::venue()), false),
            (Brokerage::of(taji_alpaca::venue()), false),
        ]
        .into_iter()
        .enumerate()
        .map(|(n, (brokerage, live))| {
            mint(
                dir.path(),
                None,
                brokerage,
                live,
                &format!("R{n}"),
                "",
                "row",
            )
            .expect("the row")
        })
        .collect();
        let config = taji_trading::config::TradingConfig {
            state_dir: dir.path().to_path_buf(),
            vault: None,
            egress: taji_brokerage::egress::Egress::new(),
            accounts: (rows.iter())
                .map(|row| taji_trading::config::AccountConfig {
                    account: row.id.clone(),
                    arm: row.arm(),
                    hash: String::new(),
                    tail: String::new(),
                })
                .collect(),
            reconcile_cadence: Duration::from_secs(1),
            seat_gates: Vec::new(),
            signed_holds: Vec::new(),
            carry: None,
        };
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let hub = hub::Hub::boot(&config, rt.handle().clone(), &hub::Vendors::builtin());
        let granted = |access| {
            BTreeMap::from([(
                InstrumentClass::Equity,
                Some(hub::grants::ClassGrant {
                    access: Some(access),
                    ..hub::grants::ClassGrant::default()
                }),
            )])
        };
        hub.seat_grants(taji_alpaca::provider(), granted(Access::Realtime));
        for p in [
            taji_schwab::provider(),
            taji_ibkr::provider(),
            taji_tradestation::provider(),
        ] {
            hub.seat_grants(p, granted(Access::Delayed { late_s: 900 }));
        }
        assert_eq!(
            refused_feed(&*hub, InstrumentClass::Equity),
            Feed::Delayed(taji_tradestation::provider())
        );
    }

    /// 10:31 ET Tuesday 2026-09-15: the hour before it is the regular session's.
    pub(crate) const T0: i64 = 1_789_482_660;

    type Fut<'a, T> =
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

    /// A vendor's minutes, each from the hour before [`T0`] to ten after it;
    /// `slow`'s never answered. Keeps each read's symbol and start.
    #[derive(Default)]
    struct Tape {
        slow: Option<&'static str>,
        /// Its oldest minute, else an hour behind `T0`.
        since: Option<i64>,
        /// Its daily bars, each its UTC midnight and close.
        daily: Vec<(i64, f64)>,
        asked: Mutex<Vec<(String, i64)>>,
    }

    impl Tape {
        /// The first loads of `symbol`'s 1m extended hours: the reads from
        /// [`first_paint_from`], a minute or so either side, never a reach's
        /// or a fill's.
        fn loads(&self, symbol: &str) -> usize {
            let item = crate::it(&format!("equity:{symbol}"));
            let first = first_paint_from(
                &item,
                Timeframe::OneMinute,
                EquitySession::Extended,
                Paint::default(),
                T0,
            );
            (self.asked.lock().unwrap().iter())
                .filter(|(s, start)| s == symbol && (first - 600..first + 600).contains(start))
                .count()
        }

        /// Every read of `symbol`.
        fn asks(&self, symbol: &str) -> usize {
            (self.asked.lock().unwrap().iter())
                .filter(|(s, _)| s == symbol)
                .count()
        }

        /// Waits until it was read `n` times.
        fn read(&self, n: usize) {
            until(&format!("{n} reads"), || {
                self.asked.lock().unwrap().len() >= n
            });
        }
    }

    impl HistoricalData for Tape {
        fn get_bars(
            &self,
            item: &Subject,
            tf: Timeframe,
            start: i64,
            end: i64,
        ) -> Fut<'_, Vec<OHLCV>> {
            self.asked.lock().unwrap().push((item.key(), start));
            let slow = self.slow == Some(item.key().as_str());
            let bars = if tf == Timeframe::Daily {
                (self.daily.iter())
                    .filter(|(t, _)| (start..end).contains(t))
                    .map(|(t, close)| minute(*t, *close, 1.0))
                    .collect()
            } else {
                (self.since.unwrap_or(T0 - 3_600)..T0 + 600)
                    .step_by(60)
                    .filter(|t| (start..end).contains(t))
                    .map(|t| minute(t, 1.0, 1.0))
                    .collect()
            };
            Box::pin(async move {
                if slow {
                    std::future::pending::<()>().await;
                }
                Ok(bars)
            })
        }

        fn get_bars_adjusted(
            &self,
            item: &Subject,
            timeframe: Timeframe,
            start: i64,
            end: i64,
            _: taji_types::Adjustment,
        ) -> Fut<'_, Vec<OHLCV>> {
            self.get_bars(item, timeframe, start, end)
        }

        fn get_bars_session(
            &self,
            item: &Subject,
            timeframe: Timeframe,
            start: i64,
            end: i64,
            _: taji_types::Adjustment,
            _: EquitySession,
        ) -> Fut<'_, Vec<OHLCV>> {
            self.get_bars(item, timeframe, start, end)
        }
    }

    /// A pipeline over a hub streaming off `vendor` (Alpaca) and reading its
    /// history off a [`Tape`], on a clock at [`T0`] the test moves ([`Rig::at`]).
    pub(crate) struct Rig {
        pub(crate) vendor: Arc<FakeStream>,
        pub(crate) pipeline: PipelineHandle,
        hub: Arc<hub::Hub>,
        tape: Arc<Tape>,
        now: Arc<AtomicI64>,
        /// Last: the hub's tasks run on it until the rig drops.
        _runtime: tokio::runtime::Runtime,
    }

    impl Rig {
        pub(crate) fn new() -> Self {
            Self::with(Tape::default())
        }

        fn with(tape: Tape) -> Self {
            Self::on(tape, None, taji_alpaca::provider())
        }

        /// [`Self::with`], the hub's store `store` where given, streaming and
        /// reading as `provider`.
        fn on(tape: Tape, store: Option<hub::store::Store>, provider: ProviderId) -> Self {
            let _vendors = crate::wire::fixture::composed();
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap();
            let entered = runtime.enter();
            let vendor = FakeStream::new();
            let hub = match store {
                Some(store) => hub::Hub::sourced(
                    vec![(provider, vendor.clone() as _)],
                    _vendors.vendors().seat().0,
                    tokio::runtime::Handle::current(),
                    store,
                ),
                None => {
                    let hub = hub::Hub::sourced(
                        vec![(provider, vendor.clone() as _)],
                        _vendors.vendors().seat().0,
                        tokio::runtime::Handle::current(),
                        hub::store::Store::temp(),
                    );
                    hub.serve_ticks();
                    hub
                }
            };
            let tape = Arc::new(tape);
            hub.seat(provider, tape.clone());
            hub.clock_at(T0);
            let now = Arc::new(AtomicI64::new(T0));
            let (read, seated) = (now.clone(), hub.clone());
            let pipeline = spawn_clocked(
                hub.clone(),
                Arc::new(move || Some(seated.clone())),
                None,
                Some(Arc::new(move || read.load(Ordering::SeqCst))),
            );
            drop(entered);
            Self {
                vendor,
                pipeline,
                hub,
                tape,
                now,
                _runtime: runtime,
            }
        }

        /// The pipeline's and the hub's clock to `now`.
        pub(crate) fn at(&self, now: i64) {
            self.now.store(now, Ordering::SeqCst);
            self.hub.clock_at(now);
        }

        /// Waits until the vendor was asked `n` streams.
        pub(crate) fn streams(&self, n: usize) {
            until(&format!("{n} streams"), || self.vendor.asked().len() >= n);
        }

        fn socket(&self, symbol: &str) -> Socket {
            self.warmed(symbol, 0)
        }

        /// [`Self::socket`], its first paint over `warm` sessions.
        fn warmed(&self, symbol: &str, warm: u32) -> Socket {
            let key = SubscriptionKey::new(crate::it(symbol), Timeframe::OneMinute)
                .session(EquitySession::Extended);
            self.keyed(key, warm)
        }

        fn keyed(&self, key: SubscriptionKey, warm: u32) -> Socket {
            let (sink, rx) = tokio::sync::mpsc::unbounded_channel();
            let handle = self.pipeline.subscribe_to(
                key,
                None,
                Paint { visible: 0, warm },
                Sink::Socket(sink),
            );
            Socket {
                rx,
                heard: Vec::new(),
                handle: Some(handle),
            }
        }
    }

    /// A socket's subscription and what it heard.
    struct Socket {
        rx: tokio::sync::mpsc::UnboundedReceiver<DataMessage>,
        heard: Vec<DataMessage>,
        handle: Option<SubscriptionHandle>,
    }

    impl Socket {
        /// Hears until `done` holds of all it heard.
        fn until(&mut self, what: &str, done: impl Fn(&[DataMessage]) -> bool) {
            until(what, || {
                done(&self.heard) || {
                    if let Ok(message) = self.rx.try_recv() {
                        self.heard.push(message);
                    }
                    false
                }
            });
        }

        /// Waits until its subscription's sink was let go.
        fn ends(&mut self) {
            until("the listener let go with its hold", || {
                matches!(
                    self.rx.try_recv(),
                    Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)
                )
            });
        }
    }

    /// The bars `heard` holds, each its last word.
    fn bars_of(heard: &[DataMessage]) -> BTreeMap<i64, OHLCV> {
        let mut held = BTreeMap::new();
        for message in heard {
            let bars: Vec<OHLCV> = match message {
                DataMessage::AtomicLoad { bars, .. }
                | DataMessage::DeepHistory { bars, .. }
                | DataMessage::HistoricalExtension { bars, .. } => bars.clone(),
                DataMessage::BarUpdate { snapshots, .. } => {
                    snapshots.iter().map(|s| s.bar).collect()
                }
                _ => Vec::new(),
            };
            held.extend(bars.into_iter().map(|bar| (bar.time, bar)));
        }
        held
    }

    fn loaded(heard: &[DataMessage]) -> bool {
        heard
            .iter()
            .any(|m| matches!(m, DataMessage::AtomicLoad { .. }))
    }

    fn live(heard: &[DataMessage]) -> bool {
        heard.iter().any(|m| {
            matches!(m, DataMessage::LivenessUpdate { state, .. } if *state == LivenessState::Live)
        })
    }

    fn bar_at(at: i64) -> impl Fn(&[DataMessage]) -> bool {
        move |heard| {
            heard.iter().any(|m| {
                matches!(m, DataMessage::BarUpdate { snapshots, .. } if snapshots.iter().any(|s| s.bar.time == at))
            })
        }
    }

    /// A chart whose stream re-dials shows the minutes it lost in its
    /// status's `gaps`; the series fills them, the gap goes and the missing
    /// bars are in the chart's.
    #[test]
    fn a_redials_lost_minutes_show_as_a_gap_until_filled() {
        // TradeStation's bars reach the hub's now: Alpaca's stop 960 s short of the fill.
        let rig = Rig::on(Tape::default(), None, taji_tradestation::provider());
        // The hub's clock moves with real time from each pin, and the stream's
        // span opens at its second, rounded up to the minute: pinned a minute
        // early, a slow setup still opens it at T0, where the first close is
        // its first.
        rig.at(T0 - 59);
        let mut socket = rig.warmed("equity:AAPL", 2);
        socket.until("load", loaded);
        rig.streams(1);
        rig.at(T0 + 61);
        rig.vendor.publish(FakeStream::closed_bar(T0, 1.0));
        socket.until("T0", bar_at(T0));

        rig.vendor.announce(StreamStatus::Reconnecting);
        rig.vendor.announce(StreamStatus::Connected);
        rig.at(T0 + 200);
        rig.vendor.publish(FakeStream::closed_bar(T0 + 180, 1.0));
        socket.until("T0 + 180", bar_at(T0 + 180));
        rig.at(T0 + 301);
        rig.vendor.publish(FakeStream::closed_bar(T0 + 240, 1.0));
        // Each status's `gaps` in turn, a repeat dropped.
        let said = |heard: &[DataMessage]| {
            let mut record = crate::tree::Provenance::default();
            let mut said = Vec::new();
            for message in heard {
                if record.note(message, T0) {
                    let status = serde_json::to_value(crate::wire::ws::status(&record)).unwrap();
                    said.push(status.get("gaps").cloned());
                }
            }
            said.dedup();
            said
        };
        let gap = Some(serde_json::json!([[T0 + 60, T0 + 240]]));
        socket.until("the fill, the gap shown then gone", |heard| {
            let bars = bars_of(heard);
            let said = said(heard);
            bar_at(T0 + 240)(heard)
                && bars.contains_key(&(T0 + 60))
                && bars.contains_key(&(T0 + 120))
                && said.contains(&gap)
                && said.last() == Some(&None)
        });
        let bars = bars_of(&socket.heard);
        let times: Vec<i64> = bars.range(T0..).map(|(t, _)| *t).collect();
        assert_eq!(times, [T0, T0 + 60, T0 + 120, T0 + 180, T0 + 240]);
    }

    /// A chart composed of TradeStation's stored minutes and Alpaca's, from
    /// its depth on, past them shows each provider's stretch in its status's
    /// `segments`, and a pane joining it is greeted with them.
    #[test]
    fn a_composed_historys_segments_show_in_its_status_and_greet_a_joiner() {
        let tmp = TempDir::new().unwrap();
        let store = hub::store::Store::new(tmp.path().join("datasets"));
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute)
            .session(EquitySession::Extended);
        let depth = T0 - 3_600;
        // A day before Alpaca's depth, then its first half hour as the tape
        // sends it: the join's window.
        let times: Vec<i64> = ((depth - 86_400..depth - 86_400 + 3_600).step_by(60))
            .chain((depth..depth + 1_800).step_by(60))
            .collect();
        let bars: Vec<OHLCV> = times.iter().map(|&t| minute(t, 1.0, 1.0)).collect();
        let span = (T0 - 10 * 86_400, depth + 1_800);
        store
            .seed(
                &hub::store::Series {
                    symbol: "AAPL".into(),
                    class: InstrumentClass::Equity,
                    interval: taji_brokerage::Interval::OneMinute,
                    adjustment: taji_types::Adjustment::SplitSpinoff,
                    provider: taji_tradestation::provider(),
                    session: key.session,
                },
                &bars,
                span,
                false,
                hub::store::Fetch {
                    at_utc: T0,
                    from: span.0,
                    to: span.1,
                    rows: bars.len(),
                    cost_usd: Decimal::ZERO,
                },
                None,
                None,
            )
            .unwrap();
        let rig = Rig::on(Tape::default(), Some(store), taji_alpaca::provider());
        rig.hub.seat_grants(
            taji_alpaca::provider(),
            BTreeMap::from([(
                InstrumentClass::Equity,
                Some(hub::grants::ClassGrant {
                    depth: Some(taji_brokerage::data_request::Depth::Since(depth)),
                    ..hub::grants::ClassGrant::default()
                }),
            )]),
        );
        let segments = |heard: &[DataMessage]| {
            (heard.iter()).find_map(|m| match m {
                DataMessage::Segments { segments, .. } => Some(segments.clone()),
                _ => None,
            })
        };
        let mut socket = rig.socket("equity:AAPL");
        socket.until("segments", |heard| segments(heard).is_some());
        let said = segments(&socket.heard).unwrap();
        let providers: Vec<ProviderId> = said.iter().map(|s| s.provider).collect();
        assert_eq!(
            providers,
            [taji_tradestation::provider(), taji_alpaca::provider()],
            "{said:?}"
        );
        let mut record = crate::tree::Provenance::default();
        for message in &socket.heard {
            record.note(message, T0);
        }
        assert_eq!(
            serde_json::to_value(crate::wire::ws::status(&record)).unwrap()["segments"],
            serde_json::json!(said)
        );
        // Greeted with the segments as they stand at the join: the first, or
        // those the deeper load widened them to before it.
        let mut joiner = rig.socket("equity:AAPL");
        joiner.until("its segments", |heard| segments(heard).is_some());
        let greeted = segments(&joiner.heard).unwrap();
        socket.until("the joiner's segments", |heard| {
            heard.iter().any(
                |m| matches!(m, DataMessage::Segments { segments, .. } if *segments == greeted),
            )
        });
    }

    /// Two panes and a socket on one key are one load and one stream, and
    /// each hears each bar once.
    #[test]
    fn two_panes_and_a_socket_on_one_key_are_one_load_and_hear_each_bar_once() {
        let rig = Rig::new();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute)
            .session(EquitySession::Extended);
        let a = rig
            .pipeline
            .subscribe_from(key.clone(), None, Paint::default());
        let b = rig.pipeline.subscribe_from(key, None, Paint::default());
        let mut socket = rig.socket("equity:AAPL");
        socket.until("liveness", live);
        rig.streams(1);
        rig.at(T0 + 61);
        rig.vendor.publish(FakeStream::closed_bar(T0, 1.0));
        socket.until("T0", bar_at(T0));
        // Listeners are sent to in order: a bar the socket hears, the panes hold.
        rig.vendor.publish(FakeStream::closed_bar(T0 + 60, 1.0));
        socket.until("T0 + 60", bar_at(T0 + 60));
        let heard: Vec<DataMessage> = std::iter::from_fn(|| rig.pipeline.try_recv()).collect();
        let bars = |id: u64| {
            heard
                .iter()
                .filter(|m| m.request_id() == Some(id) && bar_at(T0)(std::slice::from_ref(*m)))
                .count()
        };
        assert_eq!((bars(a.request_id()), bars(b.request_id())), (1, 1));
        let socket_bars = (socket.heard.iter())
            .filter(|m| bar_at(T0)(std::slice::from_ref(*m)))
            .count();
        assert_eq!(socket_bars, 1);
        assert_eq!(rig.vendor.asked().len(), 1, "streams");
        assert_eq!(rig.tape.loads("AAPL"), 1, "loads");
    }

    /// A first paint at [`T0`] (10:31 ET Tuesday) with no pane sized reads
    /// its newest 300 extended-hours bars, 100 past them and the warm-up
    /// sessions ending at the first, 1,000 bars at most: at 1m from 19:51 ET
    /// Monday; warmed over 2 sessions, from Friday's open but capped at 09:51
    /// ET Monday (Tuesday's 391 and Monday's last 609); at 5m (Tuesday's 79,
    /// Monday's 192 and Friday's last 129) from 09:15 ET Friday, warmed over
    /// 1 session from its 04:00 open.
    #[test]
    fn a_first_paint_reads_three_hundred_bars_and_their_warm_up() {
        let aapl = crate::it("equity:AAPL");
        let session = EquitySession::Extended;
        let (one, five) = (Timeframe::OneMinute, Timeframe::FiveMinute);
        let friday = T0 - 4 * 86_400;
        let warm = |warm| Paint { visible: 0, warm };
        assert_eq!(
            first_paint_from(&aapl, one, session, warm(0), T0),
            T0 - (14 * 3600 + 40 * 60)
        );
        assert_eq!(
            first_paint_from(&aapl, one, session, warm(2), T0),
            T0 - 86_400 - 40 * 60
        );
        assert_eq!(
            first_paint_from(&aapl, five, session, warm(0), T0),
            friday - (3600 + 16 * 60)
        );
        assert_eq!(
            first_paint_from(&aapl, five, session, warm(1), T0),
            friday - (6 * 3600 + 31 * 60)
        );
    }

    /// A pane's first paint asks for the bars its first viewport holds and
    /// [`WARM_BARS`], at every timeframe: a 900 px plot at 6 px a bar is 150,
    /// so 250.
    #[test]
    fn a_panes_first_paint_is_its_viewport_and_a_hundred_bars() {
        let aapl = crate::it("equity:AAPL");
        let session = EquitySession::Extended;
        let pane = Paint {
            visible: Paint::visible(900.0, 6.0),
            warm: 0,
        };
        assert_eq!(pane.visible, 150);
        let back =
            |tf, bars| hub::tail_start("AAPL", InstrumentClass::Equity, tf, session, bars, T0);
        let five = Timeframe::FiveMinute;
        assert_eq!(
            first_paint_from(&aapl, five, session, pane, T0),
            back(five, 150 + WARM_BARS)
        );
        let one = Timeframe::OneMinute;
        assert_eq!(
            first_paint_from(&aapl, one, session, pane, T0),
            back(one, 150 + WARM_BARS)
        );
    }

    /// A chart's reach ends three viewports of its own bars behind its first
    /// paint, at every intraday timeframe.
    #[test]
    fn a_reach_is_three_viewports_behind_the_first_paint() {
        let aapl = crate::it("equity:AAPL");
        let session = EquitySession::Extended;
        for word in ["1m", "5m", "15m", "30m", "1h", "4h"] {
            let tf = Timeframe::from_word(word).expect("a timeframe");
            let pane = Paint {
                visible: 197,
                warm: 0,
            };
            let first = first_paint_from(&aapl, tf, session, pane, T0);
            assert_eq!(
                reach_from(&aapl, tf, session, pane, T0),
                hub::tail_start("AAPL", InstrumentClass::Equity, tf, session, 3 * 197, first),
                "{word}"
            );
        }
    }

    /// A scroll-back past a year asks the vendor for older bars.
    #[test]
    fn a_scroll_back_past_a_year_still_reads() {
        let rig = Rig::new();
        let mut socket = rig.socket("equity:AAPL");
        socket.until("load", loaded);
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute)
            .session(EquitySession::Extended);
        let year = T0 - 365 * 86_400;
        rig.pipeline
            .load_deep_history(&key, 0, None, 400 * 1_440, None);
        until("read past a year", || {
            (rig.tape.asked.lock().unwrap().iter()).any(|(_, start)| *start < year)
        });
    }

    /// A daily chart's first year starts mid-session, a year before now: the
    /// day it starts in, where a scroll-back joins it, is neither missing nor
    /// twice, and a joiner is served each day once.
    #[test]
    fn a_daily_charts_reads_join_on_every_day_once() {
        let today = T0 - T0 % 86_400;
        let days: Vec<i64> = (1..900)
            .rev()
            .map(|k| today - k * 86_400)
            .filter(|t| (1..=5).contains(&((t / 86_400 + 4) % 7)))
            .collect();
        let rig = Rig::with(Tape {
            daily: days.iter().map(|t| (*t, 1.0)).collect(),
            ..Tape::default()
        });
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::Daily);
        let mut socket = rig.keyed(key.clone(), 0);
        socket.until("load", loaded);
        rig.pipeline.load_deep_history(&key, 0, None, 100, None);
        let older = |heard: &[DataMessage]| {
            heard.iter().any(
                |m| matches!(m, DataMessage::DeepHistory { bars, more: false, .. } if !bars.is_empty()),
            )
        };
        socket.until("older", older);
        let mut joiner = rig.keyed(key, 0);
        joiner.until("load", loaded);
        let Some(DataMessage::AtomicLoad { bars, .. }) = joiner.heard.first() else {
            panic!("no load first");
        };
        // Today's own bar is forming, off the minutes.
        let held: Vec<i64> = (bars.iter().map(|bar| bar.time))
            .filter(|t| *t < today)
            .collect();
        let edge = T0 - DAILY_HISTORY_DAYS * 86_400;
        assert!(held[0] < edge - 86_400, "{held:?}");
        let since: Vec<i64> = days.into_iter().filter(|t| *t >= held[0]).collect();
        assert_eq!(held, since);
    }

    /// A pane joining a live key is served its history from memory at once:
    /// no second load, no second stream.
    #[test]
    fn a_joiner_on_a_live_key_is_served_from_memory() {
        let rig = Rig::new();
        let mut first = rig.socket("equity:AAPL");
        first.until("liveness", live);
        let loads = rig.tape.loads("AAPL");
        let mut joiner = rig.socket("equity:AAPL");
        joiner.until("load", |heard| {
            heard.first().is_some_and(
                |m| matches!(m, DataMessage::AtomicLoad { bars, .. } if !bars.is_empty()),
            )
        });
        assert_eq!(rig.tape.loads("AAPL"), loads, "loads");
        rig.streams(1);
        assert_eq!(rig.vendor.asked().len(), 1, "streams");
    }

    /// The forming minute reads `closed: false` until its close arrives, each
    /// as the hub forwards it, named by its stream's provider.
    #[test]
    fn a_forming_minute_is_sent_open_and_its_close_closed() {
        let rig = Rig::new();
        let mut socket = rig.socket("equity:AAPL");
        socket.until("liveness", live);
        rig.streams(1);
        rig.at(T0 + 30);
        let mut forming = FakeStream::closed_bar(T0, 1.0);
        if let taji_brokerage::BarEvent::Live(snapshot) = &mut forming {
            snapshot.is_closed = false;
        }
        rig.vendor.publish(forming);
        socket.until("forming", bar_at(T0));
        rig.at(T0 + 61);
        rig.vendor.publish(FakeStream::closed_bar(T0, 2.0));
        let closes = |heard: &[DataMessage]| -> Vec<(rust_decimal::Decimal, bool, ProviderId)> {
            heard
                .iter()
                .filter_map(|m| match m {
                    DataMessage::BarUpdate {
                        snapshots,
                        provider,
                        ..
                    } => Some(
                        snapshots
                            .iter()
                            .filter(|s| s.bar.time == T0)
                            .map(|s| (s.bar.close, s.is_closed, *provider))
                            .collect::<Vec<_>>(),
                    ),
                    _ => None,
                })
                .flatten()
                .collect()
        };
        socket.until("the close", |heard| closes(heard).len() >= 2);
        let alpaca = taji_alpaca::provider();
        assert_eq!(
            closes(&socket.heard)[..2],
            [(d(1.0), false, alpaca), (d(2.0), true, alpaca)]
        );
    }

    /// A minute opening the next trading day is heard after the previous
    /// close it moves: Tuesday 2026-09-15's chart says Monday's close, and
    /// Wednesday's 09:30 ET minute comes after Tuesday's.
    #[test]
    fn a_bar_opening_the_next_day_follows_its_previous_close() {
        let tuesday = T0 - T0 % 86_400;
        let rig = Rig::with(Tape {
            daily: vec![(tuesday - 86_400, 99.0), (tuesday, 102.0)],
            ..Tape::default()
        });
        let closed = |close: f64| move |m: &DataMessage| matches!(m, DataMessage::PrevClose { prev_close: Some(c), .. } if *c == d(close));
        let mut socket = rig.socket("equity:AAPL");
        socket.until("Monday's close", |heard| heard.iter().any(closed(99.0)));
        rig.streams(1);
        let wednesday = tuesday + 86_400 + 13 * 3600 + 30 * 60;
        rig.at(wednesday + 61);
        rig.vendor.publish(FakeStream::closed_bar(wednesday, 1.0));
        socket.until("Wednesday's bar", bar_at(wednesday));
        let bar = socket
            .heard
            .iter()
            .position(|m| bar_at(wednesday)(std::slice::from_ref(m)));
        let close = socket.heard.iter().position(closed(102.0));
        assert!(
            close.zip(bar).is_some_and(|(close, bar)| close < bar),
            "Tuesday's close at {close:?}, Wednesday's bar at {bar:?}"
        );
    }

    /// A chart whose stream re-dials reads `disconnected` until the dial
    /// lands.
    #[test]
    fn a_dialing_stream_reads_disconnected_then_live() {
        let rig = Rig::new();
        let mut socket = rig.socket("equity:AAPL");
        socket.until("liveness", live);
        rig.streams(1);
        rig.vendor.announce(StreamStatus::Reconnecting);
        let reads = |state: LivenessState| {
            move |heard: &[DataMessage]| {
                heard.iter().rev().find_map(|m| match m {
                    DataMessage::LivenessUpdate { state, .. } => Some(*state),
                    _ => None,
                }) == Some(state)
            }
        };
        socket.until("disconnected", reads(LivenessState::Disconnected));
        rig.vendor.announce(StreamStatus::Connected);
        rig.vendor.publish(FakeStream::closed_bar(T0, 1.0));
        socket.until("live again", reads(LivenessState::Live));
    }

    /// A held feed that delivers nothing for [`SILENT_S`] in trading hours
    /// reads stale, not live, and live again with its next bar.
    #[test]
    fn a_held_feed_that_goes_silent_reads_stale_until_it_delivers() {
        let rig = Rig::new();
        let reads = |state: LivenessState| {
            move |heard: &[DataMessage]| {
                heard.iter().rev().find_map(|m| match m {
                    DataMessage::LivenessUpdate { state, .. } => Some(*state),
                    _ => None,
                }) == Some(state)
            }
        };
        let mut socket = rig.socket("equity:AAPL");
        socket.until("liveness", live);
        rig.streams(1);
        rig.at(T0 + 61);
        rig.vendor.publish(FakeStream::closed_bar(T0, 1.0));
        socket.until("T0", bar_at(T0));
        rig.at(T0 + 61 + SILENT_S + 1);
        socket.until("stale", reads(LivenessState::Stale));
        rig.vendor.publish(FakeStream::closed_bar(T0 + 60, 1.0));
        socket.until("live again", reads(LivenessState::Live));
    }

    /// No one holding a subscription ends its listener by the next tick; the
    /// subscription lingers, and coming back within [`LINGER_S`] is served
    /// from it: the hub is asked nothing more.
    #[test]
    fn a_revisit_within_the_linger_asks_the_hub_nothing() {
        let rig = Rig::new();
        let mut socket = rig.socket("equity:AAPL");
        socket.until("liveness", live);
        let loads = rig.tape.loads("AAPL");
        drop(socket.handle.take());
        socket.ends();
        let mut again = rig.socket("equity:AAPL");
        again.until("load", loaded);
        assert_eq!(rig.tape.loads("AAPL"), loads, "loads");
        rig.streams(1);
        assert_eq!(rig.vendor.asked().len(), 1, "streams");
    }

    /// A chart switching symbols on a provider full at its cap (Robinhood's
    /// [`taji_robinhood::mcp::MAX_SYMBOLS_PER_CALL`]) streams the new symbol
    /// from it within a sweep: the old symbol's subscription, no one holding
    /// it, gives its slot up rather than lingering.
    #[test]
    fn a_switch_on_a_full_capped_provider_streams_the_new_symbol() {
        let cap = taji_robinhood::mcp::MAX_SYMBOLS_PER_CALL;
        let rig = Rig::on(Tape::default(), None, taji_robinhood::provider());
        let mut held: Vec<Socket> = (0..cap)
            .map(|i| {
                let letter = |n: usize| char::from(b'A' + u8::try_from(n % 26).unwrap());
                rig.socket(&format!("equity:X{}{}", letter(i / 26), letter(i)))
            })
            .collect();
        for socket in &mut held {
            socket.until("liveness", live);
        }
        let mut switched = held.pop().unwrap();
        drop(switched.handle.take());
        switched.ends();
        let mut next = rig.socket("equity:AAPL");
        let sweep = std::time::Instant::now();
        next.until("AAPL live", live);
        // One sweep: the hub re-opens a refused hold at most 5 s apart.
        assert!(
            sweep.elapsed() <= Duration::from_secs(5),
            "{:?}",
            sweep.elapsed()
        );
        // Live is the hub's hold; its relay task asks the vendor after.
        until("the vendor asked for AAPL", || {
            (rig.vendor.asked().iter()).any(|(symbol, _)| symbol == "AAPL")
        });
    }

    /// Past [`LINGER_S`] an idle subscription is let go, and coming back
    /// reads the hub again.
    #[test]
    fn past_the_linger_a_revisit_asks_again() {
        let rig = Rig::new();
        let mut socket = rig.socket("equity:AAPL");
        socket.until("liveness", live);
        // The first load and its reach.
        rig.tape.read(2);
        drop(socket.handle.take());
        socket.ends();
        rig.at(T0 + LINGER_S + 1);
        until("the subscription let go", || !rig.vendor.left().is_empty());
        // Further back than the first load's reach, which the store holds now: only a
        // subscription let go reads it, a kept one greeting from memory.
        let asks = rig.tape.asks("AAPL");
        let mut again = rig.warmed("equity:AAPL", 20);
        again.until("load", loaded);
        until("revisit asking again", || rig.tape.asks("AAPL") != asks);
    }

    /// A chart open on a coarse tier with no pan, whose ask went out while its
    /// reach was queued (it held under a screen): the reach fills the screen,
    /// so the ask reads nothing past the reach.
    #[test]
    fn a_reach_filling_the_screen_answers_a_queued_ask_with_no_read() {
        let tf = Timeframe::from_word("1h").expect("a timeframe");
        let rig = Rig::with(Tape {
            since: Some(T0 - 60 * 86_400),
            ..Tape::default()
        });
        let key =
            SubscriptionKey::new(crate::it("equity:AAPL"), tf).session(EquitySession::Extended);
        let (sink, rx) = tokio::sync::mpsc::unbounded_channel();
        let paint = Paint {
            visible: 197,
            warm: 0,
        };
        let handle = rig
            .pipeline
            .subscribe_to(key.clone(), None, paint, Sink::Socket(sink));
        let mut socket = Socket {
            rx,
            heard: Vec::new(),
            handle: Some(handle),
        };
        socket.until("load", loaded);
        let Some(DataMessage::AtomicLoad { bars, .. }) = socket
            .heard
            .iter()
            .find(|m| matches!(m, DataMessage::AtomicLoad { .. }))
        else {
            panic!("a load");
        };
        let seen = bars.first().expect("a first paint").time;
        rig.pipeline
            .load_deep_history(&key, 0, None, 591, Some(seen));
        socket.until("the ask's answer", |heard| {
            heard.iter().any(|m| {
                matches!(
                    m,
                    DataMessage::DeepHistory {
                        scroll: true,
                        more: false,
                        ..
                    }
                )
            })
        });
        let reach = reach_from(key.symbol(), tf, key.session, paint, T0);
        let oldest = (rig.tape.asked.lock().unwrap().iter())
            .map(|(_, start)| *start)
            .min()
            .expect("reads");
        assert!(oldest >= reach - 86_400, "read {oldest}, the reach {reach}");
        assert!(
            socket.heard.iter().any(|m| matches!(
                m,
                DataMessage::DeepHistory { scroll: true, exhausted: false, bars, .. } if bars.is_empty()
            )),
            "answered empty, not the history's end"
        );
    }

    /// A scroll ask out when its series loads afresh (another pane's reload)
    /// is answered, empty, to the listeners that move to the new load: the
    /// ask went with the old load's task.
    #[test]
    fn a_reload_answers_the_scroll_ask_it_drops() {
        let rig = Rig::new();
        let mut socket = rig.socket("equity:AAPL");
        socket.until("load", loaded);
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute)
            .session(EquitySession::Extended);
        let asker = socket.handle.as_ref().expect("held").request_id();
        rig.pipeline.load_deep_history(&key, asker, None, 591, None);
        let _again = rig.pipeline.reload(key, Paint::default());
        socket.until("the ask's answer", |heard| {
            heard.iter().any(|m| {
                matches!(
                    m,
                    DataMessage::DeepHistory {
                        scroll: true,
                        more: false,
                        ..
                    }
                )
            })
        });
    }

    /// An adjusted pane held through a trade-day roll loads afresh: a split's
    /// ex-date leaves its held bars on the old basis.
    #[test]
    fn an_adjusted_pane_loads_afresh_at_the_trade_day_roll() {
        let rig = Rig::new();
        let (sink, rx) = tokio::sync::mpsc::unbounded_channel();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute)
            .session(EquitySession::Extended)
            .adjustment(Some(taji_types::Adjustment::SplitDividendSpinoff));
        let handle = rig
            .pipeline
            .subscribe_to(key, None, Paint::default(), Sink::Socket(sink));
        let mut socket = Socket {
            rx,
            heard: Vec::new(),
            handle: Some(handle),
        };
        let loads = |heard: &[DataMessage]| {
            (heard.iter())
                .filter(|m| matches!(m, DataMessage::AtomicLoad { .. }))
                .count()
        };
        socket.until("load", loaded);
        assert_eq!(loads(&socket.heard), 1);
        rig.at(T0 + 86_400);
        socket.until("a second load", |heard| loads(heard) == 2);
    }

    /// A scroll ask on a series no subscription holds is answered at once,
    /// empty and ended, to its asker.
    #[test]
    fn a_scroll_ask_on_no_subscription_answers_its_asker() {
        let rig = Rig::new();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute)
            .session(EquitySession::Extended);
        rig.pipeline.load_deep_history(&key, 41, None, 100, None);
        let mut answered = None;
        until("answer", || {
            if let Some(DataMessage::DeepHistory {
                scroll: true,
                more: false,
                request_id: 41,
                bars,
                ..
            }) = rig.pipeline.try_recv()
            {
                answered = Some(bars);
            }
            answered.is_some()
        });
        assert!(answered.is_some_and(|bars| bars.is_empty()));
    }

    /// Over [`IDLE_MAX`] idle subscriptions, the oldest is let go first.
    #[test]
    fn over_the_idle_count_the_oldest_idle_is_let_go() {
        let rig = Rig::new();
        let symbols = [
            "AAPL", "MSFT", "NVDA", "AMZN", "META", "GOOG", "TSLA", "AMD", "INTC",
        ];
        assert_eq!(symbols.len(), IDLE_MAX + 1);
        for (at, symbol) in (T0 + 1..).zip(symbols) {
            let mut socket = rig.warmed(&format!("equity:{symbol}"), 2);
            socket.until("load", loaded);
            drop(socket.handle.take());
            socket.ends();
            rig.at(at);
        }
        // A re-open finds its first load in the store; its tail and reach
        // still ask the vendor, which a kept subscription never does.
        let (intc, aapl) = (rig.tape.asks("INTC"), rig.tape.asks("AAPL"));
        rig.warmed("equity:INTC", 2).until("load", loaded);
        rig.warmed("equity:AAPL", 2).until("load", loaded);
        until("the oldest idle let go", || rig.tape.asks("AAPL") != aapl);
        assert_eq!(rig.tape.asks("INTC"), intc, "the newest idle was kept");
    }

    /// One pane's slow load must not hold another pane's live tail.
    #[test]
    fn a_slow_load_does_not_stall_another_panes_live_tail() {
        let rig = Rig::with(Tape {
            slow: Some("SLOW"),
            ..Tape::default()
        });
        let mut fast = rig.socket("equity:AAPL");
        fast.until("liveness", live);
        rig.streams(1);
        let mut slow = rig.socket("equity:SLOW");
        rig.at(T0 + 61);
        rig.vendor.publish(FakeStream::closed_bar(T0, 1.0));
        fast.until("T0", bar_at(T0));
        assert!(
            std::iter::from_fn(|| slow.rx.try_recv().ok())
                .all(|m| !matches!(m, DataMessage::AtomicLoad { .. })),
            "SLOW's load came first"
        );
    }

    /// One item's daily closes by date, any other read unserved.
    struct Closes(Vec<(&'static str, f64)>);

    #[async_trait::async_trait]
    impl HistoryPlane for Closes {
        async fn fetch(
            &self,
            ask: &Get,
            _: &Policy,
            _: &hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, ReadError> {
            if ask.product != DataProduct::Bars || ask.timeframe != Some(Timeframe::Daily) {
                return Err(ReadError::NotServed {
                    tried: Vec::new(),
                    product: ask.product,
                    class: None,
                    skipped: Vec::new(),
                    reason: "daily bars alone".into(),
                });
            }
            let bars: Vec<OHLCV> = (self.0.iter())
                .map(|(date, close)| minute(at(&format!("{date}T00:00:00Z")), *close, 1.0))
                .filter(|bar| ask.from.is_none_or(|from| bar.time >= from) && bar.time < ask.to)
                .collect();
            Ok(hub::bars_answer(ask, None, &bars))
        }
    }

    fn at(text: &str) -> i64 {
        text.parse::<jiff::Timestamp>().unwrap().as_second()
    }

    /// `key`'s [`PrevRead`] over `plane`.
    struct Said {
        key: SubscriptionKey,
        plane: Closes,
        prev: PrevRead,
    }

    impl Said {
        fn open(key: SubscriptionKey, plane: Closes) -> Self {
            Self {
                key,
                plane,
                prev: PrevRead::default(),
            }
        }

        /// What `event` sends, in order: each previous close read, and `None`
        /// for the event itself.
        async fn hear(&mut self, event: SeriesEvent) -> Vec<Option<Option<Decimal>>> {
            let sent = std::cell::RefCell::new(Vec::new());
            let send = |got| {
                sent.borrow_mut().push(match got {
                    Got::PrevClose(close) => Some(close),
                    _ => None,
                });
                true
            };
            let event = Got::Event(event, (None, None));
            assert!(self.prev.send(&self.plane, &self.key, event, &send).await);
            sent.into_inner()
        }
    }

    fn history(last: i64) -> SeriesEvent {
        SeriesEvent::History {
            bars: vec![minute(last, 1.0, 1.0)],
            minutes: Vec::new(),
            gaps: Vec::new(),
            segments: Vec::new(),
        }
    }

    /// The previous close a series sends is the close of the trading day
    /// before its newest bar's, read after its first load and again before
    /// the bar that opens the next trading day, by the view (2026-10-19 a
    /// Monday, EDT): AAPL's extended day at 04:00 ET and its 24h day at 20:00
    /// ET, ES's trade date at 18:00 ET, BTC's at 00:00 UTC; a minute of a day
    /// already read reads nothing; a switch from AAPL's RTH view to 24h after
    /// 20:00 ET is the 24h day's at once.
    #[test]
    fn a_series_previous_close_rolls_with_its_newest_bars_trading_day() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let stock = || Closes(vec![("2026-10-16", 99.0), ("2026-10-19", 102.0)]);
            let es = || Closes(vec![("2026-10-16", 6700.0), ("2026-10-19", 6750.0)]);
            let coin = || Closes(vec![("2026-10-18", 66000.0), ("2026-10-19", 67000.0)]);
            let rolls = [
                (
                    "equity:AAPL",
                    EquitySession::Extended,
                    stock(),
                    "2026-10-19T23:55:00Z",
                    "2026-10-20T08:00:00Z",
                    (99.0, 102.0),
                ),
                (
                    "equity:AAPL",
                    EquitySession::H24,
                    stock(),
                    "2026-10-19T23:55:00Z",
                    "2026-10-20T00:00:00Z",
                    (99.0, 102.0),
                ),
                (
                    "future:ESZ26",
                    EquitySession::Extended,
                    es(),
                    "2026-10-19T20:55:00Z",
                    "2026-10-19T22:00:00Z",
                    (6700.0, 6750.0),
                ),
                (
                    "crypto:BTC/USD",
                    EquitySession::Regular,
                    coin(),
                    "2026-10-19T23:55:00Z",
                    "2026-10-20T00:00:00Z",
                    (66000.0, 67000.0),
                ),
            ];
            for (item, session, plane, last, first, (before, after)) in rolls {
                let key =
                    SubscriptionKey::new(crate::it(item), Timeframe::OneMinute).session(session);
                let mut said = Said::open(key, plane);
                assert_eq!(
                    said.hear(history(at(last))).await,
                    [None, Some(Some(d(before)))],
                    "{item} {session:?}"
                );
                assert_eq!(
                    said.hear(SeriesEvent::Closed(minute(at(last), 1.0, 1.0)))
                        .await,
                    [None],
                    "{item} {session:?}: the same day"
                );
                assert_eq!(
                    said.hear(SeriesEvent::Closed(minute(at(first), 1.0, 1.0)))
                        .await,
                    [Some(Some(d(after))), None],
                    "{item} {session:?} at {first}: the new close before the bar"
                );
            }
            let aapl = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
            let mut regular = Said::open(aapl.clone().session(EquitySession::Regular), stock());
            assert_eq!(
                regular.hear(history(at("2026-10-19T19:59:00Z"))).await,
                [None, Some(Some(d(99.0)))]
            );
            let mut night = Said::open(aapl.session(EquitySession::H24), stock());
            assert_eq!(
                night.hear(history(at("2026-10-20T00:55:00Z"))).await,
                [None, Some(Some(d(102.0)))],
                "the 24h view's own day"
            );
        });
    }

    /// A re-read history whose older bar the vendor corrected sends that bar
    /// again, not only a bar new to the held history.
    #[test]
    fn a_re_read_history_re_sends_a_corrected_bar() {
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::Daily);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let hold = Arc::new(Hold);
        let mut sub = Sub {
            seat: 0,
            listeners: vec![Listener {
                request_id: 1,
                hold: Arc::downgrade(&hold),
                sink: Sink::Socket(tx),
            }],
            history: None,
            liveness: None,
            feed: None,
            fold: Fold::new(key.session),
            gaps: Vec::new(),
            segments: Vec::new(),
            partial: false,
            prev_close: None,
            asks: tokio::sync::mpsc::unbounded_channel().0,
            scrolls: 0,
            tasks: Vec::new(),
            idle: None,
            heard_at: 0,
            day: None,
            key,
        };
        let (main, _) = mpsc::channel();
        let sender = MessageSender::new(main, None);
        let plane: Arc<dyn HistoryPlane> = Arc::new(Closes(Vec::new()));
        let loaded = tokio::sync::mpsc::unbounded_channel().0;
        let days = |second: f64| {
            let day = at("2026-10-14T04:00:00Z");
            vec![
                minute(day, 1.0, 1.0),
                minute(day + 86_400, second, 1.0),
                minute(day + 2 * 86_400, 3.0, 1.0),
            ]
        };
        let history = |bars| SeriesEvent::History {
            bars,
            minutes: Vec::new(),
            gaps: Vec::new(),
            segments: Vec::new(),
        };
        let provider = (Some(taji_alpaca::provider()), None);
        for second in [2.0, 2.5] {
            sub.heard(&sender, history(days(second)), provider, (&plane, &loaded));
        }
        let mut heard = Vec::new();
        while let Ok(message) = rx.try_recv() {
            heard.push(message);
        }
        let corrected = days(2.5)[1];
        assert_eq!(bars_of(&heard).get(&corrected.time), Some(&corrected));
    }
}

/// The loop's two lanes, the pipeline's one wake per drain, and what the
/// intake merges.
#[cfg(test)]
mod lane_tests {
    use super::*;

    fn request() -> crate::wire::Request {
        crate::wire::Request {
            method: "GET".into(),
            path: "/read/ui".into(),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            pane: None,
        }
    }

    fn key() -> SubscriptionKey {
        SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute)
            .session(EquitySession::Extended)
    }

    fn snapshot(time: i64, close: f64, is_closed: bool) -> BarSnapshot {
        let px = |v: f64| taji_types::px::from_f64(v).unwrap();
        BarSnapshot {
            symbol: "AAPL".into(),
            timeframe: Timeframe::OneMinute,
            bar: OHLCV {
                time,
                open: px(100.0),
                high: px(close.max(100.0)),
                low: px(close.min(100.0)),
                close: px(close),
                volume: px(1.0),
                ..OHLCV::default()
            },
            is_closed,
        }
    }

    fn update(request_id: u64, snapshots: Vec<BarSnapshot>) -> DataMessage {
        DataMessage::BarUpdate {
            snapshots,
            request_id,
            key: key(),
            provider: taji_alpaca::provider(),
        }
    }

    fn forming(request_id: u64, time: i64, close: f64) -> DataMessage {
        update(request_id, vec![snapshot(time, close, false)])
    }

    fn closes(msg: &DataMessage) -> Vec<(i64, bool, Decimal)> {
        match msg {
            DataMessage::BarUpdate { snapshots, .. } => snapshots
                .iter()
                .map(|s| (s.bar.time, s.is_closed, s.bar.close))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Every variant's lane: the ones a caller blocks on ride the user lane.
    #[test]
    fn every_event_rides_its_lane() {
        let (reply, _answer) = mpsc::sync_channel(1);
        let (answer, _written) = mpsc::sync_channel(1);
        let desk = taji_types::DeskId::new();
        let user = [
            UserEvent::Wire {
                request: request(),
                reply,
            },
            UserEvent::Outlasted(1),
            UserEvent::VaultChanged,
            UserEvent::VaultDerived {
                derived: crate::entitlements::vault::Derived::Rekeyed(Ok(())),
                token: 1,
            },
            UserEvent::IndicatorChecked {
                desk,
                name: "x".into(),
                source: String::new(),
                note: String::new(),
                passed: Err(crate::wire::Reply::refusal(crate::wire::Code::Compile, "x")),
                answer,
            },
        ];
        let background = [
            UserEvent::PipelineReady,
            UserEvent::Asked,
            UserEvent::Trading(taji_trading::ModelEvent::Changed {
                path: "link".into(),
            }),
            UserEvent::Plugin(
                crate::plugin::PluginId(0),
                crate::plugin::Event(Box::new(())),
            ),
            UserEvent::PluginsMoved { charts: false },
            UserEvent::ReadinessMoved,
            UserEvent::TicketVerdict {
                account: "a".into(),
                token: 1,
                verdict: Err("no".into()),
                preview: None,
                asset: taji_trading::route::AssetFacts::default(),
            },
            UserEvent::FrozenWindowLoaded(FrozenWindowLoadedPayload {
                desk_id: desk,
                pane_id: 1,
                binding: taji_chart::ChartBinding::new(
                    crate::it("equity:AAPL"),
                    Timeframe::OneMinute,
                ),
                bars: Vec::new(),
                error: None,
            }),
            UserEvent::LinkCeremonyResult {
                outcome: crate::entitlements::CeremonyOutcome::Failed(
                    crate::wire::Code::Unreachable,
                ),
                token: 1,
            },
            UserEvent::LinkUrl("https://example.invalid".into()),
            UserEvent::DataSwitched,
            UserEvent::TradingWake(crate::trading::Wake::Rebind(1)),
            UserEvent::HeldAnswered,
        ];
        for event in &user {
            assert_eq!(event.lane(), Lane::User, "{event:?}");
        }
        for event in &background {
            assert_eq!(event.lane(), Lane::Background, "{event:?}");
        }
    }

    /// A user event waits on `users`, counted, with its marker on `events`
    /// ahead of what was posted after it.
    #[test]
    fn a_user_event_waits_on_its_lane_behind_one_marker() {
        let (wake, lanes) = wake_lanes();
        let (reply, _answer) = mpsc::sync_channel(1);
        wake.send_event(UserEvent::Wire {
            request: request(),
            reply,
        })
        .expect("the loop");
        wake.send_event(UserEvent::Trading(taji_trading::ModelEvent::Changed {
            path: "link".into(),
        }))
        .expect("the loop");
        assert!(matches!(lanes.users.try_recv(), Ok(UserEvent::Wire { .. })));
        assert!(lanes.users.try_recv().is_err());
        assert_eq!(lanes.asked.load(Ordering::SeqCst), 1);
        assert!(matches!(lanes.events.try_recv(), Ok(UserEvent::Asked)));
        assert!(matches!(lanes.events.try_recv(), Ok(UserEvent::Trading(_))));
        assert!(lanes.events.try_recv().is_err());
    }

    fn readies(lanes: &Lanes) -> usize {
        std::iter::from_fn(|| lanes.events.try_recv().ok())
            .filter(|event| matches!(event, UserEvent::PipelineReady))
            .count()
    }

    /// One wake per drain: a burst posts one, an intake re-arms it.
    #[test]
    fn a_burst_wakes_once_and_an_intake_rearms_the_wake() {
        let (wake, lanes) = wake_lanes();
        let (handle, sender) = PipelineHandle::fed(Some(wake));
        for i in 0..3 {
            sender.send(forming(1, 60 * i, 100.0)).expect("sent");
        }
        assert_eq!(readies(&lanes), 1);
        let mut heard = 0;
        handle.intake(|_| heard += 1);
        assert_eq!(heard, 3);
        sender.send(forming(1, 600, 100.0)).expect("sent");
        assert_eq!(readies(&lanes), 1, "the intake re-armed it");
    }

    /// The wake is re-armed before the drain reads: a message sent while it
    /// runs posts its own, so one landing after the last read never sleeps.
    #[test]
    fn a_message_sent_during_an_intake_still_wakes() {
        let (wake, lanes) = wake_lanes();
        let (handle, sender) = PipelineHandle::fed(Some(wake));
        sender.send(forming(1, 0, 100.0)).expect("sent");
        assert_eq!(readies(&lanes), 1);
        let late = sender.clone();
        let mut sent = false;
        handle.intake(|_| {
            if !sent {
                sent = true;
                late.send(forming(1, 60, 100.0)).expect("sent");
            }
        });
        assert_eq!(readies(&lanes), 1, "the late message woke the loop");
    }

    /// Two forming ticks of one bar on one subscription merge, the newer kept
    /// where the older stood, past another subscription's message.
    #[test]
    fn a_forming_tick_merges_over_its_own_last_forming_tick() {
        let mut backlog = VecDeque::new();
        assert!(!conflate_into(&mut backlog, forming(1, 60, 100.0)));
        assert!(!conflate_into(&mut backlog, forming(2, 60, 100.0)));
        assert!(conflate_into(&mut backlog, forming(1, 60, 101.0)));
        assert_eq!(backlog.len(), 2);
        assert_eq!(backlog[0].request_id(), Some(1));
        assert_eq!(
            closes(&backlog[0])[0].2,
            taji_types::px::from_f64(101.0).unwrap()
        );
    }

    /// A close, an envelope, a history, another subscription, another bar,
    /// or a last message past the scan: each appends.
    #[test]
    fn only_a_forming_tick_over_a_forming_tick_of_its_bar_merges() {
        let cases: Vec<(DataMessage, DataMessage)> = vec![
            (
                update(1, vec![snapshot(60, 100.0, true)]),
                forming(1, 60, 101.0),
            ),
            (
                forming(1, 60, 100.0),
                update(1, vec![snapshot(60, 101.0, true)]),
            ),
            (
                update(
                    1,
                    vec![snapshot(0, 100.0, true), snapshot(60, 100.0, false)],
                ),
                forming(1, 60, 101.0),
            ),
            (
                forming(1, 60, 100.0),
                update(
                    1,
                    vec![snapshot(0, 100.0, true), snapshot(60, 101.0, false)],
                ),
            ),
            (
                DataMessage::HistoricalExtension {
                    bars: vec![snapshot(60, 100.0, false).bar],
                    request_id: 1,
                    key: key(),
                },
                forming(1, 60, 101.0),
            ),
            (forming(2, 60, 100.0), forming(1, 60, 101.0)),
            (forming(1, 0, 100.0), forming(1, 60, 101.0)),
        ];
        for (case, (held, next)) in cases.into_iter().enumerate() {
            let mut backlog = VecDeque::from([held]);
            assert!(!conflate_into(&mut backlog, next), "case {case}");
            assert_eq!(backlog.len(), 2, "case {case}");
        }
        // The subscription's last message is more than the scan back.
        let mut backlog = VecDeque::from([forming(1, 60, 100.0)]);
        for i in 0..CONFLATE_SCAN as u64 {
            backlog.push_back(forming(10 + i, 60, 100.0));
        }
        assert!(!conflate_into(&mut backlog, forming(1, 60, 101.0)));
        // A newer message on its subscription, not a forming tick, stands
        // between: the earlier tick is never reached.
        let mut backlog = VecDeque::from([
            forming(1, 60, 100.0),
            DataMessage::Gaps {
                gaps: Vec::new(),
                request_id: 1,
                key: key(),
            },
        ]);
        assert!(!conflate_into(&mut backlog, forming(1, 60, 101.0)));
        assert_eq!(backlog.len(), 3);
    }

    /// A reach's chunks landed before a turn applies them are one message,
    /// oldest bars first, past another subscription's message, the last
    /// chunk's `more` and `exhausted` kept; a refused chunk, another source or
    /// a scroll-back's chunk onto a reach's appends.
    #[test]
    fn landed_chunks_of_a_reach_merge_into_one_apply() {
        let chunk = |times: std::ops::Range<i64>, more: bool, source, refused: Option<&str>| {
            DataMessage::DeepHistory {
                bars: times
                    .step_by(60)
                    .map(|t| snapshot(t, 100.0, true).bar)
                    .collect(),
                exhausted: !more,
                refused: refused.map(str::to_string),
                scroll: false,
                more,
                source,
                request_id: 1,
                key: key(),
            }
        };
        let alpaca = BarSource::Provider(taji_alpaca::provider());
        let mut backlog = VecDeque::new();
        assert!(!conflate_into(
            &mut backlog,
            chunk(600..1_200, true, alpaca, None)
        ));
        assert!(!conflate_into(&mut backlog, forming(2, 60, 100.0)));
        assert!(conflate_into(
            &mut backlog,
            chunk(0..600, true, alpaca, None)
        ));
        assert!(conflate_into(
            &mut backlog,
            chunk(-600..0, false, alpaca, None)
        ));
        assert_eq!(backlog.len(), 2);
        let DataMessage::DeepHistory {
            bars,
            exhausted,
            more,
            ..
        } = &backlog[0]
        else {
            panic!("a reach's chunks");
        };
        let times: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
        assert_eq!(times, (-600..1_200).step_by(60).collect::<Vec<_>>());
        assert_eq!((*exhausted, *more), (true, false));

        let mut scroll = chunk(-600..0, true, alpaca, None);
        if let DataMessage::DeepHistory { scroll: asked, .. } = &mut scroll {
            *asked = true;
        }
        for next in [
            chunk(-600..0, true, alpaca, Some("refused")),
            chunk(-600..0, true, BarSource::Store, None),
            scroll,
        ] {
            let mut backlog = VecDeque::from([chunk(0..600, true, alpaca, None)]);
            assert!(!conflate_into(&mut backlog, next));
            assert_eq!(backlog.len(), 2);
        }
    }
}
