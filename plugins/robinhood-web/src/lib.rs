//! Robinhood on the web credential, data only: the md socket the web app reads
//! ([`dxlink`]) and the market-data REST reads, behind [`client`]'s fence.
//!
//! [`RhWebStream`] is one login's one socket: every subscription multiplexed
//! on it, dialled by the first and closed once no consumer is left, each held
//! one sent again on a redial, a channel's again when it alone errs, once a
//! connection. Bars are the vendor's own 1m `Candle`, each row sent forming
//! and a minute's last row sent closed by the next minute's first. A row is the whole bar, so the minute forming at subscribe closes
//! as the vendor's too, which the hub's promotion of it would not; quotes,
//! prints, an option's greeks and summary, and a book's orders go out as the
//! vendor's own rows. Nothing
//! replays across a redial: a minute missed is history's to fill.
//!
//! History is the same socket's `Candle` snapshots, the only history the web app
//! asks for, on [`Kind::History`]'s channel ([`HistoricalData::get_bars`]): one
//! `add` from the read's start per `eventSymbol`, however many reads wait on
//! it, answered once the snapshot ends and removed with the `add` repeated. A
//! pending read holds the socket as a subscription does; a drop fails it, and
//! a redial sends it again only if it was asked while the socket was down.
//!
//! An underlying's option statistics ([`RhWebStream::option_stats`]) are a
//! read of the same kind: its `{type=optstat}` `Configuration` row, one row
//! its whole snapshot on [`Kind::Configuration`]'s channel, beside its daily
//! candles, whose `impVolatility` is the day's IV.

#![forbid(unsafe_code)]

pub mod client;
pub mod dxlink;
mod offer;
pub mod source;
mod window;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use taji_plugin::vendor::brokerage::data_request::{continuous_rank, dated_future_id, future_root};
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::traits::{HistoricalData, LiveStream};
use taji_plugin::vendor::brokerage::{
    BarEvent, BrokerageError, EquitySession, Instrument, InstrumentClass, OptionRight,
    StreamStatus, Subject,
};
use taji_plugin::vendor::types::{Adjustment, BarSnapshot, OHLCV, Timeframe, enforce_canonical};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::time::Instant;

use client::{SPENT, WebClient};
use dxlink::{Conn, Entry, Flags, Frame, Kind, Lost, ROOT_SERIES, Series};

/// The plugin a binary composes: `taji::Kernel::new().add(taji_robinhood_web::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    /// The window's sidecar is registered with the switch off too, as the manifest declares it.
    fn build(&self, b: &mut taji_plugin::Build) {
        let on = std::env::var_os("TAJI_ROBINHOOD_WINDOW").is_some_and(|v| v == "1");
        let dir = taji_plugin::state_dir().join("robinhood-window");
        let window = Arc::new(window::Shared::new(b.sidecar("window"), dir, on));
        b.source(move || {
            if window.on() {
                source::RobinhoodWeb::windowed(window.clone())
            } else {
                source::RobinhoodWeb::default()
            }
        });
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

/// The id this plugin registers its source under.
pub const ID: &str = "robinhood-web";

/// The provider [`ID`] names.
#[must_use]
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

/// Events one fan-out buffers per consumer: a quote channel runs 4 a second.
const DEPTH: usize = 1024;

const BASE_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// A session this long stayed up: the next drop starts the backoff over.
const STABLE_SESSION: Duration = Duration::from_secs(60);

/// How often a session lets go of the fan-outs no consumer holds: a consumer
/// leaves by dropping its receiver, which tells the stream nothing.
const PRUNE: Duration = Duration::from_secs(5);

/// A history read with no row this long fails: the snapshot stalled.
pub const HISTORY_IDLE: Duration = Duration::from_secs(30);

type BoxFut<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

/// What a subscription reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feed {
    Quotes,
    /// `Trade`, and an equity's `TradeETH` beside it.
    Trades,
    Bars,
    /// A book's orders, each row one order ([`book_source`]).
    Depth,
    /// An option's IV and greeks.
    Greeks,
    /// A day's open, high, low and close, an option's open interest.
    Summary,
    /// An underlying's IV and call/put volume.
    Underlying,
    /// Each expiration's IV.
    Series,
}

/// One tick consumer's event.
#[derive(Debug, Clone)]
pub enum Tick {
    /// One `FEED_DATA` frame's rows for the symbol, the vendor's own objects
    /// in its order: one slot per frame, so a snapshot of any size fits.
    Rows(Vec<Value>),
    /// The last: why the subscription ended.
    Ended(Lost),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Sub {
    feed: Feed,
    symbol: String,
}

enum Fan {
    Ticks(broadcast::Sender<Tick>),
    Bars {
        tx: broadcast::Sender<BarEvent>,
        /// The item's [`Subject::key`], each bar's symbol.
        key: String,
        /// The newest minute sent: an older row revises a minute the hub
        /// already closed.
        newest: i64,
        /// The newest minute's last row since the socket last dialled: a
        /// `Candle` row is the whole bar, so this is the close the next
        /// minute's first row sends. A redial forgets it: rows were missed.
        last: Option<OHLCV>,
    },
}

impl Fan {
    fn held(&self) -> bool {
        match self {
            Self::Ticks(tx) => tx.receiver_count() > 0,
            Self::Bars { tx, .. } => tx.receiver_count() > 0,
        }
    }

    /// A tick consumer hears why; a bar consumer hears its channel close and
    /// reads why off [`LiveStream::ended`].
    fn lapse(&self, why: &Lost) {
        if let Self::Ticks(tx) = self {
            let _ = tx.send(Tick::Ended(why.clone()));
        }
    }
}

/// The `source` a class's book is subscribed off, `None` for no book:
/// Nasdaq TotalView for an equity, the web app's `AGGREGATE` for a pair and CME
/// Globex for a future (measured 2026-11-06).
#[must_use]
pub const fn book_source(class: InstrumentClass) -> Option<&'static str> {
    match class {
        InstrumentClass::Equity => Some("NTV"),
        InstrumentClass::Crypto => Some("AGGREGATE"),
        InstrumentClass::Future => Some("GLBX"),
        _ => None,
    }
}

/// A subscription's entries, a candle's from `from_ms`.
fn entries(sub: &Sub, series: Series, from_ms: i64) -> Vec<Entry> {
    let class = series.class();
    match sub.feed {
        Feed::Quotes => vec![Entry::new(Kind::Quote, &sub.symbol)],
        Feed::Trades if class == InstrumentClass::Equity => vec![
            Entry::new(Kind::Trade, &sub.symbol),
            Entry::new(Kind::TradeEth, &sub.symbol),
        ],
        Feed::Trades => vec![Entry::new(Kind::Trade, &sub.symbol)],
        Feed::Bars => Entry::candles(&sub.symbol, series, Timeframe::OneMinute, from_ms)
            .into_iter()
            .collect(),
        Feed::Depth => (book_source(class).map(|source| Entry::order(&sub.symbol, source)))
            .into_iter()
            .collect(),
        Feed::Greeks => vec![Entry::new(Kind::Greeks, &sub.symbol)],
        Feed::Summary => vec![Entry::new(Kind::Summary, &sub.symbol)],
        Feed::Underlying => vec![Entry::new(Kind::Underlying, &sub.symbol)],
        Feed::Series => vec![Entry::new(Kind::Series, &sub.symbol)],
    }
}

/// The start of the current minute in epoch ms: a candle subscription's
/// `fromTime`, so its snapshot is the forming minute alone.
fn this_minute_ms() -> i64 {
    taji_plugin::clock::now().as_second().div_euclid(60) * 60_000
}

pub(crate) enum Control {
    Add(Vec<Entry>),
    Remove(Vec<Entry>),
}

struct Held {
    fan: Fan,
    series: Series,
    /// What the vendor holds for it, as last sent: a `remove` repeats it.
    entries: Vec<Entry>,
}

/// One history read's answer, the vendor's rows of its own `[from, to)` in
/// epoch seconds.
struct Waiter {
    from: i64,
    to: i64,
    tx: oneshot::Sender<Result<Vec<Value>, BrokerageError>>,
}

/// One `eventSymbol`'s snapshot in flight.
struct Pending {
    /// The `add` last sent; its `remove` repeats it.
    entry: Entry,
    /// Each bar's row by its start: a revision replaces it. An `optstat`'s
    /// one row at 0.
    rows: BTreeMap<i64, Value>,
    /// Whether this `add`'s snapshot has begun: rows and an end before it are
    /// a previous one's.
    begun: bool,
    waiters: Vec<Waiter>,
    last_row: Instant,
}

impl Pending {
    fn fail(self, why: &dyn Fn() -> BrokerageError) {
        for waiter in self.waiters {
            let _ = waiter.tx.send(Err(why()));
        }
    }

    fn new(entry: Entry, waiters: Vec<Waiter>) -> Self {
        Self {
            entry,
            rows: BTreeMap::new(),
            begun: false,
            waiters,
            last_row: Instant::now(),
        }
    }

    /// Each read the snapshot reached back to answered; those from earlier
    /// are the next snapshot's, from the earliest of them. An `optstat`'s
    /// row answers every read.
    fn answer(self) -> Option<Self> {
        let Self {
            entry,
            rows,
            waiters,
            ..
        } = self;
        let Some((from_ms, instrument)) = entry.candle else {
            for waiter in waiters {
                let _ = waiter.tx.send(Ok(rows.values().cloned().collect()));
            }
            return None;
        };
        let (reached, earlier): (Vec<Waiter>, Vec<Waiter>) = waiters
            .into_iter()
            .partition(|waiter| waiter.from.saturating_mul(1000) >= from_ms);
        for waiter in reached {
            let bars = rows.range(waiter.from..waiter.to);
            let _ = waiter
                .tx
                .send(Ok(bars.map(|(_, row)| row.clone()).collect()));
        }
        let from = earlier.iter().map(|waiter| waiter.from).min()?;
        let entry = Entry {
            candle: Some((from.saturating_mul(1000), instrument)),
            ..entry
        };
        Some(Self::new(entry, earlier))
    }
}

#[derive(Default)]
struct State {
    subs: HashMap<Sub, Held>,
    /// History and `optstat` reads by `eventSymbol`.
    history: HashMap<String, Pending>,
    /// The running session's id and orders: a closed one's successor is new.
    session: Option<(u64, mpsc::UnboundedSender<Control>)>,
    next: u64,
    ended: Option<Lost>,
}

impl State {
    /// Whether a consumer still wants the socket.
    fn wanted(&self) -> bool {
        !self.subs.is_empty() || !self.history.is_empty()
    }

    /// `entries` added at the vendor: on the running session, else on one
    /// dialled now, which sends what is held once up. A window's session is
    /// its orders alone, which the window task reads.
    fn add(&mut self, inner: &Arc<Inner>, entries: Vec<Entry>) {
        if self.session.is_some() {
            self.order(Control::Add(entries));
            return;
        }
        let id = self.next;
        self.next += 1;
        match &inner.transport {
            Transport::Socket(_) => {
                let (control, orders) = mpsc::unbounded_channel();
                self.session = Some((id, control));
                tokio::spawn(session_loop(inner.clone(), id, orders));
            }
            Transport::Window(end) => {
                self.session = Some((id, end.orders.clone()));
                self.order(Control::Add(entries));
            }
        }
    }

    fn order(&self, order: Control) {
        if let Some((_, control)) = &self.session {
            let _ = control.send(order);
        }
    }

    fn remove(&self, entries: Vec<Entry>) {
        self.order(Control::Remove(entries));
    }

    /// Every read on `channel` (every channel's for `None`) fails with `why`.
    fn fail_history(&mut self, channel: Option<u64>, why: &dyn Fn() -> BrokerageError) {
        let on = |pending: &Pending| channel.is_none_or(|c| pending.entry.kind.channel() == c);
        for (_, pending) in self.history.extract_if(|_, pending| on(pending)) {
            pending.fail(why);
        }
    }
}

/// What an ended stream answers a new read.
fn refusal(why: &Lost) -> BrokerageError {
    if why.spent() {
        BrokerageError::Auth(SPENT.into())
    } else {
        BrokerageError::Provider(format!("the robinhood-web stream ended: {why}"))
    }
}

/// The window task's end of a window stream: where its subscriptions are
/// ordered, and why the window is down while it is.
pub(crate) struct WindowEnd {
    pub orders: mpsc::UnboundedSender<Control>,
    pub down: Arc<Mutex<Option<String>>>,
}

/// What carries a stream: its own md socket over a login, or the Legend
/// window, which has no login.
enum Transport {
    Socket(Arc<WebClient>),
    Window(WindowEnd),
}

pub(crate) struct Inner {
    transport: Transport,
    /// Every subscription under ONE lock: whether one is new and whether the
    /// socket runs is one decision.
    state: Mutex<State>,
    status: broadcast::Sender<StreamStatus>,
    keepalive: broadcast::Sender<()>,
}

/// One login's md socket.
pub struct RhWebStream(Arc<Inner>);

impl std::fmt::Debug for RhWebStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RhWebStream").finish_non_exhaustive()
    }
}

fn locked<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl RhWebStream {
    /// The socket over `client`; nothing dials until the first subscription.
    #[must_use]
    pub fn new(client: Arc<WebClient>) -> Self {
        Self::over(Transport::Socket(client))
    }

    fn windowed(&self) -> bool {
        matches!(self.0.transport, Transport::Window(_))
    }

    fn over(transport: Transport) -> Self {
        Self(Arc::new(Inner {
            transport,
            state: Mutex::default(),
            status: broadcast::channel(16).0,
            keepalive: broadcast::channel(16).0,
        }))
    }

    /// The socket's client; a window stream has none.
    #[must_use]
    pub fn client(&self) -> Option<&Arc<WebClient>> {
        match &self.0.transport {
            Transport::Socket(client) => Some(client),
            Transport::Window(_) => None,
        }
    }

    /// The `stream` row: the distinct symbols the socket carries now. Robinhood
    /// states no per-socket symbol limit and none is measured, so no quota.
    #[must_use]
    pub fn spend(&self) -> Spend {
        let state = locked(&self.0.state);
        // A root series' prints ride `/MNQ:XCME{cfmc=category}`: still `/MNQ:XCME`.
        let carried: HashSet<&str> = (state.subs.keys())
            .map(|sub| sub.symbol.split('{').next().unwrap_or_default())
            .collect();
        Spend::symbols(carried.len(), None)
            .as_scope("stream", &["bars", "quotes", "trades", "depth"])
    }

    /// `item` as the md socket spells it (`AAPL`, `SPX`, `.SPXW261104C7690`,
    /// `BTC/USD:CXBITS`, `/MNQZ26:XCME`), off its typed form alone, and the
    /// series its candles are asked as. A future's names its exchange, held
    /// once [`WebClient::futures_product`] read its root; a front continuous
    /// is its root's series (`/MNQ:XCME`), as the web app charts it, and
    /// `/MNQ` through the window, which charts no dated contract.
    ///
    /// # Errors
    /// [`BrokerageError::Unsupported`] for an item with no spelling, a later
    /// continuous rank, or a future whose root's product is unread.
    pub fn spell(&self, item: &Subject) -> Result<(String, Series), BrokerageError> {
        let none =
            || BrokerageError::Unsupported(format!("robinhood-web has no md spelling for {item}"));
        let exchange = |root: &str| {
            let client = self.client().ok_or_else(|| {
                BrokerageError::Unsupported(
                    "robinhood-web's window charts a future's front continuous alone".into(),
                )
            })?;
            client.exchange_of(root).ok_or_else(|| {
                BrokerageError::Unsupported(format!(
                    "robinhood-web: read /{root}'s instrument first"
                ))
            })
        };
        let instrument = match item {
            Subject::Instrument(instrument) => instrument,
            Subject::Continuous { spelling } => {
                if continuous_rank(spelling) != Some(0) {
                    return Err(BrokerageError::Unsupported(format!(
                        "{item}: only the front contract trades; pick a dated contract"
                    )));
                }
                let root = future_root(spelling).ok_or_else(none)?;
                // The window has no client to read the exchange; its tap keys Legend's `/ROOT:EXCH` rows by root.
                if self.windowed() {
                    return Ok((format!("/{root}"), Series::FuturesRoot));
                }
                return Ok((format!("/{root}:{}", exchange(root)?), Series::FuturesRoot));
            }
            _ => return Err(none()),
        };
        let spelled = match instrument {
            Instrument::Equity { symbol } => symbol.clone(),
            Instrument::Index { symbol } => symbol.trim_start_matches('$').to_string(),
            Instrument::Option {
                root,
                expiry,
                strike,
                right,
            } => format!(
                ".{root}{:02}{:02}{:02}{}{}",
                expiry.year() % 100,
                expiry.month(),
                expiry.day(),
                match right {
                    OptionRight::Call => 'C',
                    OptionRight::Put => 'P',
                },
                strike.normalize()
            ),
            // Every pair Robinhood lists is in USD; `CXBITS` is measured on BTC.
            Instrument::Crypto { pair } => match pair.split_once('/') {
                Some((base, "USD")) => format!("{base}/USD:CXBITS"),
                _ => return Err(none()),
            },
            Instrument::Future { root, year, month } => {
                format!(
                    "/{}:{}",
                    dated_future_id(root, *year, *month),
                    exchange(root)?
                )
            }
            _ => return Err(none()),
        };
        Ok((spelled, Series::Instrument(instrument.class())))
    }

    /// Every subscription lapses with `why` and the socket closes; a later
    /// one is refused.
    pub fn end(&self, why: &str) {
        end(&self.0, Lost::Over(why.to_string()));
    }

    /// `item`'s [`Self::spell`], a future's root's product read first: the
    /// one home of that read.
    ///
    /// # Errors
    /// As [`Self::spell`], and a root no product names.
    async fn spelled(&self, item: &Subject) -> Result<(String, Series), BrokerageError> {
        if let (Some(root), Some(client)) = (root_of(item), self.client()) {
            client.futures_product(root).await?;
        }
        self.spell(item)
    }

    /// `feed` for `item` as the vendor's own rows; a last [`Tick::Ended`]
    /// says why it ended. A front continuous's prints and day figures are its
    /// root series' `Trade` and `Summary` (`/MNQ:XCME{cfmc=category}`), as the
    /// web app asks them.
    ///
    /// # Errors
    /// [`Feed::Bars`] (which [`LiveStream::subscribe_bars`] serves), a
    /// continuous's quotes or book (its contract's), a book of a class with
    /// none, an item the socket has no spelling for, a root no product names,
    /// or an ended stream.
    pub async fn subscribe_ticks(
        &self,
        feed: Feed,
        item: &Subject,
    ) -> Result<broadcast::Receiver<Tick>, BrokerageError> {
        let mut rxs = self.subscribe_ticks_all(&[(feed, item)]).await?;
        Ok(rxs.remove(0))
    }

    /// Each of `asks` as [`Self::subscribe_ticks`] does, in order, the new
    /// ones sent to the vendor together: one `FEED_SUBSCRIPTION` per channel,
    /// not per entry.
    ///
    /// # Errors
    /// As [`Self::subscribe_ticks`], on the first of `asks` it refuses.
    pub async fn subscribe_ticks_all(
        &self,
        asks: &[(Feed, &Subject)],
    ) -> Result<Vec<broadcast::Receiver<Tick>>, BrokerageError> {
        if self.windowed() {
            return Err(BrokerageError::Unsupported(
                "robinhood-web's window streams 1m bars alone".into(),
            ));
        }
        let mut subs = Vec::with_capacity(asks.len());
        for &(feed, item) in asks {
            if feed == Feed::Bars {
                return Err(BrokerageError::Unsupported(
                    "robinhood-web streams bars through subscribe_bars".into(),
                ));
            }
            if matches!(item, Subject::Continuous { .. })
                && !matches!(feed, Feed::Trades | Feed::Summary)
            {
                return Err(BrokerageError::Unsupported(format!(
                    "{item}: its quotes and book are its contract's; read its instrument"
                )));
            }
            if feed == Feed::Depth && item.class().and_then(book_source).is_none() {
                return Err(BrokerageError::Unsupported(format!(
                    "robinhood-web streams no book for {item}"
                )));
            }
            let (symbol, series) = self.spelled(item).await?;
            let symbol = match series {
                Series::FuturesRoot => format!("{symbol}{{{ROOT_SERIES}}}"),
                Series::Instrument(_) => symbol,
            };
            subs.push((Sub { feed, symbol }, series, None));
        }
        let rxs = self.attach(subs)?;
        Ok(rxs
            .into_iter()
            .map(|rx| match rx {
                Rx::Ticks(rx) => rx,
                Rx::Bars(_) => unreachable!("a tick feed fans out ticks"),
            })
            .collect())
    }

    /// The receiver for each of `subs` (a bars key with it), subscribed at
    /// the vendor when new, all the new in one add (a held book's snapshot
    /// asked again), and the socket dialled when the first is. Under the
    /// lock, so a prune never takes a fan-out before its consumer holds it.
    fn attach(&self, subs: Vec<(Sub, Series, Option<String>)>) -> Result<Vec<Rx>, BrokerageError> {
        let mut state = locked(&self.0.state);
        if let Some(why) = &state.ended {
            return Err(refusal(why));
        }
        if self.windowed() {
            // A bars sub no consumer holds is not the window's one symbol: let it go first, as `prune` would.
            let idle: Vec<Sub> = (state.subs.iter())
                .filter(|(held, h)| held.feed == Feed::Bars && !h.fan.held())
                .filter(|(held, _)| subs.iter().all(|(sub, ..)| sub != *held))
                .map(|(held, _)| held.clone())
                .collect();
            let removed: Vec<Entry> = (idle.iter())
                .filter_map(|sub| state.subs.remove(sub))
                .flat_map(|held| held.entries)
                .collect();
            if !removed.is_empty() {
                state.remove(removed);
            }
        }
        let other = |sub: &Sub| {
            (state.subs.keys()).any(|held| held.feed == Feed::Bars && held.symbol != sub.symbol)
        };
        if self.windowed() && subs.iter().any(|(sub, ..)| other(sub)) {
            return Err(BrokerageError::Provider(
                "robinhood-web's window streams one symbol at a time".into(),
            ));
        }
        let mut rxs = Vec::with_capacity(subs.len());
        let mut added = Vec::new();
        for (sub, series, bars) in subs {
            if let Some(held) = state.subs.get(&sub) {
                rxs.push(match &held.fan {
                    Fan::Ticks(tx) => Rx::Ticks(tx.subscribe()),
                    Fan::Bars { tx, .. } => Rx::Bars(tx.subscribe()),
                });
                // dxFeed snapshots a book only on a new subscription, and a
                // book built from deltas alone is wrong.
                if sub.feed == Feed::Depth {
                    let entries = held.entries.clone();
                    state.remove(entries.clone());
                    state.add(&self.0, entries);
                }
                continue;
            }
            let (fan, rx) = match bars {
                Some(key) => {
                    let tx = broadcast::channel(DEPTH).0;
                    let rx = Rx::Bars(tx.subscribe());
                    let fan = Fan::Bars {
                        tx,
                        key,
                        newest: i64::MIN,
                        last: None,
                    };
                    (fan, rx)
                }
                None => {
                    let tx = broadcast::channel(DEPTH).0;
                    let rx = Rx::Ticks(tx.subscribe());
                    (Fan::Ticks(tx), rx)
                }
            };
            let entries = entries(&sub, series, this_minute_ms());
            added.extend(entries.iter().cloned());
            state.subs.insert(
                sub,
                Held {
                    fan,
                    series,
                    entries,
                },
            );
            rxs.push(rx);
        }
        if !added.is_empty() {
            state.add(&self.0, added);
        }
        Ok(rxs)
    }

    /// `sub` goes, and the socket with it when it was the last.
    fn detach(&self, sub: &Sub) {
        let mut state = locked(&self.0.state);
        let Some(held) = state.subs.remove(sub) else {
            return;
        };
        if state.wanted() {
            state.remove(held.entries);
        } else {
            state.session = None;
        }
    }

    /// `symbol`'s `timeframe` candles over `[start, end)` (epoch seconds) off
    /// one snapshot from `start` ([`Self::snapshot`]).
    fn history(
        &self,
        (symbol, series): (String, Series),
        timeframe: Timeframe,
        (start, end): (i64, i64),
    ) -> Asked {
        let entry = history_entry((&symbol, series), timeframe, start)?;
        self.snapshot(entry, (start, end))
    }

    /// `item`'s option statistics, the vendor's rows: its `optstat` row where
    /// `now` (`None` where none came within [`HISTORY_IDLE`]), and its daily
    /// candles over `[start, end)` (epoch seconds).
    ///
    /// # Errors
    /// An item the socket has no spelling for, an ended stream, or a
    /// snapshot that failed.
    pub async fn option_stats(
        &self,
        item: &Subject,
        (start, end): (i64, i64),
        now: bool,
    ) -> Result<OptionStats, BrokerageError> {
        if self.windowed() {
            return Err(BrokerageError::Unsupported(
                "robinhood-web's window reads no option statistics".into(),
            ));
        }
        let (symbol, series) = self.spelled(item).await?;
        let daily = history_entry((&symbol, series), Timeframe::Daily, start)?;
        let optstat = now.then(|| Entry::optstat(&symbol));
        let asked: Vec<Entry> = optstat.iter().chain([&daily]).cloned().collect();
        let candles = taken(self.snapshot(daily, (start, end)));
        let optstat = async {
            match optstat {
                Some(entry) => Ok(taken(self.snapshot(entry, (start, end)))
                    .await?
                    .into_iter()
                    .next()),
                None => Ok::<_, BrokerageError>(None),
            }
        };
        let (optstat, daily) = tokio::join!(optstat, candles);
        Ok(OptionStats {
            asked,
            optstat: optstat?,
            daily: daily?,
        })
    }

    /// One snapshot of `entry` answering `[start, end)` (epoch seconds),
    /// joined to the one in flight for the same `eventSymbol`: one from as
    /// early answers it, a later one is sent once it ends.
    fn snapshot(&self, entry: Entry, (start, end): (i64, i64)) -> Asked {
        let (tx, rx) = oneshot::channel();
        let waiter = Waiter {
            from: start,
            to: end,
            tx,
        };
        let mut state = locked(&self.0.state);
        if let Some(why) = &state.ended {
            return Err(refusal(why));
        }
        match state.history.get_mut(&entry.symbol) {
            Some(pending) => pending.waiters.push(waiter),
            None => {
                let pending = Pending::new(entry.clone(), vec![waiter]);
                state.history.insert(entry.symbol.clone(), pending);
                state.add(&self.0, vec![entry]);
            }
        }
        Ok(rx)
    }
}

impl RhWebStream {
    /// The stream the window task at `end` carries.
    pub(crate) fn window(end: WindowEnd) -> Self {
        Self::over(Transport::Window(end))
    }

    /// The one bars symbol held, which the window's chart should show.
    pub(crate) fn wanted_bars(&self) -> Option<String> {
        (locked(&self.0.state).subs.keys())
            .find(|sub| sub.feed == Feed::Bars)
            .map(|sub| sub.symbol.clone())
    }

    /// The running session's id, `None` while none runs.
    fn running(&self) -> Option<u64> {
        locked(&self.0.state).session.as_ref().map(|(id, _)| *id)
    }

    /// The window's live 1m `Candle` rows to their bars consumers.
    pub(crate) fn deliver(&self, rows: Vec<Value>) {
        if let Some(id) = self.running() {
            route(&self.0, id, Kind::Candle, rows);
        }
    }

    /// The window heard the md socket's keepalive.
    pub(crate) fn beat(&self) {
        let _ = self.0.keepalive.send(());
    }

    /// The window is up.
    pub(crate) fn up(&self) {
        let _ = self.0.status.send(StreamStatus::Connected);
    }

    /// The subscriptions no consumer holds let go, as a socket's sweep does.
    pub(crate) fn sweep(&self) {
        if let Some(id) = self.running() {
            prune(&self.0, id);
        }
    }

    /// Every subscription drops and the session clears, but the stream is not
    /// ended: a closed window comes back, and a later subscription opens.
    pub(crate) fn lapse(&self) {
        let mut state = locked(&self.0.state);
        state.subs.clear();
        state.session = None;
        let _ = self.0.status.send(StreamStatus::Disconnected);
    }
}

enum Rx {
    Ticks(broadcast::Receiver<Tick>),
    Bars(broadcast::Receiver<BarEvent>),
}

/// An underlying's option statistics as the md socket answered them.
#[derive(Debug, Clone, PartialEq)]
pub struct OptionStats {
    /// Each entry subscribed for them.
    pub asked: Vec<Entry>,
    /// Its `optstat` `Configuration` row.
    pub optstat: Option<Value>,
    /// Its daily `Candle` rows, ascending.
    pub daily: Vec<Value>,
}

/// `symbol`'s `timeframe` candles from `start` (epoch seconds), as a history
/// read asks them.
fn history_entry(
    (symbol, series): (&str, Series),
    timeframe: Timeframe,
    start: i64,
) -> Result<Entry, BrokerageError> {
    let entry =
        Entry::candles(symbol, series, timeframe, start.saturating_mul(1000)).ok_or_else(|| {
            BrokerageError::Unsupported(format!("robinhood-web serves no {timeframe} bars"))
        })?;
    Ok(Entry {
        kind: Kind::History,
        ..entry
    })
}

/// Whether the window streams `item`'s bars: an equity of 1-5 letters A-Z, a crypto pair or a future, of which
/// [`RhWebStream::spell`] takes a USD pair and a front continuous alone.
fn window_bars(item: &Subject) -> bool {
    match item {
        Subject::Instrument(Instrument::Equity { symbol }) => {
            (1..=5).contains(&symbol.len()) && symbol.bytes().all(|b| b.is_ascii_uppercase())
        }
        Subject::Instrument(Instrument::Crypto { .. } | Instrument::Future { .. })
        | Subject::Continuous { .. } => true,
        _ => false,
    }
}

/// The root whose `futures_product` a dated or front continuous future's
/// spelling needs read first; a later rank is refused unread.
fn root_of(item: &Subject) -> Option<&str> {
    match item {
        Subject::Instrument(Instrument::Future { root, .. }) => Some(root),
        Subject::Continuous { spelling } if continuous_rank(spelling) == Some(0) => {
            future_root(spelling)
        }
        _ => None,
    }
}

impl LiveStream for RhWebStream {
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        _from_time: Option<i64>,
    ) -> BoxFut<'_, broadcast::Receiver<BarEvent>> {
        let item = item.clone();
        Box::pin(async move {
            if timeframe != Timeframe::OneMinute {
                return Err(BrokerageError::Provider(format!(
                    "robinhood-web streams 1m bars only, not {timeframe}"
                )));
            }
            if self.windowed() && !window_bars(&item) {
                return Err(BrokerageError::Unsupported(format!(
                    "robinhood-web's window streams an equity's, a crypto's or a future's bars, not {item}'s"
                )));
            }
            let (symbol, series) = self.spelled(&item).await?;
            let sub = Sub {
                feed: Feed::Bars,
                symbol,
            };
            match self
                .attach(vec![(sub, series, Some(item.key()))])?
                .remove(0)
            {
                Rx::Bars(rx) => Ok(rx),
                Rx::Ticks(_) => unreachable!("a bar subscription fans out bars"),
            }
        })
    }

    fn unsubscribe(&self, item: &Subject, _timeframe: Timeframe) -> BoxFut<'_, ()> {
        if let Ok((symbol, _)) = self.spell(item) {
            self.detach(&Sub {
                feed: Feed::Bars,
                symbol,
            });
        }
        Box::pin(async { Ok(()) })
    }

    fn stream_status_rx(&self, _item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        Some(self.0.status.subscribe())
    }

    /// A window stream not ended answers why its window is down.
    fn ended(&self, _item: &Subject) -> Option<String> {
        if let Some(why) = &locked(&self.0.state).ended {
            return Some(why.to_string());
        }
        match &self.0.transport {
            Transport::Window(end) => locked(&end.down).clone(),
            Transport::Socket(_) => None,
        }
    }

    fn keepalive_rx(&self) -> Option<broadcast::Receiver<()>> {
        Some(self.0.keepalive.subscribe())
    }
}

type Asked = Result<oneshot::Receiver<Result<Vec<Value>, BrokerageError>>, BrokerageError>;

/// A read's rows once its snapshot ends.
async fn taken(asked: Asked) -> Result<Vec<Value>, BrokerageError> {
    asked?.await.map_err(|_| {
        BrokerageError::Provider("robinhood-web: the history read was dropped".into())
    })?
}

/// A history read's bars once its snapshot ends, canonical.
async fn answer(asked: Asked, timeframe: Timeframe) -> Result<Vec<OHLCV>, BrokerageError> {
    let rows = taken(asked).await?;
    let mut bars: Vec<OHLCV> = (rows.iter())
        .filter_map(|row| dxlink::candle(row)?.1)
        .collect();
    enforce_canonical(&mut bars, timeframe, "robinhood-web");
    Ok(bars)
}

impl HistoricalData for RhWebStream {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        let item = item.clone();
        Box::pin(async move {
            if self.windowed() {
                return Err(BrokerageError::Unsupported(
                    "robinhood-web's window serves no history".into(),
                ));
            }
            let spelled = self.spelled(&item).await?;
            answer(self.history(spelled, timeframe, (start, end)), timeframe).await
        })
    }

    /// The vendor's one basis: the hub asks only the one its row states.
    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _adjustment: Adjustment,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        self.get_bars(item, timeframe, start, end)
    }

    /// Every session is the store's cut of the `tho=false` candles; which
    /// tiers are asked native is the hub's `hour_native`.
    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _adjustment: Adjustment,
        _session: EquitySession,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        self.get_bars(item, timeframe, start, end)
    }
}

/// Every subscription lapses with `why`, the session stops, and the stream
/// takes no more.
fn end(inner: &Inner, why: Lost) {
    log::warn!("robinhood-web: the md stream ended: {why}");
    let mut state = locked(&inner.state);
    for held in state.subs.values() {
        held.fan.lapse(&why);
    }
    state.subs.clear();
    state.fail_history(None, &|| refusal(&why));
    state.session = None;
    state.ended = Some(why);
    let _ = inner.status.send(StreamStatus::Disconnected);
}

fn backoff(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(10);
    (BASE_BACKOFF * (1 << shift)).min(MAX_BACKOFF)
}

/// Whether `id` is still the running session.
fn current(state: &State, id: u64) -> bool {
    state.session.as_ref().is_some_and(|(held, _)| *held == id)
}

/// The socket for as long as a consumer holds a subscription: dialled, every
/// held entry sent, redialled with backoff on a drop, ended for good on
/// [`Lost::Over`].
async fn session_loop(inner: Arc<Inner>, id: u64, mut orders: mpsc::UnboundedReceiver<Control>) {
    let mut attempt = 0_u32;
    loop {
        let up_since = Instant::now();
        let lost = match run(&inner, id, &mut orders).await {
            Ok(()) => return,
            Err(lost) => lost,
        };
        if matches!(lost, Lost::Over(_)) {
            if current(&locked(&inner.state), id) {
                end(&inner, lost);
            }
            return;
        }
        attempt = if up_since.elapsed() >= STABLE_SESSION {
            1
        } else {
            attempt.saturating_add(1)
        };
        {
            let mut state = locked(&inner.state);
            if current(&state, id) {
                state.fail_history(None, &|| {
                    BrokerageError::Provider(
                        "robinhood-web: the md socket dropped mid-snapshot".into(),
                    )
                });
            }
        }
        log::warn!("robinhood-web: {lost}; redialling");
        let _ = inner.status.send(StreamStatus::Reconnecting);
        tokio::time::sleep(backoff(attempt)).await;
        if !prune(&inner, id) {
            return;
        }
    }
}

/// Drop the subscriptions no consumer holds, removing them at the vendor;
/// `false` once the socket is wanted no more.
fn prune(inner: &Inner, id: u64) -> bool {
    let mut state = locked(&inner.state);
    if !current(&state, id) {
        return false;
    }
    let gone: Vec<Sub> = state
        .subs
        .iter()
        .filter(|(_, held)| !held.fan.held())
        .map(|(sub, _)| sub.clone())
        .collect();
    let removed: Vec<Entry> = gone
        .iter()
        .filter_map(|sub| state.subs.remove(sub))
        .flat_map(|held| held.entries)
        .collect();
    if !state.wanted() {
        state.session = None;
        return false;
    }
    if !removed.is_empty() {
        state.remove(removed);
    }
    true
}

/// Fail each history read [`HISTORY_IDLE`] without a row, removing it at
/// the vendor; an `optstat` read so idle answers no row.
fn idle(inner: &Inner, id: u64) {
    let mut state = locked(&inner.state);
    if !current(&state, id) {
        return;
    }
    let stalled: Vec<String> = (state.history.iter())
        .filter(|(_, pending)| pending.last_row.elapsed() >= HISTORY_IDLE)
        .map(|(symbol, _)| symbol.clone())
        .collect();
    for symbol in stalled {
        if let Some(pending) = state.history.remove(&symbol) {
            state.remove(vec![pending.entry.clone()]);
            if pending.entry.kind == Kind::Configuration {
                pending.answer();
                continue;
            }
            pending.fail(&|| {
                BrokerageError::Provider(format!(
                    "robinhood-web: no history row for {} s",
                    HISTORY_IDLE.as_secs()
                ))
            });
        }
    }
}

/// `add` and `remove` as one `FEED_SUBSCRIPTION` per kind.
async fn subscribe(
    conn: &mut Conn,
    add: &[Entry],
    remove: &[Entry],
    reset: bool,
) -> Result<(), Lost> {
    for kind in Kind::ALL {
        let of = |entries: &[Entry]| -> Vec<Entry> {
            entries.iter().filter(|e| e.kind == kind).cloned().collect()
        };
        let (add, remove) = (of(add), of(remove));
        if !add.is_empty() || !remove.is_empty() {
            conn.send(&dxlink::subscription(kind, &add, &remove, reset))
                .await?;
        }
    }
    Ok(())
}

/// One connection: every held entry subscribed (a candle's from the minute
/// now forming), then frames routed until the socket drops (`Err`) or no
/// consumer is left (`Ok`).
async fn run(
    inner: &Inner,
    id: u64,
    orders: &mut mpsc::UnboundedReceiver<Control>,
) -> Result<(), Lost> {
    let Transport::Socket(client) = &inner.transport else {
        unreachable!("only a socket stream runs a session");
    };
    // Released when this connection ends, before any redial.
    let _socket = (client.open_socket()).map_err(|full| Lost::Again(full.to_string()))?;
    let mut conn = Conn::open(client).await?;
    // The held set is the truth: whatever was queued while down is in it.
    loop {
        match orders.try_recv() {
            Ok(_) => {}
            Err(mpsc::error::TryRecvError::Empty) => break,
            Err(mpsc::error::TryRecvError::Disconnected) => return Ok(()),
        }
    }
    // Only reads asked while the socket was down: a drop failed the rest.
    let Some(held) = resent(inner, id, None) else {
        return Ok(());
    };
    subscribe(&mut conn, &held, &[], true).await?;
    let _ = inner.status.send(StreamStatus::Connected);
    let mut sweep = tokio::time::interval(PRUNE);
    let mut beat = tokio::time::interval(Duration::from_secs(dxlink::KEEPALIVE_SECS / 2));
    // An `ERROR` names no symbol, so its channel is asked again and its held
    // set added again on the open, once a connection; past that the
    // window's backoff governs. `asked` holds each reopen until it opens.
    let mut reopened: HashSet<Kind> = HashSet::new();
    let mut asked: HashMap<Kind, Instant> = HashMap::new();
    loop {
        let silent = conn.heard() + dxlink::SILENCE;
        tokio::select! {
            order = orders.recv() => match order {
                None => {
                    conn.close().await;
                    return Ok(());
                }
                Some(Control::Add(entries)) => subscribe(&mut conn, &entries, &[], false).await?,
                Some(Control::Remove(entries)) => subscribe(&mut conn, &[], &entries, false).await?,
            },
            frame = conn.next() => match frame? {
                Frame::Rows { channel, rows } => match Kind::on(channel) {
                    Some(Kind::History | Kind::Configuration) => snapshot(inner, id, rows),
                    Some(kind) => route(inner, id, kind, rows),
                    None => {}
                },
                Frame::Keepalive => {
                    let _ = inner.keepalive.send(());
                }
                Frame::Authorized(false) => {
                    client.forget_stream_token().await;
                    return Err(Lost::Again("robinhood-web: the md socket's token lapsed".into()));
                }
                Frame::Closed(channel) => {
                    return Err(Lost::Again(format!(
                        "robinhood-web: the md socket closed channel {channel}"
                    )));
                }
                Frame::Error { channel: 0, words } => {
                    client.forget_stream_token().await;
                    return Err(Lost::Again(words));
                }
                Frame::Error { channel, words } => {
                    log::warn!("robinhood-web: channel {channel}: {words}");
                    match Kind::on(channel) {
                        Some(kind) if reopened.insert(kind) => {
                            // A history read is one-shot: the hub's next read asks again.
                            if matches!(kind, Kind::History | Kind::Configuration) {
                                refused(inner, id, channel, &words);
                            }
                            asked.insert(kind, Instant::now());
                            conn.send(&dxlink::channel_request(kind)).await?;
                        }
                        Some(kind) => {
                            asked.remove(&kind);
                            refused(inner, id, channel, &words);
                        }
                        None => refused(inner, id, channel, &words),
                    }
                }
                Frame::Opened(channel) => {
                    let reopen = Kind::on(channel).filter(|kind| asked.remove(kind).is_some());
                    if let Some(kind) = reopen {
                        conn.send(&dxlink::feed_setup(kind)).await?;
                        if let Some(held) = resent(inner, id, Some(channel)) {
                            subscribe(&mut conn, &held, &[], true).await?;
                        }
                    }
                }
                Frame::Authorized(true) | Frame::Other => {}
            },
            () = tokio::time::sleep_until(silent) => {
                return Err(Lost::Again(format!(
                    "robinhood-web: the md socket was silent for {} s",
                    dxlink::SILENCE.as_secs()
                )));
            }
            _ = beat.tick() => conn.send(&dxlink::keepalive()).await?,
            _ = sweep.tick() => {
                asked.retain(|kind, at| {
                    let open = at.elapsed() < dxlink::HANDSHAKE;
                    if !open {
                        refused(inner, id, kind.channel(), "the reopened channel never opened");
                    }
                    open
                });
                idle(inner, id);
                if !prune(inner, id) {
                    conn.close().await;
                    return Ok(());
                }
            }
        }
    }
}

/// Every held entry on `channel` (every channel's for `None`) as sent again:
/// a candle's from the minute now forming, its bar's held close forgotten,
/// and a waiting read's snapshot begun anew. `None` once `id` is not the
/// running session.
fn resent(inner: &Inner, id: u64, channel: Option<u64>) -> Option<Vec<Entry>> {
    let mut state = locked(&inner.state);
    if !current(&state, id) {
        return None;
    }
    let on = |entry: &Entry| channel.is_none_or(|channel| entry.kind.channel() == channel);
    let from_ms = this_minute_ms();
    let state = &mut *state;
    let mut held = Vec::new();
    for (sub, kept) in &mut state.subs {
        let fresh = entries(sub, kept.series, from_ms);
        if !fresh.iter().any(on) {
            continue;
        }
        if let Fan::Bars { last, .. } = &mut kept.fan {
            *last = None;
        }
        held.extend(fresh.iter().filter(|entry| on(entry)).cloned());
        kept.entries = fresh;
    }
    for pending in state.history.values_mut().filter(|p| on(&p.entry)) {
        (pending.begun, pending.last_row) = (false, Instant::now());
        held.push(pending.entry.clone());
    }
    Some(held)
}

/// Every subscription or history read on `channel` lapses with the `ERROR`'s
/// words. The socket lives on.
fn refused(inner: &Inner, id: u64, channel: u64, words: &str) {
    let mut state = locked(&inner.state);
    if !current(&state, id) {
        return;
    }
    state.fail_history(Some(channel), &|| {
        BrokerageError::Provider(format!("robinhood-web: {words}"))
    });
    let why = Lost::Over(words.to_string());
    state.subs.retain(|_, held| {
        let on = held.entries.iter().any(|e| e.kind.channel() == channel);
        if on {
            held.fan.lapse(&why);
        }
        !on
    });
    if !state.wanted() {
        state.session = None;
    }
}

/// History rows to their reads: a begin voids what was collected, a bar's
/// row is kept by its start, and an end answers the reads it reached and
/// removes the `add` at the vendor, sending the next for any it did not. A
/// `Configuration` row is a whole snapshot.
fn snapshot(inner: &Inner, id: u64, rows: Vec<Value>) {
    let mut state = locked(&inner.state);
    if !current(&state, id) {
        return;
    }
    for row in rows {
        let Some((kind @ (Kind::Candle | Kind::Configuration), symbol)) = dxlink::keyed(&row)
        else {
            continue;
        };
        let symbol = symbol.to_string();
        let Some(pending) = state.history.get_mut(&symbol) else {
            continue;
        };
        let whole = kind == Kind::Configuration;
        let flags = Flags::of(&row);
        if flags.begins() || whole {
            pending.rows.clear();
            pending.begun = true;
        }
        if !pending.begun {
            continue;
        }
        pending.last_row = Instant::now();
        let start = match dxlink::candle(&row) {
            Some((_, Some(bar))) => Some(bar.time),
            _ => whole.then_some(0),
        };
        if let Some(start) = start {
            pending.rows.insert(start, row);
        }
        // A cut end (8,000 rows) answers like a whole one: the hub covers
        // from the first row and passes the older span on.
        if (flags.ends() || whole)
            && let Some(pending) = state.history.remove(&symbol)
        {
            state.remove(vec![pending.entry.clone()]);
            if let Some(next) = pending.answer() {
                state.order(Control::Add(vec![next.entry.clone()]));
                state.history.insert(symbol, next);
            }
        }
    }
}

/// Each row to the subscription its kind and `eventSymbol` name: a
/// candle as its forming bar unless older than the newest sent, a newer
/// minute's first after the last row held closed; every other row
/// as itself, one [`Tick::Rows`] per symbol.
fn route(inner: &Inner, id: u64, kind: Kind, rows: Vec<Value>) {
    let feed = match kind {
        Kind::Quote => Feed::Quotes,
        Kind::Trade | Kind::TradeEth => Feed::Trades,
        Kind::Candle => Feed::Bars,
        Kind::Order => Feed::Depth,
        Kind::Greeks => Feed::Greeks,
        Kind::Summary => Feed::Summary,
        Kind::Underlying => Feed::Underlying,
        Kind::Series => Feed::Series,
        Kind::History | Kind::Configuration => return,
    };
    let mut state = locked(&inner.state);
    if !current(&state, id) {
        return;
    }
    let mut ticks: HashMap<String, Vec<Value>> = HashMap::new();
    for row in rows {
        if feed == Feed::Bars {
            let Some((symbol, Some(bar))) = dxlink::candle(&row) else {
                continue;
            };
            let sub = Sub {
                feed,
                symbol: symbol.to_string(),
            };
            if let Some(Held {
                fan:
                    Fan::Bars {
                        tx,
                        key,
                        newest,
                        last,
                    },
                ..
            }) = state.subs.get_mut(&sub)
                && bar.time >= *newest
            {
                *newest = bar.time;
                let send = |bar, is_closed| {
                    let _ = tx.send(BarEvent::Live(BarSnapshot {
                        symbol: key.clone(),
                        timeframe: Timeframe::OneMinute,
                        bar,
                        is_closed,
                    }));
                };
                if let Some(held) = last.replace(bar).filter(|held| held.time < bar.time) {
                    send(held, true);
                }
                send(bar, false);
            }
            continue;
        }
        let symbol = row["eventSymbol"].as_str().unwrap_or_default().to_string();
        ticks.entry(symbol).or_default().push(row);
    }
    for (symbol, rows) in ticks {
        if let Some(Held {
            fan: Fan::Ticks(tx),
            ..
        }) = state.subs.get(&Sub { feed, symbol })
        {
            let _ = tx.send(Tick::Rows(rows));
        }
    }
}

#[cfg(test)]
mod tests;
