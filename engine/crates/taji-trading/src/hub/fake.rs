//! A faked vendor, for this crate's tests and its dependents' (`test-support`):
//! [`FakeStream`] a live side the test drives, [`FakeHistory`] a history that
//! counts its asks, [`MeteredChains`] a metered chains source that counts its
//! quotes and reads, [`Globex`] one future's session tape, [`hub_over`] a hub on them,
//! and [`hold_writer`] a store's writer held.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::chain::ChainRow;
use taji_brokerage::traits::{HistoricalData, LiveStream};
use taji_brokerage::{
    Answer, BarEvent, BrokerageError, DataProduct, EquitySession, Get, Got, InstrumentClass,
    Interval, Part, Policy, ProviderId, ReadError, Subject, calendar,
};
use taji_types::{Adjustment, BarSnapshot, OHLCV, Timeframe};
use tokio::sync::broadcast;

use super::options;
use super::products::{self, Unit};
use super::store::chain::{ChainKeep, ChainWindow};
use super::store::{Fetch, Paid, ProductKey, Series, Store};
use super::{FeedEvent, Hub, feed, got, lock};
use taji_plugin::Cx;
use taji_plugin::vendor::Gate;
use taji_plugin::vendor::VendorError;

pub use crate::quarterly::{Quarterly, quarterly};
/// `settle`: the relay is a task on this runtime, so an assertion made straight
/// after `stream` would race its first poll.
pub use taji_types::testing::{HANG, until_async as settle};

/// `store`'s writer held inside a job until the sender sends or drops.
pub fn hold_writer(store: &Store) -> std::sync::mpsc::Sender<()> {
    let (release, busy) = std::sync::mpsc::channel::<()>();
    let (entered, inside) = std::sync::mpsc::channel::<()>();
    super::store::db::write(
        &store.root,
        super::store::db::Applying::default(),
        move |_| {
            let _ = entered.send(());
            let _ = busy.recv();
            Ok(())
        },
        |_, ()| Ok(()),
        |_| {},
    )
    .expect("queued");
    inside.recv().expect("the writer busy");
    release
}

/// What the relay hands on for each `(event, now)` of `tape`, in order, from a
/// fresh relay that does not promote.
pub fn relayed(tape: &[(BarEvent, i64)]) -> Vec<Vec<FeedEvent>> {
    let mut state = feed::RelayState::new(60, false, 0, i64::MIN);
    (tape.iter())
        .map(|(event, now)| feed::relay_step(&mut state, event, *now))
        .collect()
}

/// The symbol [`FakeStream::closed_bar`] names.
pub const SYMBOL: &str = "AAPL";

pub fn d(v: f64) -> Decimal {
    taji_types::px::from_f64(v).expect("a price")
}

pub fn daily(time: i64, close: f64) -> OHLCV {
    OHLCV {
        time,
        open: d(close),
        high: d(close),
        low: d(close),
        close: d(close),
        volume: d(100.0),
        vwap: None,
        ..OHLCV::default()
    }
}

/// A [`LiveStream`] the test drives by hand: it records what was subscribed and
/// publishes on a channel the test sends into.
pub struct FakeStream {
    bars: broadcast::Sender<BarEvent>,
    asked: Mutex<Vec<(String, Timeframe)>>,
    /// What was unsubscribed, in order, each logged as its call completes.
    left: Mutex<Vec<(String, Timeframe)>>,
    /// An unsubscribe completes only once this is free: a test holds it to keep one in flight.
    stall: Arc<tokio::sync::Mutex<()>>,
    /// `Some` for a client that refuses to subscribe at all, with its words.
    refusal: Option<&'static str>,
    /// Set when this client drops — how a test sees that nothing the hub
    /// spawned still holds the vendor session.
    gone: Option<Arc<AtomicBool>>,
    /// The provider's status rail, which the relay reads; `None` once ended.
    status: Mutex<Option<broadcast::Sender<taji_brokerage::StreamStatus>>>,
    /// The crypto socket's own rail, as Alpaca's is.
    crypto_status: broadcast::Sender<taji_brokerage::StreamStatus>,
    /// [`LiveStream::closes_every_bar`], as Schwab's is.
    closes: bool,
    /// Whether a continuous future streams, else is refused as IBKR's is.
    continuous: bool,
}

impl FakeStream {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            bars: broadcast::channel(16).0,
            asked: Mutex::new(Vec::new()),
            left: Mutex::new(Vec::new()),
            stall: Arc::default(),
            refusal: None,
            gone: None,
            status: Mutex::new(Some(broadcast::channel(8).0)),
            crypto_status: broadcast::channel(8).0,
            closes: false,
            continuous: true,
        })
    }

    /// A client that reports its own drop.
    pub fn watched(gone: &Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self {
            bars: broadcast::channel(16).0,
            asked: Mutex::new(Vec::new()),
            left: Mutex::new(Vec::new()),
            stall: Arc::default(),
            refusal: None,
            gone: Some(gone.clone()),
            status: Mutex::new(Some(broadcast::channel(8).0)),
            crypto_status: broadcast::channel(8).0,
            closes: false,
            continuous: true,
        })
    }

    pub fn refusing(why: &'static str) -> Arc<Self> {
        Arc::new(Self {
            bars: broadcast::channel(16).0,
            asked: Mutex::new(Vec::new()),
            left: Mutex::new(Vec::new()),
            stall: Arc::default(),
            refusal: Some(why),
            gone: None,
            status: Mutex::new(Some(broadcast::channel(8).0)),
            crypto_status: broadcast::channel(8).0,
            closes: false,
            continuous: true,
        })
    }

    /// A client that closes every window it forms, as Schwab's does.
    pub fn closing_every_bar() -> Arc<Self> {
        let mut client = Arc::into_inner(Self::new()).expect("a fresh client");
        client.closes = true;
        Arc::new(client)
    }

    /// A client that streams no continuous future, as IBKR's does not.
    pub fn without_continuous() -> Arc<Self> {
        let mut client = Arc::into_inner(Self::new()).expect("a fresh client");
        client.continuous = false;
        Arc::new(client)
    }

    /// Events published and not yet read by the relay.
    pub fn queued(&self) -> usize {
        self.bars.len()
    }

    /// Say what the socket is doing, as the provider's own rail does.
    pub fn announce(&self, status: taji_brokerage::StreamStatus) {
        if let Some(rail) = self.status.lock().expect("the rail").as_ref() {
            let _ = rail.send(status);
        }
    }

    /// End the status rail, its bars still flowing.
    pub fn end_rail(&self) {
        self.status.lock().expect("the rail").take();
    }

    /// [`announce`](Self::announce) on the crypto socket's rail.
    pub fn announce_crypto(&self, status: taji_brokerage::StreamStatus) {
        let _ = self.crypto_status.send(status);
    }

    /// Publish one vendor event to whatever relay is subscribed.
    pub fn publish(&self, event: BarEvent) {
        let _ = self.bars.send(event);
    }

    /// What the relay asked for, in order. One entry per upstream OPENED,
    /// which is the whole claim the fan-out makes.
    pub fn asked(&self) -> Vec<(String, Timeframe)> {
        self.asked.lock().expect("the asked log").clone()
    }

    /// What was unsubscribed, in order.
    pub fn left(&self) -> Vec<(String, Timeframe)> {
        self.left.lock().expect("the left log").clone()
    }

    /// Hold every unsubscribe in flight until the returned guard drops.
    pub async fn stall_unsubscribes(&self) -> tokio::sync::OwnedMutexGuard<()> {
        self.stall.clone().lock_owned().await
    }

    pub fn closed_bar(time: i64, close: f64) -> BarEvent {
        BarEvent::Live(BarSnapshot {
            symbol: SYMBOL.into(),
            timeframe: Timeframe::OneMinute,
            bar: OHLCV {
                time,
                open: d(100.0),
                high: d(101.0),
                low: d(99.0),
                close: d(close),
                volume: d(1_000.0),
                vwap: None,
                ..OHLCV::default()
            },
            is_closed: true,
        })
    }
}

impl Drop for FakeStream {
    fn drop(&mut self) {
        if let Some(gone) = &self.gone {
            gone.store(true, Ordering::Relaxed);
        }
    }
}

impl LiveStream for FakeStream {
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        _from_time: Option<i64>,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<broadcast::Receiver<BarEvent>, BrokerageError>>
                + Send
                + '_,
        >,
    > {
        let (symbol, item) = (item.key(), item.clone());
        Box::pin(async move {
            self.asked
                .lock()
                .expect("the asked log")
                .push((symbol, timeframe));
            if !self.continuous && matches!(item, Subject::Continuous { .. }) {
                return Err(BrokerageError::NoContinuous(
                    "the fake streams no continuous".into(),
                ));
            }
            match self.refusal {
                Some(why) => Err(BrokerageError::Provider(why.into())),
                None => Ok(self.bars.subscribe()),
            }
        })
    }

    fn stream_status_rx(
        &self,
        item: &Subject,
    ) -> Option<broadcast::Receiver<taji_brokerage::StreamStatus>> {
        match item.class() {
            Some(InstrumentClass::Crypto) => Some(self.crypto_status.subscribe()),
            _ => (self.status.lock().expect("the rail").as_ref()).map(broadcast::Sender::subscribe),
        }
    }

    fn unsubscribe(
        &self,
        item: &Subject,
        timeframe: Timeframe,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), BrokerageError>> + Send + '_>>
    {
        let symbol = item.key();
        Box::pin(async move {
            let _stalled = self.stall.lock().await;
            self.left
                .lock()
                .expect("the left log")
                .push((symbol, timeframe));
            Ok(())
        })
    }

    fn closes_every_bar(&self) -> bool {
        self.closes
    }
}

/// The hub over one faked provider, Alpaca.
pub fn hub_over(client: Arc<FakeStream>) -> Arc<Hub> {
    hub_over_many(vec![(
        ProviderId::register("alpaca").expect("a provider id"),
        client,
    )])
}

/// The hub over several faked providers, best first, each tick upstream held
/// open silent ([`Hub::serve_ticks`]).
pub fn hub_over_many(clients: Vec<(ProviderId, Arc<FakeStream>)>) -> Arc<Hub> {
    let hub = Hub::new(
        clients
            .into_iter()
            .map(|(provider, client)| (provider, client as Arc<dyn LiveStream>))
            .collect(),
        tokio::runtime::Handle::current(),
    );
    hub.serve_ticks();
    hub
}

/// A [`HistoricalData`] that counts what it was asked and answers one bar, at
/// 1.4 on the dividend-adjusted basis and 1.5 on any other.
#[derive(Default)]
pub struct FakeHistory {
    asked: Mutex<Vec<(String, Timeframe)>>,
    bases: Mutex<Vec<Adjustment>>,
    /// Each `fetch_cost` asked.
    costs: std::sync::atomic::AtomicUsize,
}

/// What [`FakeHistory`] charges for any span.
pub const FAKE_COST: Decimal = Decimal::from_parts(25, 0, 0, false, 2);

impl FakeHistory {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn costs(&self) -> usize {
        self.costs.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn asked(&self) -> Vec<(String, Timeframe)> {
        self.asked.lock().expect("the asked log").clone()
    }

    pub fn bases(&self) -> Vec<Adjustment> {
        self.bases.lock().expect("the bases log").clone()
    }
}

impl HistoricalData for FakeHistory {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        _end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        self.asked
            .lock()
            .expect("the asked log")
            .push((item.to_string(), timeframe));
        Box::pin(async move { Ok(vec![daily(start, 1.5)]) })
    }

    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        self.bases.lock().expect("the bases log").push(adjustment);
        if adjustment == Adjustment::SplitDividendSpinoff {
            return Box::pin(async move { Ok(vec![daily(start, 1.4)]) });
        }
        self.get_bars(item, timeframe, start, end)
    }

    fn fetch_cost(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        _start: i64,
        _end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Decimal, BrokerageError>> + Send + '_>,
    > {
        self.costs
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Box::pin(async { Ok(FAKE_COST) })
    }
}

/// [`MeteredChains`]'s declaration: a keyless, metered source of option
/// chains over a span (`from`, `to`).
pub static METERED_CHAINS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
    id: "metered-chains",
    seat: taji_plugin::vendor::Seat::Keyless,
    reads: &[(
        InstrumentClass::Option,
        DataProduct::Chains,
        products::Span::History,
    )],
    words: &[
        (DataProduct::Chains, products::Span::History, "from"),
        (DataProduct::Chains, products::Span::History, "to"),
    ],
    metered: true,
    permits: 2,
    ..taji_plugin::vendor::Facts::NONE
};

/// What [`MeteredChains`] quotes any chain read at.
pub const CHAIN_COST: Decimal = Decimal::from_parts(150, 0, 0, false, 2);

/// A metered chains source with no vendor behind it: each read a call and a
/// put at strike 100, expiring 30 days past the ask's New York day, each
/// quote ([`Source::cost`](super::plugin::Source::cost)) counted and priced
/// [`CHAIN_COST`], each read counted.
#[derive(Default)]
pub struct MeteredChains {
    costs: std::sync::atomic::AtomicUsize,
    reads: std::sync::atomic::AtomicUsize,
}

impl MeteredChains {
    /// The quotes it was asked.
    pub fn costs(&self) -> usize {
        self.costs.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The reads it was asked.
    pub fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[async_trait::async_trait]
impl super::plugin::Source for MeteredChains {
    fn facts(&self) -> &'static taji_plugin::vendor::Facts {
        &METERED_CHAINS
    }

    fn seat(&self, _: &Cx) -> Option<super::plugin::Seated> {
        Some(super::plugin::Seated {
            history: None,
            live: None,
            kept: true,
        })
    }

    async fn probe(&self, _: &Cx) -> Option<taji_plugin::vendor::Plan> {
        None
    }

    async fn read(&self, _: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        use taji_plugin::vendor::read;
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (underlying, _) = read::underlying(ask)?;
        let window = read::chain_window(ask, taji_types::clock::now().as_second())?;
        let expiry = (window.today)
            .checked_add(jiff::Span::new().days(30))
            .map_err(|e| VendorError::Ask(e.to_string()))?;
        let rows = ['C', 'P']
            .into_iter()
            .filter_map(|right| {
                let contract = format!(
                    "{underlying}{:02}{:02}{:02}{right}00100000",
                    expiry.year() % 100,
                    expiry.month(),
                    expiry.day()
                );
                ChainRow::listing(&underlying, &contract)
            })
            .collect();
        let provider = ProviderId::from_wire(METERED_CHAINS.id)
            .ok_or_else(|| VendorError::NoSource(METERED_CHAINS.id.into()))?;
        Ok(taji_plugin::vendor::chain::chain_body(
            &underlying,
            provider,
            Some(Decimal::from(100)),
            rows,
            &window,
            Vec::new(),
        ))
    }

    async fn cost(&self, _: &Cx, _: &Unit) -> Result<Decimal, VendorError> {
        self.costs
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(CHAIN_COST)
    }
}

/// A hub over `store` with [`MeteredChains`] its one linked source, and that
/// source; inside a runtime.
pub fn metered_chains_hub(store: &Store) -> (Arc<Hub>, Arc<MeteredChains>, ProviderId) {
    let source = Arc::new(MeteredChains::default());
    let hub = Hub::sourced(
        Vec::new(),
        vec![source.clone() as Arc<dyn super::plugin::Source>],
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let p = ProviderId::from_wire(METERED_CHAINS.id).expect("registered");
    want(&hub, vec![p]);
    hub.reseat(p);
    (hub, source, p)
}

/// Tue 2026-09-15 00:00Z, inside the Globex session [`Globex`] serves.
pub const GLOBEX_DAY: i64 = 1_789_430_400;
/// That session's open, Mon 18:00 ET, and close, Tue 17:00 ET.
pub const GLOBEX_HOURS: (i64, i64) = (GLOBEX_DAY - 7_200, GLOBEX_DAY + 75_600);
/// Bars outside RTH that every reader of a future's whole tape must hold:
/// Mon 20:30 and Tue 16:30 ET (17:30 is inside CME's halt).
pub const GLOBEX_GUARDS: [i64; 2] = [GLOBEX_DAY + 1_800, GLOBEX_DAY + 73_800];

/// A futures vendor of one Globex session, [`GLOBEX_HOURS`]: a bar each
/// timeframe through it and its daily bar at [`GLOBEX_DAY`], logging the
/// session of each ask.
#[derive(Default)]
pub struct Globex {
    sessions: Mutex<Vec<EquitySession>>,
}

impl Globex {
    pub fn sessions(&self) -> Vec<EquitySession> {
        self.sessions.lock().expect("the sessions log").clone()
    }
}

impl HistoricalData for Globex {
    fn get_bars(
        &self,
        _item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        let (open, close) = GLOBEX_HOURS;
        let times: Vec<i64> = if timeframe == Timeframe::Daily {
            vec![GLOBEX_DAY]
        } else {
            (open..close)
                .step_by(usize::try_from(timeframe.seconds()).expect("a width"))
                .collect()
        };
        let bars = (times.into_iter())
            .filter(|t| (start..end).contains(t))
            .map(|t| daily(t, 100.0))
            .collect();
        Box::pin(async move { Ok(bars) })
    }

    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _adjustment: Adjustment,
        session: EquitySession,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        self.sessions
            .lock()
            .expect("the sessions log")
            .push(session);
        self.get_bars(item, timeframe, start, end)
    }
}

/// [`SYMBOL`] as a read echoes it.
pub const SHOWN: &str = "equity:AAPL";

/// A test's bare spelling as a read's item, its kind read off the spelling
/// as an order's is ([`super::untyped_item`]).
pub fn it(text: &str) -> Subject {
    text.parse().expect("an item")
}

pub fn item(text: &str) -> Subject {
    super::untyped_item(text).expect(text)
}

/// A sync test's read run to its end. A hub's read is its own task on the
/// hub's runtime; this one only drives the waiter, and gives a source called
/// directly the runtime its gate's timers need.
pub trait Block: Future + Sized {
    fn block(self) -> Self::Output {
        static DRIVER: std::sync::LazyLock<tokio::runtime::Runtime> =
            std::sync::LazyLock::new(|| tokio::runtime::Runtime::new().expect("a runtime"));
        DRIVER.block_on(self)
    }
}

impl<F: Future> Block for F {}

/// A bars part's rows as bars; any other part has none.
pub fn bars_of(part: &Part) -> Vec<OHLCV> {
    part.rows
        .batch()
        .map(taji_brokerage::read::ohlcv)
        .unwrap_or_default()
}

/// A chain part as the JSON its rows once printed: `expiries`, `rows`,
/// `spot` and `feed`.
pub fn chain_json(part: &Part) -> Value {
    use taji_brokerage::read::meta;
    let Some(batch) = part.rows.batch() else {
        panic!("not a chain: {:?}", part.rows);
    };
    let said = |key| meta::of(batch, key);
    serde_json::json!({
        "expiries": said(meta::EXPIRIES).map(|e| serde_json::from_str::<Value>(e).expect("expiries")),
        "rows": taji_brokerage::read::chain_rows(batch).expect("chain rows"),
        "spot": said(meta::SPOT).map(|s| s.parse::<f64>().expect("a spot")),
        "feed": said(meta::FEED),
    })
}

/// 09:31 ET Tuesday 2026-09-15 — inside RTH, so [`session_bounds`] answers.
pub const MINUTE: i64 = 1_789_479_060;

/// 2024-01-02 00:00 UTC — a daily bar's own stamp is its session's midnight.
pub const D0: i64 = 1_704_153_600;

pub const DAY: i64 = 86_400;

/// 21:31 UTC on 2026-09-15, past that session's 20:00 close.
pub const AFTER_CLOSE: i64 = MINUTE + 8 * 3_600;

impl Hub {
    /// [`Hub::fetch`] at the clock with each running bar cut and `g.at`
    /// unread: what a test reads closed bars with.
    pub async fn fetch_cut(&self, g: &Get, policy: &Policy) -> Result<Answer, ReadError> {
        self.read_cut(g, policy, &Paid::default(), true, self.wall())
            .await
    }
}

/// 1m bars of `symbol` at `times` (low 94, close 100), stored as one Alpaca fetch.
pub fn stored_minutes(store: &Store, symbol: &str, times: &[i64]) {
    stored_minutes_on(
        store,
        symbol,
        times,
        ProviderId::register("alpaca").expect("a provider id"),
        Adjustment::SplitSpinoff,
    );
}

/// [`stored_minutes`] off `provider` on `adjustment`.
pub fn stored_minutes_on(
    store: &Store,
    symbol: &str,
    times: &[i64],
    provider: ProviderId,
    adjustment: Adjustment,
) {
    let bars: Vec<OHLCV> = times
        .iter()
        .map(|&time| OHLCV {
            time,
            open: d(100.0),
            high: d(101.0),
            low: d(94.0),
            close: d(100.0),
            volume: d(1.0),
            vwap: None,
            ..OHLCV::default()
        })
        .collect();
    let series = Series {
        symbol: symbol.into(),
        class: InstrumentClass::Equity,
        interval: Interval::OneMinute,
        adjustment,
        provider,
        session: EquitySession::Regular,
    };
    let (from, to) = (times[0] - 60, times[times.len() - 1] + 60);
    let fetch = Fetch {
        at_utc: to,
        from,
        to,
        rows: bars.len(),
        cost_usd: Decimal::ZERO,
    };
    store
        .seed(&series, &bars, (from, to), false, fetch, None, None)
        .expect("the bars are stored");
}

pub fn store() -> (tempfile::TempDir, Store) {
    let tmp = tempfile::tempdir().expect("a temp cache");
    let store = Store::new(tmp.path().join("store"));
    (tmp, store)
}

/// A hub over the cache at `store` and no stream, its runtime `runtime`.
pub fn stored_hub(runtime: &tokio::runtime::Runtime, store: &Store) -> Arc<Hub> {
    Hub::stored(Vec::new(), runtime.handle().clone(), store.clone())
}

/// AAPL's daily bars `D0..D0 + 20 days` off Alpaca, into `store`.
pub fn seed_aapl(store: &Store) {
    seed_aapl_on(store, Adjustment::SplitSpinoff, 10.0, 20);
}

/// [`seed_aapl`] on `adjustment` for `days` days, the day `i`'s close `base + i`.
pub fn seed_aapl_on(store: &Store, adjustment: Adjustment, base: f64, days: i64) {
    let key = super::Series {
        symbol: SYMBOL.to_string(),
        class: InstrumentClass::Equity,
        interval: Interval::Daily,
        adjustment,
        provider: ProviderId::register("alpaca").expect("a provider id"),
        session: EquitySession::Regular,
    };
    let rows: Vec<OHLCV> = (0..days)
        .map(|i| daily(D0 + i * DAY, base + i as f64))
        .collect();
    let fetch = Fetch {
        at_utc: AFTER_CLOSE,
        from: D0,
        to: D0 + days * DAY,
        rows: days as usize,
        cost_usd: Decimal::ZERO,
    };
    store
        .seed(&key, &rows, (D0, D0 + days * DAY), false, fetch, None, None)
        .expect("the seeded series");
}

/// `symbol`'s minutes `rows` off Alpaca held through `to` at 1m, and folded
/// at the 5m, 30m, 1h and 4h tiers through `to`'s floor on each, as
/// [`super::serve`] stores a tier.
pub fn seed_tiers(store: &Store, item: (&str, InstrumentClass), rows: &[OHLCV], to: i64) {
    seed_symbol(store, item, Interval::OneMinute, rows, to);
    for tier in [
        Interval::FiveMinute,
        Interval::HalfHour,
        Interval::Hour,
        Interval::FourHour,
    ] {
        let tf = tier.timeframe();
        let to = super::tier_floor((item.0, item.1, EquitySession::Regular), tier, to);
        let folded: Vec<OHLCV> =
            super::aggregate_session(rows, tf, item.0, item.1, EquitySession::Regular)
                .into_iter()
                .filter(|bar| bar.time < to)
                .collect();
        if !folded.is_empty() {
            seed_symbol(store, item, tier, &folded, to);
        }
    }
}

/// `symbol`'s 1m or D series off Alpaca holding `rows` through `to`.
pub fn seed_symbol(
    store: &Store,
    item: (&str, InstrumentClass),
    interval: Interval,
    rows: &[OHLCV],
    to: i64,
) {
    seed_session(store, item, interval, rows, to, EquitySession::Regular);
}

/// [`seed_symbol`] in `session`.
pub fn seed_session(
    store: &Store,
    item: (&str, InstrumentClass),
    interval: Interval,
    rows: &[OHLCV],
    to: i64,
    session: EquitySession,
) {
    seed_off(
        store,
        ProviderId::register("alpaca").expect("a provider id"),
        item,
        interval,
        rows,
        (to, session),
    );
}

/// [`seed_session`] off `provider`.
pub fn seed_off(
    store: &Store,
    provider: ProviderId,
    (symbol, class): (&str, InstrumentClass),
    interval: Interval,
    rows: &[OHLCV],
    (to, session): (i64, EquitySession),
) {
    store
        .seed(
            &super::Series {
                symbol: symbol.into(),
                class,
                interval,
                adjustment: Adjustment::SplitSpinoff,
                provider,
                session,
            },
            rows,
            (rows[0].time, to),
            false,
            Fetch {
                at_utc: to,
                from: rows[0].time,
                to,
                rows: rows.len(),
                cost_usd: Decimal::ZERO,
            },
            None,
            None,
        )
        .expect("the series");
}

/// A reference `Get` of `product` over `symbols` at `at`, `words` its own.
pub fn reference_get(
    product: DataProduct,
    class: InstrumentClass,
    symbols: &[&str],
    words: &[(&str, &str)],
    at: Option<i64>,
) -> Get {
    Get {
        product,
        provider: None,
        class: symbols.is_empty().then_some(class),
        symbols: (symbols.iter())
            .map(|s| Subject::of_row(class, s).expect(s))
            .collect(),
        timeframe: None,
        adjustment: None,
        session: Some(EquitySession::Regular),
        words: words
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        limit: None,
        from: None,
        to: at.unwrap_or_else(|| taji_types::clock::now().as_second()),
        at,
    }
}

pub fn text_column(batch: &arrow::array::RecordBatch, column: &str) -> Vec<Option<String>> {
    use arrow::array::AsArray;
    batch
        .column_by_name(column)
        .expect("the column")
        .as_string::<i32>()
        .iter()
        .map(|v| v.map(str::to_string))
        .collect()
}

/// 2024-01-02 14:30 UTC and the hours after it: three instants, all past.
pub const T1: i64 = 1_704_205_800;

pub const T2: i64 = T1 + 3_600;

pub const T3: i64 = T1 + 7_200;

/// A hub over `store` with Alpaca linked and no client: every answer it
/// gives is the store's.
pub fn alpaca_store_hub(rt: &tokio::runtime::Runtime, store: &Store) -> Arc<Hub> {
    let hub = stored_hub(rt, store);
    lock(&hub.wanted).push(ProviderId::register("alpaca").expect("a provider id"));
    hub
}

/// Alpaca's AAPL `instrument` read as of `at`.
pub(crate) fn instrument_at(at: i64) -> Unit {
    Unit {
        product: DataProduct::Instrument,
        class: InstrumentClass::Equity,
        asked: Some("equity:AAPL".parse().unwrap()),
        from: None,
        to: Some(at),
        limit: None,
        words: std::collections::BTreeMap::new(),
        refresh: false,
    }
}

/// The store key of [`instrument_at`].
pub fn instrument_key(at: i64) -> ProductKey {
    products::key(
        &instrument_at(at),
        ProviderId::register("alpaca").expect("a provider id"),
    )
}

pub fn asset(name: &str) -> Value {
    json!({"rows": [{"symbol": "AAPL", "name": name, "exchange": "NASDAQ", "class": "us_equity"}]})
}

/// A `chains` ask by `symbols`, no class, every expiry and strike.
pub fn chain_ask(symbols: &[&str]) -> Get {
    Get {
        words: [("strikes".to_string(), "all".to_string())].into(),
        ..Get::new(
            DataProduct::Chains,
            symbols.iter().map(|s| s.parse().expect(s)).collect(),
            taji_types::clock::now().as_second(),
        )
    }
}

/// What a chain part reads as, the figures the store holds: its spot, its
/// expiries, and each row's contract, facts and quote.
pub fn chain_seen(part: &Part) -> Value {
    let rows = chain_json(part);
    let quoted: Vec<Value> = rows["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("not a chain: {rows}"))
        .iter()
        .map(|r| {
            let figure = |k: &str| r[k].as_str().map(|d| d.parse::<f64>().expect("a decimal"));
            serde_json::json!([
                r["contract"],
                r["facts"],
                figure("bid"),
                figure("ask"),
                figure("mid"),
                figure("last"),
                r["open_interest"],
                figure("iv"),
                figure("delta")
            ])
        })
        .collect();
    serde_json::json!({"spot": rows["spot"], "expiries": rows["expiries"], "rows": quoted})
}

/// AAPL's daily bars over `[from, to)` off Alpaca on its split basis.
pub fn daily_get(from: i64, to: i64) -> Get {
    Get {
        product: DataProduct::Bars,
        provider: Some(ProviderId::register("alpaca").expect("a provider id")),
        class: None,
        symbols: vec![item(SYMBOL)],
        timeframe: Some(Timeframe::Daily),
        adjustment: Some(Adjustment::SplitSpinoff),
        session: Some(EquitySession::Regular),
        words: BTreeMap::new(),
        limit: None,
        from: Some(from),
        to,
        at: None,
    }
}

pub fn alpaca() -> Policy {
    Policy {
        provider: Some(ProviderId::register("alpaca").expect("a provider id")),
        ..Policy::default()
    }
}

impl Hub {
    /// [`Hub::get`] at the clock, as rows ([`got`]).
    pub async fn got(&self, g: &Get, policy: &Policy) -> Result<Got, ReadError> {
        got(
            g.product,
            self.get(g, policy, taji_types::clock::now().as_second())
                .await,
        )
    }
}

pub fn got_rows(got: Got) -> arrow::array::RecordBatch {
    match got {
        Got::Rows(rows) => rows,
        Got::Miss(miss) => panic!("a miss: {miss:?}"),
    }
}

pub fn micros(rows: &arrow::array::RecordBatch, column: &str) -> Vec<i64> {
    rows.column_by_name(column)
        .and_then(|c| {
            c.as_any()
                .downcast_ref::<arrow::array::TimestampMicrosecondArray>()
        })
        .expect("a time column")
        .values()
        .to_vec()
}

/// `symbol`'s daily bars over `[from, to)` held off `provider` on `adjustment`.
pub fn hold_daily(
    store: &Store,
    symbol: &str,
    provider: ProviderId,
    adjustment: Adjustment,
    (from, to): (i64, i64),
) {
    let rows: Vec<OHLCV> = (0..(to - from) / DAY)
        .map(|i| daily(from + i * DAY, 10.0))
        .collect();
    hold_daily_rows(store, symbol, provider, adjustment, (from, to), rows);
}

/// A flat one-minute bar closing at `close`.
pub fn minute_at(time: i64, close: f64) -> OHLCV {
    OHLCV {
        time,
        open: d(close),
        high: d(close),
        low: d(close),
        close: d(close),
        volume: d(1.0),
        vwap: None,
        ..OHLCV::default()
    }
}

/// `rows` as `symbol`'s daily series, `[from, to)` held.
pub fn hold_daily_rows(
    store: &Store,
    symbol: &str,
    provider: ProviderId,
    adjustment: Adjustment,
    (from, to): (i64, i64),
    rows: Vec<OHLCV>,
) {
    store
        .seed(
            &Series {
                symbol: symbol.into(),
                class: InstrumentClass::Equity,
                interval: Interval::Daily,
                adjustment,
                provider,
                session: EquitySession::Regular,
            },
            &rows,
            (from, to),
            false,
            Fetch {
                at_utc: AFTER_CLOSE,
                from,
                to,
                rows: rows.len(),
                cost_usd: Decimal::ZERO,
            },
            None,
            None,
        )
        .expect("the series");
}

/// A page's `limit` in the paging tests; each fixture holds three pages.
pub const PAGE: usize = 4;

/// `3 * PAGE` instants `step` apart from `base`, the one at `PAGE` sharing
/// the instant before it: two rows of one second astride a page edge.
pub fn edge_seconds(base: i64, step: i64) -> Vec<i64> {
    (0..3 * PAGE)
        .scan(-1_i64, |k, i| {
            if i != PAGE {
                *k += 1;
            }
            Some(base + step * *k)
        })
        .collect()
}

/// `rows` held as `provider`'s `product` for `symbol` (the market where
/// `None`) over `span`, fetched at `fetched`.
pub fn hold_product(
    store: &Store,
    (product, class, symbol): (DataProduct, InstrumentClass, Option<&str>),
    provider: ProviderId,
    span: (i64, i64),
    rows: &[Value],
    fetched: i64,
) {
    let ask = Unit {
        product,
        class,
        asked: symbol.map(item),
        from: Some(span.0),
        to: Some(span.1),
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    };
    let mut rows: Vec<(i64, String)> = rows
        .iter()
        .map(|row| (row["ts_utc"].as_i64().expect("a stamp"), row.to_string()))
        .collect();
    rows.sort();
    store
        .write(&products::key(&ask, provider), &rows, span, fetched)
        .expect("held");
    store.settled().expect("landed");
}

/// Alpaca news stories at `seconds`, the `i`th `n<i>` about `symbols`.
pub fn stories(seconds: &[i64], symbols: &[&str]) -> Vec<Value> {
    seconds
        .iter()
        .zip(0..)
        .map(|(s, i)| {
            json!({"ts_utc": s, "id": format!("n{i}"), "symbols": symbols, "headline": format!("h{i}"),
                "created_at": jiff::Timestamp::from_second(*s).expect("an instant").to_string()})
        })
        .collect()
}

/// Registered `edge` held: one row a day from D0 at [`edge_seconds`], the
/// `PAGE`th an hour into the day before it, so both are knowable at that
/// day's 08:00 UTC.
pub fn edge_series(store: &Store) {
    use super::store::{Available, Custom, Kind, Origin, Provenance, Table};
    let table = Table {
        columns: vec!["value".into()],
        rows: edge_seconds(D0, DAY)
            .into_iter()
            .zip(0_u8..)
            .map(|(ts, i)| {
                let hour = if usize::from(i) == PAGE { 3_600 } else { 0 };
                (ts + hour, vec![f64::from(i)])
            })
            .collect(),
    };
    let custom = Provenance {
        id: "series:edge@1".into(),
        origin: Origin::Custom(Custom {
            name: "edge".into(),
            version: 1,
            sha256: "0".repeat(64),
            kind: Kind::Series,
            columns: table.columns.clone(),
            source: "a test".into(),
            url: None,
            how: None,
            available: Some(Available::LocalTime {
                local_time: "08:00".into(),
                zone: "UTC".into(),
            }),
            from_utc: Some(D0),
            to_utc: Some(D0 + 12 * DAY),
            arrived: Vec::new(),
        }),
        fetched_at_utc: 0,
        cost_usd: Decimal::ZERO,
        rows: table.rows.len(),
        desk_id: "d".into(),
    };
    super::store::write_table(&store.root, &custom, &table).expect("the series");
}

/// `date` at `hour:minute` New York time.
pub fn et(date: &str, hour: i8, minute: i8) -> i64 {
    calendar::et_wall_instant(date.parse().expect("a date"), hour, minute)
        .expect("a wall time")
        .as_second()
}

/// The minute at `t`'s price: it moves, so each bar's OHLC is its own.
pub fn price(t: i64) -> rust_decimal::Decimal {
    d(100.0 + f64::from(u8::try_from((t / 60).rem_euclid(37)).expect("a byte")))
}

/// A `get/<product>` span over `symbols` (the market where empty).
pub fn span_get(
    product: DataProduct,
    class: InstrumentClass,
    symbols: &[&str],
    (from, to): (i64, i64),
) -> Get {
    Get {
        product,
        provider: None,
        class: symbols.is_empty().then_some(class),
        symbols: (symbols.iter())
            .map(|s| Subject::of_row(class, s).expect(s))
            .collect(),
        timeframe: None,
        adjustment: None,
        session: Some(EquitySession::Regular),
        words: BTreeMap::new(),
        limit: None,
        from: Some(from),
        to,
        at: None,
    }
}

/// The providers `hub` reads, best first.
#[must_use]
pub fn linked(hub: &Hub) -> Vec<ProviderId> {
    hub.linked()
}

/// The providers the hub ranks, in order.
pub fn want(hub: &Hub, providers: Vec<ProviderId>) {
    *lock(&hub.wanted) = providers;
}

/// A live `Chain` body of `rows`, its rows completed at `at`, as the hub's
/// chain read builds it.
pub fn chain_body(
    underlying: &str,
    provider: ProviderId,
    spot: Option<Decimal>,
    rows: Vec<ChainRow>,
    window: &ChainWindow,
    at: jiff::Timestamp,
) -> Value {
    let mut body = products::chain_body(underlying, provider, spot, rows, window, Vec::new());
    options::complete_chain(&mut body, at);
    body
}

/// A `chains` part read at now as the hub's chain read answers it.
///
/// # Errors
/// As the hub's chain read refuses it.
pub fn chain_part(part: Part, store: &Store, keep: &ChainKeep) -> Result<Part, ReadError> {
    options::chain_part(part, None, store, keep)
}

/// `facts` admitted to the process's table as a hub seating their source admits
/// them: a store opened with no hub replays its pulls through that source's parse.
///
/// # Panics
/// Other facts held under their id.
pub fn admit(facts: &'static taji_plugin::vendor::Facts) {
    super::plugin::admit(&[facts]).unwrap_or_else(|e| panic!("{e}"));
}

/// The facts the process's table holds for `p`'s source.
#[must_use]
pub fn facts(p: ProviderId) -> Option<&'static taji_plugin::vendor::Facts> {
    super::plugin::facts(p)
}

/// `p`'s source seated off the vault as it stands and linked, as a boot
/// seats a keyless one; `None` where it seats nothing.
pub fn reseat(hub: &Hub, p: ProviderId) -> Option<bool> {
    hub.reseat(p)
}

/// `p`'s gate on `hub`.
///
/// # Errors
/// `NoSource` where no source of `p` is registered.
pub fn gate(hub: &Hub, p: ProviderId) -> Result<Arc<Gate>, VendorError> {
    Ok(hub.gate(p)?)
}

/// The [`Cx`] `hub` hands `p`'s source, so a test reads through the source itself.
pub fn cx(hub: &Hub, p: ProviderId) -> Cx {
    hub.cx(p)
}

/// `g`'s unit as a read makes it, before any provider cuts it to its release.
///
/// # Errors
/// As the read refuses it.
pub fn unit(g: &Get, asked: Option<&Subject>, policy: &Policy) -> Result<Unit, ReadError> {
    super::read::unit(g, asked, policy)
}

/// `ask` off `provider`, cut to its release at `now` ([`products::released_ask`]).
pub fn released_ask(ask: &Unit, provider: ProviderId, now: i64) -> Unit {
    products::released_ask(ask, provider, now)
}

/// The instant `provider`'s rows of a product it lags are held to at `now`
/// ([`products::released`]).
pub fn released(
    provider: ProviderId,
    product: DataProduct,
    class: InstrumentClass,
    symbol: &str,
    now: i64,
) -> Option<i64> {
    products::released(provider, product, class, symbol, now)
}

/// The key `ask`'s rows off `provider` are held under.
pub fn key(ask: &Unit, provider: ProviderId) -> ProductKey {
    products::key(ask, provider)
}

/// `g` as reference rows at `now`, as `get` answers it.
///
/// # Errors
/// The read's refusal of the whole ask.
pub async fn reference_answer(
    hub: &Hub,
    g: &Get,
    policy: &Policy,
    now: i64,
) -> Result<Answer, ReadError> {
    super::reference::answer(hub, g, policy, now).await
}

/// `ask` served off `provider`'s source over `store`, as a read at now is.
///
/// # Errors
/// The source's refusal where nothing is held, or the store's words.
pub async fn serve_product(
    hub: &Hub,
    provider: ProviderId,
    ask: &Unit,
    store: &Store,
) -> Result<Value, VendorError> {
    Ok(hub.serve_product(provider, ask, store).await?)
}

/// [`serve_product`] as a read at `now`.
///
/// # Errors
/// As [`serve_product`].
pub async fn serve_product_at(
    hub: &Hub,
    provider: ProviderId,
    ask: &Unit,
    store: &Store,
    now: i64,
) -> Result<Value, VendorError> {
    let unpaid = (&Paid::default(), false);
    Ok(hub
        .serve_product_at(provider, ask, store, now, unpaid)
        .await?)
}

/// `ask`'s span served over `store` at `now`, `fetch` asked for what it lacks.
///
/// # Errors
/// As [`products::serve_range`].
pub async fn serve_range<
    F: std::future::Future<Output = Result<(Vec<Value>, Option<i64>), VendorError>>,
>(
    ask: &Unit,
    provider: ProviderId,
    store: &Store,
    now: i64,
    fetch: impl Fn(i64, i64) -> F,
) -> Result<Value, VendorError> {
    let fetch = |from, to| {
        let fetched = fetch(from, to);
        async move { Ok(fetched.await?) }
    };
    Ok(products::serve_range(ask, provider, store, now, fetch).await?)
}

/// The part of `ask` `store` does not hold off `provider` at `now`.
pub fn uncovered(ask: &Unit, provider: ProviderId, store: &Store, now: i64) -> Option<(i64, i64)> {
    products::uncovered(ask, provider, &super::grants::Grants::default(), store, now)
}

/// What `store` holds of `ask`'s span, off `pin` where named.
pub fn held_range(ask: &Unit, pin: Option<ProviderId>, store: &Store) -> Option<Value> {
    products::held_range(ask, pin, store)
}

/// A replayed range's span and rows.
pub type RangeReplay = (Option<(i64, i64)>, Vec<(i64, String)>);

/// A kept pull's raw answer replayed as its range serve wrote it: the span
/// and the rows.
///
/// # Errors
/// An ask that does not read back to `dataset`, the parser's words, or a
/// pull that replays as a read at now.
pub fn replayed_range(
    provider: ProviderId,
    pull_ask: &Value,
    product: &str,
    dataset: i64,
    format: &str,
    pages: &[bytes::Bytes],
    at: (i64, i64),
) -> Result<RangeReplay, String> {
    match products::replayed(provider, pull_ask, product, dataset, format, pages, at)? {
        products::Replayed::Range { span, rows, .. } => Ok((span, rows)),
        products::Replayed::Now { .. } => Err("a read at now, not a range".into()),
    }
}

/// `rows` read back off their chain batch are `rows`, each stating its
/// `expiry` as its facts' (the batch has no column for it).
pub fn round_trips(rows: &[ChainRow]) {
    assert!(!rows.is_empty());
    let meta = taji_brokerage::read::ChainMeta {
        underlying: rows[0].underlying.clone(),
        provider: None,
        snapshot_dt: 0,
        spot: None,
        expiries: Vec::new(),
        feed: None,
    };
    let batch = taji_brokerage::read::chain_batch(meta, rows).expect("a chain batch");
    let stated: Vec<ChainRow> = rows
        .iter()
        .cloned()
        .map(|mut row| {
            row.facts.expiry = Some(row.expiry);
            row
        })
        .collect();
    assert_eq!(
        taji_brokerage::read::chain_rows(&batch).as_deref(),
        Ok(stated.as_slice())
    );
}

/// `read` off `provider` kept as the hub keeps it ([`products::serve_read`]).
///
/// # Errors
/// The read's, or the store's words.
pub async fn serve_read<F: std::future::Future<Output = Result<Value, VendorError>>>(
    ask: &Unit,
    provider: ProviderId,
    store: &Store,
    now: i64,
    read: impl Fn(Unit) -> F,
) -> Result<Value, VendorError> {
    let read = |ask| {
        let answer = read(ask);
        async move { Ok(answer.await?) }
    };
    Ok(products::serve_read(ask, provider, store, now, read).await?)
}

/// The `Value` `provider`'s parser reads off `pages` ([`super::raw::parse`]).
///
/// # Errors
/// A format no parser reads, or the parser's words.
pub fn parse(
    provider: ProviderId,
    format: &str,
    pages: &[bytes::Bytes],
    ask: &Unit,
    at_utc: i64,
) -> Result<Value, String> {
    super::raw::parse(provider, format, pages, ask, at_utc)
}

/// `body`'s rows of `product` typed as the hub types a reference answer
/// ([`super::reference::typed`]).
///
/// # Errors
/// A row the schema refuses, in words.
pub fn typed(
    product: DataProduct,
    class: InstrumentClass,
    provider: Option<ProviderId>,
    body: &Value,
) -> Result<arrow::array::RecordBatch, String> {
    super::reference::typed(product, class, provider, body)
}

/// `classes` seated as `p`'s probed grants on `hub`.
pub fn seat_grants(
    hub: &Hub,
    p: ProviderId,
    classes: BTreeMap<InstrumentClass, Option<super::grants::ClassGrant>>,
) {
    super::grants::seat(&hub.grants, std::path::Path::new(""), p, classes);
}

/// `sql` run on `store`'s database in one committed write: a test's seed of
/// a table no read fills (`listings`).
///
/// # Errors
/// The store's words.
pub fn execute(store: &Store, sql: &'static str) -> Result<(), String> {
    super::store::db::write_sync(
        &store.root,
        super::store::db::Applying::default(),
        move |c| c.execute_batch(sql).map_err(|e| e.to_string()),
        |_, ()| Ok(()),
    )
}

/// The one integer `sql` reads off `store`'s database.
///
/// # Errors
/// The store's words.
pub fn count(store: &Store, sql: &'static str) -> Result<i64, String> {
    super::store::db::read(&store.root, move |c| {
        c.query_row(sql, [], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())
    })
}

/// `hub`'s quotes now of `symbol`: a real-time `bid`/`ask` book and, where
/// given, a `last` print, each dated `at` by the vendor, as its first linked
/// provider's. Every symbol no call named then answers no quote. A test
/// dates it at its root's now: the gate refuses a stamp from its future.
///
/// # Panics
/// On a symbol naming no instrument, or a hub with nothing linked.
pub fn quote_at(
    hub: &Hub,
    symbol: &str,
    (bid, ask): (Decimal, Decimal),
    last: Option<Decimal>,
    at: jiff::Timestamp,
) {
    let item = super::untyped_item(symbol).expect("a symbol");
    let class = item.class().expect("an instrument");
    let provider = hub.linked()[0];
    let ns = i64::try_from(at.as_nanosecond()).expect("an instant in range");
    let quote = taji_brokerage::QuoteTick {
        volume: None,
        day: None,
        symbol: item.key(),
        class,
        provider,
        bid_price: Some(bid),
        ask_price: Some(ask),
        bid_size: None,
        ask_size: None,
        ts_event: Some(ns),
        ts_init: ns,
        delayed: Some(false),
        halted: None,
        session: None,
    };
    let trade = last.map(|price| taji_brokerage::TradeTick {
        symbol: item.key(),
        class,
        provider,
        price,
        size: None,
        exchange: None,
        conditions: Vec::new(),
        ts_event: Some(ns),
        ts_init: ns,
        delayed: Some(false),
        last_eligible: None,
        aggressor: None,
        off_exchange: None,
        bid: None,
        ask: None,
        side: None,
    });
    hub.answer_quotes(Some(quote), trade);
}
