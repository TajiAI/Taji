//! The streamer (protocol off schwab-py's streaming client and schwab-rs's
//! streaming documentation): `userPreference`
//! names the socket and the ids, `ADMIN/LOGIN` presents the access token,
//! then `SUBS`/`ADD`/`UNSUBS` per service with numeric field keys.
//!
//! One stream session for each login: a second login ends the first, so one
//! [`SchwabStream`] owns the process's only socket, opened by the first
//! subscription and closed once no consumer is left. A lost socket, or one
//! silent for 30 s (a heartbeat counts), is dialled again with backoff from
//! 1 s to 60 s, never given up while a consumer holds it; each connect logs
//! in afresh, sends every held subscription again and wakes account
//! activity's consumers. `CHART_EQUITY`/`CHART_FUTURES` are 1m bars behind [`LiveStream`],
//! the minute forming between them off the symbol's `LEVELONE_*` trades
//! (Schwab streams no time and sales) on the same session ([`Forming`]);
//! the rest are the vendor's own objects, their field numbers named as
//! schwab-py names them, through [`SchwabStream::subscribe`], the screeners
//! through [`SchwabStream::screener`] on their own keys. `LEVELONE_*`
//! send only the fields that changed, so each frame is merged into the
//! subscription's whole quote before it goes out.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use futures_util::{SinkExt as _, Stream, StreamExt as _};
use rust_decimal::Decimal;
use serde_json::{Map, Value, json};
use taji_plugin::vendor::brokerage::egress::{Frame, Ws};
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{
    BarEvent, BrokerageError, InstrumentClass, StreamStatus, Subject,
};
use taji_plugin::vendor::types::{BarSnapshot, OHLCV, Timeframe, px};
use tokio::sync::{broadcast, mpsc};
use tokio_tungstenite::tungstenite::{self, Message};

use crate::auth::ACCESS_TOKEN;
use crate::{SchwabClient, SchwabError, symbol};

/// Events one fan-out buffers per consumer.
const DEPTH: usize = 1024;
const BASE_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// A session up this long was steady: the next loss waits from 1 s again. One
/// another login ends at once (code 12) keeps backing off.
const STEADY: Duration = Duration::from_secs(60);
/// No frame (a heartbeat counts) in this long and the socket is redialled.
const READ_DEADLINE: Duration = Duration::from_secs(30);
/// How long one handshake step may take.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How often a session lets go of fan-outs no consumer holds.
const PRUNE: Duration = Duration::from_secs(5);
/// `LOGIN_DENIED`: the token is invalid or has expired.
const LOGIN_DENIED: i64 = 3;
/// How late a chart row may land past the next minute's first trade before
/// it is warned of. Schwab sends it ~3 s past its minute in RTH (the 15:59
/// row at 16:00:03), ~2 s after hours (measured 2026-10-20). Its lateness
/// delays nothing: the next minute forms meanwhile ([`Forming`]).
const CHART_GRACE: Duration = Duration::from_secs(5);

const CHART_EQUITY: &[&str] = &[
    "SYMBOL",
    "SEQUENCE",
    "OPEN_PRICE",
    "HIGH_PRICE",
    "LOW_PRICE",
    "CLOSE_PRICE",
    "VOLUME",
    "CHART_TIME_MILLIS",
    "CHART_DAY",
];
const CHART_FUTURES: &[&str] = &[
    "SYMBOL",
    "CHART_TIME_MILLIS",
    "OPEN_PRICE",
    "HIGH_PRICE",
    "LOW_PRICE",
    "CLOSE_PRICE",
    "VOLUME",
];
const LEVELONE_EQUITIES: &[&str] = &[
    "SYMBOL",
    "BID_PRICE",
    "ASK_PRICE",
    "LAST_PRICE",
    "BID_SIZE",
    "ASK_SIZE",
    "ASK_ID",
    "BID_ID",
    "TOTAL_VOLUME",
    "LAST_SIZE",
    "HIGH_PRICE",
    "LOW_PRICE",
    "CLOSE_PRICE",
    "EXCHANGE_ID",
    "MARGINABLE",
    "DESCRIPTION",
    "LAST_ID",
    "OPEN_PRICE",
    "NET_CHANGE",
    "HIGH_PRICE_52_WEEK",
    "LOW_PRICE_52_WEEK",
    "PE_RATIO",
    "DIVIDEND_AMOUNT",
    "DIVIDEND_YIELD",
    "NAV",
    "EXCHANGE_NAME",
    "DIVIDEND_DATE",
    "REGULAR_MARKET_QUOTE",
    "REGULAR_MARKET_TRADE",
    "REGULAR_MARKET_LAST_PRICE",
    "REGULAR_MARKET_LAST_SIZE",
    "REGULAR_MARKET_NET_CHANGE",
    "SECURITY_STATUS",
    "MARK",
    "QUOTE_TIME_MILLIS",
    "TRADE_TIME_MILLIS",
    "REGULAR_MARKET_TRADE_MILLIS",
    "BID_TIME_MILLIS",
    "ASK_TIME_MILLIS",
    "ASK_MIC_ID",
    "BID_MIC_ID",
    "LAST_MIC_ID",
    "NET_CHANGE_PERCENT",
    "REGULAR_MARKET_CHANGE_PERCENT",
    "MARK_CHANGE",
    "MARK_CHANGE_PERCENT",
    "HTB_QUANTITY",
    "HTB_RATE",
    "HARD_TO_BORROW",
    "IS_SHORTABLE",
    "POST_MARKET_NET_CHANGE",
    "POST_MARKET_NET_CHANGE_PERCENT",
];
const LEVELONE_OPTIONS: &[&str] = &[
    "SYMBOL",
    "DESCRIPTION",
    "BID_PRICE",
    "ASK_PRICE",
    "LAST_PRICE",
    "HIGH_PRICE",
    "LOW_PRICE",
    "CLOSE_PRICE",
    "TOTAL_VOLUME",
    "OPEN_INTEREST",
    "VOLATILITY",
    "MONEY_INTRINSIC_VALUE",
    "EXPIRATION_YEAR",
    "MULTIPLIER",
    "DIGITS",
    "OPEN_PRICE",
    "BID_SIZE",
    "ASK_SIZE",
    "LAST_SIZE",
    "NET_CHANGE",
    "STRIKE_PRICE",
    "CONTRACT_TYPE",
    "UNDERLYING",
    "EXPIRATION_MONTH",
    "DELIVERABLES",
    "TIME_VALUE",
    "EXPIRATION_DAY",
    "DAYS_TO_EXPIRATION",
    "DELTA",
    "GAMMA",
    "THETA",
    "VEGA",
    "RHO",
    "SECURITY_STATUS",
    "THEORETICAL_OPTION_VALUE",
    "UNDERLYING_PRICE",
    "UV_EXPIRATION_TYPE",
    "MARK",
    "QUOTE_TIME_MILLIS",
    "TRADE_TIME_MILLIS",
    "EXCHANGE_ID",
    "EXCHANGE_NAME",
    "LAST_TRADING_DAY",
    "SETTLEMENT_TYPE",
    "NET_PERCENT_CHANGE",
    "MARK_CHANGE",
    "MARK_CHANGE_PERCENT",
    "IMPLIED_YIELD",
    "IS_PENNY",
    "OPTION_ROOT",
    "HIGH_PRICE_52_WEEK",
    "LOW_PRICE_52_WEEK",
    "INDICATIVE_ASKING_PRICE",
    "INDICATIVE_BID_PRICE",
    "INDICATIVE_QUOTE_TIME",
    "EXERCISE_TYPE",
];
const LEVELONE_FUTURES: &[&str] = &[
    "SYMBOL",
    "BID_PRICE",
    "ASK_PRICE",
    "LAST_PRICE",
    "BID_SIZE",
    "ASK_SIZE",
    "BID_ID",
    "ASK_ID",
    "TOTAL_VOLUME",
    "LAST_SIZE",
    "QUOTE_TIME_MILLIS",
    "TRADE_TIME_MILLIS",
    "HIGH_PRICE",
    "LOW_PRICE",
    "CLOSE_PRICE",
    "EXCHANGE_ID",
    "DESCRIPTION",
    "LAST_ID",
    "OPEN_PRICE",
    "NET_CHANGE",
    "FUTURE_CHANGE_PERCENT",
    "EXCHANGE_NAME",
    "SECURITY_STATUS",
    "OPEN_INTEREST",
    "MARK",
    "TICK",
    "TICK_AMOUNT",
    "PRODUCT",
    "FUTURE_PRICE_FORMAT",
    "FUTURE_TRADING_HOURS",
    "FUTURE_IS_TRADABLE",
    "FUTURE_MULTIPLIER",
    "FUTURE_IS_ACTIVE",
    "FUTURE_SETTLEMENT_PRICE",
    "FUTURE_ACTIVE_SYMBOL",
    "FUTURE_EXPIRATION_DATE",
    "EXPIRATION_STYLE",
    "ASK_TIME_MILLIS",
    "BID_TIME_MILLIS",
    "QUOTED_IN_SESSION",
    "SETTLEMENT_DATE",
];
const LEVELONE_FUTURES_OPTIONS: &[&str] = &[
    "SYMBOL",
    "BID_PRICE",
    "ASK_PRICE",
    "LAST_PRICE",
    "BID_SIZE",
    "ASK_SIZE",
    "BID_ID",
    "ASK_ID",
    "TOTAL_VOLUME",
    "LAST_SIZE",
    "QUOTE_TIME_MILLIS",
    "TRADE_TIME_MILLIS",
    "HIGH_PRICE",
    "LOW_PRICE",
    "CLOSE_PRICE",
    "LAST_ID",
    "DESCRIPTION",
    "OPEN_PRICE",
    "OPEN_INTEREST",
    "MARK",
    "TICK",
    "TICK_AMOUNT",
    "FUTURE_MULTIPLIER",
    "FUTURE_SETTLEMENT_PRICE",
    "UNDERLYING_SYMBOL",
    "STRIKE_PRICE",
    "FUTURE_EXPIRATION_DATE",
    "EXPIRATION_STYLE",
    "CONTRACT_TYPE",
    "SECURITY_STATUS",
    "EXCHANGE_ID",
    "EXCHANGE_NAME",
];
const BOOK: &[&str] = &["SYMBOL", "BOOK_TIME", "BIDS", "ASKS"];
const SCREENER: &[&str] = &["SYMBOL", "TIMESTAMP", "SORT_FIELD", "FREQUENCY", "ITEMS"];
/// A screener key's words: `<prefix>_<sort>_<frequency>`, the prefixes per
/// service (the portal's streamer page).
const SCREENER_EQUITY_PREFIXES: [&str; 8] = [
    "$COMPX",
    "$DJI",
    "$SPX",
    "INDEX_ALL",
    "NYSE",
    "NASDAQ",
    "OTCBB",
    "EQUITY_ALL",
];
const SCREENER_OPTION_PREFIXES: [&str; 3] = ["OPTION_PUT", "OPTION_CALL", "OPTION_ALL"];
/// What a screener ranks by.
pub const SCREENER_SORTS: [&str; 5] = [
    "VOLUME",
    "TRADES",
    "PERCENT_CHANGE_UP",
    "PERCENT_CHANGE_DOWN",
    "AVERAGE_PERCENT_VOLUME",
];
/// A screener's window in minutes, 0 the whole day.
pub const SCREENER_FREQUENCIES: [u8; 6] = [0, 1, 5, 10, 30, 60];
const ACCT_ACTIVITY: &[&str] = &[
    "SUBSCRIPTION_KEY",
    "ACCOUNT",
    "MESSAGE_TYPE",
    "MESSAGE_DATA",
];

/// The streamer services Taji subscribes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    ChartEquity,
    ChartFutures,
    LevelOneEquities,
    LevelOneOptions,
    LevelOneFutures,
    LevelOneFuturesOptions,
    NyseBook,
    NasdaqBook,
    OptionsBook,
    ScreenerEquity,
    ScreenerOption,
    AcctActivity,
}

impl Service {
    const ALL: [Self; 12] = [
        Self::ChartEquity,
        Self::ChartFutures,
        Self::LevelOneEquities,
        Self::LevelOneOptions,
        Self::LevelOneFutures,
        Self::LevelOneFuturesOptions,
        Self::NyseBook,
        Self::NasdaqBook,
        Self::OptionsBook,
        Self::ScreenerEquity,
        Self::ScreenerOption,
        Self::AcctActivity,
    ];

    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::ChartEquity => "CHART_EQUITY",
            Self::ChartFutures => "CHART_FUTURES",
            Self::LevelOneEquities => "LEVELONE_EQUITIES",
            Self::LevelOneOptions => "LEVELONE_OPTIONS",
            Self::LevelOneFutures => "LEVELONE_FUTURES",
            Self::LevelOneFuturesOptions => "LEVELONE_FUTURES_OPTIONS",
            Self::NyseBook => "NYSE_BOOK",
            Self::NasdaqBook => "NASDAQ_BOOK",
            Self::OptionsBook => "OPTIONS_BOOK",
            Self::ScreenerEquity => "SCREENER_EQUITY",
            Self::ScreenerOption => "SCREENER_OPTION",
            Self::AcctActivity => "ACCT_ACTIVITY",
        }
    }

    fn of_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.word() == word)
    }

    /// The field names by number.
    const fn fields(self) -> &'static [&'static str] {
        match self {
            Self::ChartEquity => CHART_EQUITY,
            Self::ChartFutures => CHART_FUTURES,
            Self::LevelOneEquities => LEVELONE_EQUITIES,
            Self::LevelOneOptions => LEVELONE_OPTIONS,
            Self::LevelOneFutures => LEVELONE_FUTURES,
            Self::LevelOneFuturesOptions => LEVELONE_FUTURES_OPTIONS,
            Self::NyseBook | Self::NasdaqBook | Self::OptionsBook => BOOK,
            Self::ScreenerEquity | Self::ScreenerOption => SCREENER,
            Self::AcctActivity => ACCT_ACTIVITY,
        }
    }

    /// Whether a frame carries only the fields that changed.
    const fn changes_only(self) -> bool {
        matches!(
            self,
            Self::LevelOneEquities
                | Self::LevelOneOptions
                | Self::LevelOneFutures
                | Self::LevelOneFuturesOptions
        )
    }

    const fn book(self) -> bool {
        matches!(self, Self::NyseBook | Self::NasdaqBook | Self::OptionsBook)
    }

    /// The level-one service for a class, `None` where Schwab streams none.
    #[must_use]
    pub const fn quotes(class: InstrumentClass) -> Option<Self> {
        match class {
            InstrumentClass::Equity | InstrumentClass::Index => Some(Self::LevelOneEquities),
            InstrumentClass::Option => Some(Self::LevelOneOptions),
            InstrumentClass::Future => Some(Self::LevelOneFutures),
            InstrumentClass::FutureOption => Some(Self::LevelOneFuturesOptions),
            InstrumentClass::Crypto | InstrumentClass::Forex => None,
        }
    }

    /// The chart service for a class.
    const fn chart(class: InstrumentClass) -> Option<Self> {
        match class {
            InstrumentClass::Equity => Some(Self::ChartEquity),
            InstrumentClass::Future => Some(Self::ChartFutures),
            _ => None,
        }
    }

    /// The level-one service whose trades form a chart service's minute.
    const fn trades(self) -> Option<Self> {
        match self {
            Self::ChartEquity => Some(Self::LevelOneEquities),
            Self::ChartFutures => Some(Self::LevelOneFutures),
            _ => None,
        }
    }

    /// The chart service a level-one service's trades form a minute for.
    const fn charted(self) -> Option<Self> {
        match self {
            Self::LevelOneEquities => Some(Self::ChartEquity),
            Self::LevelOneFutures => Some(Self::ChartFutures),
            _ => None,
        }
    }
}

/// A frame's content element with its field numbers named: `key`, `seq` and
/// the vendor's other words kept as sent; a book's levels named too.
#[must_use]
pub fn label(service: Service, content: &Value) -> Value {
    let names = service.fields();
    let mut out = Map::new();
    for (key, value) in content.as_object().into_iter().flatten() {
        let name = key
            .parse::<usize>()
            .ok()
            .and_then(|n| names.get(n))
            .map_or(key.as_str(), |name| *name);
        let value = match name {
            "BIDS" if service.book() => levels(value, "BID"),
            "ASKS" if service.book() => levels(value, "ASK"),
            _ => value.clone(),
        };
        out.insert(name.to_string(), value);
    }
    Value::Object(out)
}

/// A book side's price levels, each with its per-exchange entries.
fn levels(side: &Value, word: &str) -> Value {
    let name = |row: &Value, names: [String; 4]| -> Value {
        let mut out = Map::new();
        for (key, value) in row.as_object().into_iter().flatten() {
            let named = key
                .parse::<usize>()
                .ok()
                .and_then(|n| names.get(n).cloned())
                .unwrap_or_else(|| key.clone());
            out.insert(named, value.clone());
        }
        Value::Object(out)
    };
    let level_names = || {
        [
            format!("{word}_PRICE"),
            "TOTAL_VOLUME".to_string(),
            format!("NUM_{word}S"),
            format!("{word}S"),
        ]
    };
    let venue_names = || {
        [
            "EXCHANGE".to_string(),
            format!("{word}_VOLUME"),
            "SEQUENCE".to_string(),
            String::new(),
        ]
    };
    Value::Array(
        side.as_array()
            .into_iter()
            .flatten()
            .map(|level| {
                let mut row = name(level, level_names());
                let venues_key = format!("{word}S");
                if let Some(venues) = row.get(&venues_key).and_then(Value::as_array).cloned() {
                    row[&venues_key] =
                        Value::Array(venues.iter().map(|v| name(v, venue_names())).collect());
                }
                row
            })
            .collect(),
    )
}

/// One subscription: a service and Schwab's key (`""` for `ACCT_ACTIVITY`,
/// whose key is the session's correlation id).
type Sub = (Service, String);

#[derive(Clone)]
enum Fan {
    Bars {
        tx: broadcast::Sender<BarEvent>,
        symbol: String,
        forming: Arc<Mutex<Forming>>,
    },
    Values(broadcast::Sender<Value>),
}

impl Fan {
    fn held(&self) -> bool {
        match self {
            Self::Bars { tx, .. } => tx.receiver_count() > 0,
            Self::Values(tx) => tx.receiver_count() > 0,
        }
    }

    /// A value consumer hears why `{"status": "lapsed", "message"}`; a bar
    /// consumer hears its channel close.
    fn lapse(&self, why: &str) {
        if let Self::Values(tx) = self {
            let _ = tx.send(json!({"status": "lapsed", "message": why}));
        }
    }
}

enum Control {
    Add(Service, String),
    Remove(Service, String),
}

#[derive(Default)]
struct State {
    fans: HashMap<Sub, Fan>,
    /// The running session's id and its control channel.
    session: Option<(u64, mpsc::UnboundedSender<Control>)>,
    next: u64,
}

struct Inner {
    client: SchwabClient,
    state: Mutex<State>,
    status: broadcast::Sender<StreamStatus>,
    deadline: Duration,
    /// How late a chart row runs before it is warned of.
    grace: Duration,
    /// The wall clock in Unix seconds, a fixed one under test.
    now: fn() -> i64,
}

/// One login's streamer socket ([`SchwabStream::of`]).
#[derive(Clone)]
pub struct SchwabStream(Arc<Inner>);

/// Where a login's streamer is found, held weakly: the streamer holds the
/// login, so a strong hold here would keep the login for the process.
#[derive(Default)]
pub(crate) struct Slot(Mutex<Weak<Inner>>);

impl Slot {
    /// The streamer, while a consumer holds it.
    pub(crate) fn get(&self) -> Option<SchwabStream> {
        locked(&self.0).upgrade().map(SchwabStream)
    }
}

impl std::fmt::Debug for SchwabStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SchwabStream").finish_non_exhaustive()
    }
}

fn locked<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl SchwabStream {
    /// The one stream over `client`'s login while any consumer holds it,
    /// else a new one: the hub's bars and ticks and the arm's wake share its
    /// socket. Nothing connects until the first subscription.
    #[must_use]
    pub fn of(client: SchwabClient) -> Self {
        let tokens = client.tokens().clone();
        let mut slot = locked(&tokens.stream().0);
        if let Some(inner) = slot.upgrade() {
            return Self(inner);
        }
        let made = Self::within(client, READ_DEADLINE);
        *slot = Arc::downgrade(&made.0);
        made
    }

    fn within(client: SchwabClient, deadline: Duration) -> Self {
        Self::clocked(client, deadline, CHART_GRACE, || {
            taji_plugin::clock::now().as_second()
        })
    }

    fn clocked(
        client: SchwabClient,
        deadline: Duration,
        grace: Duration,
        now: fn() -> i64,
    ) -> Self {
        Self(Arc::new(Inner {
            client,
            state: Mutex::default(),
            status: broadcast::channel(DEPTH).0,
            deadline,
            grace,
            now,
        }))
    }

    /// The `stream` row: the distinct symbols the socket carries now, account
    /// activity and the screeners' rankings not among them. Schwab states no
    /// streamer symbol limit, so no quota.
    #[must_use]
    pub fn spend(&self) -> Spend {
        let state = locked(&self.0.state);
        let carried: HashSet<&str> = (state.fans.keys())
            .filter(|(service, _)| {
                !matches!(
                    service,
                    Service::AcctActivity | Service::ScreenerEquity | Service::ScreenerOption
                )
            })
            .map(|(_, key)| key.as_str())
            .collect();
        Spend::symbols(carried.len(), None).as_scope("stream", &["bars", "quotes", "depth"])
    }

    /// `service` for `item`, as labeled objects; a last
    /// `{"status": "lapsed", "message"}` says why the subscription ended.
    ///
    /// # Errors
    /// A symbol Schwab cannot spell, or a chart service (bars are
    /// [`LiveStream::subscribe_bars`]'s).
    pub fn subscribe(
        &self,
        service: Service,
        item: &Subject,
    ) -> Result<broadcast::Receiver<Value>, BrokerageError> {
        if matches!(service, Service::ChartEquity | Service::ChartFutures) {
            return Err(BrokerageError::Unsupported(
                "schwab charts stream through subscribe_bars".into(),
            ));
        }
        if matches!(service, Service::ScreenerEquity | Service::ScreenerOption) {
            return Err(BrokerageError::Unsupported(
                "schwab screeners stream through screener".into(),
            ));
        }
        let key = symbol::spell(item)
            .ok_or_else(|| BrokerageError::Unsupported(format!("schwab has no {item}")))?;
        match self.attach((service, key), None) {
            Rx::Values(rx) => Ok(rx),
            Rx::Bars(_) => unreachable!("a value service fans out values"),
        }
    }

    /// `SCREENER_EQUITY` or `SCREENER_OPTION` ranking `prefix` (an index, an
    /// exchange or an option side) by `sort` over `frequency` minutes, keyed
    /// `<prefix>_<sort>_<frequency>`; a last `{"status": "lapsed", "message"}`
    /// says why the subscription ended.
    ///
    /// # Errors
    /// Another service, or a prefix, sort or frequency the service has not.
    pub fn screener(
        &self,
        service: Service,
        prefix: &str,
        sort: &str,
        frequency: u8,
    ) -> Result<broadcast::Receiver<Value>, BrokerageError> {
        let prefixes: &[&str] = match service {
            Service::ScreenerEquity => &SCREENER_EQUITY_PREFIXES,
            Service::ScreenerOption => &SCREENER_OPTION_PREFIXES,
            _ => {
                return Err(BrokerageError::Unsupported(format!(
                    "{} is no screener",
                    service.word()
                )));
            }
        };
        if !prefixes.contains(&prefix)
            || !SCREENER_SORTS.contains(&sort)
            || !SCREENER_FREQUENCIES.contains(&frequency)
        {
            return Err(BrokerageError::Unsupported(format!(
                "{} ranks {} by {} over {:?} minutes, not {prefix} {sort} {frequency}",
                service.word(),
                prefixes.join(", "),
                SCREENER_SORTS.join(", "),
                SCREENER_FREQUENCIES
            )));
        }
        match self.attach((service, format!("{prefix}_{sort}_{frequency}")), None) {
            Rx::Values(rx) => Ok(rx),
            Rx::Bars(_) => unreachable!("a screener fans out values"),
        }
    }

    /// `ACCT_ACTIVITY` on the session's own correlation id: one object per
    /// order event on any of the login's accounts.
    #[must_use]
    pub fn account_activity(&self) -> broadcast::Receiver<Value> {
        match self.attach((Service::AcctActivity, String::new()), None) {
            Rx::Values(rx) => rx,
            Rx::Bars(_) => unreachable!("account activity fans out values"),
        }
    }

    /// A consumer of `sub`, a chart's (`bars`, its Taji symbol) holding its
    /// level-one trades too, on the one session.
    fn attach(&self, sub: Sub, bars: Option<&str>) -> Rx {
        let mut state = locked(&self.0.state);
        let rx = match state.fans.get(&sub) {
            Some(fan) => fan.subscribe(),
            None => {
                let fan = match bars {
                    Some(symbol) => Fan::Bars {
                        tx: broadcast::channel(DEPTH).0,
                        symbol: symbol.to_string(),
                        forming: Arc::default(),
                    },
                    None => Fan::Values(broadcast::channel(DEPTH).0),
                };
                let rx = fan.subscribe();
                self.hold(&mut state, sub.clone(), fan);
                rx
            }
        };
        if bars.is_some()
            && let Some(trades) = sub.0.trades()
        {
            let trades = (trades, sub.1);
            if !state.fans.contains_key(&trades) {
                self.hold(&mut state, trades, Fan::Values(broadcast::channel(DEPTH).0));
            }
        }
        rx
    }

    /// `sub` on the session, which the first one opens.
    fn hold(&self, state: &mut State, sub: Sub, fan: Fan) {
        state.fans.insert(sub.clone(), fan);
        match &state.session {
            Some((_, control)) => {
                let _ = control.send(Control::Add(sub.0, sub.1));
            }
            None => {
                let (control, orders) = mpsc::unbounded_channel();
                let id = state.next;
                state.next += 1;
                state.session = Some((id, control));
                tokio::spawn(session_loop(self.0.clone(), id, orders));
            }
        }
    }

    /// `sub` off the session, and a chart's level-one trades unless a quote
    /// consumer holds them.
    fn detach(&self, sub: &Sub) {
        let mut state = locked(&self.0.state);
        if state.fans.remove(sub).is_none() {
            return;
        }
        let mut gone = vec![sub.clone()];
        if let Some(trades) = sub.0.trades().map(|service| (service, sub.1.clone()))
            && state.fans.get(&trades).is_some_and(|fan| !fan.held())
        {
            state.fans.remove(&trades);
            gone.push(trades);
        }
        if state.fans.is_empty() {
            state.session = None;
        } else if let Some((_, control)) = &state.session {
            for (service, key) in gone {
                let _ = control.send(Control::Remove(service, key));
            }
        }
    }
}

enum Rx {
    Bars(broadcast::Receiver<BarEvent>),
    Values(broadcast::Receiver<Value>),
}

impl Fan {
    fn subscribe(&self) -> Rx {
        match self {
            Self::Bars { tx, .. } => Rx::Bars(tx.subscribe()),
            Self::Values(tx) => Rx::Values(tx.subscribe()),
        }
    }
}

/// `item`'s chart subscription, else why not.
fn chart(item: &Subject) -> Result<Sub, BrokerageError> {
    let service = item
        .class()
        .and_then(Service::chart)
        .ok_or_else(|| BrokerageError::Unsupported(format!("schwab streams no {item} bars")))?;
    let key = symbol::spell(item)
        .ok_or_else(|| BrokerageError::Unsupported(format!("schwab has no {item}")))?;
    Ok((service, key))
}

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

impl LiveStream for SchwabStream {
    /// `CHART_EQUITY`/`CHART_FUTURES`: one closed 1m bar a minute, stamped at
    /// its open; between them the minute forming off the symbol's level-one
    /// trades ([`Forming`]).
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
                    "schwab streams 1m bars only, not {timeframe}"
                )));
            }
            match self.attach(chart(&item)?, Some(&item.key())) {
                Rx::Bars(rx) => Ok(rx),
                Rx::Values(_) => unreachable!("a chart fans out bars"),
            }
        })
    }

    fn unsubscribe(&self, item: &Subject, _timeframe: Timeframe) -> BoxFut<'_, ()> {
        if let Ok(sub) = chart(item) {
            self.detach(&sub);
        }
        Box::pin(async { Ok(()) })
    }

    fn stream_status_rx(&self, _item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        Some(self.0.status.subscribe())
    }

    /// Every minute formed off level one gets its chart row, the only close.
    fn closes_every_bar(&self) -> bool {
        true
    }
}

/// Why a session stopped: the sign-in is dead, or anything a reconnect may cure.
#[derive(Debug)]
enum Session {
    Relink,
    Lost(String),
}

impl From<SchwabError> for Session {
    fn from(e: SchwabError) -> Self {
        match e {
            SchwabError::Relink => Self::Relink,
            e => Self::Lost(e.to_string()),
        }
    }
}

fn backoff(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(10);
    (BASE_BACKOFF * (1 << shift)).min(MAX_BACKOFF)
}

/// How long before the `attempt`th reconnect since the last connect after
/// `why`; `None`, a dead sign-in, stops. A lost socket never gives up.
fn retry(attempt: u32, why: &Session) -> Option<Duration> {
    match why {
        Session::Relink => None,
        Session::Lost(_) => Some(backoff(attempt)),
    }
}

/// The socket for as long as a consumer holds it, redialled with backoff
/// that a [`STEADY`] session resets; a dead sign-in lapses every consumer at
/// once.
async fn session_loop(inner: Arc<Inner>, id: u64, mut orders: mpsc::UnboundedReceiver<Control>) {
    let mut attempt = 0;
    loop {
        let mut connected = None;
        let why = match run(&inner, id, &mut orders, &mut connected).await {
            Ok(()) => return,
            Err(why) => why,
        };
        if connected.is_some_and(|at: Instant| at.elapsed() >= STEADY) {
            attempt = 0;
        }
        attempt += 1;
        let Some(delay) = retry(attempt, &why) else {
            return close(&inner, id, &SchwabError::Relink.to_string());
        };
        let Session::Lost(why) = why else {
            unreachable!("a relink stops")
        };
        log::warn!("schwab stream: {why}; reconnecting");
        let _ = inner.status.send(StreamStatus::Reconnecting);
        tokio::time::sleep(delay).await;
        if !prune(&inner, id) {
            return;
        }
    }
}

/// The session is over: its consumers lapse with `why`.
fn close(inner: &Inner, id: u64, why: &str) {
    log::warn!("schwab stream: {why}");
    let mut state = locked(&inner.state);
    if state.session.as_ref().is_some_and(|(held, _)| *held == id) {
        state.session = None;
        for (_, fan) in state.fans.drain() {
            fan.lapse(why);
        }
    }
    let _ = inner.status.send(StreamStatus::Disconnected);
}

/// Drop the fan-outs no consumer holds; `false` once nothing is held or the
/// session is not this one.
fn prune(inner: &Inner, id: u64) -> bool {
    let mut state = locked(&inner.state);
    if state.session.as_ref().is_none_or(|(held, _)| *held != id) {
        return false;
    }
    // A chart held holds its level-one trades.
    let charting = |(service, key): &Sub| {
        service
            .charted()
            .is_some_and(|chart| state.fans.get(&(chart, key.clone())).is_some_and(Fan::held))
    };
    let gone: Vec<Sub> = state
        .fans
        .iter()
        .filter(|(sub, fan)| !fan.held() && !charting(sub))
        .map(|(sub, _)| sub.clone())
        .collect();
    for sub in gone {
        state.fans.remove(&sub);
        if let Some((_, control)) = &state.session {
            let _ = control.send(Control::Remove(sub.0, sub.1));
        }
    }
    if state.fans.is_empty() {
        state.session = None;
        return false;
    }
    true
}

/// The ids `userPreference.streamerInfo[0]` names.
struct Ids {
    url: String,
    customer: String,
    correl: String,
    channel: String,
    function: String,
}

impl Ids {
    fn of(prefs: &Value) -> Result<Self, Session> {
        let info = &prefs["streamerInfo"][0];
        let word = |key: &str| {
            info[key]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| Session::Lost(format!("userPreference has no {key}")))
        };
        Ok(Self {
            url: word("streamerSocketUrl")?,
            customer: word("schwabClientCustomerId")?,
            correl: word("schwabClientCorrelId")?,
            channel: word("schwabClientChannel")?,
            function: word("schwabClientFunctionId")?,
        })
    }

    fn request(&self, n: u64, service: &str, command: &str, parameters: Value) -> Value {
        json!({
            "service": service,
            "requestid": n.to_string(),
            "command": command,
            "SchwabClientCustomerId": self.customer,
            "SchwabClientCorrelId": self.correl,
            "parameters": parameters,
        })
    }

    /// The key a subscription is sent under: `ACCT_ACTIVITY`'s is ours.
    fn key<'a>(&'a self, (service, key): &'a Sub) -> &'a str {
        if *service == Service::AcctActivity {
            &self.correl
        } else {
            key
        }
    }
}

async fn send(socket: &mut Ws, requests: Vec<Value>) -> Result<(), Session> {
    if requests.is_empty() {
        return Ok(());
    }
    socket
        .send(Message::text(json!({"requests": requests}).to_string()))
        .await
        .map_err(|e| Session::Lost(format!("send: {e}")))
}

/// `command` for every key of `service` in `subs`, one request.
fn subs_request(ids: &Ids, n: u64, command: &str, service: Service, keys: &[String]) -> Value {
    let fields = (0..service.fields().len())
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let parameters = if command == "UNSUBS" {
        json!({"keys": keys.join(",")})
    } else {
        json!({"keys": keys.join(","), "fields": fields})
    };
    ids.request(n, service.word(), command, parameters)
}

/// One connection: log in, subscribe everything held, wake account activity,
/// route frames until the socket drops or falls silent past the deadline
/// (`Err`) or no consumer is left (`Ok`). `connected` is when it subscribed.
async fn run(
    inner: &Inner,
    id: u64,
    orders: &mut mpsc::UnboundedReceiver<Control>,
    connected: &mut Option<Instant>,
) -> Result<(), Session> {
    let ids = Ids::of(&inner.client.get("/trader/v1/userPreference", &[]).await?)?;
    let tokens = inner.client.tokens();
    let token = tokens.token().await?;
    let mut socket = tokio::time::timeout(HANDSHAKE, tokens.login().dial(ids.url.as_str(), None))
        .await
        .map_err(|_| Session::Lost("the streamer did not answer".into()))?
        .map_err(|e| Session::Lost(format!("connect: {e}")))?;
    let mut n = 0;
    // The access token's marker, swapped toward the dialled host alone.
    let login = ids.request(
        n,
        "ADMIN",
        "LOGIN",
        json!({
            "Authorization": tokens.login().secret(ACCESS_TOKEN).to_string(),
            "SchwabClientChannel": ids.channel,
            "SchwabClientFunctionId": ids.function,
        }),
    );
    (socket
        .authenticate(Frame::Json(json!({"requests": [login]}).to_string()))
        .await)
        .map_err(|e| Session::Lost(format!("send: {e}")))?;
    let mut socket = socket.into_ws();
    let code = login_answer(&mut socket).await?;
    if code == LOGIN_DENIED {
        tokens.refresh_if_still(token).await?;
    }
    if code != 0 {
        return Err(Session::Lost(format!("login refused, code {code}")));
    }
    // The held set is the truth: whatever was queued while down is in it.
    loop {
        match orders.try_recv() {
            Ok(_) => {}
            Err(mpsc::error::TryRecvError::Empty) => break,
            Err(mpsc::error::TryRecvError::Disconnected) => return Ok(()),
        }
    }
    let held: HashMap<Service, Vec<Sub>> = {
        let state = locked(&inner.state);
        if state.session.as_ref().is_none_or(|(held, _)| *held != id) {
            return Ok(());
        }
        let mut by_service: HashMap<Service, Vec<Sub>> = HashMap::new();
        for sub in state.fans.keys() {
            by_service.entry(sub.0).or_default().push(sub.clone());
        }
        by_service
    };
    // Each SUBS and ADD not yet answered, by request id: a refusal lapses its subs.
    let mut asked: HashMap<String, Vec<Sub>> = HashMap::new();
    let requests = held
        .into_iter()
        .map(|(service, subs)| {
            n += 1;
            let keys: Vec<String> = subs.iter().map(|sub| ids.key(sub).to_string()).collect();
            asked.insert(n.to_string(), subs);
            subs_request(&ids, n, "SUBS", service, &keys)
        })
        .collect();
    send(&mut socket, requests).await?;
    *connected = Some(Instant::now());
    // What a gap missed is no trade: each forming minute starts over from
    // the connect's first row, its baseline.
    for fan in locked(&inner.state).fans.values() {
        if let Fan::Bars { forming, .. } = fan {
            locked(forming).reset();
        }
    }
    let _ = inner.status.send(StreamStatus::Connected);
    // A connect wakes the reconcile: what this gap missed is on the REST book.
    if let Some(Fan::Values(tx)) = locked(&inner.state)
        .fans
        .get(&(Service::AcctActivity, String::new()))
    {
        let _ = tx.send(json!({"status": "connected"}));
    }
    // Each level-one subscription's whole quote, rebuilt on each connection.
    let mut whole: HashMap<Sub, Map<String, Value>> = HashMap::new();
    let mut sweep = tokio::time::interval(PRUNE);
    let mut heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            order = orders.recv() => {
                let (command, sub) = match order {
                    None => {
                        let _ = socket.close(None).await;
                        return Ok(());
                    }
                    Some(Control::Add(service, key)) => ("ADD", (service, key)),
                    Some(Control::Remove(service, key)) => ("UNSUBS", (service, key)),
                };
                n += 1;
                let key = ids.key(&sub).to_string();
                send(&mut socket, vec![subs_request(&ids, n, command, sub.0, &[key])]).await?;
                if command == "ADD" {
                    asked.insert(n.to_string(), vec![sub]);
                }
            }
            frame = next_frame(&mut socket, &mut heard, inner.deadline) => {
                match frame? {
                    Message::Text(text) => {
                        let message: Value = serde_json::from_str(text.as_str()).unwrap_or_default();
                        route(inner, &message, &mut asked, &mut whole)?;
                    }
                    Message::Ping(p) => socket
                        .send(Message::Pong(p))
                        .await
                        .map_err(|e| Session::Lost(format!("pong: {e}")))?,
                    Message::Close(c) => return Err(Session::Lost(format!("closed: {c:?}"))),
                    _ => {}
                }
            }
            _ = sweep.tick() => {
                if !prune(inner, id) {
                    let _ = socket.close(None).await;
                    return Ok(());
                }
            }
        }
    }
}

/// The socket's next frame, any kind, `heard` moved to it; lost once none
/// came within `deadline` of the last.
async fn next_frame(
    socket: &mut (impl Stream<Item = tungstenite::Result<Message>> + Unpin),
    heard: &mut tokio::time::Instant,
    deadline: Duration,
) -> Result<Message, Session> {
    let frame = tokio::time::timeout_at(*heard + deadline, socket.next())
        .await
        .map_err(|_| Session::Lost(format!("no frame in {deadline:?}")))?
        .ok_or_else(|| Session::Lost("the socket ended".into()))?
        .map_err(|e| Session::Lost(e.to_string()))?;
    *heard = tokio::time::Instant::now();
    Ok(frame)
}

/// The LOGIN response's code; any frame before it is dropped (none carries
/// data before a login).
async fn login_answer(socket: &mut Ws) -> Result<i64, Session> {
    loop {
        let frame = tokio::time::timeout(HANDSHAKE, socket.next())
            .await
            .map_err(|_| Session::Lost("no login answer".into()))?
            .ok_or_else(|| Session::Lost("closed at login".into()))?
            .map_err(|e| Session::Lost(e.to_string()))?;
        let Message::Text(text) = frame else {
            continue;
        };
        let message: Value = serde_json::from_str(text.as_str()).unwrap_or_default();
        if let Some(answer) = message["response"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["service"] == "ADMIN" && r["command"] == "LOGIN")
        {
            return Ok(answer["content"]["code"].as_i64().unwrap_or(-1));
        }
    }
}

/// One message: `data` to its fan-outs, a refused request logged and, a
/// SUBS or ADD in `asked`, its subscriptions lapsed with Schwab's words, and
/// a notice that severs the session (code 12, another login; 30, stopped)
/// an error.
fn route(
    inner: &Inner,
    message: &Value,
    asked: &mut HashMap<String, Vec<Sub>>,
    whole: &mut HashMap<Sub, Map<String, Value>>,
) -> Result<(), Session> {
    for answer in message["response"].as_array().into_iter().flatten() {
        let subs = (answer["requestid"].as_str()).and_then(|requestid| asked.remove(requestid));
        let code = answer["content"]["code"].as_i64().unwrap_or(0);
        if code != 0 {
            let why = format!(
                "schwab stream: {} {} answered {code}: {}",
                answer["service"].as_str().unwrap_or_default(),
                answer["command"].as_str().unwrap_or_default(),
                answer["content"]["msg"].as_str().unwrap_or_default()
            );
            log::warn!("{why}");
            let mut state = locked(&inner.state);
            for sub in subs.into_iter().flatten() {
                if let Some(fan) = state.fans.remove(&sub) {
                    fan.lapse(&why);
                }
            }
        }
    }
    for notice in message["notify"].as_array().into_iter().flatten() {
        if let Some(code) = notice["content"]["code"].as_i64().filter(|c| *c != 0) {
            return Err(Session::Lost(format!(
                "the streamer ended the session, code {code}: {}",
                notice["content"]["msg"]
            )));
        }
    }
    for data in message["data"].as_array().into_iter().flatten() {
        let Some(service) = data["service"].as_str().and_then(Service::of_word) else {
            continue;
        };
        for content in data["content"].as_array().into_iter().flatten() {
            let key = if service == Service::AcctActivity {
                String::new()
            } else {
                content["key"].as_str().unwrap_or_default().to_string()
            };
            let Some((sub, fan)) = fan_of(inner, (service, key)) else {
                continue;
            };
            let mut row = label(service, content);
            let chart = service.charted().map(|chart| (chart, sub.1.clone()));
            if service.changes_only() {
                let held = whole.entry(sub).or_default();
                held.extend(row.as_object().cloned().unwrap_or_default());
                row = Value::Object(held.clone());
            }
            row["timestamp"] = data["timestamp"].clone();
            match fan {
                Fan::Values(tx) => {
                    let charted =
                        chart.and_then(|chart| locked(&inner.state).fans.get(&chart).cloned());
                    if let Some(Fan::Bars {
                        tx: bars,
                        symbol,
                        forming,
                    }) = charted
                        && let Some(bar) =
                            locked(&forming).trade(&symbol, &row, (inner.now)(), inner.grace)
                    {
                        let _ = bars.send(minute(symbol, bar, false));
                    }
                    let _ = tx.send(row);
                }
                Fan::Bars {
                    tx,
                    symbol,
                    forming,
                } => {
                    if let Some(bar) = chart_bar(&row) {
                        locked(&forming).seal(&symbol, bar.time, inner.grace);
                        let _ = tx.send(minute(symbol, bar, true));
                    }
                }
            }
        }
    }
    Ok(())
}

/// `sub`'s fan-out, else, for a futures service keyed by a dated contract,
/// its front's (`/ESZ26` to `/ES`): a front subscription may be echoed under
/// the contract it resolves to.
fn fan_of(inner: &Inner, sub: Sub) -> Option<(Sub, Fan)> {
    let state = locked(&inner.state);
    if let Some(fan) = state.fans.get(&sub) {
        return Some((sub, fan.clone()));
    }
    if !matches!(sub.0, Service::ChartFutures | Service::LevelOneFutures) {
        return None;
    }
    let front = (sub.0, symbol::front(&sub.1)?);
    let fan = state.fans.get(&front)?.clone();
    Some((front, fan))
}

fn minute(symbol: String, bar: OHLCV, is_closed: bool) -> BarEvent {
    BarEvent::Live(BarSnapshot {
        symbol,
        timeframe: Timeframe::OneMinute,
        bar,
        is_closed,
    })
}

/// A labeled chart row as its 1m bar, stamped at the minute's open; `None`,
/// logged, for a negative volume.
fn chart_bar(row: &Value) -> Option<OHLCV> {
    let price = |key: &str| px::from_json(&row[key]);
    let millis = row["CHART_TIME_MILLIS"].as_i64()?;
    // Chart `VOLUME` is a float that misses its whole count (24 of ~90 TSLA
    // minutes on 2026-10-20); `count` rounds it.
    let volume = px::count("schwab", price("VOLUME").unwrap_or_default(), false)
        .map_err(|e| log::warn!("{e}"))
        .ok()?;
    Some(OHLCV {
        time: taji_plugin::vendor::types::bar_start(millis / 1000, Timeframe::OneMinute),
        open: price("OPEN_PRICE")?,
        high: price("HIGH_PRICE")?,
        low: price("LOW_PRICE")?,
        close: price("CLOSE_PRICE")?,
        volume,
        vwap: None,
        ..OHLCV::default()
    })
}

/// One symbol's minute as its level-one trades form it, between the chart
/// rows that are each minute's truth and its only close (the hub's relay
/// never promotes this fold: [`LiveStream::closes_every_bar`]). Level one is
/// a conflated last trade, not every print. A trade is a row whose
/// `TRADE_TIME_MILLIS` advanced (a bid, an ask or `TOTAL_VOLUME` moving
/// alone is none), stamped in that minute, dropped when more than a minute
/// behind the wall clock (yesterday's last trade at a pre-market connect);
/// the volume is approximate, the day's `TOTAL_VOLUME` less what it read
/// before the minute's first trade, a drop (a session reset) re-basing it.
/// The first row after subscribing or a connect is the day so far and only
/// sets the baseline. A chart row seals its minute: a trade stamped in it
/// is dropped, as IBKR drops a late 5 s bar. The next minute's forming bar
/// never waits on the last one's chart row (2026-10-21: a
/// held bar reads as lag): that row may land after it, and every consumer
/// takes a close for an earlier minute in place. Its lateness is logged.
#[derive(Default)]
struct Forming {
    /// The newest `TRADE_TIME_MILLIS` heard; `None` until the baseline.
    heard: Option<Option<i64>>,
    /// `TOTAL_VOLUME` as last heard.
    total: Option<Decimal>,
    /// The minute in progress and the `TOTAL_VOLUME` before its first trade.
    bar: Option<(OHLCV, Decimal)>,
    /// The newest minute a chart row sealed.
    sealed: Option<i64>,
    /// The unsealed minute whose chart row is owed, since the next minute's
    /// first trade, and whether its lateness was warned of. Logged only.
    awaiting: Option<(i64, Instant, bool)>,
}

impl Forming {
    /// Back to before the baseline, keeping what is sealed.
    fn reset(&mut self) {
        *self = Self {
            sealed: self.sealed,
            ..Self::default()
        };
    }

    /// A merged level-one row at wall-clock `now`: the forming bar to send,
    /// if any.
    fn trade(&mut self, symbol: &str, row: &Value, now: i64, grace: Duration) -> Option<OHLCV> {
        let millis = row["TRADE_TIME_MILLIS"].as_i64();
        let total = px::from_json(&row["TOTAL_VOLUME"]);
        let Some(heard) = self.heard else {
            self.heard = Some(millis);
            self.total = total;
            return None;
        };
        let before = self.total;
        if let Some(total) = total {
            if before.is_some_and(|before| total < before)
                && let Some((bar, base)) = &mut self.bar
            {
                *base = total - bar.volume;
            }
            self.total = Some(total);
        }
        let millis = millis.filter(|m| heard.is_none_or(|heard| *m > heard))?;
        self.heard = Some(Some(millis));
        let at = millis.div_euclid(1000);
        if at < now - 60 {
            log::debug!("schwab {symbol}: a trade at {at}, behind the clock at {now}, dropped");
            return None;
        }
        let price = px::from_json(&row["LAST_PRICE"])?;
        let start = taji_plugin::vendor::types::bar_start(at, Timeframe::OneMinute);
        if self.sealed.is_some_and(|sealed| start <= sealed) {
            log::debug!("schwab {symbol}: a trade at {at} for a sealed minute, dropped");
            return None;
        }
        match &mut self.bar {
            Some((bar, _)) if bar.time == start => {
                bar.high = bar.high.max(price);
                bar.low = bar.low.min(price);
                bar.close = price;
            }
            Some((bar, _)) if bar.time > start => return None,
            last => {
                if let Some((previous, _)) = last.as_ref()
                    && self.sealed.is_none_or(|sealed| sealed < previous.time)
                    && self.awaiting.is_none()
                {
                    self.awaiting = Some((previous.time, Instant::now(), false));
                }
                let base = match (before, total) {
                    (Some(before), Some(total)) if total < before => total,
                    (Some(before), _) => before,
                    (None, total) => total.unwrap_or_default(),
                };
                *last = Some((
                    OHLCV {
                        time: start,
                        open: price,
                        high: price,
                        low: price,
                        close: price,
                        volume: Decimal::ZERO,
                        vwap: None,
                        ..OHLCV::default()
                    },
                    base,
                ));
            }
        }
        if let (Some((bar, base)), Some(total)) = (&mut self.bar, self.total) {
            bar.volume =
                px::count("schwab", (total - *base).max(Decimal::ZERO), false).unwrap_or_default();
        }
        if let Some((minute, since, warned)) = &mut self.awaiting
            && !*warned
            && since.elapsed() >= grace
        {
            *warned = true;
            log::warn!(
                "schwab {symbol}: the chart row for {minute} is over {grace:?} late; \
                 the next minute forms meanwhile"
            );
        }
        self.bar.as_ref().map(|(bar, _)| *bar)
    }

    /// A chart row's minute seals it (and any earlier one it never came
    /// for); a later minute forming stays.
    fn seal(&mut self, symbol: &str, start: i64, grace: Duration) {
        self.sealed = Some(self.sealed.map_or(start, |sealed| sealed.max(start)));
        if self.bar.as_ref().is_some_and(|(bar, _)| bar.time <= start) {
            self.bar = None;
        }
        let Some((minute, since, _)) = self.awaiting.filter(|(minute, ..)| *minute <= start) else {
            return;
        };
        self.awaiting = None;
        let late = since.elapsed();
        if minute < start {
            log::warn!("schwab {symbol}: no chart row came for {minute}; {start}'s sealed it");
        } else if late >= grace {
            log::warn!(
                "schwab {symbol}: the chart row for {minute} landed {late:?} past the next minute's first trade"
            );
        }
    }
}

#[cfg(test)]
mod tests;
