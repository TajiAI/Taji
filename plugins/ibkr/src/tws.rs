//! The TWS API calls the adapter makes, as one trait: `ibapi::Client` answers
//! them against a Gateway, `FakeTws` in the tests. `ibapi` keeps its message
//! bus and protobuf decoders crate-private, so the seam is here rather than
//! under the client.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use ibapi::Client;
use ibapi::Error;
use ibapi::accounts::{
    AccountGroup, AccountSummary, AccountSummaryResult, PnL, PnLSingle, Position, PositionUpdate,
};
use ibapi::contracts::tick_types::TickType;
use ibapi::contracts::{
    Contract, ContractDescription, ContractDetails, MarketRule, OptionChain, OptionComputation,
    SecurityType, SmartComponent, TagValue,
};
use ibapi::market_data::historical::{
    Bar, BarSize, Duration as IbDuration, HistogramEntry, Schedule, TickBidAsk, TickLast,
    WhatToShow,
};
use ibapi::market_data::realtime::{
    Bar as RealtimeBar, DepthMarketDataDescription, MarketDepths, TickTypes,
    WhatToShow as RealtimeWhat,
};
use ibapi::market_data::{IgnoreSize, MarketDataType, SmartDepth, TradingHours};
use ibapi::news::{NewsArticleBody, NewsHeadline, NewsProvider};
use ibapi::notices::{Notice, NoticeEvent, TwsLink};
use ibapi::orders::{
    ApiOnly, CompletedOrder, ExecutionFilter, Executions, ExerciseAction, Order, OrderState,
    OrderUpdate, Orders, PlaceOrder,
};
use ibapi::scanner::{ScannerData, ScannerSubscription};
use ibapi::subscriptions::{Gap, SubscriptionItem};
use ibapi::wsh::{WshEventData, WshMetadata};
use time::OffsetDateTime;
use time_tz::TimeZone as _;
use tokio::sync::mpsc;

use taji_plugin::vendor::brokerage::queue::{self, Budget, Charge, Kind, Spend};

use crate::history::Pacer;
use crate::{ERROR_100_HOLD_MS, IbkrError};

pub type TwsFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, IbkrError>> + Send + 'a>>;

/// A batch's send; its error names how many of the orders were written before it.
pub type BatchFut<'a> = Pin<Box<dyn Future<Output = Result<(), (usize, IbkrError)>> + Send + 'a>>;

/// How long a connect may take before the Gateway reads unreachable: boot
/// never waits on a Gateway that is down.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Loopback has no idle close; the period bounds how late a returned Gateway is re-dialled.
pub const WARM_EVERY: Duration = Duration::from_secs(60);

/// How long a one-shot list (orders, positions, the summary) may take.
pub(crate) const LIST_TIMEOUT: Duration = Duration::from_secs(10);

/// IB's option model: the computation a snapshot's tick 13 (83 delayed)
/// carries, or `calculateImpliedVolatility`/`calculateOptionPrice` answers.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Greeks {
    pub iv: Option<f64>,
    pub delta: Option<f64>,
    pub gamma: Option<f64>,
    pub vega: Option<f64>,
    pub theta: Option<f64>,
    pub option_price: Option<f64>,
    pub underlying_price: Option<f64>,
}

impl Greeks {
    /// Whether IB sent any value at all.
    #[must_use]
    pub fn any(&self) -> bool {
        [
            self.iv,
            self.delta,
            self.gamma,
            self.vega,
            self.theta,
            self.option_price,
            self.underlying_price,
        ]
        .iter()
        .any(Option::is_some)
    }
}

/// ibapi answers TWS's not-computed sentinels (-1 for a volatility or price,
/// -2 for a greek) as `None`; a negative volatility or price is still no value.
impl From<&OptionComputation> for Greeks {
    fn from(c: &OptionComputation) -> Self {
        let level = |v: Option<f64>| v.filter(|v| *v >= 0.0);
        Self {
            iv: level(c.implied_volatility),
            delta: c.delta,
            gamma: c.gamma,
            vega: c.vega,
            theta: c.theta,
            option_price: level(c.option_price),
            underlying_price: level(c.underlying_price),
        }
    }
}

/// What one market-data snapshot answered: the tick type ids that landed, the
/// notice code that refused it, if one did, and each value IB sent, live or
/// delayed (a price IB sends as -1, unset, stays `None`); `last_at` is IB's
/// own stamp of the last trade (ticks 45 and 88, UNIX seconds), `at` receipt;
/// `open`, `high` and `low` the session's (ticks 14, 6 and 7; delayed 72 and 73,
/// IB sends no delayed open); `open` before the session opens is the day before's;
/// `greeks` an option's model computation (ticks 13 and 83; the bid, ask and
/// last computations, 10–12 and 80–82, are not read); `bid_exch`,
/// `ask_exch` and `last_exch` the exchange letters of ticks 32, 33 and 84 in
/// the alphabet `bbo` (`RequestParameters.bbo_exchange`) names.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    pub ticks: Vec<i32>,
    pub refused: Option<i32>,
    pub bid: Option<f64>,
    pub ask: Option<f64>,
    pub last: Option<f64>,
    pub bid_size: Option<f64>,
    pub ask_size: Option<f64>,
    pub last_size: Option<f64>,
    pub volume: Option<f64>,
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub last_at: Option<i64>,
    pub greeks: Option<Greeks>,
    pub bid_exch: Option<String>,
    pub ask_exch: Option<String>,
    pub last_exch: Option<String>,
    pub bbo: Option<String>,
    /// IB's halt code (tick 49, 90 delayed): 0 trading, above 0 halted; an
    /// unset -1 is none.
    pub halt: Option<f64>,
    #[serde(with = "unix_seconds")]
    pub at: OffsetDateTime,
}

/// `at` as UTC seconds: `time`'s serde follows feature flags, and a pull is
/// kept forever.
mod unix_seconds {
    use serde::{Deserialize, Deserializer, Serializer};
    use time::OffsetDateTime;

    pub fn serialize<S: Serializer>(at: &OffsetDateTime, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_i64(at.unix_timestamp())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<OffsetDateTime, D::Error> {
        OffsetDateTime::from_unix_timestamp(i64::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            ticks: Vec::new(),
            refused: None,
            bid: None,
            ask: None,
            last: None,
            bid_size: None,
            ask_size: None,
            last_size: None,
            volume: None,
            open: None,
            high: None,
            low: None,
            last_at: None,
            greeks: None,
            bid_exch: None,
            ask_exch: None,
            last_exch: None,
            bbo: None,
            halt: None,
            at: OffsetDateTime::UNIX_EPOCH,
        }
    }
}

impl Snapshot {
    /// One market-data tick into the fields, and whether it moved one of
    /// them; each tick id is listed once.
    pub fn apply(&mut self, tick: TickTypes) -> bool {
        let values = |s: &Self| {
            (
                s.bid,
                s.ask,
                s.last,
                s.bid_size,
                s.ask_size,
                s.last_size,
                (s.volume, s.open, s.high, s.low),
                s.last_at,
                s.greeks,
                s.bid_exch.clone(),
                s.ask_exch.clone(),
                (s.last_exch.clone(), s.halt),
            )
        };
        let before = values(self);
        match tick {
            TickTypes::Price(t) => self.take(i32::from(t.tick_type), t.price),
            TickTypes::Size(t) => self.take(i32::from(t.tick_type), t.size),
            TickTypes::PriceSize(t) => {
                self.take(i32::from(t.price_tick_type), t.price);
                self.take_value(i32::from(t.size_tick_type), t.size);
            }
            TickTypes::String(t)
                if matches!(
                    t.tick_type,
                    TickType::LastTimestamp | TickType::DelayedLastTimestamp
                ) =>
            {
                self.last_at = t.value.trim().parse().ok();
            }
            TickTypes::String(t) => match t.tick_type {
                TickType::BidExch => self.bid_exch = Some(t.value),
                TickType::AskExch => self.ask_exch = Some(t.value),
                TickType::LastExch => self.last_exch = Some(t.value),
                _ => {}
            },
            TickTypes::Generic(t)
                if matches!(t.tick_type, TickType::Halted | TickType::DelayedHalted)
                    && t.value >= 0.0 =>
            {
                self.halt = Some(t.value);
            }
            TickTypes::RequestParameters(p) if !p.bbo_exchange.is_empty() => {
                self.bbo = Some(p.bbo_exchange);
            }
            TickTypes::OptionComputation(c)
                if matches!(
                    c.tick_type,
                    TickType::ModelOption | TickType::DelayedModelOption
                ) =>
            {
                self.greeks = Some(Greeks::from(&c));
                let tick = i32::from(c.tick_type);
                if !self.ticks.contains(&tick) {
                    self.ticks.push(tick);
                }
            }
            _ => {}
        }
        values(self) != before
    }

    /// One tick, listed once under its id, and its value.
    fn take(&mut self, tick: i32, value: f64) {
        if !self.ticks.contains(&tick) {
            self.ticks.push(tick);
        }
        self.take_value(tick, value);
    }

    /// One tick's value into its field: the live id or its delayed twin.
    fn take_value(&mut self, tick: i32, value: f64) {
        let field = match tick {
            1 | 66 => &mut self.bid,
            2 | 67 => &mut self.ask,
            4 | 68 => &mut self.last,
            0 | 69 => &mut self.bid_size,
            3 | 70 => &mut self.ask_size,
            5 | 71 => &mut self.last_size,
            8 | 74 => &mut self.volume,
            14 => &mut self.open,
            6 | 72 => &mut self.high,
            7 | 73 => &mut self.low,
            _ => return,
        };
        if value >= 0.0 {
            *field = Some(value);
        }
    }
}

/// What a generic-tick read answered, by IB's tick id: each number and each
/// string, the last of each id kept as IB sent it (an unset -1 included).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Generic {
    pub values: BTreeMap<i32, f64>,
    pub strings: BTreeMap<i32, String>,
}

impl Generic {
    #[must_use]
    pub fn of(ticks: Vec<TickTypes>) -> Self {
        let mut out = Self::default();
        for tick in ticks {
            out.apply(tick);
        }
        out
    }

    pub fn apply(&mut self, tick: TickTypes) {
        match tick {
            TickTypes::Price(t) => self.value(i32::from(t.tick_type), t.price),
            TickTypes::Size(t) => self.value(i32::from(t.tick_type), t.size),
            TickTypes::Generic(t) => self.value(i32::from(t.tick_type), t.value),
            TickTypes::PriceSize(t) => {
                self.value(i32::from(t.price_tick_type), t.price);
                self.value(i32::from(t.size_tick_type), t.size);
            }
            TickTypes::String(t) => {
                self.strings.insert(i32::from(t.tick_type), t.value);
            }
            _ => {}
        }
    }

    fn value(&mut self, id: i32, value: f64) {
        self.values.insert(id, value);
    }

    #[must_use]
    pub fn get(&self, id: i32) -> Option<f64> {
        self.values.get(&id).copied()
    }

    #[must_use]
    pub fn text(&self, id: i32) -> Option<&str> {
        self.strings.get(&id).map(String::as_str)
    }
}

/// One item of a live stream: data, a notice IB sent without ending it, or
/// the error that ended it, always the last.
pub type Frame<T> = Result<SubscriptionItem<T>, IbkrError>;

/// A live stream's items until it ends; dropping it cancels the request.
pub type Frames<T> = mpsc::UnboundedReceiver<Frame<T>>;

/// What the order stream carries: an update, or a notice bound to an order
/// (a rejection, or 202 for a confirmed cancel).
#[derive(Debug, Clone)]
pub enum OrderEvent {
    Update(Box<OrderUpdate>),
    Notice(Notice),
}

pub trait Tws: Send + Sync {
    fn managed_accounts(&self) -> TwsFut<'_, Vec<String>>;
    fn account_summary(&self, tags: &'static [&'static str]) -> TwsFut<'_, Summary>;
    fn contract_details(&self, contract: Contract) -> TwsFut<'_, Vec<ContractDetails>>;
    #[allow(clippy::too_many_arguments)] // the TWS request's own fields
    fn historical_data(
        &self,
        contract: Contract,
        bar_size: BarSize,
        end: OffsetDateTime,
        duration: IbDuration,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<Bar>>;
    /// One window ending now: `ADJUSTED_LAST` takes no end date.
    fn historical_data_to_now(
        &self,
        contract: Contract,
        bar_size: BarSize,
        duration: IbDuration,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<Bar>>;
    fn head_timestamp(
        &self,
        contract: Contract,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, OffsetDateTime>;
    /// Up to `count` prints from `start` on (IB answers at most 1000, plus the
    /// rest of the last second).
    fn historical_ticks_trades(
        &self,
        contract: Contract,
        start: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickLast>>;
    /// Up to `count` quotes from `start` on, as the prints.
    fn historical_ticks_bid_ask(
        &self,
        contract: Contract,
        start: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickBidAsk>>;
    /// Up to `count` quotes ending at `end` (IB's one of start or end).
    fn historical_ticks_bid_ask_ending(
        &self,
        contract: Contract,
        end: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickBidAsk>>;
    fn matching_symbols(&self, pattern: String) -> TwsFut<'_, Vec<ContractDescription>>;
    /// `reqSecDefOptParams`: one row per exchange and trading class;
    /// `exchange` is a future's own (IB's `futFopExchange`), empty for none.
    fn option_chain(
        &self,
        symbol: String,
        security_type: SecurityType,
        conid: i32,
        exchange: String,
    ) -> TwsFut<'_, Vec<OptionChain>>;
    /// `calculateImpliedVolatility` at a hypothetical option and underlying
    /// price.
    fn implied_volatility(
        &self,
        contract: Contract,
        option_price: f64,
        underlying_price: f64,
    ) -> TwsFut<'_, OptionComputation>;
    /// `calculateOptionPrice` at a hypothetical volatility and underlying
    /// price.
    fn option_price(
        &self,
        contract: Contract,
        volatility: f64,
        underlying_price: f64,
    ) -> TwsFut<'_, OptionComputation>;
    fn market_rule(&self, id: i32) -> TwsFut<'_, MarketRule>;
    fn market_depth_exchanges(&self) -> TwsFut<'_, Vec<DepthMarketDataDescription>>;
    /// The regular sessions of the `duration` ending at `end`.
    fn historical_schedules(
        &self,
        contract: Contract,
        duration: IbDuration,
        end: OffsetDateTime,
    ) -> TwsFut<'_, Schedule>;
    /// The account's first P&L frame; the subscription drops after it.
    fn pnl(&self, account: String) -> TwsFut<'_, PnL>;
    /// One position's first P&L frame; the subscription drops after it.
    fn pnl_single(&self, account: String, conid: i32) -> TwsFut<'_, PnLSingle>;
    /// The next order id for this client. Unique per client id only.
    fn next_order_id(&self) -> TwsFut<'_, i32>;
    /// The client id this connection placed its orders under.
    fn client_id(&self) -> i32;
    /// Held from asking an order id to sending its order, by every broker on
    /// this connection, so two places never share an id or send them out of
    /// order.
    fn placing(&self) -> &tokio::sync::Mutex<()>;
    /// The executions on every account the login holds, each followed by its
    /// commission report: today's, or those after `since` (IB's filter time,
    /// `yyyymmdd-hh:mm:ss` in UTC) as far back as the Gateway keeps them.
    fn executions(&self, since: Option<String>) -> TwsFut<'_, Vec<Executions>>;
    fn place_order(&self, order_id: i32, contract: Contract, order: Order) -> TwsFut<'_, ()>;
    /// Each order in turn, as given: a group's parent before its children,
    /// `transmit` on the last alone.
    fn place_orders(&self, orders: Vec<(i32, Contract, Order)>) -> BatchFut<'_>;
    /// IB's margin and commission estimate for `order`, sent `what_if`: it
    /// consumes `order_id` and places nothing.
    fn what_if(&self, order_id: i32, contract: Contract, order: Order) -> TwsFut<'_, OrderState>;
    /// IB's `exerciseOptions`, which takes its own order id off the client's
    /// counter: the caller holds the id lock across it.
    fn exercise_options(
        &self,
        contract: Contract,
        action: ExerciseAction,
        qty: i32,
        account: String,
        ovrd: bool,
    ) -> TwsFut<'_, Frames<PlaceOrder>>;
    fn cancel_order(&self, order_id: i32) -> TwsFut<'_, ()>;
    fn all_open_orders(&self) -> TwsFut<'_, Vec<Orders>>;
    fn completed_orders(&self, api_only: bool) -> TwsFut<'_, Vec<CompletedOrder>>;
    /// Every order status, open order, execution and order-bound notice this
    /// client hears, until the client drops.
    fn order_updates(&self) -> TwsFut<'_, mpsc::UnboundedReceiver<OrderEvent>>;
    fn positions(&self) -> TwsFut<'_, Vec<Position>>;
    fn switch_market_data_type(&self, kind: MarketDataType) -> TwsFut<'_, ()>;
    fn market_data_snapshot(&self, contract: Contract, timeout: Duration) -> TwsFut<'_, Snapshot>;
    /// `generic` ticks on a `reqMktData` stream (IB refuses them on a
    /// snapshot), as [`read_ticks`] collects them; the stream is then dropped,
    /// which cancels it.
    fn market_data_ticks(
        &self,
        contract: Contract,
        generic: &'static [&'static str],
        timeout: Duration,
        done: &'static [TickType],
    ) -> TwsFut<'_, Vec<TickTypes>>;
    /// `reqHistogramData`: volume by price over the `period` ending now.
    fn histogram(
        &self,
        contract: Contract,
        hours: TradingHours,
        period: BarSize,
    ) -> TwsFut<'_, Vec<HistogramEntry>>;
    /// 5 s `TRADES` bars.
    fn realtime_bars(
        &self,
        contract: Contract,
        hours: TradingHours,
    ) -> TwsFut<'_, Frames<RealtimeBar>>;
    /// `reqMktData` streaming with `generic` ticks: live where subscribed,
    /// else delayed.
    fn market_data_stream(
        &self,
        contract: Contract,
        generic: &'static [&'static str],
    ) -> TwsFut<'_, Frames<TickTypes>>;
    /// Tick-by-tick `Last` prints.
    fn tick_by_tick_last(&self, contract: Contract) -> TwsFut<'_, Frames<TickLast>>;
    /// `rows` a side: smart depth on SMART ([`smart_depth`]).
    fn market_depth(&self, contract: Contract, rows: i32) -> TwsFut<'_, Frames<MarketDepths>>;
    /// The news providers the account subscribes to.
    fn news_providers(&self) -> TwsFut<'_, Vec<NewsProvider>>;
    /// Up to `total` headlines on `conid` from `codes` in `[start, end]`,
    /// until IB's end marker or a notice.
    fn historical_news(
        &self,
        conid: i32,
        codes: Vec<String>,
        start: OffsetDateTime,
        end: OffsetDateTime,
        total: u8,
    ) -> TwsFut<'_, Vec<NewsHeadline>>;
    fn news_article(&self, code: String, id: String) -> TwsFut<'_, NewsArticleBody>;
    /// Wall Street Horizon's metadata, which IB requires before event data.
    fn wsh_metadata(&self) -> TwsFut<'_, WshMetadata>;
    fn wsh_events(&self, conid: i32, limit: i32) -> TwsFut<'_, WshEventData>;
    /// IB's JSON `filter` passed verbatim; the first frame answers.
    fn wsh_events_by_filter(&self, filter: String, limit: i32) -> TwsFut<'_, WshEventData>;
    /// The scan's first frame; the subscription is dropped with it, which
    /// cancels it.
    fn scan(&self, sub: ScannerSubscription, filter: Vec<TagValue>)
    -> TwsFut<'_, Vec<ScannerData>>;
    /// IB's scanner parameters, its XML as sent.
    fn scanner_parameters(&self) -> TwsFut<'_, String>;
    /// The exchanges behind the letters of the `bbo` alphabet.
    fn smart_components(&self, bbo: String) -> TwsFut<'_, Vec<SmartComponent>>;
    fn is_connected(&self) -> bool;
    /// Whether IB's servers are out of the Gateway's reach, as this session's
    /// notices last said it (1100, or 2110 to a session opened in the outage).
    fn link_lost(&self) -> bool;
    fn server_time(&self) -> TwsFut<'_, OffsetDateTime>;
    /// The Gateway's IANA zone from the handshake. Intraday bars already come
    /// as epoch seconds under server ≥213, so a bar's UTC stamp needs no zone;
    /// this is what the keyed test prints to show which zone the Gateway runs.
    fn time_zone(&self) -> Option<String>;
    /// Request-less notices: connectivity (1100/1101/1102) and farm status
    /// (2104/2105/2106), for the row's `bound`/`reason`.
    fn notice_stream(&self) -> Result<mpsc::UnboundedReceiver<Notice>, IbkrError>;
}

/// What a contract's 5 s bars show: ibapi 5.4.0 names `AGGTRADES` "required
/// for crypto contracts: TWS rejects `TRADES` for crypto with error 10299".
#[must_use]
pub fn realtime_what(contract: &Contract) -> RealtimeWhat {
    if contract.security_type == Some(SecurityType::Crypto) {
        RealtimeWhat::AggTrades
    } else {
        RealtimeWhat::Trades
    }
}

/// A client on `host:port` as `client_id`, which reconnects on its own after a
/// drop. Every client asks delayed data once: IB serves live where the user
/// subscribes and delayed otherwise.
///
/// # Errors
/// `ClientIdTaken` on 326, `Unreachable` when nothing answers in
/// [`CONNECT_TIMEOUT`].
pub async fn connect(host: &str, port: u16, client_id: i32) -> Result<Arc<Client>, IbkrError> {
    let address = format!("{host}:{port}");
    let client = tokio::time::timeout(
        CONNECT_TIMEOUT,
        Client::builder()
            .address(address.clone())
            .client_id(client_id)
            .reconnect_forever()
            .connect(),
    )
    .await
    .map_err(|_| IbkrError::Unreachable(format!("no answer from {address} in 5 s")))?
    .map_err(IbkrError::from)?;
    client
        .switch_market_data_type(MarketDataType::Delayed)
        .await
        .map_err(IbkrError::from)?;
    Ok(Arc::new(client))
}

/// One connection per `(host, port, client_id)` for the process, shared by
/// every row, reboot and link that dials it: the Gateway refuses a second
/// connection on a held id (326), and a connection takes one order stream
/// (`AlreadySubscribed`), which [`Session::order_updates`] fans out.
pub struct Session {
    client: Arc<Client>,
    orders: tokio::sync::Mutex<Option<Arc<std::sync::Mutex<Vec<OrderTx>>>>>,
    summary: Arc<Standing>,
    placing: tokio::sync::Mutex<()>,
    lists: tokio::sync::Mutex<()>,
}

/// One connection's budgets over its [`Tws`]: IB's message rate (50 a
/// second at the 100-line floor, since lines are not readable over the API)
/// on every request, and the history pacer on the history reads no caller
/// paces. A refused request is never sent.
pub struct Metered {
    inner: Arc<dyn Tws>,
    msgs: Arc<Budget>,
    pacer: Arc<Pacer>,
    /// A market-data line per live stream: its symbol and a token the
    /// forwarding task holds, so a dropped stream's entry reads dead.
    lines: std::sync::Mutex<Vec<(String, std::sync::Weak<()>)>>,
}

impl Metered {
    #[must_use]
    pub fn new(inner: Arc<dyn Tws>) -> Self {
        Self {
            inner,
            msgs: Budget::new("ibkr-msgs", MSGS_PER_SECOND, Duration::from_secs(1)),
            pacer: Arc::default(),
            lines: std::sync::Mutex::default(),
        }
    }

    /// `frames` as one market-data line on `contract` until either end drops.
    fn line<T: Send + 'static>(&self, contract: &Contract, mut frames: Frames<T>) -> Frames<T> {
        let key = match crate::contract::spell(contract) {
            spelled if spelled.is_empty() => contract.symbol.to_string(),
            spelled => spelled,
        };
        let token = Arc::new(());
        {
            let mut lines = lock(&self.lines);
            lines.retain(|(_, held)| held.strong_count() > 0);
            lines.push((key, Arc::downgrade(&token)));
        }
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let _line = token;
            loop {
                let frame = tokio::select! {
                    () = tx.closed() => return,
                    frame = frames.recv() => frame,
                };
                let Some(frame) = frame else { return };
                if tx.send(frame).is_err() {
                    return;
                }
            }
        });
        rx
    }

    /// This connection's history pacing: IB meters requests per connection.
    #[must_use]
    pub fn pacer(&self) -> Arc<Pacer> {
        Arc::clone(&self.pacer)
    }

    /// The message rate, the history pacing windows and the symbols holding a
    /// live line, as scopes.
    #[must_use]
    pub fn spend(&self) -> Vec<Spend> {
        let mut all = vec![
            self.msgs
                .spend()
                .as_scope("messages", &["bars", "quotes", "orders", "account"]),
        ];
        all.extend(self.pacer.spend());
        let held: std::collections::HashSet<String> = (lock(&self.lines).iter())
            .filter(|(_, held)| held.strong_count() > 0)
            .map(|(key, _)| key.clone())
            .collect();
        // Lines are unreadable over the API, so no quota.
        all.push(Spend::symbols(held.len(), None).as_scope(
            "stream",
            &["bars", "quotes", "trades", "depth", "imbalance"],
        ));
        all
    }

    /// `call` sent once `cost` messages are admitted.
    fn metered<'a, T: 'a>(
        &'a self,
        kind: Kind,
        cost: usize,
        call: impl FnOnce() -> TwsFut<'a, T> + Send + 'a,
    ) -> TwsFut<'a, T> {
        Box::pin(async move {
            self.admit(kind, cost)?;
            let out = call().await;
            if let Err(e) = &out {
                self.held_by(e);
            }
            out
        })
    }

    fn admit(&self, kind: Kind, cost: usize) -> Result<(), IbkrError> {
        let charge = Charge {
            budget: Arc::clone(&self.msgs),
            cost: u32::try_from(cost).unwrap_or(u32::MAX),
        };
        queue::admit(kind, vec![charge])
            .map(drop)
            .map_err(IbkrError::Budget)
    }

    /// An error 100 holds the budget its second: three in a row end the
    /// session in reject mode.
    fn held_by(&self, e: &IbkrError) {
        if let IbkrError::RateLimited {
            retry_after_ms: ERROR_100_HOLD_MS,
            ..
        } = e
        {
            self.msgs
                .hold(tokio::time::Instant::now() + Duration::from_millis(ERROR_100_HOLD_MS));
        }
    }
}

/// IB's 50 messages a second at 100 market-data lines, the floor (`plugins/ibkr/README.md`).
const MSGS_PER_SECOND: u32 = 50;

impl Tws for Metered {
    fn managed_accounts(&self) -> TwsFut<'_, Vec<String>> {
        self.metered(Kind::Read, 1, move || self.inner.managed_accounts())
    }
    fn account_summary(&self, tags: &'static [&'static str]) -> TwsFut<'_, Summary> {
        self.metered(Kind::Read, 1, move || self.inner.account_summary(tags))
    }
    fn contract_details(&self, contract: Contract) -> TwsFut<'_, Vec<ContractDetails>> {
        self.metered(Kind::Read, 1, move || self.inner.contract_details(contract))
    }
    fn historical_data(
        &self,
        contract: Contract,
        bar_size: BarSize,
        end: OffsetDateTime,
        duration: IbDuration,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<Bar>> {
        self.metered(Kind::Read, 1, move || {
            self.inner
                .historical_data(contract, bar_size, end, duration, what, hours)
        })
    }
    fn historical_data_to_now(
        &self,
        contract: Contract,
        bar_size: BarSize,
        duration: IbDuration,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<Bar>> {
        self.metered(Kind::Read, 1, move || {
            self.inner
                .historical_data_to_now(contract, bar_size, duration, what, hours)
        })
    }
    fn head_timestamp(
        &self,
        contract: Contract,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, OffsetDateTime> {
        self.metered(Kind::Read, 1, move || {
            boxed(async move {
                self.pacer.pace(&contract, 1)?;
                self.inner.head_timestamp(contract, what, hours).await
            })
        })
    }
    fn historical_ticks_trades(
        &self,
        contract: Contract,
        start: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickLast>> {
        self.metered(Kind::Read, 1, move || {
            self.inner
                .historical_ticks_trades(contract, start, count, hours)
        })
    }
    fn historical_ticks_bid_ask(
        &self,
        contract: Contract,
        start: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickBidAsk>> {
        self.metered(Kind::Read, 1, move || {
            self.inner
                .historical_ticks_bid_ask(contract, start, count, hours)
        })
    }
    fn historical_ticks_bid_ask_ending(
        &self,
        contract: Contract,
        end: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickBidAsk>> {
        self.metered(Kind::Read, 1, move || {
            self.inner
                .historical_ticks_bid_ask_ending(contract, end, count, hours)
        })
    }
    fn matching_symbols(&self, pattern: String) -> TwsFut<'_, Vec<ContractDescription>> {
        self.metered(Kind::Read, 1, move || self.inner.matching_symbols(pattern))
    }
    fn option_chain(
        &self,
        symbol: String,
        security_type: SecurityType,
        conid: i32,
        exchange: String,
    ) -> TwsFut<'_, Vec<OptionChain>> {
        self.metered(Kind::Read, 1, move || {
            self.inner
                .option_chain(symbol, security_type, conid, exchange)
        })
    }
    fn implied_volatility(
        &self,
        contract: Contract,
        option_price: f64,
        underlying_price: f64,
    ) -> TwsFut<'_, OptionComputation> {
        self.metered(Kind::Read, 1, move || {
            self.inner
                .implied_volatility(contract, option_price, underlying_price)
        })
    }
    fn option_price(
        &self,
        contract: Contract,
        volatility: f64,
        underlying_price: f64,
    ) -> TwsFut<'_, OptionComputation> {
        self.metered(Kind::Read, 1, move || {
            self.inner
                .option_price(contract, volatility, underlying_price)
        })
    }
    fn market_rule(&self, id: i32) -> TwsFut<'_, MarketRule> {
        self.metered(Kind::Read, 1, move || self.inner.market_rule(id))
    }
    fn market_depth_exchanges(&self) -> TwsFut<'_, Vec<DepthMarketDataDescription>> {
        self.metered(Kind::Read, 1, move || self.inner.market_depth_exchanges())
    }
    fn historical_schedules(
        &self,
        contract: Contract,
        duration: IbDuration,
        end: OffsetDateTime,
    ) -> TwsFut<'_, Schedule> {
        self.metered(Kind::Read, 1, move || {
            boxed(async move {
                self.pacer.pace(&contract, 1)?;
                self.inner
                    .historical_schedules(contract, duration, end)
                    .await
            })
        })
    }
    fn pnl(&self, account: String) -> TwsFut<'_, PnL> {
        self.metered(Kind::Read, 1, move || self.inner.pnl(account))
    }
    fn pnl_single(&self, account: String, conid: i32) -> TwsFut<'_, PnLSingle> {
        self.metered(Kind::Read, 1, move || self.inner.pnl_single(account, conid))
    }
    /// ibapi's local counter sends no message, so it spends no budget.
    fn next_order_id(&self) -> TwsFut<'_, i32> {
        self.inner.next_order_id()
    }
    fn client_id(&self) -> i32 {
        self.inner.client_id()
    }
    fn placing(&self) -> &tokio::sync::Mutex<()> {
        self.inner.placing()
    }
    fn executions(&self, since: Option<String>) -> TwsFut<'_, Vec<Executions>> {
        self.metered(Kind::Read, 1, move || self.inner.executions(since))
    }
    fn place_order(&self, order_id: i32, contract: Contract, order: Order) -> TwsFut<'_, ()> {
        self.metered(Kind::Write, 1, move || {
            self.inner.place_order(order_id, contract, order)
        })
    }
    /// Admitted whole, or refused before any order is written.
    fn place_orders(&self, orders: Vec<(i32, Contract, Order)>) -> BatchFut<'_> {
        Box::pin(async move {
            self.admit(Kind::Write, orders.len()).map_err(|e| (0, e))?;
            let out = self.inner.place_orders(orders).await;
            if let Err((_, e)) = &out {
                self.held_by(e);
            }
            out
        })
    }
    fn what_if(&self, order_id: i32, contract: Contract, order: Order) -> TwsFut<'_, OrderState> {
        self.metered(Kind::Write, 1, move || {
            self.inner.what_if(order_id, contract, order)
        })
    }
    fn exercise_options(
        &self,
        contract: Contract,
        action: ExerciseAction,
        qty: i32,
        account: String,
        ovrd: bool,
    ) -> TwsFut<'_, Frames<PlaceOrder>> {
        self.metered(Kind::Write, 1, move || {
            self.inner
                .exercise_options(contract, action, qty, account, ovrd)
        })
    }
    fn cancel_order(&self, order_id: i32) -> TwsFut<'_, ()> {
        self.metered(Kind::Write, 1, move || self.inner.cancel_order(order_id))
    }
    fn all_open_orders(&self) -> TwsFut<'_, Vec<Orders>> {
        self.metered(Kind::Read, 1, move || self.inner.all_open_orders())
    }
    fn completed_orders(&self, api_only: bool) -> TwsFut<'_, Vec<CompletedOrder>> {
        self.metered(Kind::Read, 1, move || self.inner.completed_orders(api_only))
    }
    fn order_updates(&self) -> TwsFut<'_, mpsc::UnboundedReceiver<OrderEvent>> {
        self.inner.order_updates()
    }
    fn positions(&self) -> TwsFut<'_, Vec<Position>> {
        self.metered(Kind::Read, 1, move || self.inner.positions())
    }
    fn switch_market_data_type(&self, kind: MarketDataType) -> TwsFut<'_, ()> {
        self.metered(Kind::Read, 1, move || {
            self.inner.switch_market_data_type(kind)
        })
    }
    fn market_data_snapshot(&self, contract: Contract, timeout: Duration) -> TwsFut<'_, Snapshot> {
        self.metered(Kind::Read, 1, move || {
            self.inner.market_data_snapshot(contract, timeout)
        })
    }
    fn market_data_ticks(
        &self,
        contract: Contract,
        generic: &'static [&'static str],
        timeout: Duration,
        done: &'static [TickType],
    ) -> TwsFut<'_, Vec<TickTypes>> {
        self.metered(Kind::Read, 1, move || {
            self.inner
                .market_data_ticks(contract, generic, timeout, done)
        })
    }
    fn histogram(
        &self,
        contract: Contract,
        hours: TradingHours,
        period: BarSize,
    ) -> TwsFut<'_, Vec<HistogramEntry>> {
        self.metered(Kind::Read, 1, move || {
            boxed(async move {
                self.pacer.pace(&contract, 1)?;
                self.inner.histogram(contract, hours, period).await
            })
        })
    }
    fn realtime_bars(
        &self,
        contract: Contract,
        hours: TradingHours,
    ) -> TwsFut<'_, Frames<RealtimeBar>> {
        self.metered(Kind::Read, 1, move || {
            boxed(async move {
                self.pacer.pace(&contract, 1)?;
                let frames = self.inner.realtime_bars(contract.clone(), hours).await?;
                Ok(self.line(&contract, frames))
            })
        })
    }
    fn market_data_stream(
        &self,
        contract: Contract,
        generic: &'static [&'static str],
    ) -> TwsFut<'_, Frames<TickTypes>> {
        self.metered(Kind::Read, 1, move || {
            boxed(async move {
                let frames = self
                    .inner
                    .market_data_stream(contract.clone(), generic)
                    .await?;
                Ok(self.line(&contract, frames))
            })
        })
    }
    fn tick_by_tick_last(&self, contract: Contract) -> TwsFut<'_, Frames<TickLast>> {
        self.metered(Kind::Read, 1, move || {
            boxed(async move {
                let frames = self.inner.tick_by_tick_last(contract.clone()).await?;
                Ok(self.line(&contract, frames))
            })
        })
    }
    fn market_depth(&self, contract: Contract, rows: i32) -> TwsFut<'_, Frames<MarketDepths>> {
        self.metered(Kind::Read, 1, move || {
            boxed(async move {
                let frames = self.inner.market_depth(contract.clone(), rows).await?;
                Ok(self.line(&contract, frames))
            })
        })
    }
    fn news_providers(&self) -> TwsFut<'_, Vec<NewsProvider>> {
        self.metered(Kind::Read, 1, move || self.inner.news_providers())
    }
    fn historical_news(
        &self,
        conid: i32,
        codes: Vec<String>,
        start: OffsetDateTime,
        end: OffsetDateTime,
        total: u8,
    ) -> TwsFut<'_, Vec<NewsHeadline>> {
        self.metered(Kind::Read, 1, move || {
            self.inner.historical_news(conid, codes, start, end, total)
        })
    }
    fn news_article(&self, code: String, id: String) -> TwsFut<'_, NewsArticleBody> {
        self.metered(Kind::Read, 1, move || self.inner.news_article(code, id))
    }
    fn wsh_metadata(&self) -> TwsFut<'_, WshMetadata> {
        self.metered(Kind::Read, 1, move || self.inner.wsh_metadata())
    }
    fn wsh_events(&self, conid: i32, limit: i32) -> TwsFut<'_, WshEventData> {
        self.metered(Kind::Read, 1, move || self.inner.wsh_events(conid, limit))
    }
    fn wsh_events_by_filter(&self, filter: String, limit: i32) -> TwsFut<'_, WshEventData> {
        self.metered(Kind::Read, 1, move || {
            self.inner.wsh_events_by_filter(filter, limit)
        })
    }
    fn scan(
        &self,
        sub: ScannerSubscription,
        filter: Vec<TagValue>,
    ) -> TwsFut<'_, Vec<ScannerData>> {
        self.metered(Kind::Read, 1, move || self.inner.scan(sub, filter))
    }
    fn scanner_parameters(&self) -> TwsFut<'_, String> {
        self.metered(Kind::Read, 1, move || self.inner.scanner_parameters())
    }
    fn smart_components(&self, bbo: String) -> TwsFut<'_, Vec<SmartComponent>> {
        self.metered(Kind::Read, 1, move || self.inner.smart_components(bbo))
    }
    fn is_connected(&self) -> bool {
        self.inner.is_connected()
    }
    fn link_lost(&self) -> bool {
        self.inner.link_lost()
    }
    fn server_time(&self) -> TwsFut<'_, OffsetDateTime> {
        self.metered(Kind::Read, 1, move || self.inner.server_time())
    }
    fn time_zone(&self) -> Option<String> {
        self.inner.time_zone()
    }
    fn notice_stream(&self) -> Result<mpsc::UnboundedReceiver<Notice>, IbkrError> {
        self.inner.notice_stream()
    }
}

type OrderTx = mpsc::UnboundedSender<OrderEvent>;

type Held = Vec<((String, u16, i32), Arc<Session>, Arc<Metered>)>;

static SESSIONS: tokio::sync::Mutex<Held> = tokio::sync::Mutex::const_new(Vec::new());

/// Each held session's scopes by `host:port/client_id`; none while a dial
/// holds the list.
#[must_use]
pub fn rate_limits() -> Vec<(String, Vec<Spend>)> {
    let Ok(held) = SESSIONS.try_lock() else {
        return Vec::new();
    };
    (held.iter())
        .map(|((host, port, id), _, metered)| (format!("{host}:{port}/{id}"), metered.spend()))
        .collect()
}

/// The process's session on `host:port` as `client_id`, dialled on the first
/// ask. A failed dial is not kept.
///
/// # Errors
/// As [`connect`].
pub async fn session(host: &str, port: u16, client_id: i32) -> Result<Arc<Metered>, IbkrError> {
    dial(host, port, client_id)
        .await
        .map(|(session, _)| session)
}

/// [`session`], and whether this call dialled it rather than finding it held.
///
/// # Errors
/// As [`connect`].
pub async fn dial(
    host: &str,
    port: u16,
    client_id: i32,
) -> Result<(Arc<Metered>, bool), IbkrError> {
    let key = (host.to_string(), port, client_id);
    let mut held = SESSIONS.lock().await;
    if let Some((_, _, metered)) = held.iter().find(|(k, ..)| *k == key) {
        return Ok((Arc::clone(metered), false));
    }
    let session = Arc::new(Session {
        client: connect(host, port, client_id).await?,
        orders: tokio::sync::Mutex::const_new(None),
        summary: Arc::new(Standing::new()),
        placing: tokio::sync::Mutex::const_new(()),
        lists: tokio::sync::Mutex::const_new(()),
    });
    if let Ok(notices) = Tws::notice_stream(&*session.client) {
        session.summary.watch(notices);
    }
    let metered = Arc::new(Metered::new(session.clone()));
    held.push((key, session, Arc::clone(&metered)));
    Ok((metered, true))
}

/// Drops the process's session on `host:port` as `client_id` and closes its
/// connection, so the next dial is fresh; a session never dialled is a no-op.
pub async fn evict(host: &str, port: u16, client_id: i32) {
    let mut held = SESSIONS.lock().await;
    if let Some(at) = held
        .iter()
        .position(|((h, p, id), ..)| h == host && *p == port && *id == client_id)
    {
        let (_, session, _) = held.remove(at);
        session.client.disconnect().await;
    }
}

impl Tws for Session {
    fn managed_accounts(&self) -> TwsFut<'_, Vec<String>> {
        Tws::managed_accounts(&*self.client)
    }
    fn account_summary(&self, tags: &'static [&'static str]) -> TwsFut<'_, Summary> {
        boxed(standing_summary(
            &self.summary,
            async {
                Ok(Client::account_summary(
                    &self.client,
                    &AccountGroup("All".into()),
                    STANDING_TAGS,
                )
                .await?)
            },
            tags,
            || taji_plugin::clock::now().as_second(),
        ))
    }
    fn contract_details(&self, contract: Contract) -> TwsFut<'_, Vec<ContractDetails>> {
        Tws::contract_details(&*self.client, contract)
    }
    fn historical_data(
        &self,
        contract: Contract,
        bar_size: BarSize,
        end: OffsetDateTime,
        duration: IbDuration,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<Bar>> {
        Tws::historical_data(
            &*self.client,
            contract,
            bar_size,
            end,
            duration,
            what,
            hours,
        )
    }
    fn head_timestamp(
        &self,
        contract: Contract,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, OffsetDateTime> {
        Tws::head_timestamp(&*self.client, contract, what, hours)
    }
    fn historical_data_to_now(
        &self,
        contract: Contract,
        bar_size: BarSize,
        duration: IbDuration,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<Bar>> {
        Tws::historical_data_to_now(&*self.client, contract, bar_size, duration, what, hours)
    }
    fn historical_ticks_trades(
        &self,
        contract: Contract,
        start: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickLast>> {
        Tws::historical_ticks_trades(&*self.client, contract, start, count, hours)
    }
    fn historical_ticks_bid_ask(
        &self,
        contract: Contract,
        start: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickBidAsk>> {
        Tws::historical_ticks_bid_ask(&*self.client, contract, start, count, hours)
    }
    fn historical_ticks_bid_ask_ending(
        &self,
        contract: Contract,
        end: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickBidAsk>> {
        Tws::historical_ticks_bid_ask_ending(&*self.client, contract, end, count, hours)
    }
    fn matching_symbols(&self, pattern: String) -> TwsFut<'_, Vec<ContractDescription>> {
        Tws::matching_symbols(&*self.client, pattern)
    }
    fn option_chain(
        &self,
        symbol: String,
        security_type: SecurityType,
        conid: i32,
        exchange: String,
    ) -> TwsFut<'_, Vec<OptionChain>> {
        Tws::option_chain(&*self.client, symbol, security_type, conid, exchange)
    }
    fn implied_volatility(
        &self,
        contract: Contract,
        option_price: f64,
        underlying_price: f64,
    ) -> TwsFut<'_, OptionComputation> {
        Tws::implied_volatility(&*self.client, contract, option_price, underlying_price)
    }
    fn option_price(
        &self,
        contract: Contract,
        volatility: f64,
        underlying_price: f64,
    ) -> TwsFut<'_, OptionComputation> {
        Tws::option_price(&*self.client, contract, volatility, underlying_price)
    }
    fn market_rule(&self, id: i32) -> TwsFut<'_, MarketRule> {
        Tws::market_rule(&*self.client, id)
    }
    fn market_depth_exchanges(&self) -> TwsFut<'_, Vec<DepthMarketDataDescription>> {
        Tws::market_depth_exchanges(&*self.client)
    }
    fn historical_schedules(
        &self,
        contract: Contract,
        duration: IbDuration,
        end: OffsetDateTime,
    ) -> TwsFut<'_, Schedule> {
        Tws::historical_schedules(&*self.client, contract, duration, end)
    }
    fn pnl(&self, account: String) -> TwsFut<'_, PnL> {
        Tws::pnl(&*self.client, account)
    }
    fn pnl_single(&self, account: String, conid: i32) -> TwsFut<'_, PnLSingle> {
        Tws::pnl_single(&*self.client, account, conid)
    }
    fn next_order_id(&self) -> TwsFut<'_, i32> {
        Tws::next_order_id(&*self.client)
    }
    fn client_id(&self) -> i32 {
        Tws::client_id(&*self.client)
    }
    fn placing(&self) -> &tokio::sync::Mutex<()> {
        &self.placing
    }
    fn executions(&self, since: Option<String>) -> TwsFut<'_, Vec<Executions>> {
        Tws::executions(&*self.client, since)
    }
    fn place_order(&self, order_id: i32, contract: Contract, order: Order) -> TwsFut<'_, ()> {
        Tws::place_order(&*self.client, order_id, contract, order)
    }
    fn place_orders(&self, orders: Vec<(i32, Contract, Order)>) -> BatchFut<'_> {
        Tws::place_orders(&*self.client, orders)
    }
    fn what_if(&self, order_id: i32, contract: Contract, order: Order) -> TwsFut<'_, OrderState> {
        Tws::what_if(&*self.client, order_id, contract, order)
    }
    fn exercise_options(
        &self,
        contract: Contract,
        action: ExerciseAction,
        qty: i32,
        account: String,
        ovrd: bool,
    ) -> TwsFut<'_, Frames<PlaceOrder>> {
        Tws::exercise_options(&*self.client, contract, action, qty, account, ovrd)
    }
    fn cancel_order(&self, order_id: i32) -> TwsFut<'_, ()> {
        Tws::cancel_order(&*self.client, order_id)
    }
    fn all_open_orders(&self) -> TwsFut<'_, Vec<Orders>> {
        boxed(one_list(&self.lists, Tws::all_open_orders(&*self.client)))
    }
    fn completed_orders(&self, api_only: bool) -> TwsFut<'_, Vec<CompletedOrder>> {
        boxed(one_list(
            &self.lists,
            Tws::completed_orders(&*self.client, api_only),
        ))
    }
    /// The connection's one order stream, opened on the first ask and copied
    /// to every receiver still listening. It survives a reconnect, which only
    /// the notice stream tells of; an error ends it, so it is reopened and a
    /// [`crate::tws::RECONNECT_CODE`] notice tells the listeners their
    /// view may have missed updates.
    fn order_updates(&self) -> TwsFut<'_, mpsc::UnboundedReceiver<OrderEvent>> {
        boxed(async move {
            let (tx, rx) = mpsc::unbounded_channel();
            let mut orders = self.orders.lock().await;
            if let Some(subs) = orders.as_ref() {
                lock(subs).push(tx);
                return Ok(rx);
            }
            let subs = Arc::new(std::sync::Mutex::new(vec![tx]));
            let mut stream = Tws::order_updates(&*self.client).await?;
            let copies = Arc::clone(&subs);
            let client = Arc::clone(&self.client);
            tokio::spawn(async move {
                loop {
                    while let Some(event) = stream.recv().await {
                        lock(&copies).retain(|tx| tx.send(event.clone()).is_ok());
                    }
                    stream = loop {
                        if lock(&copies).is_empty() {
                            return;
                        }
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        if !client.is_connected() {
                            continue;
                        }
                        if let Ok(stream) = Tws::order_updates(&*client).await {
                            break stream;
                        }
                    };
                    let resync = OrderEvent::Notice(synthesized(RECONNECT_CODE));
                    lock(&copies).retain(|tx| tx.send(resync.clone()).is_ok());
                }
            });
            *orders = Some(subs);
            Ok(rx)
        })
    }
    fn positions(&self) -> TwsFut<'_, Vec<Position>> {
        boxed(one_list(&self.lists, Tws::positions(&*self.client)))
    }
    fn switch_market_data_type(&self, kind: MarketDataType) -> TwsFut<'_, ()> {
        Tws::switch_market_data_type(&*self.client, kind)
    }
    fn market_data_snapshot(&self, contract: Contract, timeout: Duration) -> TwsFut<'_, Snapshot> {
        Tws::market_data_snapshot(&*self.client, contract, timeout)
    }
    fn market_data_ticks(
        &self,
        contract: Contract,
        generic: &'static [&'static str],
        timeout: Duration,
        done: &'static [TickType],
    ) -> TwsFut<'_, Vec<TickTypes>> {
        Tws::market_data_ticks(&*self.client, contract, generic, timeout, done)
    }
    fn histogram(
        &self,
        contract: Contract,
        hours: TradingHours,
        period: BarSize,
    ) -> TwsFut<'_, Vec<HistogramEntry>> {
        Tws::histogram(&*self.client, contract, hours, period)
    }
    fn realtime_bars(
        &self,
        contract: Contract,
        hours: TradingHours,
    ) -> TwsFut<'_, Frames<RealtimeBar>> {
        Tws::realtime_bars(&*self.client, contract, hours)
    }
    fn market_data_stream(
        &self,
        contract: Contract,
        generic: &'static [&'static str],
    ) -> TwsFut<'_, Frames<TickTypes>> {
        Tws::market_data_stream(&*self.client, contract, generic)
    }
    fn tick_by_tick_last(&self, contract: Contract) -> TwsFut<'_, Frames<TickLast>> {
        Tws::tick_by_tick_last(&*self.client, contract)
    }
    fn market_depth(&self, contract: Contract, rows: i32) -> TwsFut<'_, Frames<MarketDepths>> {
        Tws::market_depth(&*self.client, contract, rows)
    }
    fn news_providers(&self) -> TwsFut<'_, Vec<NewsProvider>> {
        Tws::news_providers(&*self.client)
    }
    fn historical_news(
        &self,
        conid: i32,
        codes: Vec<String>,
        start: OffsetDateTime,
        end: OffsetDateTime,
        total: u8,
    ) -> TwsFut<'_, Vec<NewsHeadline>> {
        Tws::historical_news(&*self.client, conid, codes, start, end, total)
    }
    fn news_article(&self, code: String, id: String) -> TwsFut<'_, NewsArticleBody> {
        Tws::news_article(&*self.client, code, id)
    }
    fn wsh_metadata(&self) -> TwsFut<'_, WshMetadata> {
        Tws::wsh_metadata(&*self.client)
    }
    fn wsh_events(&self, conid: i32, limit: i32) -> TwsFut<'_, WshEventData> {
        Tws::wsh_events(&*self.client, conid, limit)
    }
    fn wsh_events_by_filter(&self, filter: String, limit: i32) -> TwsFut<'_, WshEventData> {
        Tws::wsh_events_by_filter(&*self.client, filter, limit)
    }
    fn scan(
        &self,
        sub: ScannerSubscription,
        filter: Vec<TagValue>,
    ) -> TwsFut<'_, Vec<ScannerData>> {
        Tws::scan(&*self.client, sub, filter)
    }
    fn scanner_parameters(&self) -> TwsFut<'_, String> {
        Tws::scanner_parameters(&*self.client)
    }
    fn smart_components(&self, bbo: String) -> TwsFut<'_, Vec<SmartComponent>> {
        Tws::smart_components(&*self.client, bbo)
    }
    fn is_connected(&self) -> bool {
        Tws::is_connected(&*self.client)
    }
    fn link_lost(&self) -> bool {
        Tws::link_lost(&*self.client)
    }
    fn server_time(&self) -> TwsFut<'_, OffsetDateTime> {
        Tws::server_time(&*self.client)
    }
    fn time_zone(&self) -> Option<String> {
        Tws::time_zone(&*self.client)
    }
    fn notice_stream(&self) -> Result<mpsc::UnboundedReceiver<Notice>, IbkrError> {
        Tws::notice_stream(&*self.client)
    }
}

/// A notice Taji raises itself, bound to no request.
#[must_use]
pub fn synthesized(code: i32) -> Notice {
    Notice {
        request_id: None,
        code,
        message: String::new(),
        error_time: None,
        advanced_order_reject_json: None,
    }
}

/// Taji's codes for a stream's gap, below every code IB sends: a stream
/// that fell behind and dropped frames, the notice stream that did, and a
/// reconnect (a new session, its requests gone).
pub const LAG_CODE: i32 = -6;
pub const NOTICE_LAG_CODE: i32 = -7;
pub const RECONNECT_CODE: i32 = -8;

/// A stream's gap as the notice Taji reads it by: a lag, else a reconnect.
#[must_use]
pub fn gap_notice(gap: &Gap) -> Notice {
    match gap {
        Gap::Lagged { .. } => synthesized(LAG_CODE),
        _ => synthesized(RECONNECT_CODE),
    }
}

/// A warning, or the 2188 advisory: ibapi files 2188 under `is_data_advisory`,
/// which scanner, news and what-if loops don't consult.
pub(crate) fn warns(n: &Notice) -> bool {
    n.is_warning() || n.code == 2188
}

/// A historical-ticks count as ibapi takes it.
fn tick_count(count: i32) -> Result<usize, IbkrError> {
    usize::try_from(count).map_err(|_| IbkrError::Invalid(format!("{count} is no tick count")))
}

/// A WSH event limit as ibapi takes it.
fn wsh_limit(limit: i32) -> Result<u16, IbkrError> {
    u16::try_from(limit).map_err(|_| IbkrError::Invalid(format!("{limit} is no WSH limit")))
}

/// Generic tick ids (`"588"`) as ibapi takes them.
fn generic_ids(generic: &[&str]) -> Result<Vec<u16>, IbkrError> {
    generic
        .iter()
        .map(|g| {
            g.parse()
                .map_err(|_| IbkrError::Invalid(format!("{g} is no generic tick id")))
        })
        .collect()
}

/// An executions filter time, IB's `yyyymmdd-hh:mm:ss` in UTC, as the
/// instant ibapi sends.
fn filter_time(text: &str) -> Result<OffsetDateTime, IbkrError> {
    time::PrimitiveDateTime::parse(
        text,
        time::macros::format_description!("[year][month][day]-[hour]:[minute]:[second]"),
    )
    .map(time::PrimitiveDateTime::assume_utc)
    .map_err(|e| IbkrError::Invalid(format!("{text} is no executions filter time: {e}")))
}

/// `fut`, or the Gateway not answering in [`LIST_TIMEOUT`]: a one-shot whose
/// answer never lands must not hold its caller.
pub(crate) async fn within<T>(
    fut: impl Future<Output = Result<T, IbkrError>>,
) -> Result<T, IbkrError> {
    tokio::time::timeout(LIST_TIMEOUT, fut)
        .await
        .unwrap_or_else(|_| Err(IbkrError::Api("the Gateway did not answer in 10 s".into())))
}

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The data items of `sub` until it ends, errs or `LIST_TIMEOUT` passes;
/// `keep` answers `None` on an end marker, `Some(None)` to skip an item.
async fn collect<T, U>(
    sub: impl futures_util::Stream<Item = Result<SubscriptionItem<T>, Error>>,
    mut keep: impl FnMut(T) -> Option<Option<U>>,
) -> Result<Vec<U>, IbkrError> {
    let mut sub = std::pin::pin!(sub);
    let mut out = Vec::new();
    let deadline = tokio::time::Instant::now() + LIST_TIMEOUT;
    loop {
        match tokio::time::timeout_at(deadline, sub.next()).await {
            Err(_) => return Err(IbkrError::Api("the Gateway did not finish the list".into())),
            Ok(None) => return Ok(out),
            Ok(Some(Err(e))) => return Err(e.into()),
            Ok(Some(Ok(SubscriptionItem::Notice(n)))) => log::debug!("ibkr: {n}"),
            Ok(Some(Ok(SubscriptionItem::Gap(gap)))) => log::debug!("ibkr: {gap:?}"),
            Ok(Some(Ok(SubscriptionItem::Data(item)))) => match keep(item) {
                None => return Ok(out),
                Some(Some(item)) => out.push(item),
                Some(None) => {}
            },
        }
    }
}

/// [`collect`], ended early by IB's refusal of a shared-channel list: an
/// unrouted 321 (a Read-Only Gateway: "The API interface is currently in
/// Read-Only mode.") reaches only `refused`, the client's notice stream, so
/// `sub` alone would wait out `LIST_TIMEOUT`.
async fn listed<T, U>(
    refused: impl futures_util::Stream<Item = NoticeEvent>,
    sub: impl futures_util::Stream<Item = Result<SubscriptionItem<T>, Error>>,
    keep: impl FnMut(T) -> Option<Option<U>>,
) -> Result<Vec<U>, IbkrError> {
    let refusal = async {
        let mut refused = std::pin::pin!(refused);
        while let Some(event) = refused.next().await {
            if let NoticeEvent::Notice(n) = event
                && n.code == 321
            {
                return n.message;
            }
        }
        std::future::pending().await
    };
    tokio::select! {
        out = collect(sub, keep) => out,
        message = refusal => {
            let cause = message.split_once("cause - ").map_or(message.as_str(), |(_, c)| c);
            Err(IbkrError::Api(format!("IB refused the list: {cause}")))
        }
    }
}

/// One list (open orders, completed orders, positions) at a time on a
/// connection, `one` held from send to its end, 321 or timeout: these share
/// one channel per kind, and ibapi starts a second request listening when sent
/// (`resubscribe`), so a list sent mid-delivery of another reads that one's
/// tail and end marker and comes back short, its account read flat.
async fn one_list<T>(
    one: &tokio::sync::Mutex<()>,
    list: impl Future<Output = Result<T, IbkrError>>,
) -> Result<T, IbkrError> {
    let _one = one.lock().await;
    list.await
}

/// Every tag a caller reads off the account summary: the one standing
/// subscription asks them all.
pub(crate) const STANDING_TAGS: &[&str] = &[
    "AccountType",
    "NetLiquidation",
    "TotalCashValue",
    "BuyingPower",
    "MaintMarginReq",
    "DayTradesRemaining",
    "Leverage",
    "Cushion",
];

/// The open account summaries IB holds per connection; past it, 322.
const SUMMARY_CAP: u8 = 2;

/// The account's summary rows a read answers, and when IB last sent one: it
/// sends every value and `End` at the open, then each three-minute cycle's
/// changed values (`NetLiquidation` every cycle, paper 2026-10-27), so the
/// newest arrival is the instant the rows were last known current.
pub struct Summary {
    pub rows: Vec<AccountSummary>,
    pub asof_utc: i64,
}

/// A connection's one account summary, held open and drained as IB sends:
/// the Gateway frees none on `cancelAccountSummary` (paper, server 225,
/// 2026-10-27), so each open spends one of [`SUMMARY_CAP`] until the
/// connection resets.
pub(crate) struct Standing {
    state: std::sync::Mutex<SummaryState>,
    opening: tokio::sync::Mutex<()>,
    ended: tokio::sync::Notify,
}

#[derive(Default)]
struct SummaryState {
    /// A drain task owns an open summary.
    live: bool,
    ended: bool,
    /// Summaries the Gateway counts against this connection.
    slots: u8,
    rows: Vec<AccountSummary>,
    last: i64,
    /// Why the last summary stopped, said by the next read.
    failed: Option<IbkrError>,
}

impl Standing {
    pub(crate) fn new() -> Self {
        Self {
            state: std::sync::Mutex::default(),
            opening: tokio::sync::Mutex::const_new(()),
            ended: tokio::sync::Notify::new(),
        }
    }

    /// Frees every slot when the client reconnects on a new socket, which
    /// IB counts afresh, whether or not a summary was open to see the reset.
    /// A lagged notice stream may have dropped that notice, so it frees too.
    fn watch(self: &Arc<Self>, mut notices: mpsc::UnboundedReceiver<Notice>) {
        let standing = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(notice) = notices.recv().await {
                let Some(standing) = standing.upgrade() else {
                    return;
                };
                if matches!(notice.code, RECONNECT_CODE | NOTICE_LAG_CODE) {
                    standing.held().slots = 0;
                }
            }
        });
    }

    fn held(&self) -> std::sync::MutexGuard<'_, SummaryState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// `tags`' rows off the connection's standing summary, opened on the first
/// read and again after one stops (that stop said once first). Only the
/// opening read waits, for `End` within [`LIST_TIMEOUT`]; a summary that
/// never sent `End` answers once each account it named sent every asked tag.
async fn standing_summary<S>(
    standing: &Arc<Standing>,
    open: impl Future<Output = Result<S, IbkrError>>,
    tags: &[&str],
    now: fn() -> i64,
) -> Result<Summary, IbkrError>
where
    S: futures_util::Stream<Item = Result<SubscriptionItem<AccountSummaryResult>, Error>>
        + Send
        + Unpin
        + 'static,
{
    let _one = standing.opening.lock().await;
    let opens = {
        let mut held = standing.held();
        if let Some(failed) = held.failed.take() {
            return Err(failed);
        }
        if !held.live && held.slots >= SUMMARY_CAP {
            return Err(IbkrError::Api(format!(
                "IB holds this connection's {SUMMARY_CAP} account summaries until it reconnects"
            )));
        }
        if !held.live {
            // Counted before the open: a caller dropped mid-open spends a
            // slot the Gateway may hold, never one uncounted.
            held.slots += 1;
            held.ended = false;
            held.rows.clear();
        }
        !held.live
    };
    if opens {
        let ended = standing.ended.notified();
        let sub = open.await.inspect_err(|_| standing.held().slots -= 1)?;
        standing.held().live = true;
        tokio::spawn(drain(sub, Arc::clone(standing), now));
        let _ = tokio::time::timeout(LIST_TIMEOUT, ended).await;
    }
    let mut held = standing.held();
    if !held.live
        && let Some(failed) = held.failed.take()
    {
        return Err(failed);
    }
    if !held.ended {
        let mut accounts: Vec<&str> = held.rows.iter().map(|r| r.account.as_str()).collect();
        accounts.sort_unstable();
        accounts.dedup();
        if accounts.is_empty()
            && let Some(tag) = tags.first()
        {
            return Err(IbkrError::Api(format!(
                "the Gateway has not sent the account summary's {tag}"
            )));
        }
        for account in accounts {
            if let Some(tag) = tags.iter().find(|tag| {
                !held
                    .rows
                    .iter()
                    .any(|r| r.account == account && r.tag == **tag)
            }) {
                return Err(IbkrError::Api(format!(
                    "the Gateway has not sent {account}'s account summary {tag}"
                )));
            }
        }
    }
    Ok(Summary {
        rows: held
            .rows
            .iter()
            .filter(|r| tags.contains(&r.tag.as_str()))
            .map(|r| AccountSummary {
                account: r.account.clone(),
                tag: r.tag.clone(),
                value: r.value.clone(),
                currency: r.currency.clone(),
            })
            .collect(),
        asof_utc: held.last,
    })
}

/// Seats each row of `sub` as it arrives until it stops: a reset connection
/// frees every slot, a 322 held none.
async fn drain<S>(mut sub: S, standing: Arc<Standing>, now: fn() -> i64)
where
    S: futures_util::Stream<Item = Result<SubscriptionItem<AccountSummaryResult>, Error>> + Unpin,
{
    let failed = loop {
        let Some(item) = sub.next().await else {
            break IbkrError::Api("the account summary ended".into());
        };
        let mut held = standing.held();
        match item {
            Ok(SubscriptionItem::Data(AccountSummaryResult::Summary(row))) => {
                held.last = now();
                match held
                    .rows
                    .iter_mut()
                    .find(|r| r.account == row.account && r.tag == row.tag)
                {
                    Some(seated) => *seated = row,
                    None => held.rows.push(row),
                }
            }
            Ok(SubscriptionItem::Data(AccountSummaryResult::End)) => {
                held.ended = true;
                drop(held);
                standing.ended.notify_waiters();
            }
            Ok(SubscriptionItem::Notice(n)) => log::debug!("ibkr: {n}"),
            Ok(SubscriptionItem::Gap(gap)) => log::debug!("ibkr: {gap:?}"),
            Err(e) => {
                match &e {
                    Error::ConnectionReset => held.slots = 0,
                    Error::Notice(n) if n.code == 322 => {
                        held.slots = held.slots.saturating_sub(1);
                    }
                    _ => {}
                }
                break e.into();
            }
        }
    };
    let mut held = standing.held();
    held.live = false;
    held.failed = Some(failed);
    drop(held);
    standing.ended.notify_waiters();
}

/// The first data frame of a stream that runs until dropped, within
/// `LIST_TIMEOUT`; dropping the stream with the answer cancels it.
async fn first<T>(
    sub: impl futures_util::Stream<Item = Result<SubscriptionItem<T>, Error>>,
) -> Result<T, IbkrError> {
    let mut sub = std::pin::pin!(sub);
    let deadline = tokio::time::Instant::now() + LIST_TIMEOUT;
    loop {
        match tokio::time::timeout_at(deadline, sub.next()).await {
            Err(_) | Ok(None) => {
                return Err(IbkrError::Api("the Gateway sent no frame in 10 s".into()));
            }
            Ok(Some(Ok(SubscriptionItem::Data(item)))) => return Ok(item),
            Ok(Some(Ok(SubscriptionItem::Notice(n)))) => log::debug!("ibkr: {n}"),
            Ok(Some(Ok(SubscriptionItem::Gap(gap)))) => log::debug!("ibkr: {gap:?}"),
            Ok(Some(Err(e))) => return Err(e.into()),
        }
    }
}

/// A scan's first frame within `LIST_TIMEOUT`; a notice that is not a
/// warning before it is the refusal.
async fn scanned(
    sub: impl futures_util::Stream<Item = Result<SubscriptionItem<Vec<ScannerData>>, Error>>,
) -> Result<Vec<ScannerData>, IbkrError> {
    let mut sub = std::pin::pin!(sub);
    let deadline = tokio::time::Instant::now() + LIST_TIMEOUT;
    loop {
        match tokio::time::timeout_at(deadline, sub.next()).await {
            Err(_) | Ok(None) => {
                return Err(IbkrError::Api("the Gateway sent no scan in 10 s".into()));
            }
            Ok(Some(Ok(SubscriptionItem::Data(rows)))) => return Ok(rows),
            Ok(Some(Ok(SubscriptionItem::Gap(gap)))) => {
                return Err(Error::Notice(gap_notice(&gap)).into());
            }
            Ok(Some(Ok(SubscriptionItem::Notice(n)) | Err(Error::Notice(n)))) => {
                if !warns(&n) {
                    return Err(Error::Notice(n).into());
                }
            }
            Ok(Some(Err(e))) => return Err(e.into()),
        }
    }
}

/// Headlines until IB's end marker or a notice that is not a warning, within
/// `LIST_TIMEOUT`; such a notice before any headline is the refusal.
async fn headlines(
    sub: impl futures_util::Stream<Item = Result<SubscriptionItem<NewsHeadline>, Error>>,
) -> Result<Vec<NewsHeadline>, IbkrError> {
    let mut sub = std::pin::pin!(sub);
    let mut out = Vec::new();
    let deadline = tokio::time::Instant::now() + LIST_TIMEOUT;
    loop {
        match tokio::time::timeout_at(deadline, sub.next()).await {
            Err(_) => return Err(IbkrError::Api("the Gateway did not finish the news".into())),
            Ok(None) => return Ok(out),
            Ok(Some(Ok(SubscriptionItem::Data(article)))) => out.push(article),
            Ok(Some(Ok(SubscriptionItem::Gap(gap)))) => {
                if out.is_empty() {
                    return Err(Error::Notice(gap_notice(&gap)).into());
                }
                return Ok(out);
            }
            Ok(Some(Ok(SubscriptionItem::Notice(n)) | Err(Error::Notice(n)))) => {
                if warns(&n) {
                    continue;
                }
                if out.is_empty() {
                    return Err(Error::Notice(n).into());
                }
                return Ok(out);
            }
            Ok(Some(Err(e))) => return Err(e.into()),
        }
    }
}

/// One snapshot's ticks and the last notice code, until its end marker, a
/// hard refusal (10089: not subscribed) or `timeout`. A data advisory (10167:
/// delayed follows) is read past, since the delayed ticks come after it.
pub(crate) async fn read_snapshot(
    sub: impl futures_util::Stream<Item = Result<SubscriptionItem<TickTypes>, Error>>,
    timeout: Duration,
) -> Result<Snapshot, IbkrError> {
    let mut sub = std::pin::pin!(sub);
    let mut out = Snapshot {
        at: OffsetDateTime::from(taji_plugin::clock::system_now()),
        ..Snapshot::default()
    };
    let deadline = tokio::time::Instant::now() + timeout;
    while let Ok(Some(item)) = tokio::time::timeout_at(deadline, sub.next()).await {
        match item {
            Ok(SubscriptionItem::Data(TickTypes::SnapshotEnd)) => break,
            Ok(SubscriptionItem::Data(tick)) => {
                out.apply(tick);
            }
            Ok(SubscriptionItem::Notice(n)) | Err(Error::Notice(n)) => {
                out.refused = Some(n.code);
                if !n.is_warning() && !n.is_data_advisory() {
                    break;
                }
            }
            Ok(SubscriptionItem::Gap(gap)) => {
                out.refused = Some(gap_notice(&gap).code);
                break;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(out)
}

/// The tick types `tick` carries.
fn kinds(tick: &TickTypes) -> Vec<&TickType> {
    match tick {
        TickTypes::Price(t) => vec![&t.tick_type],
        TickTypes::Size(t) => vec![&t.tick_type],
        TickTypes::String(t) => vec![&t.tick_type],
        TickTypes::Generic(t) => vec![&t.tick_type],
        TickTypes::OptionComputation(c) => vec![&c.tick_type],
        TickTypes::PriceSize(t) => vec![&t.price_tick_type, &t.size_tick_type],
        _ => Vec::new(),
    }
}

/// `sub`'s ticks until every one of `done` has landed (none: `timeout`
/// alone ends it) or `timeout` passes. A warning or a data advisory is read
/// past, since delayed ticks follow it; any other notice ends the read.
pub(crate) async fn read_ticks(
    sub: impl futures_util::Stream<Item = Result<SubscriptionItem<TickTypes>, Error>>,
    timeout: Duration,
    done: &[TickType],
) -> Result<Vec<TickTypes>, IbkrError> {
    let mut sub = std::pin::pin!(sub);
    let mut left: Vec<&TickType> = done.iter().collect();
    let mut out = Vec::new();
    let deadline = tokio::time::Instant::now() + timeout;
    while done.is_empty() || !left.is_empty() {
        let Ok(Some(item)) = tokio::time::timeout_at(deadline, sub.next()).await else {
            break;
        };
        match item {
            Ok(SubscriptionItem::Data(tick)) => {
                let landed = kinds(&tick);
                left.retain(|d| !landed.contains(d));
                out.push(tick);
            }
            Ok(SubscriptionItem::Notice(n)) | Err(Error::Notice(n)) => {
                if !n.is_warning() && !n.is_data_advisory() {
                    return Err(Error::Notice(n).into());
                }
            }
            Ok(SubscriptionItem::Gap(gap)) => return Err(Error::Notice(gap_notice(&gap)).into()),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(out)
}

/// Smart depth aggregates every exchange's book, which IB serves on SMART
/// alone; a listing's own exchange (a future's CME) asks its one book.
pub(crate) fn smart_depth(contract: &Contract) -> SmartDepth {
    if contract.exchange.as_str() == "SMART" {
        SmartDepth::Yes
    } else {
        SmartDepth::No
    }
}

/// `sub`'s items onto a channel until it ends or the receiver drops; the
/// task then drops `sub`, which cancels the request.
fn forward<T: Send + 'static>(
    sub: impl futures_util::Stream<Item = Result<SubscriptionItem<T>, Error>> + Send + 'static,
) -> Frames<T> {
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut sub = std::pin::pin!(sub);
        loop {
            let item = tokio::select! {
                () = tx.closed() => return,
                item = sub.next() => item,
            };
            let Some(item) = item else { return };
            let end = item.is_err();
            if tx.send(item.map_err(IbkrError::from)).is_err() || end {
                return;
            }
        }
    });
    rx
}

fn boxed<'a, T>(f: impl Future<Output = Result<T, IbkrError>> + Send + 'a) -> TwsFut<'a, T> {
    Box::pin(f)
}

impl Tws for Client {
    fn managed_accounts(&self) -> TwsFut<'_, Vec<String>> {
        boxed(within(
            async move { Ok(Client::managed_accounts(self).await?) },
        ))
    }

    fn account_summary(&self, tags: &'static [&'static str]) -> TwsFut<'_, Summary> {
        boxed(async move {
            let sub = Client::account_summary(self, &AccountGroup("All".into()), tags).await?;
            let rows = collect(sub, |item| match item {
                AccountSummaryResult::Summary(row) => Some(Some(row)),
                AccountSummaryResult::End => None,
            })
            .await?;
            Ok(Summary {
                rows,
                asof_utc: taji_plugin::clock::now().as_second(),
            })
        })
    }

    fn contract_details(&self, contract: Contract) -> TwsFut<'_, Vec<ContractDetails>> {
        boxed(within(async move {
            Ok(Client::contract_details(self, &contract).fetch().await?)
        }))
    }

    fn historical_data(
        &self,
        contract: Contract,
        bar_size: BarSize,
        end: OffsetDateTime,
        duration: IbDuration,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<Bar>> {
        boxed(within(async move {
            let data = Client::historical_data(self, &contract, bar_size)
                .what_to_show(what)
                .trading_hours(hours)
                .duration(duration)
                .ending(end)
                .fetch()
                .await?;
            Ok(data.bars)
        }))
    }

    fn head_timestamp(
        &self,
        contract: Contract,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, OffsetDateTime> {
        boxed(within(async move {
            Ok(Client::head_timestamp(self, &contract, what, hours).await?)
        }))
    }

    fn historical_data_to_now(
        &self,
        contract: Contract,
        bar_size: BarSize,
        duration: IbDuration,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<Bar>> {
        boxed(within(async move {
            let data = Client::historical_data(self, &contract, bar_size)
                .what_to_show(what)
                .trading_hours(hours)
                .duration(duration)
                .fetch()
                .await?;
            Ok(data.bars)
        }))
    }

    fn historical_ticks_trades(
        &self,
        contract: Contract,
        start: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickLast>> {
        boxed(within(async move {
            let count = tick_count(count)?;
            Ok(Client::historical_ticks(self, &contract)
                .starting(start)
                .count(count)
                .trading_hours(hours)
                .last()
                .await?)
        }))
    }

    fn historical_ticks_bid_ask(
        &self,
        contract: Contract,
        start: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickBidAsk>> {
        boxed(within(async move {
            let count = tick_count(count)?;
            Ok(Client::historical_ticks(self, &contract)
                .starting(start)
                .count(count)
                .trading_hours(hours)
                .bid_ask(IgnoreSize::Yes)
                .await?)
        }))
    }

    fn historical_ticks_bid_ask_ending(
        &self,
        contract: Contract,
        end: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickBidAsk>> {
        boxed(within(async move {
            let count = tick_count(count)?;
            Ok(Client::historical_ticks(self, &contract)
                .ending(end)
                .count(count)
                .trading_hours(hours)
                .bid_ask(IgnoreSize::Yes)
                .await?)
        }))
    }

    fn matching_symbols(&self, pattern: String) -> TwsFut<'_, Vec<ContractDescription>> {
        boxed(within(async move {
            Ok(Client::matching_symbols(self, &pattern).await?)
        }))
    }

    fn option_chain(
        &self,
        symbol: String,
        security_type: SecurityType,
        conid: i32,
        exchange: String,
    ) -> TwsFut<'_, Vec<OptionChain>> {
        boxed(async move {
            let ask = if exchange.is_empty() {
                Client::option_chain(self, &symbol, security_type, conid)
            } else {
                Client::futures_option_chain(self, &symbol, conid, &exchange)
            };
            let sub = ask.subscribe().await?;
            collect(sub, |row| Some(Some(row))).await
        })
    }

    fn implied_volatility(
        &self,
        contract: Contract,
        option_price: f64,
        underlying_price: f64,
    ) -> TwsFut<'_, OptionComputation> {
        boxed(within(async move {
            Ok(Client::calculate_implied_volatility(
                self,
                &contract,
                option_price,
                underlying_price,
            )
            .await?)
        }))
    }

    fn option_price(
        &self,
        contract: Contract,
        volatility: f64,
        underlying_price: f64,
    ) -> TwsFut<'_, OptionComputation> {
        boxed(within(async move {
            Ok(
                Client::calculate_option_price(self, &contract, volatility, underlying_price)
                    .await?,
            )
        }))
    }

    fn market_rule(&self, id: i32) -> TwsFut<'_, MarketRule> {
        boxed(within(
            async move { Ok(Client::market_rule(self, id).await?) },
        ))
    }

    fn market_depth_exchanges(&self) -> TwsFut<'_, Vec<DepthMarketDataDescription>> {
        boxed(within(async move {
            Ok(Client::market_depth_exchanges(self).await?)
        }))
    }

    fn historical_schedules(
        &self,
        contract: Contract,
        duration: IbDuration,
        end: OffsetDateTime,
    ) -> TwsFut<'_, Schedule> {
        boxed(within(async move {
            Ok(Client::historical_schedule(self, &contract, duration)
                .ending(end)
                .fetch()
                .await?)
        }))
    }

    fn pnl(&self, account: String) -> TwsFut<'_, PnL> {
        boxed(async move { first(Client::pnl(self, account).subscribe().await?).await })
    }

    fn pnl_single(&self, account: String, conid: i32) -> TwsFut<'_, PnLSingle> {
        boxed(async move {
            let sub = Client::pnl_single(self, account, conid).subscribe().await?;
            first(sub).await
        })
    }

    /// ibapi's local counter, seeded from the handshake's `nextValidId` and
    /// raised again on every reconnect: two concurrent asks never share an id,
    /// which a `reqIds` round trip cannot promise.
    fn next_order_id(&self) -> TwsFut<'_, i32> {
        let id = Client::next_order_id(self);
        boxed(async move { Ok(id) })
    }

    fn client_id(&self) -> i32 {
        Client::client_id(self)
    }

    /// A bare client is the live tests' alone; they share one lock.
    fn placing(&self) -> &tokio::sync::Mutex<()> {
        static PLACING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        &PLACING
    }

    fn executions(&self, since: Option<String>) -> TwsFut<'_, Vec<Executions>> {
        boxed(async move {
            let time = since.as_deref().map(filter_time).transpose()?;
            let filter = ExecutionFilter {
                time,
                ..ExecutionFilter::default()
            };
            collect(Client::executions(self, filter).await?, |e| Some(Some(e))).await
        })
    }

    fn place_order(&self, order_id: i32, contract: Contract, order: Order) -> TwsFut<'_, ()> {
        // Fire and forget: the status lands on `order_updates`.
        boxed(async move { Ok(Client::submit_order(self, order_id, &contract, &order).await?) })
    }

    fn place_orders(&self, orders: Vec<(i32, Contract, Order)>) -> BatchFut<'_> {
        Box::pin(async move {
            for (written, (order_id, contract, order)) in orders.into_iter().enumerate() {
                Client::submit_order(self, order_id, &contract, &order)
                    .await
                    .map_err(|e| (written, e.into()))?;
            }
            Ok(())
        })
    }

    /// The first `OpenOrder` on the order's own stream carries the estimate;
    /// a refusal arrives there as a notice (`OrderBuilder::analyze`'s read).
    fn what_if(&self, order_id: i32, contract: Contract, order: Order) -> TwsFut<'_, OrderState> {
        boxed(within(async move {
            let order = Order {
                what_if: true,
                ..order
            };
            let mut sub =
                std::pin::pin!(Client::place_order(self, order_id, &contract, &order).await?);
            while let Some(item) = sub.next().await {
                match item {
                    Ok(SubscriptionItem::Data(PlaceOrder::OpenOrder(data)))
                        if data.order.order_id == order_id =>
                    {
                        return Ok(data.order_state);
                    }
                    Ok(SubscriptionItem::Notice(n)) | Err(Error::Notice(n)) if warns(&n) => {
                        log::debug!("ibkr what-if: {n}");
                    }
                    Ok(SubscriptionItem::Notice(n)) => return Err(Error::Notice(n).into()),
                    Ok(SubscriptionItem::Gap(gap)) => {
                        return Err(Error::Notice(gap_notice(&gap)).into());
                    }
                    Ok(SubscriptionItem::Data(_)) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            Err(IbkrError::Api(
                "the what-if order's stream ended unanswered".into(),
            ))
        }))
    }

    fn exercise_options(
        &self,
        contract: Contract,
        action: ExerciseAction,
        qty: i32,
        account: String,
        ovrd: bool,
    ) -> TwsFut<'_, Frames<PlaceOrder>> {
        boxed(async move {
            let ex = Client::exercise_options(self, &contract).account(account);
            let ex = match action {
                ExerciseAction::Exercise => ex.exercise(qty),
                ExerciseAction::Lapse => ex.lapse(qty),
            };
            let ex = if ovrd {
                ex.override_natural_action()
            } else {
                ex
            };
            Ok(forward(ex.place().await?))
        })
    }

    fn cancel_order(&self, order_id: i32) -> TwsFut<'_, ()> {
        boxed(async move {
            // The outcome lands on `order_updates`; this request's own stream
            // is not read.
            drop(Client::cancel_order(self, order_id).await?);
            Ok(())
        })
    }

    fn all_open_orders(&self) -> TwsFut<'_, Vec<Orders>> {
        boxed(async move {
            let notices = Client::notice_stream(self);
            let sub = Client::all_open_orders(self).await?;
            listed(notices, sub, |o| Some(Some(o))).await
        })
    }

    fn completed_orders(&self, api_only: bool) -> TwsFut<'_, Vec<CompletedOrder>> {
        boxed(async move {
            let notices = Client::notice_stream(self);
            let api_only = if api_only { ApiOnly::Yes } else { ApiOnly::No };
            let sub = Client::completed_orders(self, api_only).await?;
            listed(notices, sub, |o| Some(Some(o))).await
        })
    }

    fn order_updates(&self) -> TwsFut<'_, mpsc::UnboundedReceiver<OrderEvent>> {
        boxed(async move {
            let mut sub = Client::order_update_stream(self).await?;
            let (tx, rx) = mpsc::unbounded_channel();
            tokio::spawn(async move {
                while let Some(item) = sub.next().await {
                    let event = match item {
                        Ok(SubscriptionItem::Data(update)) => OrderEvent::Update(Box::new(update)),
                        Ok(SubscriptionItem::Notice(n)) | Err(Error::Notice(n)) => {
                            OrderEvent::Notice(n)
                        }
                        Ok(SubscriptionItem::Gap(gap)) => OrderEvent::Notice(gap_notice(&gap)),
                        Err(e) => {
                            log::warn!("ibkr order stream: {e}");
                            continue;
                        }
                    };
                    if tx.send(event).is_err() {
                        return;
                    }
                }
            });
            Ok(rx)
        })
    }

    fn positions(&self) -> TwsFut<'_, Vec<Position>> {
        boxed(async move {
            let notices = Client::notice_stream(self);
            let sub = Client::positions(self).await?;
            listed(notices, sub, |update| match update {
                PositionUpdate::Position(p) => Some(Some(p)),
                PositionUpdate::End => None,
            })
            .await
        })
    }

    fn switch_market_data_type(&self, kind: MarketDataType) -> TwsFut<'_, ()> {
        boxed(async move { Ok(Client::switch_market_data_type(self, kind).await?) })
    }

    fn market_data_snapshot(&self, contract: Contract, timeout: Duration) -> TwsFut<'_, Snapshot> {
        boxed(async move {
            let sub = Client::market_data(self, &contract)
                .snapshot()
                .subscribe()
                .await?;
            read_snapshot(sub, timeout).await
        })
    }

    fn market_data_ticks(
        &self,
        contract: Contract,
        generic: &'static [&'static str],
        timeout: Duration,
        done: &'static [TickType],
    ) -> TwsFut<'_, Vec<TickTypes>> {
        boxed(async move {
            let sub = Client::market_data(self, &contract)
                .generic_ticks(generic_ids(generic)?)
                .streaming()
                .subscribe()
                .await?;
            read_ticks(sub, timeout, done).await
        })
    }

    fn histogram(
        &self,
        contract: Contract,
        hours: TradingHours,
        period: BarSize,
    ) -> TwsFut<'_, Vec<HistogramEntry>> {
        boxed(within(async move {
            let period = match period {
                BarSize::Day => IbDuration::DAY,
                BarSize::Week => IbDuration::WEEK,
                BarSize::Month => IbDuration::MONTH,
                other => {
                    return Err(IbkrError::Invalid(format!(
                        "a histogram reaches back a day, a week or a month, not {other}"
                    )));
                }
            };
            Ok(Client::histogram_data(self, &contract, period, hours).await?)
        }))
    }

    fn realtime_bars(
        &self,
        contract: Contract,
        hours: TradingHours,
    ) -> TwsFut<'_, Frames<RealtimeBar>> {
        boxed(async move {
            let sub = Client::realtime_bars(self, &contract)
                .what_to_show(realtime_what(&contract))
                .trading_hours(hours)
                .subscribe()
                .await?;
            Ok(forward(sub))
        })
    }

    fn market_data_stream(
        &self,
        contract: Contract,
        generic: &'static [&'static str],
    ) -> TwsFut<'_, Frames<TickTypes>> {
        boxed(async move {
            let sub = Client::market_data(self, &contract)
                .generic_ticks(generic_ids(generic)?)
                .streaming()
                .subscribe()
                .await?;
            Ok(forward(sub))
        })
    }

    fn tick_by_tick_last(&self, contract: Contract) -> TwsFut<'_, Frames<TickLast>> {
        // `Last` excludes combos, derivatives and average-price prints `AllLast` carries (https://interactivebrokers.github.io/tws-api/tick_data.html, https://www.interactivebrokers.com/docs/tws-api/doc/md/live-ticks, fetched 2026-12-02).
        boxed(async move { Ok(forward(Client::tick_by_tick(self, &contract).last().await?)) })
    }

    fn market_depth(&self, contract: Contract, rows: i32) -> TwsFut<'_, Frames<MarketDepths>> {
        boxed(async move {
            let smart = smart_depth(&contract);
            let rows = u16::try_from(rows)
                .map_err(|_| IbkrError::Invalid(format!("{rows} is no depth row count")))?;
            let sub = Client::market_depth(self, &contract, rows)
                .smart_depth(smart)
                .subscribe()
                .await?;
            Ok(forward(sub))
        })
    }

    fn news_providers(&self) -> TwsFut<'_, Vec<NewsProvider>> {
        boxed(within(
            async move { Ok(Client::news_providers(self).await?) },
        ))
    }

    fn historical_news(
        &self,
        conid: i32,
        codes: Vec<String>,
        _start: OffsetDateTime,
        end: OffsetDateTime,
        total: u8,
    ) -> TwsFut<'_, Vec<NewsHeadline>> {
        boxed(async move {
            let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
            // TWS reads one bound of the two (ibapi's `historical_news`): the
            // window's end, so the newest headlines inside it come first.
            let sub = Client::historical_news(self, conid, &codes)
                .before(end)
                .limit(u16::from(total))
                .subscribe()
                .await?;
            headlines(sub).await
        })
    }

    fn news_article(&self, code: String, id: String) -> TwsFut<'_, NewsArticleBody> {
        boxed(within(async move {
            Ok(Client::news_article(self, &code, &id).await?)
        }))
    }

    fn wsh_metadata(&self) -> TwsFut<'_, WshMetadata> {
        boxed(within(async move { Ok(Client::wsh_metadata(self).await?) }))
    }

    fn wsh_events(&self, conid: i32, limit: i32) -> TwsFut<'_, WshEventData> {
        boxed(within(async move {
            Ok(Client::wsh_event_data_by_contract(self, conid)
                .limit(wsh_limit(limit)?)
                .fetch()
                .await?)
        }))
    }

    fn wsh_events_by_filter(&self, filter: String, limit: i32) -> TwsFut<'_, WshEventData> {
        boxed(async move {
            first(
                Client::wsh_event_data_by_filter(self, &filter)
                    .limit(wsh_limit(limit)?)
                    .subscribe()
                    .await?,
            )
            .await
        })
    }

    fn scan(
        &self,
        sub: ScannerSubscription,
        filter: Vec<TagValue>,
    ) -> TwsFut<'_, Vec<ScannerData>> {
        boxed(async move {
            let sub = ScannerSubscription {
                filter_options: filter,
                ..sub
            };
            scanned(Client::scanner_subscription(self, &sub).await?).await
        })
    }

    fn scanner_parameters(&self) -> TwsFut<'_, String> {
        boxed(within(async move {
            Ok(Client::scanner_parameters(self).await?)
        }))
    }

    fn smart_components(&self, bbo: String) -> TwsFut<'_, Vec<SmartComponent>> {
        boxed(within(async move {
            Ok(Client::smart_components(self, &bbo).await?)
        }))
    }

    fn is_connected(&self) -> bool {
        Client::is_connected(self)
    }

    fn link_lost(&self) -> bool {
        matches!(Client::link_state(self).tws, TwsLink::Lost { .. })
    }

    fn server_time(&self) -> TwsFut<'_, OffsetDateTime> {
        boxed(async move { Ok(Client::server_time(self).await?) })
    }

    fn time_zone(&self) -> Option<String> {
        Client::time_zone(self).map(|tz| tz.name().to_string())
    }

    fn notice_stream(&self) -> Result<mpsc::UnboundedReceiver<Notice>, IbkrError> {
        let mut stream = Client::notice_stream(self);
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(event) = stream.next().await {
                let notice = match event {
                    NoticeEvent::Notice(n) => n,
                    NoticeEvent::Gap(Gap::Lagged { .. }) => synthesized(NOTICE_LAG_CODE),
                    NoticeEvent::Gap(_) => synthesized(RECONNECT_CODE),
                    // ibapi logs a dropped frame itself; no reader acts on one.
                    _ => continue,
                };
                if tx.send(notice).is_err() {
                    return;
                }
            }
        });
        Ok(rx)
    }
}

#[cfg(test)]
mod tests {

    use ibapi::market_data::realtime::{TickAttribute, TickPrice, TickString};

    use super::*;
    use crate::probe::{LATE_S, verdict};
    use taji_plugin::vendor::brokerage::data_request::Access;

    type SummaryItem = Result<SubscriptionItem<AccountSummaryResult>, Error>;

    fn summary_row(tag: &str, value: &str) -> SummaryItem {
        account_row("DU1", tag, value)
    }

    fn account_row(account: &str, tag: &str, value: &str) -> SummaryItem {
        Ok(SubscriptionItem::Data(AccountSummaryResult::Summary(
            AccountSummary {
                account: account.into(),
                tag: tag.into(),
                value: value.into(),
                currency: "USD".into(),
            },
        )))
    }

    /// A Gateway as measured (paper, server 225, 2026-10-27): each summary
    /// spends one of two slots whatever is cancelled, freed only by a reset
    /// connection; past them an open answers 322. An open answers `first`
    /// (rows and `End`), then what [`Self::push`] sends.
    #[derive(Default)]
    struct FakeGateway {
        held: std::sync::atomic::AtomicUsize,
        opened: std::sync::atomic::AtomicUsize,
        tx: std::sync::Mutex<Option<mpsc::UnboundedSender<SummaryItem>>>,
    }

    impl FakeGateway {
        fn open(
            &self,
            first: Vec<SummaryItem>,
        ) -> Pin<Box<dyn futures_util::Stream<Item = SummaryItem> + Send>> {
            use std::sync::atomic::Ordering::SeqCst;
            self.opened.fetch_add(1, SeqCst);
            if self.held.fetch_add(1, SeqCst) >= 2 {
                self.held.fetch_sub(1, SeqCst);
                let mut refused = synthesized(322);
                refused.message = "Maximum number of account summary requests exceeded".into();
                return Box::pin(futures_util::stream::iter([Err(Error::Notice(refused))]));
            }
            let (tx, rx) = mpsc::unbounded_channel();
            *self.tx.lock().unwrap() = Some(tx);
            // An error ends the stream after it, as ibapi's does.
            let rest = futures_util::stream::unfold(Some(rx), |rx| async move {
                let mut rx = rx?;
                let item = rx.recv().await?;
                let next = item.is_ok().then_some(rx);
                Some((item, next))
            });
            Box::pin(futures_util::stream::iter(first).chain(rest))
        }

        fn push(&self, item: SummaryItem) {
            self.tx
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .send(item)
                .unwrap();
        }

        /// The connection resets: IB frees every slot.
        fn reset(&self) {
            self.held.store(0, std::sync::atomic::Ordering::SeqCst);
            self.push(Err(Error::ConnectionReset));
        }

        fn opened(&self) -> usize {
            self.opened.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    fn opening() -> Vec<SummaryItem> {
        vec![
            summary_row("NetLiquidation", "1000.00"),
            summary_row("Leverage", "0.00"),
            Ok(SubscriptionItem::Data(AccountSummaryResult::End)),
        ]
    }

    static CLOCK: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

    fn clock() -> i64 {
        CLOCK.load(std::sync::atomic::Ordering::SeqCst)
    }

    async fn summary_read(
        standing: &Arc<Standing>,
        gateway: &FakeGateway,
        first: fn() -> Vec<SummaryItem>,
        tags: &'static [&'static str],
    ) -> Result<Summary, IbkrError> {
        standing_summary(standing, async { Ok(gateway.open(first())) }, tags, clock).await
    }

    /// Five reads on one connection, a pushed change between: one summary is
    /// ever opened, each read answers the asked tags as last sent, and a row
    /// is stamped with its arrival, never with the read.
    #[tokio::test(start_paused = true)]
    async fn account_summaries_hold_one_subscription() {
        let (standing, gateway) = (Arc::new(Standing::new()), FakeGateway::default());
        CLOCK.store(100, std::sync::atomic::Ordering::SeqCst);
        for n in 0..5 {
            if n == 3 {
                CLOCK.store(200, std::sync::atomic::Ordering::SeqCst);
                gateway.push(summary_row("NetLiquidation", "990.00"));
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            if n > 0 {
                CLOCK.store(300 + n, std::sync::atomic::Ordering::SeqCst);
            }
            let summary = summary_read(&standing, &gateway, opening, &["NetLiquidation"])
                .await
                .unwrap();
            let (value, asof) = if n < 3 {
                ("1000.00", 100)
            } else {
                ("990.00", 200)
            };
            assert_eq!(summary.rows.len(), 1);
            assert_eq!(summary.rows[0].value, value, "read {n}");
            assert_eq!(summary.asof_utc, asof, "read {n}");
        }
        assert_eq!(gateway.opened(), 1);
    }

    /// Two resets of the connection: each stop is said once and the next
    /// read opens again, on the slots the reset freed.
    #[tokio::test(start_paused = true)]
    async fn a_summary_opens_again_after_each_reset() {
        let (standing, gateway) = (Arc::new(Standing::new()), FakeGateway::default());
        summary_read(&standing, &gateway, opening, &["Leverage"])
            .await
            .unwrap();
        for _ in 0..2 {
            gateway.reset();
            tokio::time::sleep(Duration::from_millis(1)).await;
            assert!(
                summary_read(&standing, &gateway, opening, &["Leverage"])
                    .await
                    .is_err()
            );
            let summary = summary_read(&standing, &gateway, opening, &["Leverage"]).await;
            assert_eq!(summary.unwrap().rows[0].value, "0.00");
        }
        assert_eq!(gateway.opened(), 3);
    }

    /// Two summaries that stop without a reset spend both slots: the next
    /// read says so and opens nothing IB would refuse 322, until the client's
    /// reconnect notice frees them with no summary open.
    #[tokio::test(start_paused = true)]
    async fn spent_slots_are_said_not_opened_into_322() {
        let (standing, gateway) = (Arc::new(Standing::new()), FakeGateway::default());
        for _ in 0..2 {
            summary_read(&standing, &gateway, opening, &["Leverage"])
                .await
                .unwrap();
            gateway.push(Err(Error::Notice(synthesized(2100))));
            tokio::time::sleep(Duration::from_millis(1)).await;
            assert!(
                summary_read(&standing, &gateway, opening, &["Leverage"])
                    .await
                    .is_err()
            );
        }
        let spent = summary_read(&standing, &gateway, opening, &["Leverage"]).await;
        assert!(
            matches!(&spent, Err(IbkrError::Api(why)) if why.contains("until it reconnects")),
            "{:?}",
            spent.err()
        );
        assert_eq!(gateway.opened(), 2);

        let (notices, rx) = mpsc::unbounded_channel();
        standing.watch(rx);
        gateway.held.store(0, std::sync::atomic::Ordering::SeqCst);
        notices.send(synthesized(RECONNECT_CODE)).unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
        let reopened = summary_read(&standing, &gateway, opening, &["Leverage"]).await;
        assert_eq!(reopened.unwrap().rows[0].value, "0.00");
        assert_eq!(gateway.opened(), 3);
    }

    /// A summary that never sends `End`: only the open waits, later reads
    /// answer at once, refusing until every account it named has sent every
    /// asked tag; one account's does not stand for the other's.
    #[tokio::test(start_paused = true)]
    async fn a_summary_without_end_waits_once_and_refuses_until_every_account_sent_every_tag() {
        let one: fn() -> Vec<SummaryItem> = || vec![summary_row("Leverage", "0.00")];
        let two: fn() -> Vec<SummaryItem> = || {
            vec![
                summary_row("Leverage", "0.00"),
                summary_row("NetLiquidation", "1000.00"),
                account_row("DU2", "Leverage", "0.00"),
            ]
        };
        let tags: &[&str] = &["Leverage", "NetLiquidation"];
        for (case, partial, missing, rest, rows) in [
            (
                "one account",
                one,
                "DU1's account summary NetLiquidation",
                summary_row("NetLiquidation", "1000.00"),
                2,
            ),
            (
                "two accounts, one of them whole",
                two,
                "DU2's account summary NetLiquidation",
                account_row("DU2", "NetLiquidation", "0.00"),
                4,
            ),
        ] {
            eprintln!("case: {case}");
            let (standing, gateway) = (Arc::new(Standing::new()), FakeGateway::default());
            for (read, waits) in [("the open", LIST_TIMEOUT), ("the next", Duration::ZERO)] {
                let started = tokio::time::Instant::now();
                let refused = summary_read(&standing, &gateway, partial, tags).await;
                let Err(why) = refused else {
                    panic!("{case}, {read}: {missing} has not arrived");
                };
                assert!(why.to_string().contains(missing), "{case}, {read}: {why}");
                assert_eq!(started.elapsed(), waits, "{case}, {read}");
            }
            gateway.push(rest);
            tokio::time::sleep(Duration::from_millis(1)).await;
            let summary = summary_read(&standing, &gateway, partial, tags).await;
            assert_eq!(summary.unwrap().rows.len(), rows, "{case}");
            assert_eq!(gateway.opened(), 1, "{case}");
        }
    }

    /// Every tag a caller asks is one the standing summary asks.
    #[test]
    fn the_standing_summary_asks_every_read_tag() {
        for tag in crate::reads::SUMMARY_TAGS
            .iter()
            .chain(crate::data::CONFIG_TAGS)
        {
            assert!(STANDING_TAGS.contains(tag), "{tag}");
        }
    }

    /// Four lists on one connection: each is sent only after the last ended,
    /// a refused one included.
    #[tokio::test(start_paused = true)]
    async fn lists_run_one_at_a_time() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let one = tokio::sync::Mutex::const_new(());
        let (open, peak) = (&AtomicUsize::new(0), &AtomicUsize::new(0));
        let list = |refused: bool| {
            one_list(&one, async move {
                peak.fetch_max(open.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(10)).await;
                open.fetch_sub(1, Ordering::SeqCst);
                if refused {
                    Err(IbkrError::Api("IB refused the list".into()))
                } else {
                    Ok(())
                }
            })
        };
        let done =
            futures_util::future::join_all([list(true), list(false), list(false), list(true)])
                .await;
        assert_eq!(done.iter().filter(|d| d.is_err()).count(), 2);
        assert_eq!(peak.load(Ordering::SeqCst), 1);
    }

    fn advisory(code: i32) -> Result<SubscriptionItem<TickTypes>, Error> {
        let mut n = synthesized(code);
        n.message =
            "Requested market data is not subscribed. Displaying delayed market data.".into();
        Ok(SubscriptionItem::Notice(n))
    }

    /// A live tick or its delayed twin lands in one field; IB's -1 "unset"
    /// leaves it empty.
    #[test]
    fn a_snapshot_takes_live_and_delayed_ticks_alike() {
        let mut snap = Snapshot::default();
        snap.take(1, 10.0);
        snap.take(67, 11.0);
        snap.take(68, -1.0);
        snap.take(74, 500.0);
        snap.take(72, 12.0);
        snap.take(73, 9.0);
        snap.take(76, 10.0);
        snap.take(99, 1.0);
        assert_eq!(
            (snap.bid, snap.ask, snap.last, snap.volume),
            (Some(10.0), Some(11.0), None, Some(500.0))
        );
        assert_eq!(
            (snap.open, snap.high, snap.low),
            (None, Some(12.0), Some(9.0)),
            "IB sends no delayed open"
        );
        snap.take(14, 10.5);
        snap.take(6, 12.5);
        assert_eq!((snap.open, snap.high), (Some(10.5), Some(12.5)));
    }

    fn tick(tick_type: TickType) -> Result<SubscriptionItem<TickTypes>, Error> {
        Ok(SubscriptionItem::Data(TickTypes::Price(TickPrice {
            tick_type,
            price: 200.0,
            attributes: TickAttribute::default(),
        })))
    }

    fn computation(field: TickType, delta: f64) -> Result<SubscriptionItem<TickTypes>, Error> {
        Ok(SubscriptionItem::Data(TickTypes::OptionComputation(
            OptionComputation {
                tick_type: field,
                implied_volatility: Some(0.3),
                delta: Some(delta),
                option_price: Some(5.0),
                underlying_price: Some(200.0),
                ..OptionComputation::default()
            },
        )))
    }

    /// IB sends 10167 and then the delayed ticks: the snapshot reads on past
    /// the advisory, and the ticks make it `Delayed`, not `None`; 10089 ends
    /// the request. The last trade is stamped by IB's own tick, live or
    /// delayed, never by when the snapshot landed. The model computation (13,
    /// or 83 delayed) is the greeks and reads delayed as the equity ids do;
    /// the bid computation is not read.
    #[tokio::test]
    async fn a_snapshot_read_keeps_ibs_ticks_stamp_model_greeks_and_refusal() {
        let end = || Ok(SubscriptionItem::Data(TickTypes::SnapshotEnd));
        let stamp = |tick_type| {
            Ok(SubscriptionItem::Data(TickTypes::String(TickString {
                tick_type,
                value: "1790688600".into(),
            })))
        };
        let last = Snapshot {
            ticks: vec![4],
            last: Some(200.0),
            ..Snapshot::default()
        };
        let stamped = Snapshot {
            last_at: Some(1_790_688_600),
            ..last.clone()
        };
        let delayed = Some(Access::Delayed { late_s: LATE_S });
        for (case, items, want, tier) in [
            (
                "delayed ticks after 10167",
                vec![
                    advisory(10167),
                    tick(TickType::DelayedLast),
                    tick(TickType::Last),
                    end(),
                ],
                Snapshot {
                    ticks: vec![68, 4],
                    refused: Some(10167),
                    ..last.clone()
                },
                delayed,
            ),
            (
                "10089 ends the read",
                vec![advisory(10089), tick(TickType::Last)],
                Snapshot {
                    refused: Some(10089),
                    ..Snapshot::default()
                },
                Some(Access::Refused),
            ),
            (
                "a live stamp",
                vec![tick(TickType::Last), stamp(TickType::LastTimestamp), end()],
                stamped.clone(),
                Some(Access::Realtime),
            ),
            (
                "a delayed stamp",
                vec![
                    tick(TickType::Last),
                    stamp(TickType::DelayedLastTimestamp),
                    end(),
                ],
                stamped,
                Some(Access::Realtime),
            ),
            (
                "no stamp",
                vec![tick(TickType::Last)],
                last,
                Some(Access::Realtime),
            ),
            (
                "a delayed model computation after the bid's",
                vec![
                    computation(TickType::BidOption, 0.9),
                    computation(TickType::DelayedModelOption, 0.5),
                    end(),
                ],
                Snapshot {
                    ticks: vec![83],
                    greeks: Some(Greeks {
                        iv: Some(0.3),
                        delta: Some(0.5),
                        gamma: None,
                        vega: None,
                        theta: None,
                        option_price: Some(5.0),
                        underlying_price: Some(200.0),
                    }),
                    ..Snapshot::default()
                },
                delayed,
            ),
        ] {
            let got = read_snapshot(futures_util::stream::iter(items), Duration::from_secs(1))
                .await
                .unwrap();
            assert_eq!(verdict(&got), tier, "{case}");
            assert_eq!(got, Snapshot { at: got.at, ..want }, "{case}");
        }

        let mut live = Snapshot::default();
        let Ok(SubscriptionItem::Data(tick)) = computation(TickType::ModelOption, 0.4) else {
            unreachable!()
        };
        assert!(live.apply(tick), "a computation is a change");
        assert_eq!(verdict(&live), Some(Access::Realtime));
    }

    /// A negative volatility or price reads as none, and a computation of
    /// nothing but unset values has no value.
    #[test]
    fn a_computations_negative_levels_read_as_none() {
        let unset = OptionComputation {
            tick_type: TickType::ModelOption,
            implied_volatility: Some(-1.0),
            option_price: Some(-1.0),
            underlying_price: Some(-1.0),
            ..OptionComputation::default()
        };
        let greeks = Greeks::from(&unset);
        assert_eq!(greeks, Greeks::from(&OptionComputation::default()));
        assert!(!greeks.any());
        let put = OptionComputation {
            delta: Some(-0.4),
            theta: Some(-0.05),
            ..unset
        };
        let greeks = Greeks::from(&put);
        assert_eq!(
            (greeks.delta, greeks.theta, greeks.iv),
            (Some(-0.4), Some(-0.05), None)
        );
        assert!(greeks.any());
    }

    fn size(tick_type: TickType, size: f64) -> Result<SubscriptionItem<TickTypes>, Error> {
        Ok(SubscriptionItem::Data(TickTypes::Size(
            ibapi::market_data::realtime::TickSize { tick_type, size },
        )))
    }

    /// The read ends once every `done` id has landed, past other ticks and a
    /// delayed advisory; without `done`, at the timeout; a refusal is IB's
    /// notice.
    #[tokio::test(start_paused = true)]
    async fn generic_ticks_read_until_done_or_the_timeout() {
        const DONE: &[TickType] = &[TickType::Shortable, TickType::ShortableShares];
        let generic = |tick_type, value| {
            Ok(SubscriptionItem::Data(TickTypes::Generic(
                ibapi::market_data::realtime::TickGeneric { tick_type, value },
            )))
        };
        let items = vec![
            advisory(10167),
            size(TickType::Volume, 9.0),
            generic(TickType::Shortable, 3.0),
            size(TickType::ShortableShares, 5e6),
            size(TickType::Volume, 10.0),
        ];
        let got = read_ticks(
            futures_util::stream::iter(items),
            Duration::from_secs(1),
            DONE,
        );
        let got = Generic::of(got.await.unwrap());
        assert_eq!(
            (got.get(46), got.get(89), got.get(8)),
            (Some(3.0), Some(5e6), Some(9.0))
        );

        let open = futures_util::stream::iter(vec![size(TickType::Volume, 9.0)])
            .chain(futures_util::stream::pending());
        let got = read_ticks(open, Duration::from_secs(1), &[]).await.unwrap();
        assert_eq!(got.len(), 1, "no done: every tick until the timeout");

        let mut refused = synthesized(354);
        refused.message = "Requested market data is not subscribed.".into();
        let items = vec![
            Ok(SubscriptionItem::Notice(refused)),
            generic(TickType::Shortable, 3.0),
        ];
        let err = read_ticks(
            futures_util::stream::iter(items),
            Duration::from_secs(1),
            DONE,
        );
        assert!(matches!(
            err.await,
            Err(IbkrError::Notice { code: 354, .. })
        ));
    }

    /// A generic read folds by id, the last value kept, a string beside the
    /// numbers.
    #[test]
    fn a_generic_read_keeps_the_last_of_each_id() {
        use ibapi::market_data::realtime::TickSize;
        let mut got = Generic::default();
        let size = |tick_type, size| TickTypes::Size(TickSize { tick_type, size });
        got.apply(size(TickType::ShortableShares, 1.0));
        got.apply(size(TickType::ShortableShares, 2.0));
        got.apply(TickTypes::String(TickString {
            tick_type: TickType::IbDividends,
            value: "1.00,1.10,20261109,0.25".into(),
        }));
        assert_eq!(got.get(89), Some(2.0));
        assert_eq!(got.text(59), Some("1.00,1.10,20261109,0.25"));
    }

    /// A one-shot the Gateway never answers gives up at `LIST_TIMEOUT`.
    #[tokio::test(start_paused = true)]
    async fn a_silent_one_shot_times_out() {
        let never = std::future::pending::<Result<(), IbkrError>>();
        assert!(within(never).await.is_err());
    }

    /// An unrouted 321 ends a list the Gateway will not answer, well before
    /// `LIST_TIMEOUT`, other notices read past; with no 321 the list times out,
    /// and a closed notice stream leaves the list to finish.
    #[tokio::test(start_paused = true)]
    async fn a_read_only_refusal_ends_the_list() {
        let notice = |code, message: &str| Notice {
            request_id: None,
            code,
            message: message.into(),
            error_time: None,
            advanced_order_reject_json: None,
        };
        let farm = || notice(2104, "Market data farm connection is OK:usfarm");
        let never = || futures_util::stream::pending::<Result<SubscriptionItem<u32>, Error>>();
        let keep = |n: u32| Some(Some(n));
        let open = |notices: Vec<Notice>| {
            futures_util::stream::iter(notices.into_iter().map(NoticeEvent::Notice))
                .chain(futures_util::stream::pending())
        };

        let started = tokio::time::Instant::now();
        let read_only = notice(
            321,
            "Error validating request.-'bN' : cause - The API interface is currently in \
             Read-Only mode.",
        );
        let err = listed(open(vec![farm(), read_only]), never(), keep)
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "IB refused the list: The API interface is currently in Read-Only mode."
        );
        assert!(started.elapsed() < Duration::from_secs(1));

        let err = listed(open(vec![farm()]), never(), keep).await.unwrap_err();
        assert_eq!(err.to_string(), "the Gateway did not finish the list");
        assert_eq!(started.elapsed(), LIST_TIMEOUT);

        let rows = futures_util::stream::iter([Ok(SubscriptionItem::Data(7))]);
        let closed = futures_util::stream::empty();
        assert_eq!(listed(closed, rows, keep).await.unwrap(), [7]);
    }

    /// Headlines run to the stream's end; a notice that is not a warning ends
    /// them too, and is the refusal only before the first.
    #[tokio::test]
    async fn headlines_end_at_the_streams_end_or_a_notice() {
        let article = |id: &str| {
            Ok(SubscriptionItem::Data(NewsHeadline {
                time: Some(OffsetDateTime::UNIX_EPOCH),
                provider_code: "BRFG".into(),
                article_id: id.into(),
                headline: String::new(),
                extra_data: None,
            }))
        };
        let refused = || Err(Error::Notice(synthesized(10276)));
        let ids = |items| async move {
            headlines(futures_util::stream::iter(items))
                .await
                .map(|rows| rows.into_iter().map(|a| a.article_id).collect::<Vec<_>>())
        };
        assert_eq!(
            ids(vec![article("a"), article("b")]).await.unwrap(),
            ["a", "b"]
        );
        assert_eq!(
            ids(vec![article("a"), refused(), article("b")])
                .await
                .unwrap(),
            ["a"]
        );
        assert!(matches!(
            ids(vec![refused()]).await,
            Err(IbkrError::Notice { code: 10276, .. })
        ));
        let warning = || Ok(SubscriptionItem::Notice(synthesized(2104)));
        assert_eq!(
            ids(vec![warning(), article("a"), warning(), article("b"),])
                .await
                .unwrap(),
            ["a", "b"],
            "a warning is read past"
        );
    }

    /// Ticks 32, 33 and 84 land as IB's letters and `RequestParameters`
    /// names their alphabet; a letter is a change, the alphabet alone is not.
    #[test]
    fn exchange_ticks_keep_the_letters_and_their_alphabet() {
        use ibapi::market_data::realtime::TickRequestParameters;
        let letters = |tick_type, value: &str| {
            TickTypes::String(TickString {
                tick_type,
                value: value.into(),
            })
        };
        let mut snap = Snapshot::default();
        assert!(
            !snap.apply(TickTypes::RequestParameters(TickRequestParameters {
                min_tick: 0.01,
                bbo_exchange: "a6".into(),
                snapshot_permissions: 3,
                ..TickRequestParameters::default()
            }))
        );
        assert!(snap.apply(letters(TickType::BidExch, "PQZ")));
        assert!(snap.apply(letters(TickType::AskExch, "Q")));
        assert!(snap.apply(letters(TickType::LastExch, "D")));
        assert!(!snap.apply(letters(TickType::LastExch, "D")));
        assert_eq!(
            (snap.bid_exch, snap.ask_exch, snap.last_exch, snap.bbo),
            (
                Some("PQZ".into()),
                Some("Q".into()),
                Some("D".into()),
                Some("a6".into())
            )
        );
        assert!(snap.ticks.is_empty(), "letters say nothing of the tier");
    }

    /// A scan answers its first frame past a warning, IB's 165 (a bond scan's
    /// "N out of M items retrieved" before its rows) and the 2188 advisory
    /// among them; a notice that is not a warning is the refusal, never an
    /// empty list.
    #[tokio::test]
    async fn a_scan_is_its_first_frame_or_the_refusal() {
        let row = |rank| ScannerData {
            rank,
            ..ScannerData::default()
        };
        let ranks = |items| async move {
            scanned(futures_util::stream::iter(items))
                .await
                .map(|rows| rows.into_iter().map(|r| r.rank).collect::<Vec<_>>())
        };
        assert_eq!(
            ranks(vec![
                Ok(SubscriptionItem::Notice(synthesized(2104))),
                Ok(SubscriptionItem::Notice(synthesized(2188))),
                Ok(SubscriptionItem::Data(vec![row(0), row(1)])),
                Ok(SubscriptionItem::Data(vec![row(9)])),
            ])
            .await
            .unwrap(),
            [0, 1]
        );
        assert!(matches!(
            ranks(vec![Err(Error::Notice(synthesized(162)))]).await,
            Err(IbkrError::Notice { code: 162, .. })
        ));
        assert_eq!(
            ranks(vec![
                Ok(SubscriptionItem::Notice(synthesized(165))),
                Ok(SubscriptionItem::Data(vec![row(3)])),
            ])
            .await
            .unwrap(),
            [3]
        );
        // ibapi 5.8.0 `src/messages/notice.rs:61`: 321, "Error validating
        // request", is an error.
        assert!(matches!(
            ranks(vec![Ok(SubscriptionItem::Notice(synthesized(321)))]).await,
            Err(IbkrError::Notice { code: 321, .. })
        ));
    }

    fn metered() -> (Arc<crate::fake::FakeTws>, Metered) {
        let fake = Arc::new(crate::fake::FakeTws::default());
        (fake.clone(), Metered::new(fake))
    }

    fn read(tws: &Metered) -> TwsFut<'_, Vec<Bar>> {
        tws.historical_data(
            Contract::stock("AAPL").build(),
            BarSize::Day,
            OffsetDateTime::UNIX_EPOCH,
            IbDuration::days(1),
            WhatToShow::Trades,
            TradingHours::Regular,
        )
    }

    /// Fifty messages a second on one connection; the fifty-first read is
    /// refused unsent, naming the release.
    #[tokio::test(start_paused = true)]
    async fn the_fifty_first_read_in_a_second_is_refused_unsent() {
        let (fake, tws) = metered();
        for _ in 0..50 {
            read(&tws).await.unwrap();
        }
        let refused = read(&tws).await.unwrap_err();
        assert!(matches!(refused, IbkrError::Budget(_)), "{refused:?}");
        assert!(matches!(
            taji_plugin::vendor::brokerage::BrokerageError::from(refused),
            taji_plugin::vendor::brokerage::BrokerageError::RateLimited {
                retry_after_ms: 1000
            }
        ));
        assert_eq!(fake.asked.lock().unwrap().len(), 50);
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(read(&tws).await.is_ok());
    }

    /// A write past the rate is sent into debt, every leg of a batch.
    #[tokio::test(start_paused = true)]
    async fn a_write_in_debt_is_sent() {
        let (fake, tws) = metered();
        for _ in 0..50 {
            read(&tws).await.unwrap();
        }
        let aapl = Contract::stock("AAPL").build();
        tws.place_order(1, aapl.clone(), Order::default())
            .await
            .unwrap();
        tws.place_orders(vec![
            (2, aapl.clone(), Order::default()),
            (3, aapl, Order::default()),
        ])
        .await
        .unwrap();
        assert_eq!(fake.placed.lock().unwrap().len(), 3);
        assert_eq!(tws.msgs.spend().debt, 3);
    }

    #[tokio::test]
    async fn every_scope_answers_with_its_draws() {
        let (_, tws) = metered();
        read(&tws).await.unwrap();
        let all = tws.spend();
        let names: Vec<_> = all.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "messages",
                "history_10m",
                "history_burst",
                "history_identical",
                "stream"
            ]
        );
        assert_eq!((all[0].used, all[0].quota), (1, Some(MSGS_PER_SECOND)));
        assert!(all.iter().all(|s| !s.draws.is_empty()));
        assert!(
            all[4].draws.contains(&"imbalance"),
            "a 225 line is a stream's"
        );
    }

    /// The `stream` row counts the distinct symbols holding a live line, the
    /// same symbol on two products once, a dropped stream not at all; a line
    /// passes its frames through, and dropping it cancels the inner request.
    #[tokio::test]
    async fn the_stream_row_counts_the_distinct_symbols_holding_a_line() {
        let (fake, tws) = metered();
        let used = || {
            let all = tws.spend();
            let row = all.iter().find(|s| s.name == "stream").expect("the row");
            assert_eq!((row.kind, row.quota), (queue::LimitKind::Symbols, None));
            row.used
        };
        let settled = || async {
            for _ in 0..8 {
                tokio::task::yield_now().await;
            }
        };
        assert_eq!(used(), 0);
        let aapl = Contract::stock("AAPL").build();
        let mut bars = tws
            .realtime_bars(aapl.clone(), TradingHours::Regular)
            .await
            .unwrap();
        let bar = || RealtimeBar {
            date: OffsetDateTime::UNIX_EPOCH,
            open: 1.0,
            high: 1.0,
            low: 1.0,
            close: 1.0,
            volume: Some(1.0),
            wap: Some(1.0),
            count: Some(1),
        };
        assert!(fake.push_bar(Ok(SubscriptionItem::Data(bar()))));
        assert!(matches!(
            bars.recv().await,
            Some(Ok(SubscriptionItem::Data(got))) if got.close == 1.0
        ));
        let ticks = tws.market_data_stream(aapl, &[]).await.unwrap();
        assert_eq!(used(), 1, "AAPL on two products");
        let book = tws
            .market_depth(Contract::stock("MSFT").build(), 5)
            .await
            .unwrap();
        assert_eq!(used(), 2);
        drop(bars);
        settled().await;
        assert!(
            !fake.push_bar(Ok(SubscriptionItem::Data(bar()))),
            "cancelled"
        );
        assert_eq!(used(), 2, "AAPL still holds its ticks");
        drop((ticks, book));
        settled().await;
        assert_eq!(used(), 0);
    }

    /// Error 100 holds the connection its second: the next read and the next
    /// write are refused unsent.
    #[tokio::test(start_paused = true)]
    async fn error_100_holds_the_connection_a_second() {
        let (fake, tws) = metered();
        let hundred = Error::Notice(Notice {
            message: "Max rate of messages per second has been exceeded".into(),
            ..synthesized(100)
        });
        fake.pages.lock().unwrap().push_back(Err(hundred.into()));
        assert!(matches!(
            read(&tws).await,
            Err(IbkrError::RateLimited {
                retry_after_ms: 1000,
                ..
            })
        ));
        assert!(matches!(
            read(&tws).await,
            Err(IbkrError::Budget(held)) if held.retry_after_ms() == 1000
        ));
        assert!(matches!(
            tws.cancel_order(1).await,
            Err(IbkrError::Budget(_))
        ));
        assert_eq!(fake.asked.lock().unwrap().len(), 1);
        assert!(fake.cancelled.lock().unwrap().is_empty());
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(read(&tws).await.is_ok());
    }

    /// `reqHeadTimeStamp` is a history request: it charges the connection's
    /// pacing window.
    #[tokio::test(start_paused = true)]
    async fn head_timestamp_charges_the_history_window() {
        let (_, tws) = metered();
        tws.head_timestamp(
            Contract::stock("AAPL").build(),
            WhatToShow::Trades,
            TradingHours::Extended,
        )
        .await
        .unwrap();
        assert_eq!(tws.pacer().room(), 59);
    }

    /// `tick_by_tick_last` subscribes to `Last`, not `AllLast`, so IB filters
    /// combos, derivatives and average-price prints before they reach stops.
    #[tokio::test]
    async fn tick_by_tick_last_subscribes_to_last_not_all_last() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<Vec<u8>>();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("accept");
            sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let read_frame = |s: &mut std::net::TcpStream| -> Vec<u8> {
                let mut len = [0u8; 4];
                s.read_exact(&mut len).expect("frame len");
                let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
                s.read_exact(&mut body).expect("frame body");
                body
            };
            let write_frame = |s: &mut std::net::TcpStream, payload: &[u8]| {
                s.write_all(&(payload.len() as u32).to_be_bytes()).unwrap();
                s.write_all(payload).unwrap();
            };
            // Client greeting: `API\0` followed by length-prefixed version range.
            let mut prefix = [0u8; 4];
            sock.read_exact(&mut prefix).expect("API prefix");
            assert_eq!(&prefix, b"API\0");
            let _versions = read_frame(&mut sock);
            // Handshake ack (server version 213) + startApi + NextValidId(9) + ManagedAccounts(15).
            write_frame(&mut sock, b"213\x0020261202 12:00:00 EST\0");
            let _start_api = read_frame(&mut sock);
            let mut next_id = (9i32 + 200).to_be_bytes().to_vec();
            next_id.extend_from_slice(&[0x08, 0x01]);
            write_frame(&mut sock, &next_id);
            let mut accounts = (15i32 + 200).to_be_bytes().to_vec();
            accounts.extend_from_slice(&[0x0a, 0x03, b'D', b'U', b'1']);
            write_frame(&mut sock, &accounts);
            // Read frames until RequestTickByTickData (97 + 200 = 297).
            loop {
                let frame = read_frame(&mut sock);
                if frame.len() >= 4 && i32::from_be_bytes(frame[..4].try_into().unwrap()) == 297 {
                    let _ = tx.send(frame[4..].to_vec());
                    break;
                }
            }
        });

        let client = Client::connect(&addr.to_string(), 1701)
            .await
            .expect("connect");
        let _frames = Tws::tick_by_tick_last(&client, Contract::stock("AAPL").build())
            .await
            .expect("subscribe");
        let proto = rx.await.expect("tick-by-tick request frame");
        let _ = server.join();
        // Protobuf field 3 (tag 0x1a, length-delimited) carries `tick_type`.
        let last_field = b"\x1a\x04Last";
        let all_last_field = b"\x1a\x07AllLast";
        assert!(
            proto.windows(last_field.len()).any(|w| w == last_field)
                && !proto
                    .windows(all_last_field.len())
                    .any(|w| w == all_last_field),
            "expected tick_type=Last in TickByTickRequest, got {proto:?}"
        );
    }
}
