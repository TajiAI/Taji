//! Alpaca live-data WS impl. `LiveStream::subscribe_bars` returns a
//! receiver of 1-minute `BarEvent::Live(BarSnapshot)` events: for a stock,
//! produced by subscribing to the SIP **trade** channel and running every
//! print through the shared `AlpacaBarAggregator` (see `aggregator.rs`); for a
//! crypto pair, the crypto socket's own closed `bars` ([`CRYPTO_WS_PATH`]).
//! Between closes each symbol's `trades` form the minute, sent
//! `is_closed: false` ([`crate::forming`]). Overnight (20:00–04:00 ET) a
//! second equity socket, BOATS or below it Alpaca's `overnight` feed, holds
//! the same symbols' `trades` into the same minutes; it dials only then.
//!
//! Key invariants:
//!
//! - SIP enforces 1 concurrent connection per account → one shared WS per
//!   `AlpacaClient`, additive subscribe messages for new symbols.
//! - Auth → wait for `success` → subscribe (DO NOT pipeline; the server
//!   406s the subscribe if auth ack hasn't been read yet).
//! - WS pings must be answered with pongs on the split sink (tungstenite
//!   does not auto-pong when sink+stream are split).
//! - A read deadline catches a silent socket (a half-open connection after
//!   sleep or a network change): a client ping every third of it draws the
//!   server's pong, so a quiet tape stays connected.
//! - Retracted prints (`u: "incorrect" | "canceled"`) MUST be carried
//!   through to the aggregator — without that the aggregator over-counts
//!   volume by ~0.4% per day vs Alpaca's REST bars.
//! - Wire encoding: **msgpack everywhere**, matching alpaca-py / alpaca-go
//!   SDK defaults. We negotiate via `Content-Type: application/msgpack`,
//!   send auth/subscribe/unsubscribe as msgpack-encoded `Message::Binary`
//!   (via `rmp_serde::to_vec_named` — NOT `to_vec` — so structs encode
//!   as maps, which Alpaca's server parses by field name), and decode
//!   inbound binary frames via `rmpv::decode::read_value` + a tree-walk
//!   that converts msgpack standard Timestamp Ext (tag = -1) into the
//!   RFC3339 strings our existing typed structs expect for `t` fields.
//!
//!   Both halves must be msgpack: text-JSON outbound is rejected with
//!   `{"T":"error","code":400,"msg":"invalid syntax"}`, and rmp-serde cannot
//!   decode the Ext-Timestamp straight into `serde_json::Value` (its Visitor does
//!   not handle `newtype struct`), hence `decode_envelopes_msgpack` +
//!   `rmpv_to_json_value` below.
//! - We subscribe to `updatedBars` alongside `trades`. When Alpaca emits a
//!   `T:"u"` envelope (~30s after a late trade is applied to a prior
//!   minute), we forward it as `BarEvent::Updated(BarSnapshot)`. The
//!   strategy MUST NOT re-evaluate; downstream consumers apply the
//!   correction to the audit log only.
//! - Ticks ([`AlpacaClient::subscribe_ticks`]) ride the same sockets:
//!   `trades`, `quotes`, `statuses`, `lulds` on the equity tape, `trades`, `quotes`,
//!   `orderbooks` on crypto, `trades`, `quotes` on the option socket. Every
//!   `(channel, symbol)` is refcounted across bars and ticks, so dropping the
//!   last tick consumer of a symbol's trades never unsubscribes the bar
//!   aggregator's.
//! - A subscribe past the plan's symbol limit is answered `error` 405 with no
//!   symbol, and the vendor's set stays as it was (`plugins/alpaca/README.md`).
//!   Control frames go one symbol each, so the venue rejects only that frame;
//!   the `subscription` echo is the truth of what it holds. Once every frame
//!   sent is answered, a tracked symbol missing from the latest echo after a
//!   405 is refused ([`answer`], [`LiveCore::refuse`]): its consumers end with
//!   the limit in words, and it is not asked again until a place is freed (an
//!   unsubscribe, or a new session).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use chrono::DateTime;
use futures_util::{SinkExt, StreamExt};
use log::{debug, error, info, warn};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use taji_plugin::vendor::brokerage::egress::{Frame, Login, Secret};
use taji_plugin::vendor::brokerage::{
    BarEvent, BrokerageError, LiveStream, StreamStatus, Subject, Trade,
};
use taji_plugin::vendor::types::{BarSnapshot, Timeframe, px};
use tokio::sync::{Mutex, broadcast, mpsc};
use tokio::time::sleep;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use crate::aggregator::AlpacaBarAggregator;
use crate::forming::{FORMING_EVERY, Forming};
use crate::{AlpacaClient, KEY, SECRET};

/// The streaming host every feed is a path of.
pub(crate) const STREAM_URL: &str = "wss://stream.data.alpaca.markets";
const SIP_WS_PATH: &str = "/v2/sip";
/// The consolidated tape 15 minutes late — the only feed below SIP Taji will
/// read. Never a single-exchange one, whatever the vendor also offers
/// (`plugins/alpaca/README.md` names it): one exchange is incomplete.
/// A basic key answers the SIP socket
/// `{"T":"error","code":409,"msg":"insufficient subscription"}` and every new
/// user's key is basic, so one 409 moves the session here for the rest of the
/// process rather than ending the provider (`plugins/alpaca/README.md`).
const DELAYED_SIP_WS_PATH: &str = "/v2/delayed_sip";
/// Crypto off [`crate::CRYPTO_PATH`]'s location: its `bars` channel closes each
/// minute, so no trade is aggregated here (a crypto print's size is
/// fractional). Its own socket, beside the equity one, with its own reconnect.
const CRYPTO_WS_PATH: &str = "/v1beta3/crypto/us-1";
/// Options, msgpack only (docs.alpaca.markets/docs/real-time-option-data).
const OPRA_WS_PATH: &str = "/v1beta1/opra";
const INDICATIVE_WS_PATH: &str = "/v1beta1/indicative";
/// Blue Ocean's overnight tape (20:00–04:00 ET), Algo Trader Plus only: a key
/// without it answers 409, as SIP does a basic one.
const BOATS_WS_PATH: &str = "/v1beta1/boats";
/// Alpaca's derived overnight tape, on every key: trades 15 minutes late,
/// adjusted to fit the real-time bid-ask spread (`plugins/alpaca/README.md`).
const OVERNIGHT_WS_PATH: &str = "/v1beta1/overnight";
/// The overnight tape is held this long past 04:00 ET: its trades arrive up to
/// 15 minutes late, so the night's last quarter hour lands after it ends.
const NIGHT_TAIL: jiff::SignedDuration = jiff::SignedDuration::from_mins(15);
/// How often an overnight socket checks whether the night still holds it.
const NIGHT_CHECK: Duration = Duration::from_secs(30);
/// Alpaca's code for a subscription this key does not hold.
const INSUFFICIENT_SUBSCRIPTION: i64 = 409;
/// Alpaca's code for a subscribe past the plan's symbol limit.
const SYMBOL_LIMIT: i64 = 405;
/// Alpaca's code for one stream connection too many. A key gets ONE, so a
/// socket the venue has not yet released answers this to the next dial — which
/// is a wait, not a wrong key (measured 2026-09-17: two signings ten seconds
/// apart, the second dial refused).
const CONNECTION_LIMIT: i64 = 406;
const MSGPACK_CONTENT_TYPE: &str = "application/msgpack";
const BASE_BACKOFF: Duration = Duration::from_millis(1000);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// A session this long stayed up: the next drop starts the backoff over.
const STABLE_SESSION: Duration = Duration::from_secs(60);
/// No frame (a pong counts) in this long and the socket is redialled.
const READ_DEADLINE: Duration = Duration::from_secs(30);
const BROADCAST_CAPACITY: usize = 256;
const STATUS_CHANNEL_CAPACITY: usize = 16;
const KEEPALIVE_CHANNEL_CAPACITY: usize = 16;

#[derive(Serialize)]
struct AuthMsg<'a> {
    action: &'a str,
    key: Secret,
    secret: Secret,
}

/// One stream channel, in the vendor's subscribe words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Channel {
    Trades,
    Quotes,
    /// Equity trading status: halts, pauses, resumptions (`T:"s"`).
    Statuses,
    /// Equity limit-up/limit-down bands (`T:"l"`).
    Lulds,
    /// Crypto books (`T:"o"`), delivered here as the whole book.
    Orderbooks,
    /// The equity tape's late-trade minute corrections; the bar path's own.
    UpdatedBars,
    /// Crypto's closed minutes; the bar path's own.
    Bars,
}

impl Channel {
    fn wire(self) -> &'static str {
        match self {
            Self::Trades => "trades",
            Self::Quotes => "quotes",
            Self::Statuses => "statuses",
            Self::Lulds => "lulds",
            Self::Orderbooks => "orderbooks",
            Self::UpdatedBars => "updatedBars",
            Self::Bars => "bars",
        }
    }

    /// The channel a tick envelope's `T` arrives on. A stock print's
    /// correction (`c`) and cancel or error (`x`) come with `trades`
    /// (docs.alpaca.markets/docs/real-time-stock-pricing-data).
    fn of_kind(kind: &str) -> Option<Self> {
        match kind {
            "t" | "c" | "x" => Some(Self::Trades),
            "q" => Some(Self::Quotes),
            "s" => Some(Self::Statuses),
            "l" => Some(Self::Lulds),
            "o" => Some(Self::Orderbooks),
            _ => None,
        }
    }
}

/// One (un)subscribe frame, `{action, <channel>: [symbols], …}`, a msgpack map.
fn control_frame<'a>(
    action: &str,
    wants: impl IntoIterator<Item = &'a (Channel, String)>,
) -> Result<Vec<u8>, SessionError> {
    let mut frame = serde_json::Map::new();
    frame.insert("action".into(), action.into());
    for (channel, symbol) in wants {
        frame
            .entry(channel.wire())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()))
            .as_array_mut()
            .expect("a channel's entry is an array")
            .push(symbol.as_str().into());
    }
    rmp_serde::to_vec_named(&frame)
        .map_err(|e| SessionError::Transient(format!("{action} msgpack: {e}")))
}

/// An Alpaca bar envelope: a crypto minute closing (`T:"b"`), or a correction
/// to an equity minute already emitted after a late trade was applied
/// (`T:"u"`). Field shape: `o/h/l/c/v/n/vw/t`; `v` is fractional on crypto.
#[derive(Deserialize, Debug)]
pub(crate) struct WsBar {
    #[serde(rename = "S")]
    pub(crate) symbol: String,
    #[serde(rename = "t")]
    pub(crate) t: String,
    #[serde(rename = "o")]
    pub(crate) open: Decimal,
    #[serde(rename = "h")]
    pub(crate) high: Decimal,
    #[serde(rename = "l")]
    pub(crate) low: Decimal,
    #[serde(rename = "c")]
    pub(crate) close: Decimal,
    #[serde(rename = "v")]
    pub(crate) volume: Decimal,
    #[serde(rename = "vw", default)]
    pub(crate) vwap: Decimal,
    #[serde(rename = "n")]
    pub(crate) trades: Option<u64>,
}

impl WsBar {
    /// Materialize into a `BarSnapshot` keyed at the start-of-minute UTC
    /// seconds.
    ///
    /// # Errors
    /// A malformed timestamp, or a negative volume.
    pub(crate) fn to_snapshot(&self) -> Result<BarSnapshot, String> {
        let dt =
            DateTime::parse_from_rfc3339(&self.t).map_err(|e| format!("bar ts {}: {e}", self.t))?;
        let volume = px::count("alpaca", self.volume, self.symbol.contains('/'))?;
        Ok(BarSnapshot {
            symbol: self.symbol.clone(),
            timeframe: Timeframe::OneMinute,
            bar: taji_plugin::vendor::types::OHLCV {
                time: dt.timestamp(),
                open: self.open,
                high: self.high,
                low: self.low,
                close: self.close,
                volume,
                vwap: (self.vwap > Decimal::ZERO).then_some(self.vwap),
                trade_count: self.trades.map(Decimal::from),
                ..taji_plugin::vendor::types::OHLCV::default()
            },
            is_closed: true,
        })
    }
}

/// SIP trade message envelope. Same field layout as REST `/v2/stocks/trades`
/// plus the `T:"t"` discriminator tag at the top level.
#[derive(Deserialize, Debug)]
pub(crate) struct WsTrade {
    #[serde(rename = "S")]
    pub(crate) symbol: String,
    #[serde(rename = "t")]
    pub(crate) t: String,
    #[serde(rename = "x")]
    pub(crate) exchange: String,
    #[serde(rename = "p")]
    pub(crate) price: Decimal,
    #[serde(rename = "s")]
    pub(crate) size: u64,
    #[serde(rename = "c", default)]
    pub(crate) conditions: Vec<String>,
    #[serde(rename = "z", default)]
    pub(crate) tape: String,
    #[serde(rename = "u", default)]
    pub(crate) update_status: Option<String>,
}

impl WsTrade {
    /// Materialize into the canonical `Trade` the aggregator consumes.
    pub(crate) fn to_trade(&self) -> Option<Trade> {
        let dt = DateTime::parse_from_rfc3339(&self.t).ok()?;
        let secs = dt.timestamp();
        let nanos = i64::from(dt.timestamp_subsec_nanos());
        let timestamp_ns = secs.checked_mul(1_000_000_000)?.checked_add(nanos)?;
        Some(Trade {
            timestamp_ns,
            exchange: self.exchange.chars().next().unwrap_or(' '),
            price: self.price,
            size: self.size,
            conditions: self.conditions.clone(),
            tape: self.tape.chars().next().unwrap_or(' '),
            update_status: self.update_status.clone(),
        })
    }
}

/// A pair's print on the crypto socket: `{t, p, s, i, tks}`, `s` fractional.
#[derive(Deserialize, Debug)]
struct WsCoinTrade {
    #[serde(rename = "S")]
    symbol: String,
    t: String,
    p: Decimal,
    s: Decimal,
}

/// A pair's quote on the crypto socket: `{t, bp, ap}`.
#[derive(Deserialize, Debug)]
struct WsCoinQuote {
    #[serde(rename = "S")]
    symbol: String,
    t: String,
    #[serde(default)]
    bp: Option<Decimal>,
    #[serde(default)]
    ap: Option<Decimal>,
}

struct PerSymbol {
    bars_tx: broadcast::Sender<BarEvent>,
    aggregator: AlpacaBarAggregator,
    forming: Forming,
}

impl PerSymbol {
    fn new(symbol: &str, bars_tx: broadcast::Sender<BarEvent>) -> Self {
        Self {
            bars_tx,
            aggregator: AlpacaBarAggregator::new(),
            forming: Forming::new(symbol),
        }
    }

    fn send(&self, events: impl IntoIterator<Item = BarEvent>) {
        for event in events {
            let _ = self.bars_tx.send(event);
        }
    }
}

/// Which data feed the socket asks for. Both carry the whole consolidated tape;
/// only the lag differs, and which one this key holds is not knowable before the
/// socket says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Feed {
    Sip,
    DelayedSip,
    Crypto,
    /// The option socket's consolidated feed; a key without it answers 409.
    Opra,
    /// The option socket's feed below OPRA.
    Indicative,
    /// The equity tape's overnight socket, beside SIP; a key without it
    /// answers 409.
    Boats,
    /// The overnight feed below BOATS.
    Overnight,
}

impl Feed {
    /// The feed's path on the streaming host.
    fn path(self) -> &'static str {
        match self {
            Self::Sip => SIP_WS_PATH,
            Self::DelayedSip => DELAYED_SIP_WS_PATH,
            Self::Crypto => CRYPTO_WS_PATH,
            Self::Opra => OPRA_WS_PATH,
            Self::Indicative => INDICATIVE_WS_PATH,
            Self::Boats => BOATS_WS_PATH,
            Self::Overnight => OVERNIGHT_WS_PATH,
        }
    }

    /// The word a tick row carries as `feed`, as the snapshot reads name it.
    fn word(self) -> &'static str {
        match self {
            Self::Sip => "sip",
            Self::DelayedSip => "delayed_sip",
            Self::Crypto => "us-1",
            Self::Opra => "opra",
            Self::Indicative => "indicative",
            Self::Boats => "boats",
            Self::Overnight => "overnight",
        }
    }

    /// The one step down, taken on a 409. `None` at the bottom, where a 409 is
    /// a key that reaches no feed at all, and on crypto, which has one feed.
    fn downgrade(self) -> Option<Self> {
        match self {
            Self::Sip => Some(Self::DelayedSip),
            Self::Opra => Some(Self::Indicative),
            Self::Boats => Some(Self::Overnight),
            Self::DelayedSip | Self::Crypto | Self::Indicative | Self::Overnight => None,
        }
    }

    /// The channels a bar subscription holds for a symbol on this socket: a
    /// pair's `trades` and `quotes` form the minute its `bars` close
    /// (`https://docs.alpaca.markets/docs/real-time-crypto-pricing-data`, fetched 2026-12-02).
    pub(crate) fn bar_channels(self) -> &'static [Channel] {
        match self {
            Self::Sip | Self::DelayedSip => &[Channel::Trades, Channel::UpdatedBars],
            Self::Crypto => &[Channel::Bars, Channel::Trades, Channel::Quotes],
            // `updatedBars` answers 410 there (measured 2026-11-05).
            Self::Boats | Self::Overnight => &[Channel::Trades],
            Self::Opra | Self::Indicative => &[],
        }
    }

    /// Whether this socket is the overnight tape's, dialed only at night.
    fn nightly(self) -> bool {
        matches!(self, Self::Boats | Self::Overnight)
    }
}

/// Whether the overnight socket dials at `now`: a symbol held, inside the
/// overnight session or its [`NIGHT_TAIL`].
fn dials_at_night(held: bool, now: jiff::Timestamp) -> bool {
    held && [Some(now), now.checked_sub(NIGHT_TAIL).ok()]
        .into_iter()
        .flatten()
        .any(taji_plugin::vendor::brokerage::calendar::overnight)
}

enum ControlMsg {
    Subscribe(Channel, String),
    Unsubscribe(Channel, String),
}

/// What a tick subscription hears: a vendor envelope with the answering
/// `feed` added, or the words the socket ended on for good.
#[derive(Debug, Clone, PartialEq)]
pub enum TickFrame {
    Envelope(serde_json::Value),
    Ended(String),
    /// The venue refused this symbol past its plan's limit: terminal like
    /// `Ended`, and the ask's own doing.
    Refused(String),
}

/// One held `(channel, symbol)`; dropping it releases the subscription.
pub struct Ticks {
    rx: broadcast::Receiver<TickFrame>,
    core: Arc<LiveCore>,
    key: (Channel, String),
    /// Whether the socket holds this consumer's subscription; a refused one
    /// never did.
    held: bool,
}

impl Ticks {
    /// The next frame. Frames this receiver lagged past are counted, never
    /// replayed.
    ///
    /// # Errors
    /// [`broadcast::error::RecvError`] as the channel reports it.
    pub async fn recv(&mut self) -> Result<TickFrame, broadcast::error::RecvError> {
        self.rx.recv().await
    }
}

impl Drop for Ticks {
    fn drop(&mut self) {
        if !self.held {
            return;
        }
        let (channel, symbol) = &self.key;
        let mut ticks = self
            .core
            .ticks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if ticks
            .get(&self.key)
            .is_some_and(|tx| tx.receiver_count() <= 1)
        {
            ticks.remove(&self.key);
        }
        drop(ticks);
        self.core.release(*channel, symbol);
    }
}

/// A crypto book, levels by price; built from a `r: true` snapshot and moved
/// by the deltas after it, a size of 0 removing its level.
#[derive(Debug, Default)]
struct Book {
    bids: Vec<Level>,
    asks: Vec<Level>,
}

/// A book level: its price read, and the vendor's own `p` and `s`.
type Level = (Decimal, serde_json::Value, serde_json::Value);

impl Book {
    fn apply(&mut self, env: &serde_json::Value) {
        let dec = |v: &serde_json::Value| serde_json::from_value::<Decimal>(v.clone()).ok();
        for (side, levels) in [(&mut self.bids, &env["b"]), (&mut self.asks, &env["a"])] {
            for level in levels.as_array().into_iter().flatten() {
                let Some(price) = dec(&level["p"]) else {
                    continue;
                };
                side.retain(|(p, ..)| *p != price);
                if dec(&level["s"]).is_some_and(|size| !size.is_zero()) {
                    side.push((price, level["p"].clone(), level["s"].clone()));
                }
            }
        }
        self.bids.sort_by_key(|bid| std::cmp::Reverse(bid.0));
        self.asks.sort_by_key(|a| a.0);
    }

    /// The whole book as the vendor would send it whole, stamped `t`.
    fn envelope(&self, symbol: &str, t: &serde_json::Value) -> serde_json::Value {
        let levels = |side: &[Level]| {
            side.iter()
                .map(|(_, p, s)| serde_json::json!({"p": p, "s": s}))
                .collect::<Vec<_>>()
        };
        serde_json::json!({
            "T": "o",
            "S": symbol,
            "t": t,
            "b": levels(&self.bids),
            "a": levels(&self.asks),
            "r": true,
        })
    }
}

/// A crypto `T:"o"` folded into `books`: the whole book after it, or `None`
/// for a delta with no snapshot under it (a reconnect cleared the book).
fn fold_book(
    books: &mut HashMap<String, Book>,
    env: &serde_json::Value,
) -> Option<serde_json::Value> {
    let symbol = env["S"].as_str()?;
    if env["r"].as_bool() == Some(true) {
        books.insert(symbol.to_string(), Book::default());
    }
    let book = books.get_mut(symbol)?;
    book.apply(env);
    Some(book.envelope(symbol, &env["t"]))
}

/// Single shared live-streaming core attached to an `AlpacaClient`.
/// Lazy-spawns the WS task on first `subscribe`.
pub(crate) struct LiveCore {
    /// The pair, sent only as markers.
    login: Login,
    /// The streaming host, [`STREAM_URL`] unless a test names its own.
    stream: String,
    /// The feed the first dial asks for.
    feed: Feed,
    /// Shared with [`Self::night`]: both tapes form one minute per symbol.
    symbols: Arc<Mutex<HashMap<String, PerSymbol>>>,
    /// The equity tape's overnight socket, holding `trades` of every symbol
    /// this core holds bars of.
    night: Option<Arc<LiveCore>>,
    control_tx: mpsc::UnboundedSender<ControlMsg>,
    control_rx: Mutex<Option<mpsc::UnboundedReceiver<ControlMsg>>>,
    status_tx: broadcast::Sender<StreamStatus>,
    keepalive_tx: broadcast::Sender<()>,
    /// Every `(channel, symbol)` held, bars and ticks together, by count: the
    /// socket subscribes at the first and unsubscribes at the last.
    wants: std::sync::Mutex<HashMap<(Channel, String), usize>>,
    /// The tick consumers per `(channel, symbol)`.
    ticks: std::sync::Mutex<HashMap<(Channel, String), broadcast::Sender<TickFrame>>>,
    /// The crypto books, cleared when the socket drops.
    books: std::sync::Mutex<HashMap<String, Book>>,
    /// The feed answering now: the first dial's, until a 409 steps it down.
    feed_now: std::sync::Mutex<Feed>,
    /// Why the session ended for good, once it has.
    ended: std::sync::Mutex<Option<String>>,
    /// The symbols the venue refused for its plan's limit, with the words.
    refused: std::sync::Mutex<HashMap<String, String>>,
    started: Mutex<bool>,
    /// The WS task, so the socket dies WITH its client instead of outliving it:
    /// the task holds an `Arc<Self>`, so nothing else can ever drop it. A key
    /// gets one stream connection, and a session left running by a replaced
    /// client made the next dial answer 406 (measured 2026-09-17).
    session: std::sync::OnceLock<tokio::task::AbortHandle>,
}

impl LiveCore {
    /// The equity tape: SIP, and beside it the overnight socket.
    pub(crate) fn new(login: Login, stream: String) -> Self {
        let (status_tx, _) = broadcast::channel(STATUS_CHANNEL_CAPACITY);
        let (keepalive_tx, _) = broadcast::channel(KEEPALIVE_CHANNEL_CAPACITY);
        let mut core = Self::on(login, stream, Feed::Sip, status_tx, keepalive_tx);
        let mut night = core.beside(Feed::Boats);
        night.symbols = core.symbols.clone();
        core.night = Some(Arc::new(night));
        core
    }

    /// A second socket on the same key for `feed`, on its own status rail: a
    /// crypto disconnect is not the equity tape's.
    pub(crate) fn beside(&self, feed: Feed) -> Self {
        Self::on(
            self.login.clone(),
            self.stream.clone(),
            feed,
            broadcast::channel(STATUS_CHANNEL_CAPACITY).0,
            self.keepalive_tx.clone(),
        )
    }

    fn on(
        login: Login,
        stream: String,
        feed: Feed,
        status_tx: broadcast::Sender<StreamStatus>,
        keepalive_tx: broadcast::Sender<()>,
    ) -> Self {
        let (control_tx, control_rx) = mpsc::unbounded_channel();
        Self {
            login,
            stream,
            feed,
            symbols: Arc::default(),
            night: None,
            control_tx,
            control_rx: Mutex::new(Some(control_rx)),
            status_tx,
            keepalive_tx,
            wants: std::sync::Mutex::default(),
            ticks: std::sync::Mutex::default(),
            books: std::sync::Mutex::default(),
            feed_now: std::sync::Mutex::new(feed),
            ended: std::sync::Mutex::default(),
            refused: std::sync::Mutex::default(),
            started: Mutex::new(false),
            session: std::sync::OnceLock::new(),
        }
    }

    /// `feed`'s URL on this core's streaming host.
    fn url(&self, feed: Feed) -> String {
        format!("{}{}", self.stream, feed.path())
    }

    /// Hold `handle` as the session this core's client closes when it goes.
    pub(crate) fn watch_session(&self, handle: tokio::task::AbortHandle) {
        let _ = self.session.set(handle);
    }

    /// End the WS session, if one was ever started. Called from
    /// `Drop for AlpacaClient`: the last owner of the client is the last owner
    /// of the socket.
    pub(crate) fn close(&self) {
        if let Some(session) = self.session.get() {
            session.abort();
        }
        if let Some(night) = &self.night {
            night.close();
        }
    }

    pub(crate) fn status_rx(&self) -> broadcast::Receiver<StreamStatus> {
        self.status_tx.subscribe()
    }

    pub(crate) fn keepalive_rx(&self) -> broadcast::Receiver<()> {
        self.keepalive_tx.subscribe()
    }

    pub(crate) async fn subscribe(
        self: &Arc<Self>,
        symbol: String,
    ) -> Result<broadcast::Receiver<BarEvent>, BrokerageError> {
        let rx = self
            .hold_bars(symbol)
            .await
            .map_err(BrokerageError::Provider)?;
        self.clone().ensure_started().await;
        if let Some(night) = &self.night {
            night.clone().ensure_started().await;
        }
        Ok(rx)
    }

    /// A bar consumer of `symbol`, without starting the socket.
    ///
    /// # Errors
    /// The venue's refusal of `symbol`, checked under the `symbols` lock that
    /// [`Self::refuse`] holds.
    async fn hold_bars(&self, symbol: String) -> Result<broadcast::Receiver<BarEvent>, String> {
        if let Some(why) = self.ended_why() {
            return Err(why);
        }
        {
            let mut symbols = self.symbols.lock().await;
            // A dropped receiver says nothing: only a sweep here frees the
            // socket slot the venue's symbol cap counts, and a freed slot
            // clears the refusals checked next.
            let idle: Vec<String> = (symbols.iter())
                .filter(|(held, entry)| **held != symbol && entry.bars_tx.receiver_count() == 0)
                .map(|(held, _)| held.clone())
                .collect();
            for held in idle {
                self.drop_bars(&mut symbols, &held);
            }
            if let Some(why) = self.refusal(&symbol) {
                return Err(why);
            }
            Ok(match symbols.get(&symbol) {
                Some(entry) => entry.bars_tx.subscribe(),
                None => {
                    let (bars_tx, rx) = broadcast::channel(BROADCAST_CAPACITY);
                    symbols.insert(symbol.clone(), PerSymbol::new(&symbol, bars_tx));
                    for channel in self.feed.bar_channels() {
                        self.want(*channel, &symbol);
                    }
                    if let Some(night) = &self.night {
                        night.want(Channel::Trades, &symbol);
                    }
                    rx
                }
            })
        }
    }

    pub(crate) async fn unsubscribe(&self, symbol: &str) {
        let mut symbols = self.symbols.lock().await;
        self.drop_bars(&mut symbols, symbol);
    }

    /// Forget `symbol`'s bars and let go of its socket channels.
    fn drop_bars(&self, symbols: &mut HashMap<String, PerSymbol>, symbol: &str) {
        if symbols.remove(symbol).is_some() {
            for channel in self.feed.bar_channels() {
                self.release(*channel, symbol);
            }
            if let Some(night) = &self.night {
                night.release(Channel::Trades, symbol);
            }
        }
    }

    /// The symbols this socket and its overnight one hold now, any channel.
    pub(crate) fn carried(&self) -> BTreeSet<String> {
        let mut held: BTreeSet<String> = (self.wants.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .map(|(_, symbol)| symbol.clone())
            .collect();
        if let Some(night) = &self.night {
            held.extend(night.carried());
        }
        held
    }

    /// Whether a 409 stepped the equity tape down to delayed SIP: a Basic key.
    pub(crate) fn basic(&self) -> bool {
        *self
            .feed_now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            == Feed::DelayedSip
    }

    /// Hold `(channel, symbol)`; the first holder subscribes the socket.
    fn want(&self, channel: Channel, symbol: &str) {
        let mut wants = self
            .wants
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let held = wants.entry((channel, symbol.to_string())).or_insert(0);
        *held += 1;
        if *held == 1 {
            let _ = self
                .control_tx
                .send(ControlMsg::Subscribe(channel, symbol.to_string()));
        }
    }

    /// Let go of `(channel, symbol)`; the last holder unsubscribes the socket.
    fn release(&self, channel: Channel, symbol: &str) {
        let mut wants = self
            .wants
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (channel, symbol.to_string());
        let Some(held) = wants.get_mut(&key) else {
            return;
        };
        *held -= 1;
        if *held == 0 {
            wants.remove(&key);
            // A place is freed at the venue: the refused may ask again.
            self.refused
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clear();
            let _ = self
                .control_tx
                .send(ControlMsg::Unsubscribe(channel, symbol.to_string()));
        }
    }

    /// A tick consumer of `(channel, symbol)`, without starting the socket.
    fn hold_ticks(self: &Arc<Self>, channel: Channel, symbol: &str) -> Result<Ticks, String> {
        if let Some(why) = self.ended_why() {
            return Err(why);
        }
        let key = (channel, symbol.to_string());
        // Held through `want`: `refuse` takes the same locks in the same order,
        // so a refusal never lands between the sender and its hold.
        let mut ticks = self
            .ticks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(why) = self.refusal(symbol) {
            let (tx, rx) = broadcast::channel(1);
            let _ = tx.send(TickFrame::Refused(why));
            return Ok(Ticks {
                rx,
                core: self.clone(),
                key,
                held: false,
            });
        }
        let rx = ticks
            .entry(key.clone())
            .or_insert_with(|| broadcast::channel(BROADCAST_CAPACITY).0)
            .subscribe();
        self.want(channel, symbol);
        drop(ticks);
        Ok(Ticks {
            rx,
            core: self.clone(),
            key,
            held: true,
        })
    }

    /// A tick consumer of `(channel, symbol)`, the socket started if it was not.
    pub(crate) async fn subscribe_ticks(
        self: &Arc<Self>,
        channel: Channel,
        symbol: &str,
    ) -> Result<Ticks, BrokerageError> {
        let ticks = self
            .hold_ticks(channel, symbol)
            .map_err(BrokerageError::Provider)?;
        self.clone().ensure_started().await;
        Ok(ticks)
    }

    /// Why the venue refused `symbol`, once it has: the limit in words.
    pub(crate) fn refusal(&self, symbol: &str) -> Option<String> {
        self.refused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(symbol)
            .cloned()
    }

    /// The venue refused `symbols` past its plan's limit: their tick consumers
    /// hear why, their bar channels close (the relay reads [`Self::refusal`]),
    /// and their holds go. All under the `symbols` lock, so a hold in flight
    /// is wholly before or wholly after; with a control message still queued
    /// nothing is refused and `false` answers, because that hold's subscribe
    /// is not yet asked of the venue.
    async fn refuse(
        &self,
        symbols: &[String],
        control_rx: &mpsc::UnboundedReceiver<ControlMsg>,
    ) -> bool {
        let mut bars = self.symbols.lock().await;
        let mut ticks = self
            .ticks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut wants = self
            .wants
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !control_rx.is_empty() {
            return false;
        }
        let mut refused = self
            .refused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for symbol in symbols {
            let why = format!("Alpaca refused {symbol}: 405 symbol limit exceeded on this plan");
            warn!("Alpaca live: {why}");
            refused.insert(symbol.clone(), why.clone());
            wants.retain(|(_, s), _| s != symbol);
            ticks.retain(|(_, s), tx| {
                if s != symbol {
                    return true;
                }
                let _ = tx.send(TickFrame::Refused(why.clone()));
                false
            });
            bars.remove(symbol);
        }
        true
    }

    /// Hand a tick envelope to its consumers, `feed` added.
    fn forward(&self, channel: Channel, mut env: serde_json::Value) {
        let Some(symbol) = env["S"].as_str().map(str::to_string) else {
            return;
        };
        let ticks = self
            .ticks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(tx) = ticks.get(&(channel, symbol)) else {
            return;
        };
        let feed = *self
            .feed_now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        env["feed"] = feed.word().into();
        let _ = tx.send(TickFrame::Envelope(env));
    }

    /// The session is over for good: every tick consumer hears why, and a
    /// later subscribe is refused with the same words.
    fn end(&self, why: String) {
        for tx in self
            .ticks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
        {
            let _ = tx.send(TickFrame::Ended(why.clone()));
        }
        *self
            .ended
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(why);
    }

    fn ended_why(&self) -> Option<String> {
        self.ended
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    async fn ensure_started(self: Arc<Self>) {
        let mut started = self.started.lock().await;
        if *started {
            return;
        }
        *started = true;
        let rx = self
            .control_rx
            .lock()
            .await
            .take()
            .expect("control_rx taken exactly once at ensure_started");
        let core = self.clone();
        let session = tokio::spawn(async move { ws_main_loop(core, rx, READ_DEADLINE).await });
        self.watch_session(session.abort_handle());
    }
}

async fn ws_main_loop(
    core: Arc<LiveCore>,
    mut control_rx: mpsc::UnboundedReceiver<ControlMsg>,
    deadline: Duration,
) {
    let mut tracked: std::collections::BTreeSet<(Channel, String)> =
        std::collections::BTreeSet::new();
    while let Ok(msg) = control_rx.try_recv() {
        apply_control(&mut tracked, msg);
    }
    let mut attempt: u32 = 0;
    let mut feed = core.feed;
    loop {
        if feed.nightly() && !night_falls(&mut control_rx, &mut tracked).await {
            return;
        }
        let up_since = tokio::time::Instant::now();
        match run_session(&core, &mut control_rx, &mut tracked, feed, deadline).await {
            Ok(()) => {
                info!("Alpaca live: WS session ended normally");
                let _ = core.status_tx.send(StreamStatus::Disconnected);
                core.end("the Alpaca stream closed".into());
                return;
            }
            Err(SessionError::Fatal(e)) => {
                error!("Alpaca live: fatal WS error (not retrying): {e}");
                let _ = core.status_tx.send(StreamStatus::Disconnected);
                core.end(e);
                return;
            }
            // Not a failure: the key does not reach this feed, and the other
            // one is the whole of the answer. It costs no reconnect attempt.
            Err(SessionError::Insufficient(e)) => {
                let Some(next) = feed.downgrade() else {
                    error!("Alpaca live: this key reaches no data feed ({e})");
                    let _ = core.status_tx.send(StreamStatus::Disconnected);
                    core.end(e);
                    return;
                };
                warn!(
                    "Alpaca live: {} refused this key ({e}); asking {}",
                    core.url(feed),
                    core.url(next)
                );
                feed = next;
                *core
                    .feed_now
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = next;
                reset_aggregators(&core).await;
            }
            // The night is over: the socket closes until the next one. The
            // minute it formed last is sealed by the day tape's first print.
            Err(SessionError::Dawn) => {
                info!(
                    "Alpaca live: {} closes until the next night",
                    core.url(feed)
                );
            }
            Err(SessionError::Transient(e)) => {
                warn!("Alpaca live: WS session error: {e}");
                // Reset aggregators across disconnect — the SIP trade stream
                // has no replay, so any in-flight minute's partial state
                // would emit a corrupt bar (missing trades from
                // disconnect-window). Runtime gap-fetches the missing
                // minutes via REST `get_bars`.
                reset_aggregators(&core).await;
                attempt = next_attempt(attempt, up_since.elapsed());
                let _ = core.status_tx.send(StreamStatus::Reconnecting);
                let delay = backoff(attempt);
                debug!("Alpaca live: reconnect attempt {attempt} after {delay:?}");
                sleep(delay).await;
            }
        }
    }
}

/// Wait, applying control messages, until the overnight socket dials
/// ([`dials_at_night`]); `false` once its core is gone.
async fn night_falls(
    control_rx: &mut mpsc::UnboundedReceiver<ControlMsg>,
    tracked: &mut BTreeSet<(Channel, String)>,
) -> bool {
    loop {
        if dials_at_night(!tracked.is_empty(), taji_plugin::clock::now()) {
            return true;
        }
        tokio::select! {
            msg = control_rx.recv() => match msg {
                Some(msg) => apply_control(tracked, msg),
                None => return false,
            },
            () = sleep(NIGHT_CHECK) => {}
        }
    }
}

/// Across a disconnect: every in-flight minute, forming ones too, and every
/// crypto book is discarded, a book until its next snapshot; what the
/// throttle held of a forming minute goes out first.
async fn reset_aggregators(core: &Arc<LiveCore>) {
    let mut symbols = core.symbols.lock().await;
    for per in symbols.values_mut() {
        per.aggregator = AlpacaBarAggregator::new();
        let held = per.forming.restart();
        per.send(held);
    }
    core.books
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}

/// Session-level error class. `Fatal` short-circuits the reconnect loop;
/// `Transient` triggers backoff-and-retry; `Insufficient` retries on the feed
/// below this one. Auth failures are `Fatal` (config is wrong — no amount of
/// retrying fixes it), but a 409 is not: it names the feed, not the key.
#[derive(Debug)]
enum SessionError {
    Fatal(String),
    Transient(String),
    Insufficient(String),
    /// The overnight socket's night ended ([`dials_at_night`]).
    Dawn,
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fatal(s) | Self::Transient(s) | Self::Insufficient(s) => f.write_str(s),
            Self::Dawn => f.write_str("the overnight session ended"),
        }
    }
}

/// The error envelope carrying `code` in a decoded frame, if one is there. Its
/// own function because a 409 is read at three points — each handshake stage,
/// and mid-session where the subscribe is what the venue refuses — and a 406 at
/// the handshake.
fn error_with_code(envs: &[serde_json::Value], code: i64) -> Option<String> {
    envs.iter()
        .find(|env| {
            env.get("T").and_then(|v| v.as_str()) == Some("error")
                && env.get("code").and_then(serde_json::Value::as_i64) == Some(code)
        })
        .map(ToString::to_string)
}

/// The 409 envelope: the key does not hold this feed's subscription.
fn insufficient(envs: &[serde_json::Value]) -> Option<String> {
    error_with_code(envs, INSUFFICIENT_SUBSCRIPTION)
}

/// What the venue has answered of the control frames this session sent.
#[derive(Default)]
struct Replies {
    /// Frames sent and not yet answered by an echo or an error.
    outstanding: usize,
    /// The symbols the latest `subscription` echo says the venue holds.
    held: BTreeSet<String>,
    /// A 405 came, so a tracked symbol may be missing from `held`.
    limit_hit: bool,
}

impl Replies {
    /// The symbols of every channel an echo lists.
    fn echoed(env: &serde_json::Value) -> BTreeSet<String> {
        env.as_object()
            .into_iter()
            .flatten()
            .filter_map(|(_, v)| v.as_array())
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect()
    }
}

/// Read the venue's reply to the frames sent. Each `subscription` echo, and
/// each `error`, answers one frame; the echo is the truth of what the venue
/// holds. After a 405, once nothing is outstanding, a tracked symbol the echo
/// lacks was refused.
async fn answer(
    core: &LiveCore,
    replies: &mut Replies,
    tracked: &mut BTreeSet<(Channel, String)>,
    control_rx: &mpsc::UnboundedReceiver<ControlMsg>,
    envs: &[serde_json::Value],
) {
    for env in envs {
        match env.get("T").and_then(|v| v.as_str()) {
            Some("subscription") => {
                replies.outstanding = replies.outstanding.saturating_sub(1);
                replies.held = Replies::echoed(env);
            }
            Some("error") => {
                let code = env.get("code").and_then(serde_json::Value::as_i64);
                // Only an error that answers a request is a reply; a 407 or a
                // 500 may come unasked and owes no frame.
                if matches!(code, Some(400 | SYMBOL_LIMIT | 410)) {
                    replies.outstanding = replies.outstanding.saturating_sub(1);
                }
                replies.limit_hit |= code == Some(SYMBOL_LIMIT);
            }
            _ => {}
        }
    }
    if !replies.limit_hit || replies.outstanding > 0 {
        return;
    }
    let missing: Vec<String> = tracked
        .iter()
        .map(|(_, s)| s.clone())
        .filter(|s| !replies.held.contains(s))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if missing.is_empty() || core.refuse(&missing, control_rx).await {
        replies.limit_hit = false;
        tracked.retain(|(_, s)| !missing.contains(s));
    }
}

/// The frames a fresh session opens with: one subscribe per tracked symbol, so
/// the venue rejects past its limit only the frames over it.
fn redial_frames(tracked: &BTreeSet<(Channel, String)>) -> Result<Vec<Vec<u8>>, SessionError> {
    let mut by_symbol: BTreeMap<&str, Vec<&(Channel, String)>> = BTreeMap::new();
    for want in tracked {
        by_symbol.entry(want.1.as_str()).or_default().push(want);
    }
    by_symbol
        .into_values()
        .map(|wants| control_frame("subscribe", wants))
        .collect()
}

/// A control message applied to `tracked`, as the frame that asks it.
fn dynamic_frame(
    tracked: &mut BTreeSet<(Channel, String)>,
    msg: ControlMsg,
) -> Result<Vec<u8>, SessionError> {
    let (act, want) = match &msg {
        ControlMsg::Subscribe(c, s) => ("subscribe", (*c, s.clone())),
        ControlMsg::Unsubscribe(c, s) => ("unsubscribe", (*c, s.clone())),
    };
    apply_control(tracked, msg);
    control_frame(act, [&want])
}

fn apply_control(tracked: &mut std::collections::BTreeSet<(Channel, String)>, msg: ControlMsg) {
    match msg {
        ControlMsg::Subscribe(channel, s) => {
            tracked.insert((channel, s));
        }
        ControlMsg::Unsubscribe(channel, s) => {
            tracked.remove(&(channel, s));
        }
    }
}

/// The reconnect count after a drop: a session that stayed up starts over.
fn next_attempt(attempt: u32, uptime: Duration) -> u32 {
    if uptime >= STABLE_SESSION {
        1
    } else {
        attempt.saturating_add(1)
    }
}

fn backoff(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(10);
    let exp_ms = (BASE_BACKOFF.as_millis() as u64).saturating_mul(1u64 << shift);
    Duration::from_millis(exp_ms.min(MAX_BACKOFF.as_millis() as u64))
}

async fn run_session(
    core: &Arc<LiveCore>,
    control_rx: &mut mpsc::UnboundedReceiver<ControlMsg>,
    tracked: &mut std::collections::BTreeSet<(Channel, String)>,
    feed: Feed,
    deadline: Duration,
) -> Result<(), SessionError> {
    let url = core.url(feed);
    info!("Alpaca live: connecting to {url} (Content-Type: {MSGPACK_CONTENT_TYPE})");
    // Request msgpack via the HTTP upgrade `Content-Type` header per
    // Alpaca's streaming docs (matches alpaca-py extra_headers, alpaca-go's
    // header convention). Once negotiated, BOTH directions use
    // msgpack-binary frames — text-JSON auth under msgpack negotiation
    // produces server error `{"T":"error","code":400,"msg":"invalid syntax"}`
    // (verified 2026-05-13).
    let mut request = url
        .into_client_request()
        .map_err(|e| SessionError::Transient(format!("build request: {e}")))?;
    request.headers_mut().insert(
        "Content-Type",
        HeaderValue::from_static(MSGPACK_CONTENT_TYPE),
    );
    let mut socket = core
        .login
        .dial(request, None)
        .await
        .map_err(|e| SessionError::Transient(format!("connect: {e}")))?;

    expect_success_frame(socket.ws(), HandshakeStage::Connect).await?;

    // Auth: msgpack-encoded binary frame. `to_vec_named` produces a
    // msgpack map (struct field names as keys) — `to_vec` would produce
    // an array, which Alpaca's server can't parse.
    let auth = rmp_serde::to_vec_named(&AuthMsg {
        action: "auth",
        key: core.login.secret(KEY),
        secret: core.login.secret(SECRET),
    })
    .map_err(|e| SessionError::Transient(format!("auth msgpack: {e}")))?;
    socket
        .authenticate(Frame::Msgpack(auth))
        .await
        .map_err(|e| SessionError::Transient(format!("auth send: {e}")))?;
    let (mut ws_tx, mut ws_rx) = socket.into_ws().split();

    expect_success_frame(&mut ws_rx, HandshakeStage::Auth).await?;

    // A new session is a new plan's chance (an upgrade, a freed key).
    core.refused
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    let mut replies = Replies::default();
    for sub in redial_frames(tracked)? {
        ws_tx
            .send(Message::Binary(sub.into()))
            .await
            .map_err(|e| SessionError::Transient(format!("subscribe send: {e}")))?;
        replies.outstanding += 1;
    }

    let _ = core.status_tx.send(StreamStatus::Connected);

    let mut forming = tokio::time::interval(FORMING_EVERY);
    forming.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut night = tokio::time::interval(NIGHT_CHECK);
    let beat = deadline / 3;
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + beat, beat);
    let mut heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            _ = forming.tick() => release_forming(core).await,
            _ = ping.tick() => {
                ws_tx.send(Message::Ping(Vec::new().into())).await
                    .map_err(|e| SessionError::Transient(format!("ping: {e}")))?;
            }
            _ = night.tick(), if feed.nightly() => {
                if !dials_at_night(!tracked.is_empty(), taji_plugin::clock::now()) {
                    return Err(SessionError::Dawn);
                }
            }
            ctrl = control_rx.recv() => {
                match ctrl {
                    None => return Ok(()),
                    Some(msg) => {
                        let payload = dynamic_frame(tracked, msg)?;
                        ws_tx.send(Message::Binary(payload.into())).await
                            .map_err(|e| SessionError::Transient(format!("dyn ctrl send: {e}")))?;
                        replies.outstanding += 1;
                    }
                }
            }
            frame = tokio::time::timeout_at(heard + deadline, ws_rx.next()) => {
                let frame = frame
                    .map_err(|_| SessionError::Transient(format!("no frame in {deadline:?}")))?;
                heard = tokio::time::Instant::now();
                let Some(frame) = frame else {
                    return Err(SessionError::Transient("ws stream ended".to_string()));
                };
                let frame = frame.map_err(|e| SessionError::Transient(format!("ws recv: {e}")))?;
                match frame {
                    // Binary frames: msgpack envelopes (the standard path
                    // under Content-Type: application/msgpack).
                    Message::Binary(b) => {
                        match decode_envelopes_msgpack(&b) {
                            Ok(envs) => {
                                if let Some(env) = insufficient(&envs) {
                                    return Err(SessionError::Insufficient(env));
                                }
                                answer(core, &mut replies, tracked, control_rx, &envs).await;
                                if let Err(e) = handle_envelopes(core, envs).await {
                                    warn!("Alpaca live: binary frame error: {e}");
                                }
                            }
                            Err(e) => warn!("Alpaca live: msgpack decode error ({} bytes): {e}", b.len()),
                        }
                    }
                    // Text frames: rare fall-through (some out-of-band
                    // administrative messages, or if the server ever
                    // ignores our Content-Type).
                    Message::Text(t) => {
                        match decode_envelopes_text(&t) {
                            Ok(envs) => {
                                if let Some(env) = insufficient(&envs) {
                                    return Err(SessionError::Insufficient(env));
                                }
                                answer(core, &mut replies, tracked, control_rx, &envs).await;
                                if let Err(e) = handle_envelopes(core, envs).await {
                                    warn!("Alpaca live: text frame error: {e}");
                                }
                            }
                            Err(e) => warn!("Alpaca live: text decode error: {e} — body: {t}"),
                        }
                    }
                    Message::Ping(p) => {
                        let _ = core.keepalive_tx.send(());
                        ws_tx.send(Message::Pong(p)).await
                            .map_err(|e| SessionError::Transient(format!("pong: {e}")))?;
                    }
                    Message::Pong(_) | Message::Frame(_) => {}
                    Message::Close(c) => {
                        return Err(SessionError::Transient(format!("close: {c:?}")));
                    }
                }
            }
        }
    }
}

/// Every forming minute the throttle or a pair's wait on its bar held.
async fn release_forming(core: &LiveCore) {
    let now = tokio::time::Instant::now();
    for per in core.symbols.lock().await.values_mut() {
        let out = per.forming.tick(now);
        per.send(out);
    }
}

#[derive(Debug, Clone, Copy)]
enum HandshakeStage {
    Connect,
    Auth,
}

impl HandshakeStage {
    fn as_str(self) -> &'static str {
        match self {
            Self::Connect => "connect",
            Self::Auth => "auth",
        }
    }
}

async fn expect_success_frame<S>(ws_rx: &mut S, stage: HandshakeStage) -> Result<(), SessionError>
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let label = stage.as_str();
    let frame = ws_rx
        .next()
        .await
        .ok_or_else(|| SessionError::Transient(format!("{label}: ws closed before frame")))?;
    let frame = frame.map_err(|e| SessionError::Transient(format!("{label}: ws err: {e}")))?;
    // Accept either text (JSON) or binary (msgpack) — Alpaca's
    // documentation is silent on which format handshake acks arrive in,
    // and observed behavior is the server returns msgpack-binary when
    // Content-Type: msgpack was negotiated, but text-JSON in some
    // failure paths. Accept both so the auth-error message is readable
    // regardless.
    let envs: Vec<serde_json::Value> = match frame {
        Message::Text(t) => decode_envelopes_text(&t).map_err(|e| {
            SessionError::Transient(format!("{label}: parse text env: {e} — body: {t}"))
        })?,
        Message::Binary(b) => decode_envelopes_msgpack(&b).map_err(|e| {
            SessionError::Transient(format!(
                "{label}: parse msgpack env ({} bytes): {e}",
                b.len()
            ))
        })?,
        other => {
            return Err(SessionError::Transient(format!(
                "{label}: expected text/binary frame, got: {other:?}"
            )));
        }
    };
    // Before the fatal/transient split: a 409 is neither, and a basic key's
    // SIP refusal arrives here.
    if let Some(env) = insufficient(&envs) {
        return Err(SessionError::Insufficient(format!("{label}: {env}")));
    }
    // A 406 is the venue still holding the last socket, not a bad key: retry it
    // on the existing budget instead of ending the provider.
    if let Some(env) = error_with_code(&envs, CONNECTION_LIMIT) {
        return Err(SessionError::Transient(format!("{label}: {env}")));
    }
    for env in &envs {
        let kind = env.get("T").and_then(|v| v.as_str()).unwrap_or("");
        if kind == "error" {
            // Auth-stage errors are fatal — config is wrong (bad key/secret,
            // expired subscription, IP-block); no amount of retrying fixes
            // it. Connect-stage errors are usually transient (network).
            let msg = format!("{label}: error frame: {env}");
            return Err(match stage {
                HandshakeStage::Auth => SessionError::Fatal(msg),
                HandshakeStage::Connect => SessionError::Transient(msg),
            });
        }
    }
    Ok(())
}

/// Decode a text frame's JSON-array body. Used for any out-of-band text
/// frames the server may send even under msgpack negotiation.
fn decode_envelopes_text(t: &str) -> Result<Vec<serde_json::Value>, String> {
    serde_json::from_str(t).map_err(|e| format!("json: {e}"))
}

/// Decode a binary frame's msgpack body. Primary path under
/// `Content-Type: application/msgpack`.
///
/// Goes via `rmpv::Value` rather than direct `rmp_serde::from_slice
/// ::<serde_json::Value>` because Alpaca's wire format uses the msgpack
/// standard Timestamp Ext type (tag = -1) for `t` fields on trade and
/// bar envelopes. `serde_json::Value`'s Visitor doesn't implement
/// `visit_newtype_struct` (the way rmp-serde surfaces Ext), so a direct
/// decode chokes with `invalid type: newtype struct, expected any valid
/// JSON value`. The two-pass rmpv-then-walk approach handles Ext
/// natively, converting Timestamps to RFC3339 strings that the
/// downstream typed structs (WsTrade, WsBar) parse via chrono's
/// existing `parse_from_rfc3339`.
fn decode_envelopes_msgpack(b: &[u8]) -> Result<Vec<serde_json::Value>, String> {
    let mut cursor = std::io::Cursor::new(b);
    let value = rmpv::decode::read_value(&mut cursor).map_err(|e| format!("msgpack read: {e}"))?;
    let json = rmpv_to_json_value(&value)?;
    match json {
        serde_json::Value::Array(arr) => Ok(arr),
        other => Err(format!(
            "expected top-level msgpack array of envelopes, got: {other:?}"
        )),
    }
}

/// Walk an `rmpv::Value` and convert to `serde_json::Value`. The only
/// non-trivial leaf is the msgpack Ext type — tag = -1 (standard
/// Timestamp) becomes an RFC3339 string; any other Ext tag passes
/// through as a tagged stub string so downstream decode fails loudly
/// rather than silently dropping data.
fn rmpv_to_json_value(v: &rmpv::Value) -> Result<serde_json::Value, String> {
    use rmpv::Value;
    use serde_json::Number;
    Ok(match v {
        Value::Nil => serde_json::Value::Null,
        Value::Boolean(b) => serde_json::Value::Bool(*b),
        Value::Integer(i) => {
            if let Some(n) = i.as_i64() {
                serde_json::Value::Number(n.into())
            } else if let Some(n) = i.as_u64() {
                serde_json::Value::Number(n.into())
            } else {
                serde_json::Value::Null
            }
        }
        Value::F32(f) => Number::from_f64(*f as f64)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        Value::F64(f) => Number::from_f64(*f)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        Value::String(s) => serde_json::Value::String(s.as_str().unwrap_or("").to_string()),
        Value::Binary(b) => {
            // Alpaca doesn't use raw Binary for any field we consume; if
            // this ever fires it's a wire-shape change we want to notice.
            serde_json::Value::String(format!("<msgpack-binary:{} bytes>", b.len()))
        }
        Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                out.push(rmpv_to_json_value(item)?);
            }
            serde_json::Value::Array(out)
        }
        Value::Map(pairs) => {
            let mut out = serde_json::Map::new();
            for (k, v) in pairs {
                let key = match k {
                    Value::String(s) => s.as_str().unwrap_or("").to_string(),
                    Value::Integer(i) => i.to_string(),
                    other => format!("{other:?}"),
                };
                out.insert(key, rmpv_to_json_value(v)?);
            }
            serde_json::Value::Object(out)
        }
        Value::Ext(tag, bytes) => {
            if *tag == -1 {
                // msgpack standard Timestamp ext type
                let rfc3339 = decode_ext_timestamp(bytes)?;
                serde_json::Value::String(rfc3339)
            } else {
                serde_json::Value::String(format!("<msgpack-ext:tag={tag}:{} bytes>", bytes.len()))
            }
        }
    })
}

/// Decode the msgpack standard Timestamp ext type (tag = -1) into an
/// RFC3339-formatted UTC string. Three encodings per the msgpack spec:
///   - 4 bytes : u32 seconds (1970..2106), nanos = 0
///   - 8 bytes : 30-bit nanos + 34-bit seconds, packed big-endian
///   - 12 bytes: u32 nanos + i64 seconds (covers full range)
fn decode_ext_timestamp(bytes: &[u8]) -> Result<String, String> {
    use chrono::TimeZone;
    let (secs, nanos): (i64, u32) = match bytes.len() {
        4 => {
            let secs = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as i64;
            (secs, 0)
        }
        8 => {
            let data = u64::from_be_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]);
            let nanos = (data >> 34) as u32;
            let secs = (data & 0x0003_FFFF_FFFFu64) as i64;
            (secs, nanos)
        }
        12 => {
            let nanos = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            let secs = i64::from_be_bytes([
                bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9], bytes[10], bytes[11],
            ]);
            (secs, nanos)
        }
        n => {
            return Err(format!(
                "msgpack timestamp ext payload must be 4/8/12 bytes, got {n}"
            ));
        }
    };
    let dt = chrono::Utc
        .timestamp_opt(secs, nanos)
        .single()
        .ok_or_else(|| format!("timestamp out of range: secs={secs}, nanos={nanos}"))?;
    // Match Alpaca's RFC3339 representation in their JSON wire shape
    // (`Use=Z` for UTC, nanosecond precision).
    Ok(dt.to_rfc3339_opts(chrono::SecondsFormat::Nanos, true))
}

async fn handle_envelopes(
    core: &Arc<LiveCore>,
    envs: Vec<serde_json::Value>,
) -> Result<(), String> {
    for env in envs {
        let kind = env
            .get("T")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(channel) = Channel::of_kind(&kind) {
            if channel == Channel::Orderbooks {
                let book = fold_book(
                    &mut core
                        .books
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner),
                    &env,
                );
                if let Some(book) = book {
                    core.forward(channel, book);
                }
                continue;
            }
            core.forward(channel, env.clone());
        }
        match kind.as_str() {
            "t" if matches!(core.feed, Feed::Sip | Feed::DelayedSip | Feed::Boats) => {
                let trade: WsTrade =
                    serde_json::from_value(env).map_err(|e| format!("parse trade: {e}"))?;
                let Some(parsed) = trade.to_trade() else {
                    debug!("Alpaca live: bad trade ts: {}", trade.t);
                    continue;
                };
                let mut symbols = core.symbols.lock().await;
                let Some(per) = symbols.get_mut(&trade.symbol) else {
                    continue;
                };
                let now = tokio::time::Instant::now();
                let mut out = Vec::new();
                if let Some(bar) = per.aggregator.ingest(&parsed) {
                    out.extend(per.forming.seal(bar, now));
                }
                if let Some(bar) = per.aggregator.forming() {
                    out.extend(per.forming.mirror(bar, now));
                }
                per.send(out);
            }
            "t" if core.feed == Feed::Crypto => {
                let trade: WsCoinTrade =
                    serde_json::from_value(env).map_err(|e| format!("parse trade: {e}"))?;
                let Ok(at) = DateTime::parse_from_rfc3339(&trade.t) else {
                    debug!("Alpaca live: bad trade ts: {}", trade.t);
                    continue;
                };
                let mut symbols = core.symbols.lock().await;
                let Some(per) = symbols.get_mut(&trade.symbol) else {
                    continue;
                };
                let out = per.forming.trade(
                    at.timestamp(),
                    trade.p,
                    trade.s,
                    tokio::time::Instant::now(),
                );
                per.send(out);
            }
            "q" if core.feed == Feed::Crypto => {
                let quote: WsCoinQuote =
                    serde_json::from_value(env).map_err(|e| format!("parse quote: {e}"))?;
                let (Some(bp), Some(ap)) = (quote.bp, quote.ap) else {
                    continue;
                };
                let Ok(at) = DateTime::parse_from_rfc3339(&quote.t) else {
                    debug!("Alpaca live: bad quote ts: {}", quote.t);
                    continue;
                };
                let mut symbols = core.symbols.lock().await;
                let Some(per) = symbols.get_mut(&quote.symbol) else {
                    continue;
                };
                let out = per
                    .forming
                    .quote(at.timestamp(), bp, ap, tokio::time::Instant::now());
                per.send(out);
            }
            // Retroactive minute-bar correction (`T:"u"`). Alpaca emits
            // these ~30s after a late trade is applied to a prior minute.
            // Forwarded as `BarEvent::Updated`; consumers must not
            // re-evaluate strategy state. See `bar_event.rs` for the
            // variant contract.
            "u" | "b" => {
                let bar: WsBar =
                    serde_json::from_value(env).map_err(|e| format!("parse bar {kind}: {e}"))?;
                let snap = match bar.to_snapshot() {
                    Ok(snap) => snap,
                    Err(e) => {
                        warn!("Alpaca live: {} bar dropped: {e}", bar.symbol);
                        continue;
                    }
                };
                let mut symbols = core.symbols.lock().await;
                let Some(per) = symbols.get_mut(&bar.symbol) else {
                    continue;
                };
                if kind == "b" {
                    let out = per.forming.seal(snap.bar, tokio::time::Instant::now());
                    per.send(out);
                } else {
                    per.send([BarEvent::Updated(snap)]);
                }
            }
            // A correction or cancel reaches the tick consumers above; the bar
            // aggregator reads the `u` on the print itself, which matched REST
            // bars exactly (the cross-reference check).
            "t" | "q" | "s" | "l" | "c" | "x" => {}
            "error" => warn!("Alpaca live: error frame: {env}"),
            "subscription" | "success" => debug!("Alpaca live: control frame: {env}"),
            _ => debug!("Alpaca live: unknown kind {kind}: {env}"),
        }
    }
    Ok(())
}

impl LiveStream for AlpacaClient {
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        _from_time: Option<i64>,
    ) -> Pin<
        Box<dyn Future<Output = Result<broadcast::Receiver<BarEvent>, BrokerageError>> + Send + '_>,
    > {
        let item = item.clone();
        Box::pin(async move {
            if timeframe != Timeframe::OneMinute {
                return Err(BrokerageError::Provider(format!(
                    "Alpaca LiveStream only supports OneMinute (got {timeframe:?})"
                )));
            }
            let symbol = crate::spell(&item)
                .ok_or_else(|| BrokerageError::Unsupported(format!("alpaca streams no {item}")))?;
            self.live_core_for(&item).subscribe(symbol).await
        })
    }

    fn unsubscribe(
        &self,
        item: &Subject,
        _timeframe: Timeframe,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move {
            if let Some(symbol) = crate::spell(&item) {
                self.live_core_for(&item).unsubscribe(&symbol).await;
            }
            Ok(())
        })
    }

    fn stream_status_rx(&self, item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        Some(self.live_core_for(item).status_rx())
    }

    fn ended(&self, item: &Subject) -> Option<String> {
        self.live_core_for(item).refusal(&crate::spell(item)?)
    }

    fn keepalive_rx(&self) -> Option<broadcast::Receiver<()>> {
        Some(self.live_core().keepalive_rx())
    }

    /// A pair's vendor bar closes every minute; a stock's aggregator closes
    /// every minute it formed, before the next one's first frame. Across a
    /// redial the partial it held is dropped, never promoted.
    fn closes_every_bar(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use super::*;

    #[test]
    fn ws_trade_parses_minimal() {
        let json = r#"{"T":"t","S":"QQQ","t":"2026-05-12T13:30:00.123Z","x":"D","p":480.5,"s":100,"c":["@"],"z":"C"}"#;
        let env: serde_json::Value = serde_json::from_str(json).unwrap();
        let trade: WsTrade = serde_json::from_value(env).unwrap();
        let t = trade.to_trade().unwrap();
        assert_eq!(t.exchange, 'D');
        assert_eq!(t.price, Decimal::new(4805, 1));
        assert_eq!(t.size, 100);
        assert_eq!(t.conditions, vec!["@".to_string()]);
        assert_eq!(t.tape, 'C');
        assert!(t.update_status.is_none());
    }

    #[test]
    fn ws_trade_carries_update_flag() {
        let json = r#"{"T":"t","S":"QQQ","t":"2026-05-12T13:30:00.123Z","x":"D","p":480.5,"s":100,"c":["@","7","V"],"z":"C","u":"canceled"}"#;
        let env: serde_json::Value = serde_json::from_str(json).unwrap();
        let trade: WsTrade = serde_json::from_value(env).unwrap();
        let t = trade.to_trade().unwrap();
        assert_eq!(t.update_status.as_deref(), Some("canceled"));
    }

    #[test]
    fn ws_updated_bar_parses_and_materializes_snapshot() {
        let json = r#"{"T":"u","S":"QQQ","t":"2026-05-12T13:49:00Z","o":480.5,"h":481.2,"l":480.1,"c":480.9,"v":12345,"vw":480.6,"n":42}"#;
        let env: serde_json::Value = serde_json::from_str(json).unwrap();
        let ub: WsBar = serde_json::from_value(env).unwrap();
        let snap = ub.to_snapshot().expect("snapshot materializes");
        assert_eq!(snap.symbol, "QQQ");
        assert!(snap.is_closed);
        assert_eq!(snap.bar.open, Decimal::new(4805, 1));
        assert_eq!(snap.bar.close, Decimal::new(4809, 1));
        assert_eq!(snap.bar.volume, Decimal::from(12_345));
        assert_eq!(snap.bar.vwap, Some(Decimal::new(4806, 1)));
        // 2026-05-12T13:49:00Z → start-of-minute UTC seconds.
        assert_eq!(snap.bar.time % 60, 0);
    }

    /// A crypto minute closes on the `bars` channel: it reaches the pair's
    /// channel as a closed live bar, fractional volume intact.
    #[tokio::test]
    async fn a_crypto_bar_frame_is_a_closed_live_bar() {
        let core =
            Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()).beside(Feed::Crypto));
        let (bars_tx, mut rx) = broadcast::channel(8);
        core.symbols
            .lock()
            .await
            .insert("BTC/USD".into(), PerSymbol::new("BTC/USD", bars_tx));
        let envs: Vec<serde_json::Value> = serde_json::from_str(
            r#"[{"T":"b","S":"BTC/USD","o":50000.5,"h":50001,"l":50000,"c":50000.5,"v":0.5,"t":"2026-09-23T18:39:00Z","n":1,"vw":50000.25}]"#,
        )
        .unwrap();
        handle_envelopes(&core, envs).await.expect("handled");
        let Ok(BarEvent::Live(snap)) = rx.try_recv() else {
            panic!("no closed live bar");
        };
        assert!(snap.is_closed);
        assert_eq!(snap.bar.close, Decimal::new(500_005, 1));
        assert_eq!(snap.bar.volume, Decimal::new(5, 1));
        assert_eq!(snap.bar.time, 1_790_188_740);
    }

    /// A pair dials the crypto socket, anything else the equity tape, and each
    /// reports on its own status rail.
    #[tokio::test]
    async fn a_pair_streams_on_the_crypto_socket() {
        let client = AlpacaClient::new(
            crate::test_login(),
            crate::PAPER_TRADING_URL,
            std::sync::Arc::new(crate::ratelimit::RateLimits::new()),
        );
        let crypto = client.live_core_for(&it("crypto:BTC/USD"));
        assert_eq!(crypto.feed, Feed::Crypto);
        assert!(crypto.feed.path().ends_with("/v1beta3/crypto/us-1"));
        assert_eq!(client.live_core_for(&it("equity:AAPL")).feed, Feed::Sip);
        assert!(
            client.closes_every_bar(),
            "a forming minute is never the close"
        );
        assert!(Arc::ptr_eq(
            &crypto,
            &client.live_core_for(&it("crypto:ETH/USD"))
        ));
        let mut equity = client.live_core().status_rx();
        let mut pair = crypto.status_rx();
        let _ = crypto.status_tx.send(StreamStatus::Disconnected);
        assert_eq!(pair.try_recv().ok(), Some(StreamStatus::Disconnected));
        assert!(
            equity.try_recv().is_err(),
            "a crypto disconnect is not the equity tape's"
        );
    }

    /// An equity minute's fractional volume is refused naming the vendor; a
    /// price f64 cannot hold reads as sent.
    #[test]
    fn a_ws_bar_reads_exactly_and_refuses_a_fractional_share() {
        let bar = |v: &str| -> WsBar {
            serde_json::from_str(&format!(
                r#"{{"T":"u","S":"QQQ","t":"2026-05-12T13:49:00Z","o":1234.5678901,"h":1234.5678901,"l":0.1,"c":0.3,"v":{v}}}"#
            ))
            .unwrap()
        };
        let snap = bar("100").to_snapshot().unwrap();
        assert_eq!(snap.bar.open.to_string(), "1234.5678901");
        assert_eq!(snap.bar.close.to_string(), "0.3");
        assert_eq!(
            bar("10.5").to_snapshot().unwrap().bar.volume,
            Decimal::from(10)
        );
    }

    #[test]
    fn ws_updated_bar_zero_vwap_maps_to_none() {
        let json = r#"{"T":"u","S":"QQQ","t":"2026-05-12T13:49:00Z","o":480.5,"h":481.2,"l":480.1,"c":480.9,"v":0,"vw":0.0}"#;
        let env: serde_json::Value = serde_json::from_str(json).unwrap();
        let ub: WsBar = serde_json::from_value(env).unwrap();
        let snap = ub.to_snapshot().unwrap();
        assert_eq!(snap.bar.vwap, None);
    }

    #[test]
    fn decode_envelopes_msgpack_round_trips_via_serde() {
        // Build a JSON-equivalent value, encode it as msgpack, decode
        // through the same generic Value carrier the live path uses.
        let original = serde_json::json!([
            {"T":"t","S":"QQQ","t":"2026-05-12T13:30:00Z","x":"D","p":480.5,"s":100u64,"c":["@"],"z":"C"}
        ]);
        let bytes = rmp_serde::to_vec(&original).expect("encode msgpack");
        let envs = decode_envelopes_msgpack(&bytes).expect("decode msgpack");
        assert_eq!(envs.len(), 1);
        let env = &envs[0];
        assert_eq!(env.get("T").and_then(|v| v.as_str()), Some("t"));
        assert_eq!(env.get("S").and_then(|v| v.as_str()), Some("QQQ"));
        assert_eq!(env.get("p").and_then(|v| v.as_f64()), Some(480.5));
        // Trade ID precision: msgpack u64 → serde_json::Number → as_u64.
        // (Alpaca's `i` field on real trades is u64; verify the carrier
        // doesn't quietly cast to f64.)
    }

    #[test]
    fn decode_envelopes_msgpack_preserves_u64_id() {
        let big_id: u64 = 96_921_000_000_000;
        let original = serde_json::json!([{"T":"t","i":big_id}]);
        let bytes = rmp_serde::to_vec(&original).expect("encode");
        let envs = decode_envelopes_msgpack(&bytes).expect("decode");
        assert_eq!(envs[0].get("i").and_then(|v| v.as_u64()), Some(big_id));
    }

    #[test]
    fn decode_envelopes_text_parses_json_array() {
        let body = r#"[{"T":"success","msg":"connected"}]"#;
        let envs = decode_envelopes_text(body).expect("decode");
        assert_eq!(envs.len(), 1);
        assert_eq!(envs[0].get("T").and_then(|v| v.as_str()), Some("success"));
    }

    #[test]
    fn ext_timestamp_decodes_4_byte_form() {
        // msgpack Timestamp 32: u32 seconds since epoch. 2026-05-13 20:00:00 UTC.
        let secs: u32 = 1_778_702_400; // 2026-05-13T20:00:00Z
        let bytes = secs.to_be_bytes().to_vec();
        let rfc3339 = decode_ext_timestamp(&bytes).expect("decode 4-byte");
        assert_eq!(rfc3339, "2026-05-13T20:00:00.000000000Z");
    }

    #[test]
    fn ext_timestamp_decodes_8_byte_form() {
        // msgpack Timestamp 64: 30-bit nanos + 34-bit seconds, packed BE.
        let secs: u64 = 1_778_702_400;
        let nanos: u32 = 123_456_789;
        let data: u64 = ((nanos as u64) << 34) | (secs & 0x0003_FFFF_FFFFu64);
        let bytes = data.to_be_bytes().to_vec();
        let rfc3339 = decode_ext_timestamp(&bytes).expect("decode 8-byte");
        assert_eq!(rfc3339, "2026-05-13T20:00:00.123456789Z");
    }

    #[test]
    fn ext_timestamp_decodes_12_byte_form() {
        // msgpack Timestamp 96: u32 nanos + i64 seconds. Covers full range.
        let nanos: u32 = 987_654_321;
        let secs: i64 = 1_778_702_400;
        let mut bytes = Vec::with_capacity(12);
        bytes.extend_from_slice(&nanos.to_be_bytes());
        bytes.extend_from_slice(&secs.to_be_bytes());
        let rfc3339 = decode_ext_timestamp(&bytes).expect("decode 12-byte");
        assert_eq!(rfc3339, "2026-05-13T20:00:00.987654321Z");
    }

    #[test]
    fn ext_timestamp_via_decode_envelopes_round_trips_through_ws_trade() {
        // End-to-end: encode an Alpaca-shape trade envelope with the `t`
        // field as a msgpack Ext-Timestamp, send it through
        // decode_envelopes_msgpack (which goes via rmpv), then parse the
        // resulting JSON into WsTrade and check timestamp precision is
        // preserved.
        use rmpv::Utf8String;
        use rmpv::Value as V;
        // 2025-05-13T13:30:00.123456789Z = 1747143000s + 123_456_789ns
        let secs: u64 = 1_747_143_000;
        let nanos: u32 = 123_456_789;
        let packed: u64 = ((nanos as u64) << 34) | (secs & 0x0003_FFFF_FFFFu64);
        let ts_ext_bytes = packed.to_be_bytes().to_vec();
        let trade_env = V::Map(vec![
            (
                V::String(Utf8String::from("T")),
                V::String(Utf8String::from("t")),
            ),
            (
                V::String(Utf8String::from("S")),
                V::String(Utf8String::from("QQQ")),
            ),
            (V::String(Utf8String::from("t")), V::Ext(-1, ts_ext_bytes)),
            (
                V::String(Utf8String::from("x")),
                V::String(Utf8String::from("D")),
            ),
            (V::String(Utf8String::from("p")), V::F64(480.5)),
            (V::String(Utf8String::from("s")), V::Integer(100i64.into())),
            (
                V::String(Utf8String::from("c")),
                V::Array(vec![V::String(Utf8String::from("@"))]),
            ),
        ]);
        let top = V::Array(vec![trade_env]);
        let mut buf = Vec::new();
        rmpv::encode::write_value(&mut buf, &top).expect("encode");

        let envs = decode_envelopes_msgpack(&buf).expect("decode");
        assert_eq!(envs.len(), 1);
        let trade: WsTrade =
            serde_json::from_value(envs.into_iter().next().unwrap()).expect("WsTrade parse");
        let t = trade.to_trade().expect("to_trade");
        // Confirm secs + nanos survived the full pipeline.
        let expected_ns = (secs as i64) * 1_000_000_000 + nanos as i64;
        assert_eq!(t.timestamp_ns, expected_ns);
    }

    #[test]
    fn ws_trade_no_fractional_seconds_ok() {
        let json =
            r#"{"T":"t","S":"QQQ","t":"2026-05-12T13:30:00Z","x":"D","p":480.5,"s":100,"c":[" "]}"#;
        let env: serde_json::Value = serde_json::from_str(json).unwrap();
        let trade: WsTrade = serde_json::from_value(env).unwrap();
        let t = trade.to_trade().unwrap();
        assert_eq!(t.timestamp_ns % 1_000_000_000, 0);
    }

    #[test]
    fn ws_trade_nanosecond_precision_preserved() {
        let json = r#"{"T":"t","S":"QQQ","t":"2026-05-12T13:30:00.123456789Z","x":"D","p":480.5,"s":100,"c":["@"]}"#;
        let env: serde_json::Value = serde_json::from_str(json).unwrap();
        let trade: WsTrade = serde_json::from_value(env).unwrap();
        let t = trade.to_trade().unwrap();
        assert_eq!(t.timestamp_ns % 1_000_000_000, 123_456_789);
    }

    #[test]
    fn backoff_caps_at_max() {
        for n in 1..=20 {
            let d = backoff(n);
            assert!(d <= MAX_BACKOFF, "attempt {n} produced {d:?} > MAX_BACKOFF");
            assert!(
                d >= BASE_BACKOFF,
                "attempt {n} produced {d:?} < BASE_BACKOFF"
            );
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn reset_aggregators_clears_in_flight_state() {
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        // Manually seed a symbol with mid-minute aggregator state.
        {
            let (bars_tx, _rx) = broadcast::channel(8);
            let mut agg = AlpacaBarAggregator::new();
            // Feed one trade so the aggregator has an in-flight bucket.
            let t = Trade {
                timestamp_ns: 1_715_000_000 * 1_000_000_000 + 5_000_000_000,
                exchange: 'V',
                price: Decimal::from(100),
                size: 100,
                conditions: vec!["@".into()],
                tape: 'C',
                update_status: None,
            };
            let _ = agg.ingest(&t);
            core.symbols.lock().await.insert(
                "TEST".into(),
                PerSymbol {
                    aggregator: agg,
                    ..PerSymbol::new("TEST", bars_tx)
                },
            );
        }
        reset_aggregators(&core).await;
        // After reset, finishing the aggregator should yield no bar (state
        // cleared) — proving the partial in-flight minute was discarded.
        let mut symbols = core.symbols.lock().await;
        let per = symbols.get_mut("TEST").unwrap();
        assert!(
            per.aggregator.finish().is_none(),
            "aggregator should be empty after reset"
        );
    }

    #[test]
    fn session_error_display_passes_through_message() {
        assert_eq!(SessionError::Fatal("bad key".into()).to_string(), "bad key");
        assert_eq!(SessionError::Transient("net".into()).to_string(), "net");
    }

    /// The frame a basic key gets back from the SIP socket, as the walk
    /// captured it 2026-09-17. It must NOT end the provider: every new user's
    /// key is basic, so the session asks the feed below instead.
    #[tokio::test]
    async fn a_basic_keys_409_asks_for_the_other_feed() {
        const CAPTURED: &str = r#"[{"T":"error","code":409,"msg":"insufficient subscription"}]"#;
        let mut frames = futures_util::stream::iter(vec![Ok(Message::Text(CAPTURED.into()))]);

        let err = expect_success_frame(&mut frames, HandshakeStage::Auth)
            .await
            .expect_err("a 409 is not a successful handshake");
        assert!(
            !matches!(err, SessionError::Fatal(_)),
            "a 409 must not end the provider: {err}"
        );
        assert!(
            matches!(err, SessionError::Insufficient(_)),
            "a 409 asks for the other feed: {err}"
        );
        assert!(err.to_string().contains("insufficient subscription"));

        // One step down, and only one: at the bottom a 409 is a key that
        // reaches nothing.
        assert_eq!(Feed::Sip.downgrade(), Some(Feed::DelayedSip));
        assert_eq!(Feed::DelayedSip.downgrade(), None);
        assert!(Feed::Sip.path().ends_with("/v2/sip"));
        assert!(Feed::DelayedSip.path().ends_with("/v2/delayed_sip"));
        assert_eq!(Feed::Crypto.downgrade(), None);
    }

    /// Any OTHER auth error stays fatal — a wrong key is not a feed to retry.
    #[tokio::test]
    async fn a_wrong_key_is_still_fatal() {
        const FRAME: &str = r#"[{"T":"error","code":402,"msg":"auth failed"}]"#;
        let mut frames = futures_util::stream::iter(vec![Ok(Message::Text(FRAME.into()))]);
        let err = expect_success_frame(&mut frames, HandshakeStage::Auth)
            .await
            .expect_err("auth failed");
        assert!(matches!(err, SessionError::Fatal(_)), "{err}");
    }

    /// The same refusal mid-session (the venue refusing the subscribe rather
    /// than the auth) reads the same way.
    #[test]
    fn a_409_is_found_in_any_frame() {
        let envs: Vec<serde_json::Value> = serde_json::from_str(
            r#"[{"T":"subscription","trades":[]},{"T":"error","code":409,"msg":"insufficient subscription"}]"#,
        )
        .unwrap();
        assert!(insufficient(&envs).is_some());
        let fine: Vec<serde_json::Value> =
            serde_json::from_str(r#"[{"T":"error","code":400,"msg":"invalid syntax"}]"#).unwrap();
        assert!(insufficient(&fine).is_none());
    }

    /// The frame the SECOND dial on one key gets while the venue still holds
    /// the first socket, as the walk captured it 2026-09-17. A wait, not a
    /// wrong key: the reconnect budget is what bounds it.
    #[tokio::test]
    async fn a_connection_limit_is_transient() {
        const CAPTURED: &str = r#"[{"T":"error","code":406,"msg":"connection limit exceeded"}]"#;
        let mut frames = futures_util::stream::iter(vec![Ok(Message::Text(CAPTURED.into()))]);

        let err = expect_success_frame(&mut frames, HandshakeStage::Auth)
            .await
            .expect_err("a 406 is not a successful handshake");
        assert!(
            matches!(err, SessionError::Transient(_)),
            "a 406 costs a retry, not the provider: {err}"
        );
        assert!(err.to_string().contains("connection limit exceeded"));
    }

    /// The socket belongs to the client: a client dropped on a re-seat ends its
    /// WS task, or the key's one stream connection is held by nothing anyone can
    /// reach and the next dial answers 406 for good.
    #[tokio::test]
    async fn the_session_dies_with_its_client() {
        let client = AlpacaClient::new(
            crate::test_login(),
            crate::PAPER_TRADING_URL,
            std::sync::Arc::new(crate::ratelimit::RateLimits::new()),
        );
        // What `ensure_started` seats, without dialing anything.
        let session = tokio::spawn(std::future::pending::<()>());
        client.live_core().watch_session(session.abort_handle());

        drop(client);

        let ended = tokio::time::timeout(Duration::from_secs(1), session).await;
        assert!(
            ended.is_ok_and(|joined| joined.is_err_and(|e| e.is_cancelled())),
            "the client's drop ends its session"
        );
    }

    type Controls = (
        mpsc::UnboundedSender<ControlMsg>,
        mpsc::UnboundedReceiver<ControlMsg>,
    );

    /// A client never dialed and its equity core, an empty tracked set, no
    /// answered frame and a control queue of its own.
    fn session() -> (
        AlpacaClient,
        Arc<LiveCore>,
        BTreeSet<(Channel, String)>,
        Replies,
        Controls,
    ) {
        let client = AlpacaClient::new(
            crate::test_login(),
            crate::PAPER_TRADING_URL,
            std::sync::Arc::new(crate::ratelimit::RateLimits::new()),
        );
        let core = client.live_core_for(&it("equity:AAPL"));
        (
            client,
            core,
            BTreeSet::new(),
            Replies::default(),
            mpsc::unbounded_channel(),
        )
    }

    fn frames(json: &str) -> Vec<serde_json::Value> {
        serde_json::from_str(json).unwrap()
    }

    /// The venue's echo of what it holds, as it sends it.
    fn echo(symbols: &[&str]) -> Vec<serde_json::Value> {
        let list = serde_json::to_string(symbols).unwrap();
        frames(&format!(
            r#"[{{"T":"subscription","trades":{list},"quotes":[],"bars":[],"updatedBars":{list},"dailyBars":[],"statuses":[],"lulds":[],"corrections":[],"cancelErrors":[]}}]"#
        ))
    }

    /// The recorded shape of the refusal (Basic, 31st symbol,
    /// `plugins/alpaca/README.md` 2026-10-02): no symbol in it.
    fn limit() -> Vec<serde_json::Value> {
        frames(r#"[{"T":"error","code":405,"msg":"symbol limit exceeded"}]"#)
    }

    const WORDS: &str = "Alpaca refused AAPL: 405 symbol limit exceeded on this plan";

    /// AAPL's frame is answered 405 and MSFT's with the echo: AAPL's bar
    /// channel closes with the limit named, its tick consumer is told it is
    /// refused, and MSFT streams on. A later ask for AAPL is answered at once,
    /// without the venue, until a place is freed.
    #[tokio::test]
    async fn a_405_ends_the_refused_symbols_streams_naming_the_limit() {
        let (client, core, mut tracked, mut replies, (_ctl, ctl_rx)) = session();
        let mut aapl_bars = core.hold_bars("AAPL".into()).await.expect("held");
        let mut msft_bars = core.hold_bars("MSFT".into()).await.expect("held");
        let mut aapl_trades = core.hold_ticks(Channel::Trades, "AAPL").expect("held");
        for (_, channel, symbol) in controls(&core).await {
            tracked.insert((channel, symbol));
        }
        replies.outstanding = 2;

        answer(&core, &mut replies, &mut tracked, &ctl_rx, &limit()).await;
        assert!(
            client.ended(&it("equity:AAPL")).is_none(),
            "MSFT's frame is unanswered"
        );
        answer(&core, &mut replies, &mut tracked, &ctl_rx, &echo(&["MSFT"])).await;

        assert!(matches!(
            aapl_bars.try_recv(),
            Err(broadcast::error::TryRecvError::Closed)
        ));
        assert_eq!(client.ended(&it("equity:AAPL")).as_deref(), Some(WORDS));
        assert_eq!(
            aapl_trades.rx.try_recv().unwrap(),
            TickFrame::Refused(WORDS.into())
        );
        assert!(tracked.iter().all(|(_, s)| s == "MSFT"), "{tracked:?}");
        assert!(core.wants.lock().unwrap().keys().all(|(_, s)| s == "MSFT"));
        assert!(client.ended(&it("equity:MSFT")).is_none());
        assert!(matches!(
            msft_bars.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        ));
        drop(aapl_trades);
        assert!(controls(&core).await.is_empty(), "nothing to unsubscribe");

        let ask = core.subscribe("AAPL".into()).await;
        assert!(
            matches!(&ask, Err(BrokerageError::Provider(why)) if why == WORDS),
            "{ask:?}"
        );
        let mut again = core.hold_ticks(Channel::Quotes, "AAPL").expect("answered");
        assert_eq!(
            again.rx.try_recv().unwrap(),
            TickFrame::Refused(WORDS.into())
        );
        drop(again);
        assert!(controls(&core).await.is_empty(), "the venue is not asked");

        core.unsubscribe("MSFT").await;
        assert!(
            client.ended(&it("equity:AAPL")).is_none(),
            "a freed place may be asked"
        );
    }

    /// NVDA and TSLA are asked and a 500 arrives unasked, then NVDA's 405 and
    /// TSLA's echo: the 500 owes no frame, so the check waits for the echo and
    /// refuses NVDA alone.
    #[tokio::test]
    async fn an_unasked_error_does_not_move_a_later_405() {
        let (client, core, mut tracked, mut replies, (_ctl, ctl_rx)) = session();
        for symbol in ["AAPL", "MSFT"] {
            core.hold_bars(symbol.into()).await.expect("held");
        }
        for (_, channel, symbol) in controls(&core).await {
            tracked.insert((channel, symbol));
        }
        let opening = redial_frames(&tracked).unwrap();
        assert_eq!(opening.len(), 2, "one frame a symbol");
        replies.outstanding = opening.len();
        let both = echo(&["AAPL", "MSFT"]);
        answer(&core, &mut replies, &mut tracked, &ctl_rx, &both).await;
        answer(&core, &mut replies, &mut tracked, &ctl_rx, &both).await;

        let server_error = frames(r#"[{"T":"error","code":500,"msg":"internal error"}]"#);
        answer(&core, &mut replies, &mut tracked, &ctl_rx, &server_error).await;
        assert_eq!(replies.outstanding, 0);

        for symbol in ["NVDA", "TSLA"] {
            core.hold_bars(symbol.into()).await.expect("held");
        }
        for (_, channel, symbol) in controls(&core).await {
            tracked.insert((channel, symbol));
        }
        replies.outstanding = 2;
        answer(&core, &mut replies, &mut tracked, &ctl_rx, &server_error).await;
        assert_eq!(replies.outstanding, 2, "an unasked error is no reply");
        answer(&core, &mut replies, &mut tracked, &ctl_rx, &limit()).await;
        assert!(
            client.ended(&it("equity:NVDA")).is_none(),
            "TSLA's frame is unanswered"
        );
        answer(
            &core,
            &mut replies,
            &mut tracked,
            &ctl_rx,
            &echo(&["AAPL", "MSFT", "TSLA"]),
        )
        .await;

        assert!(
            client
                .ended(&it("equity:NVDA"))
                .is_some_and(|why| why.contains("NVDA")),
            "{:?}",
            client.ended(&it("equity:NVDA"))
        );
        assert!(client.ended(&it("equity:AAPL")).is_none());
        assert!(client.ended(&it("equity:MSFT")).is_none());
        assert!(client.ended(&it("equity:TSLA")).is_none());
    }

    /// The frames a session builds: a redial asks one symbol a frame, its
    /// channels together; a pushed control message is its own frame and moves
    /// the tracked set.
    #[tokio::test]
    async fn the_sessions_frames_ask_one_symbol_each() {
        let (_, _, mut tracked, _, _) = session();
        tracked.extend([
            (Channel::Trades, "AAPL".to_string()),
            (Channel::UpdatedBars, "AAPL".to_string()),
            (Channel::Trades, "MSFT".to_string()),
        ]);
        let decode =
            |frame: &Vec<u8>| -> serde_json::Value { rmp_serde::from_slice(frame).unwrap() };
        let redial: Vec<_> = redial_frames(&tracked)
            .unwrap()
            .iter()
            .map(decode)
            .collect();
        assert_eq!(
            redial,
            [
                serde_json::json!({"action":"subscribe","trades":["AAPL"],"updatedBars":["AAPL"]}),
                serde_json::json!({"action":"subscribe","trades":["MSFT"]}),
            ]
        );
        let push = dynamic_frame(
            &mut tracked,
            ControlMsg::Subscribe(Channel::Trades, "NVDA".into()),
        );
        assert_eq!(
            decode(&push.unwrap()),
            serde_json::json!({"action":"subscribe","trades":["NVDA"]})
        );
        let drop_msft = dynamic_frame(
            &mut tracked,
            ControlMsg::Unsubscribe(Channel::Trades, "MSFT".into()),
        );
        assert_eq!(
            decode(&drop_msft.unwrap()),
            serde_json::json!({"action":"unsubscribe","trades":["MSFT"]})
        );
        assert_eq!(tracked.iter().filter(|(_, s)| s == "MSFT").count(), 0);
        assert_eq!(tracked.iter().filter(|(_, s)| s == "NVDA").count(), 1);
    }

    /// A hold arriving as the 405 is settled has a subscribe still queued, so
    /// nothing is refused then; once that subscribe is sent and the venue's echo
    /// lists the symbol, the stale 405 refuses nothing.
    #[tokio::test]
    async fn a_hold_in_flight_is_never_refused_by_a_stale_405() {
        let (client, core, mut tracked, mut replies, (ctl, mut ctl_rx)) = session();
        let mut bars = core.hold_bars("AAPL".into()).await.expect("held");
        for (_, channel, symbol) in controls(&core).await {
            tracked.insert((channel, symbol));
        }
        replies.outstanding = 1;
        ctl.send(ControlMsg::Subscribe(Channel::Trades, "AAPL".into()))
            .unwrap();

        answer(&core, &mut replies, &mut tracked, &ctl_rx, &limit()).await;
        assert!(
            client.ended(&it("equity:AAPL")).is_none(),
            "a subscribe is queued"
        );
        assert!(replies.limit_hit, "the check waits");

        let queued = ctl_rx.try_recv().unwrap();
        dynamic_frame(&mut tracked, queued).unwrap();
        replies.outstanding += 1;
        answer(&core, &mut replies, &mut tracked, &ctl_rx, &echo(&["AAPL"])).await;

        assert!(client.ended(&it("equity:AAPL")).is_none());
        assert!(!replies.limit_hit);
        assert!(matches!(
            bars.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        ));
        assert!(core.wants.lock().unwrap().keys().any(|(_, s)| s == "AAPL"));
    }

    /// A symbol under the limit is echoed, and streams as it did.
    #[tokio::test]
    async fn a_symbol_under_the_limit_streams_unchanged() {
        let (client, core, mut tracked, mut replies, (_ctl, ctl_rx)) = session();
        let mut bars = core.hold_bars("AAPL".into()).await.expect("held");
        tracked.insert((Channel::Trades, "AAPL".into()));
        replies.outstanding = 1;

        answer(&core, &mut replies, &mut tracked, &ctl_rx, &echo(&["AAPL"])).await;
        let correction = frames(
            r#"[{"T":"u","S":"AAPL","t":"2026-05-12T13:49:00Z","o":1,"h":2,"l":1,"c":2,"v":10,"vw":1.5,"n":1}]"#,
        );
        handle_envelopes(&core, correction).await.expect("handled");

        assert_eq!(replies.outstanding, 0);
        assert_eq!(tracked.len(), 1);
        assert!(client.ended(&it("equity:AAPL")).is_none());
        assert!(matches!(bars.recv().await, Ok(BarEvent::Updated(_))));
    }

    /// Every control message queued so far, as `(subscribe?, channel, symbol)`.
    async fn controls(core: &LiveCore) -> Vec<(bool, Channel, String)> {
        let mut guard = core.control_rx.lock().await;
        let rx = guard.as_mut().expect("the socket never started");
        let mut out = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            out.push(match msg {
                ControlMsg::Subscribe(c, s) => (true, c, s),
                ControlMsg::Unsubscribe(c, s) => (false, c, s),
            });
        }
        out
    }

    /// A bar subscription whose receivers all dropped holds its socket slot
    /// until the next hold sweeps it, or Alpaca's 30-symbol cap fills.
    #[tokio::test]
    async fn a_symbol_with_no_receiver_left_is_released_by_the_next_hold() {
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        let aapl = core.hold_bars("AAPL".into()).await.expect("held");
        let kept = core.hold_bars("MSFT".into()).await.expect("held");
        controls(&core).await;
        drop(aapl);
        let _nvda = core.hold_bars("NVDA".into()).await.expect("held");
        assert_eq!(
            controls(&core).await,
            [
                (false, Channel::Trades, "AAPL".to_string()),
                (false, Channel::UpdatedBars, "AAPL".to_string()),
                (true, Channel::Trades, "NVDA".to_string()),
                (true, Channel::UpdatedBars, "NVDA".to_string()),
            ]
        );
        assert_eq!(
            core.carried(),
            BTreeSet::from(["MSFT".to_string(), "NVDA".to_string()])
        );
        drop(kept);
    }

    /// A symbol the venue refused is asked again after a chart's receiver
    /// dropped: the sweep frees that chart's slot, clearing the refusal, so the
    /// hold is answered rather than refused until some other symbol is held.
    #[tokio::test]
    async fn a_refused_symbol_held_again_sweeps_first() {
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        let aapl = core.hold_bars("AAPL".into()).await.expect("held");
        let kept = core.hold_bars("MSFT".into()).await.expect("held");
        controls(&core).await;
        core.refused
            .lock()
            .unwrap()
            .insert("NVDA".into(), "limit".into());
        drop(aapl);
        let _nvda = core.hold_bars("NVDA".into()).await.expect("held");
        assert_eq!(
            core.carried(),
            BTreeSet::from(["MSFT".to_string(), "NVDA".to_string()])
        );
        drop(kept);
    }

    /// The bar aggregator and a tick consumer share AAPL's trades: the socket
    /// subscribes once, and the tick's drop leaves the bars' channels held.
    #[tokio::test]
    async fn dropping_the_last_tick_consumer_leaves_the_bars_subscribed() {
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        let _bars = core.hold_bars("AAPL".into()).await.expect("held");
        let trades = core.hold_ticks(Channel::Trades, "AAPL").expect("held");
        let quotes = core.hold_ticks(Channel::Quotes, "AAPL").expect("held");
        drop(trades);
        drop(quotes);
        assert_eq!(
            controls(&core).await,
            [
                (true, Channel::Trades, "AAPL".to_string()),
                (true, Channel::UpdatedBars, "AAPL".to_string()),
                (true, Channel::Quotes, "AAPL".to_string()),
                (false, Channel::Quotes, "AAPL".to_string()),
            ]
        );
        assert!(core.ticks.lock().unwrap().is_empty(), "no consumer left");

        // And the other way: the bars go, the held trades stay.
        let _trades = core.hold_ticks(Channel::Trades, "AAPL").expect("held");
        core.unsubscribe("AAPL").await;
        assert_eq!(
            controls(&core).await,
            [(false, Channel::UpdatedBars, "AAPL".to_string())]
        );
    }

    /// The key's `stream` row: the distinct symbols its sockets carry, bars
    /// and ticks alike; a Basic key's 30 while one socket carries them all.
    #[tokio::test]
    async fn the_stream_row_counts_the_distinct_symbols_its_sockets_carry() {
        let limits = crate::ratelimit::RateLimits::new();
        let row = |limits: &crate::ratelimit::RateLimits| {
            let row = (limits.spend().into_iter())
                .find(|s| s.name == "stream")
                .expect("the row");
            (row.kind, row.used, row.quota)
        };
        let symbols = taji_plugin::vendor::brokerage::queue::LimitKind::Symbols;
        assert!(
            limits.spend().iter().all(|s| s.name != "stream"),
            "no socket, no row"
        );
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        limits.carry(&core);
        assert_eq!(row(&limits), (symbols, 0, None));
        let _bars = core.hold_bars("AAPL".into()).await.expect("held");
        let quotes = core.hold_ticks(Channel::Quotes, "AAPL").expect("held");
        let trades = core.hold_ticks(Channel::Trades, "MSFT").expect("held");
        assert_eq!(row(&limits), (symbols, 2, None), "the plan unknown");
        *core.feed_now.lock().unwrap() = Feed::DelayedSip;
        assert_eq!(row(&limits), (symbols, 2, Some(30)), "a Basic key");
        let crypto = Arc::new(core.beside(Feed::Crypto));
        limits.carry(&crypto);
        let btc = crypto.hold_ticks(Channel::Trades, "BTC/USD").expect("held");
        assert_eq!(
            row(&limits),
            (symbols, 3, None),
            "two sockets, each its own 30"
        );
        core.unsubscribe("AAPL").await;
        drop((quotes, trades, btc));
        assert_eq!(row(&limits), (symbols, 0, Some(30)));
    }

    /// The subscribe frame is one msgpack map, one symbol list per channel.
    #[test]
    fn a_control_frame_lists_each_channels_symbols() {
        let wants = [
            (Channel::Trades, "AAPL".to_string()),
            (Channel::Statuses, "AAPL".to_string()),
            (Channel::Lulds, "AAPL".to_string()),
            (Channel::Trades, "MSFT".to_string()),
        ];
        let frame = control_frame("subscribe", wants.iter()).expect("encodes");
        let decoded = rmpv_to_json_value(
            &rmpv::decode::read_value(&mut std::io::Cursor::new(&frame)).expect("msgpack"),
        )
        .expect("json");
        assert_eq!(
            decoded,
            serde_json::json!({"action": "subscribe", "trades": ["AAPL", "MSFT"], "statuses": ["AAPL"], "lulds": ["AAPL"]})
        );
    }

    /// The equity tape's `t`, `q`, `s` and `l` frames, shaped as
    /// docs.alpaca.markets/docs/real-time-stock-pricing-data, reach their
    /// consumers whole, `feed` added, and a symbol no one holds reaches no one.
    #[tokio::test]
    async fn equity_tick_frames_reach_their_consumers_with_the_feed() {
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        let mut trades = core.hold_ticks(Channel::Trades, "AAPL").expect("held");
        let mut quotes = core.hold_ticks(Channel::Quotes, "AMD").expect("held");
        let mut statuses = core.hold_ticks(Channel::Statuses, "AAPL").expect("held");
        let mut lulds = core.hold_ticks(Channel::Lulds, "AAPL").expect("held");
        let envs: Vec<serde_json::Value> = serde_json::from_str(
            r#"[{"T":"t","i":1001,"S":"AAPL","x":"D","p":100.5,"s":1,"t":"2021-02-22T15:51:44.208Z","c":["@","I"],"z":"C"},
                {"T":"q","S":"AMD","bx":"U","bp":50.5,"bs":1,"ax":"Q","ap":50.6,"as":4,"t":"2021-02-22T15:51:45.100000001Z","c":["R"],"z":"C"},
                {"T":"s","S":"AAPL","sc":"H","sm":"Trading Halt","rc":"T12","rm":"Trading Halted; For information requested by NASDAQ","t":"2021-02-22T19:15:00Z","z":"C"},
                {"T":"l","S":"AAPL","u":110.0,"d":90.0,"i":"B","t":"2021-02-22T19:15:00Z","z":"C"},
                {"T":"q","S":"MSFT","bp":1.0,"bs":1,"ap":1.1,"as":1,"t":"2021-02-22T15:51:45Z"}]"#,
        )
        .unwrap();
        handle_envelopes(&core, envs.clone())
            .await
            .expect("handled");
        let heard = |frame: Result<TickFrame, _>| match frame {
            Ok(TickFrame::Envelope(env)) => env,
            other => panic!("{other:?}"),
        };
        let trade = heard(trades.rx.try_recv());
        assert_eq!(trade["p"], 100.5);
        assert_eq!(trade["feed"], "sip");
        assert_eq!(heard(quotes.rx.try_recv())["ap"], 50.6);
        assert_eq!(heard(statuses.rx.try_recv())["sc"], "H");
        assert_eq!(heard(lulds.rx.try_recv())["u"], 110.0);
        assert!(quotes.rx.try_recv().is_err(), "MSFT is no one's");

        core.end("insufficient subscription".into());
        assert_eq!(
            trades.rx.try_recv().ok(),
            Some(TickFrame::Ended("insufficient subscription".into()))
        );
        assert!(core.hold_ticks(Channel::Trades, "AAPL").is_err());
    }

    /// A snapshot, one update and one removal fold to the book applied by
    /// hand; a delta with no snapshot under it (after a reconnect) is nothing.
    #[test]
    fn a_crypto_book_folds_its_snapshot_and_deltas() {
        let mut books = HashMap::new();
        let delta = serde_json::json!({"T":"o","S":"BTC/USD","t":"2026-09-24T08:00:01Z","b":[{"p":100.0,"s":2.0}],"a":[]});
        assert_eq!(fold_book(&mut books, &delta), None, "no snapshot yet");

        let snapshot = serde_json::json!({"T":"o","S":"BTC/USD","t":"2026-09-24T08:00:00Z",
            "b":[{"p":99.0,"s":1.0},{"p":98.5,"s":3.0}],"a":[{"p":101.0,"s":0.5},{"p":102.0,"s":4.0}],"r":true});
        fold_book(&mut books, &snapshot).expect("a book");
        fold_book(&mut books, &delta).expect("an update");
        let removal = serde_json::json!({"T":"o","S":"BTC/USD","t":"2026-09-24T08:00:02Z","b":[{"p":98.5,"s":0}],"a":[{"p":101.0,"s":0}]});
        assert_eq!(
            fold_book(&mut books, &removal),
            Some(
                serde_json::json!({"T":"o","S":"BTC/USD","t":"2026-09-24T08:00:02Z",
                "b":[{"p":100.0,"s":2.0},{"p":99.0,"s":1.0}],"a":[{"p":102.0,"s":4.0}],"r":true})
            )
        );
    }

    /// A crypto quote reaches its consumer; the trade path's aggregator, an
    /// equity one, never reads a crypto print.
    #[tokio::test]
    async fn crypto_tick_frames_reach_their_consumers() {
        let core =
            Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()).beside(Feed::Crypto));
        let mut trades = core.hold_ticks(Channel::Trades, "BTC/USD").expect("held");
        let mut books = core
            .hold_ticks(Channel::Orderbooks, "BTC/USD")
            .expect("held");
        let envs: Vec<serde_json::Value> = serde_json::from_str(
            r#"[{"S":"BTC/USD","T":"t","i":10000000000000001,"p":50000.5,"s":0.5,"t":"2026-09-24T08:16:28.100000001Z","tks":"B"},
                {"T":"o","S":"BTC/USD","t":"2024-03-12T10:38:50.100000001Z","b":[{"p":50000.5,"s":0.5}],"a":[{"p":50001.5,"s":1.5}],"r":true}]"#,
        )
        .unwrap();
        handle_envelopes(&core, envs).await.expect("handled");
        let Ok(TickFrame::Envelope(trade)) = trades.rx.try_recv() else {
            panic!("no trade");
        };
        assert_eq!(
            (trade["s"].clone(), trade["feed"].clone()),
            (0.5.into(), "us-1".into())
        );
        let Ok(TickFrame::Envelope(book)) = books.rx.try_recv() else {
            panic!("no book");
        };
        assert_eq!(book["b"][0]["p"], 50000.5);
    }

    /// The option socket's `t` and `q` frames, shaped as
    /// docs.alpaca.markets/docs/real-time-option-data, encoded here as the
    /// socket sends them: msgpack, `t` the standard Timestamp ext. Decoded,
    /// each reaches its consumer with the feed the socket answered on.
    #[tokio::test]
    async fn option_frames_decode_from_msgpack_to_their_consumers() {
        use rmpv::Value;
        let stamp = |secs: i64, nanos: u32| {
            let mut bytes = nanos.to_be_bytes().to_vec();
            bytes.extend_from_slice(&secs.to_be_bytes());
            Value::Ext(-1, bytes)
        };
        let map = |pairs: Vec<(&str, Value)>| {
            Value::Map(
                pairs
                    .into_iter()
                    .map(|(k, v)| (Value::from(k), v))
                    .collect(),
            )
        };
        let frame = Value::Array(vec![
            map(vec![
                ("T", "t".into()),
                ("S", "AAPL240315C00172500".into()),
                ("t", stamp(1_710_164_135, 100_000_001)),
                ("p", Value::F64(2.5)),
                ("s", 1.into()),
                ("x", "N".into()),
                ("c", "S".into()),
            ]),
            map(vec![
                ("T", "q".into()),
                ("S", "SPXW240327P04925000".into()),
                ("t", stamp(1_710_244_778, 100_000_001)),
                ("bx", "C".into()),
                ("bp", Value::F64(5.5)),
                ("bs", 10.into()),
                ("ax", "C".into()),
                ("ap", Value::F64(5.6)),
                ("as", 20.into()),
                ("c", "A".into()),
            ]),
        ]);
        let mut bytes = Vec::new();
        rmpv::encode::write_value(&mut bytes, &frame).expect("encodes");

        let core =
            Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()).beside(Feed::Opra));
        *core.feed_now.lock().unwrap() = Feed::Indicative;
        let mut trades = core
            .hold_ticks(Channel::Trades, "AAPL240315C00172500")
            .expect("held");
        let mut quotes = core
            .hold_ticks(Channel::Quotes, "SPXW240327P04925000")
            .expect("held");
        let envs = decode_envelopes_msgpack(&bytes).expect("decodes");
        handle_envelopes(&core, envs).await.expect("handled");
        let Ok(TickFrame::Envelope(trade)) = trades.rx.try_recv() else {
            panic!("no trade");
        };
        assert_eq!(
            trade,
            serde_json::json!({"T":"t","S":"AAPL240315C00172500","t":"2024-03-11T13:35:35.100000001Z",
                "p":2.5,"s":1,"x":"N","c":"S","feed":"indicative"})
        );
        let Ok(TickFrame::Envelope(quote)) = quotes.rx.try_recv() else {
            panic!("no quote");
        };
        assert_eq!(quote["t"], "2024-03-12T11:59:38.100000001Z");
        assert_eq!(
            (quote["bp"].clone(), quote["as"].clone()),
            (5.5.into(), 20.into())
        );
        assert_eq!(Feed::Opra.downgrade(), Some(Feed::Indicative));
        assert!(Feed::Indicative.path().ends_with("/v1beta1/indicative"));
    }

    #[test]
    fn backoff_grows_exponentially_at_first() {
        assert_eq!(backoff(1), BASE_BACKOFF);
        assert_eq!(backoff(2), Duration::from_millis(2000));
        assert_eq!(backoff(3), Duration::from_millis(4000));
        assert_eq!(backoff(4), Duration::from_millis(8000));
        assert_eq!(backoff(5), Duration::from_millis(16000));
        // After cap.
        assert_eq!(backoff(6), MAX_BACKOFF);
        assert_eq!(backoff(15), MAX_BACKOFF);
    }

    #[test]
    fn a_stable_session_restarts_the_backoff() {
        assert_eq!(next_attempt(7, STABLE_SESSION), 1);
        assert_eq!(
            next_attempt(7, STABLE_SESSION - Duration::from_millis(1)),
            8
        );
        assert_eq!(next_attempt(u32::MAX, Duration::ZERO), u32::MAX);
    }

    #[tokio::test]
    async fn an_ended_core_refuses_bar_holders() {
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        core.end("x".into());
        assert_eq!(
            core.hold_bars("AAPL".into()).await.err().as_deref(),
            Some("x")
        );
    }

    /// Every bar event `rx` holds now, as `(time, o, h, l, c, v, is_closed)`.
    fn drained(
        rx: &mut broadcast::Receiver<BarEvent>,
    ) -> Vec<(i64, f64, f64, f64, f64, f64, bool)> {
        let f = |d: Decimal| px::to_f64(d);
        let mut out = Vec::new();
        while let Ok(event) = rx.try_recv() {
            let BarEvent::Live(snap) = event else {
                panic!("not a live bar: {event:?}");
            };
            let b = snap.bar;
            out.push((
                b.time,
                f(b.open),
                f(b.high),
                f(b.low),
                f(b.close),
                f(b.volume),
                snap.is_closed,
            ));
        }
        out
    }

    /// One frame's envelopes through the socket's own handler.
    async fn hear(core: &Arc<LiveCore>, json: &str) {
        let envs: Vec<serde_json::Value> = serde_json::from_str(json).unwrap();
        handle_envelopes(core, envs).await.expect("handled");
    }

    fn stock_trade(at: &str, price: f64, size: u64) -> String {
        format!(
            r#"[{{"T":"t","S":"AAPL","t":"2026-10-20T14:31:{at}Z","x":"V","p":{price},"s":{size},"c":["@"],"z":"C"}}]"#
        )
    }

    fn coin_trade(minute: u32, at: &str, price: f64, size: &str) -> String {
        format!(
            r#"[{{"T":"t","S":"BTC/USD","t":"2026-10-20T14:{minute}:{at}Z","p":{price},"s":{size},"i":7,"tks":"B"}}]"#
        )
    }

    fn coin_quote(minute: u32, at: &str, bid: f64, ask: f64) -> String {
        format!(
            r#"[{{"T":"q","S":"BTC/USD","t":"2026-10-20T14:{minute}:{at}Z","bp":{bid},"bs":1.0,"ap":{ask},"as":1.0}}]"#
        )
    }

    fn coin_bar(minute: u32, close: f64) -> String {
        format!(
            r#"[{{"T":"b","S":"BTC/USD","o":100.0,"h":102.0,"l":99.0,"c":{close},"v":0.5,"t":"2026-10-20T14:{minute}:00Z","n":3,"vw":100.5}}]"#
        )
    }

    /// A pair's core with the bar for 14:30 heard, the minute before the
    /// tests' first.
    async fn seeded() -> (Arc<LiveCore>, broadcast::Receiver<BarEvent>) {
        let core =
            Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()).beside(Feed::Crypto));
        let mut rx = core.hold_bars("BTC/USD".into()).await.expect("held");
        hear(&core, &coin_bar(30, 100.0)).await;
        assert_eq!(drained(&mut rx).len(), 1, "the seed bar");
        (core, rx)
    }

    /// 2026-10-20T14:31:00Z, the stock trades' minute.
    const AAPL_MINUTE: i64 = 1_792_506_660;

    /// A stock print moves the minute it lands in, sent forming: the chart's
    /// candle moves between closes instead of once a minute.
    #[tokio::test(start_paused = true)]
    async fn a_stock_trade_moves_the_forming_minute() {
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        let mut rx = core.hold_bars("AAPL".into()).await.expect("held");
        hear(&core, &stock_trade("05", 100.0, 100)).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &stock_trade("20", 101.0, 200)).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &stock_trade("40", 99.5, 50)).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m, 100.0, 100.0, 100.0, 100.0, 100.0, false),
                (m, 100.0, 101.0, 100.0, 101.0, 300.0, false),
                (m, 100.0, 101.0, 99.5, 99.5, 350.0, false),
            ]
        );
    }

    /// The next minute's first print seals the last one closed, then forms its
    /// own; a print for the sealed minute after that moves nothing.
    #[tokio::test(start_paused = true)]
    async fn a_stock_minute_seals_and_a_late_print_is_dropped() {
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        let mut rx = core.hold_bars("AAPL".into()).await.expect("held");
        hear(&core, &stock_trade("05", 100.0, 100)).await;
        hear(&core, r#"[{"T":"t","S":"AAPL","t":"2026-10-20T14:32:01Z","x":"V","p":102.0,"s":10,"c":["@"],"z":"C"}]"#).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &stock_trade("59", 90.0, 999)).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m, 100.0, 100.0, 100.0, 100.0, 100.0, false),
                (m, 100.0, 100.0, 100.0, 100.0, 100.0, true),
                (m + 60, 102.0, 102.0, 102.0, 102.0, 10.0, false),
            ]
        );
    }

    /// A pair's trades and quote midpoints fold to the same OHLC as the vendor's
    /// closed bar, including a trade-less minute whose bar is quote midpoints alone.
    #[tokio::test(start_paused = true)]
    async fn a_crypto_forming_bar_folds_quote_midpoints_to_match_the_closed_bar() {
        assert!(Feed::Crypto.bar_channels().contains(&Channel::Quotes));
        let (core, mut rx) = seeded().await;
        // Minute 31: trades + quote midpoints fold to o=100, h=102, l=99, c=101, v=0.5.
        hear(&core, &coin_quote(31, "01", 99.5, 100.5)).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &coin_trade(31, "15", 101.0, "0.2")).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &coin_quote(31, "30", 101.5, 102.5)).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &coin_quote(31, "40", 98.5, 99.5)).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &coin_trade(31, "45", 100.5, "0.3")).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &coin_quote(31, "50", 0.0, 105.0)).await;
        hear(&core, &coin_quote(31, "55", 100.5, 101.5)).await;
        hear(&core, &coin_bar(31, 101.0)).await;
        let frames = drained(&mut rx);
        let closed = frames.last().copied().expect("closed bar");
        let forming = frames
            .iter()
            .rev()
            .find(|f| !f.6)
            .copied()
            .expect("forming bar");
        assert!(closed.6);
        assert_eq!(
            (
                forming.0, forming.1, forming.2, forming.3, forming.4, forming.5
            ),
            (closed.0, closed.1, closed.2, closed.3, closed.4, closed.5),
        );

        // Minute 32: quotes alone (no trades) still form and match a zero-volume vendor bar.
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &coin_quote(32, "05", 101.0, 103.0)).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &coin_quote(32, "40", 102.0, 104.0)).await;
        hear(
            &core,
            r#"[{"T":"b","S":"BTC/USD","o":102.0,"h":103.0,"l":102.0,"c":103.0,"v":0,"t":"2026-10-20T14:32:00Z","n":0,"vw":0}]"#,
        )
        .await;
        let frames = drained(&mut rx);
        let closed = frames.last().copied().expect("closed zero-vol bar");
        let forming = frames
            .iter()
            .rev()
            .find(|f| !f.6)
            .copied()
            .expect("forming zero-vol bar");
        assert!(closed.6);
        assert_eq!(
            (
                forming.0, forming.1, forming.2, forming.3, forming.4, forming.5
            ),
            (closed.0, closed.1, closed.2, closed.3, closed.4, closed.5),
        );
    }

    /// A pair's trades form its minute on the crypto socket, fractional sizes
    /// summed as sent; the vendor's bar seals it and is what closes.
    #[tokio::test(start_paused = true)]
    async fn a_crypto_trade_forms_the_minute_and_the_vendor_bar_seals_it() {
        assert!(Feed::Crypto.bar_channels().contains(&Channel::Trades));
        let (core, mut rx) = seeded().await;
        hear(&core, &coin_trade(31, "05.5", 100.5, "0.0001")).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &coin_trade(31, "30", 101.25, "0.00025")).await;
        hear(&core, &coin_bar(31, 101.0)).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m, 100.5, 100.5, 100.5, 100.5, 0.0001, false),
                (m, 100.5, 101.25, 100.5, 101.25, 0.00035, false),
                (m, 100.0, 102.0, 99.0, 101.0, 0.5, true),
            ]
        );
    }

    /// A trade of the next minute heard before the last one's bar forms that
    /// minute at once, never held for the bar (2026-10-21: a held bar reads
    /// as lag); the bar lands after it, closed, and a trade for the sealed
    /// minute is dropped.
    #[tokio::test(start_paused = true)]
    async fn a_crypto_trade_for_a_sealed_minute_is_dropped() {
        let (core, mut rx) = seeded().await;
        hear(&core, &coin_trade(31, "05", 100.0, "0.1")).await;
        hear(&core, &coin_trade(32, "00.2", 103.0, "0.2")).await;
        hear(&core, &coin_bar(31, 101.0)).await;
        hear(&core, &coin_trade(31, "59.9", 999.0, "5")).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &coin_trade(32, "10", 104.0, "0.3")).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m, 100.0, 100.0, 100.0, 100.0, 0.1, false),
                (m + 60, 103.0, 103.0, 103.0, 103.0, 0.2, false),
                (m, 100.0, 102.0, 99.0, 101.0, 0.5, true),
                (m + 60, 103.0, 104.0, 103.0, 104.0, 0.5, false),
            ]
        );
    }

    /// Prints closer than [`FORMING_EVERY`] are one frame, the latest, sent
    /// by the session's tick.
    #[tokio::test(start_paused = true)]
    async fn prints_inside_the_throttle_are_one_frame_on_the_tick() {
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        let mut rx = core.hold_bars("AAPL".into()).await.expect("held");
        hear(&core, &stock_trade("05", 100.0, 100)).await;
        hear(&core, &stock_trade("05.1", 101.0, 100)).await;
        hear(&core, &stock_trade("05.2", 100.5, 100)).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![(m, 100.0, 100.0, 100.0, 100.0, 100.0, false)]
        );
        release_forming(&core).await;
        assert!(drained(&mut rx).is_empty(), "held inside the throttle");
        tokio::time::advance(FORMING_EVERY).await;
        release_forming(&core).await;
        release_forming(&core).await;
        assert_eq!(
            drained(&mut rx),
            vec![(m, 100.0, 101.0, 100.0, 100.5, 300.0, false)]
        );
    }

    /// A pair's last bar running past the grace delays nothing: the next
    /// minute forms as its trades come, and the late bar is still the close,
    /// sent alone when it lands.
    #[tokio::test(start_paused = true)]
    async fn a_late_crypto_bar_delays_nothing() {
        let (core, mut rx) = seeded().await;
        hear(&core, &coin_trade(31, "05", 100.0, "0.1")).await;
        hear(&core, &coin_trade(32, "00.2", 103.0, "0.2")).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m, 100.0, 100.0, 100.0, 100.0, 0.1, false),
                (m + 60, 103.0, 103.0, 103.0, 103.0, 0.2, false),
            ]
        );
        tokio::time::advance(crate::forming::BAR_GRACE * 3).await;
        release_forming(&core).await;
        hear(&core, &coin_trade(32, "20", 104.0, "0.3")).await;
        release_forming(&core).await;
        assert_eq!(
            drained(&mut rx),
            vec![(m + 60, 103.0, 104.0, 103.0, 104.0, 0.5, false)],
            "past the grace, still sent"
        );
        hear(&core, &coin_bar(31, 101.0)).await;
        release_forming(&core).await;
        assert_eq!(
            drained(&mut rx),
            vec![(m, 100.0, 102.0, 99.0, 101.0, 0.5, true)]
        );
    }

    /// A print the throttle holds is sent before the next minute replaces its
    /// fold: a pair's minute is sealed by the vendor's midpoint bar, so a lost
    /// low (94 here) may never reach an exit any other way.
    #[tokio::test(start_paused = true)]
    async fn a_held_print_goes_out_before_the_next_minute_forms() {
        let (core, mut rx) = seeded().await;
        hear(&core, &coin_trade(31, "00", 100.0, "0.1")).await;
        tokio::time::advance(Duration::from_millis(100)).await;
        hear(&core, &coin_trade(31, "59", 94.0, "0.1")).await;
        tokio::time::advance(Duration::from_millis(100)).await;
        hear(&core, &coin_trade(32, "00", 96.0, "0.1")).await;
        tokio::time::advance(Duration::from_millis(100)).await;
        release_forming(&core).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m, 100.0, 100.0, 100.0, 100.0, 0.1, false),
                (m, 100.0, 100.0, 94.0, 94.0, 0.2, false),
                (m + 60, 96.0, 96.0, 96.0, 96.0, 0.1, false),
            ]
        );
    }

    /// A print the throttle holds is sent before the vendor's bar seals its
    /// minute, and before a redial starts the fold over.
    #[tokio::test(start_paused = true)]
    async fn a_held_print_goes_out_before_the_seal_and_the_redial() {
        let (core, mut rx) = seeded().await;
        hear(&core, &coin_trade(31, "00", 100.0, "0.1")).await;
        tokio::time::advance(Duration::from_millis(100)).await;
        hear(&core, &coin_trade(31, "30", 94.0, "0.1")).await;
        hear(&core, &coin_bar(31, 101.0)).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m, 100.0, 100.0, 100.0, 100.0, 0.1, false),
                (m, 100.0, 100.0, 94.0, 94.0, 0.2, false),
                (m, 100.0, 102.0, 99.0, 101.0, 0.5, true),
            ]
        );
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &coin_trade(32, "00", 100.0, "0.1")).await;
        tokio::time::advance(Duration::from_millis(100)).await;
        hear(&core, &coin_trade(32, "10", 93.0, "0.1")).await;
        reset_aggregators(&core).await;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m + 60, 100.0, 100.0, 100.0, 100.0, 0.1, false),
                (m + 60, 100.0, 100.0, 93.0, 93.0, 0.2, false),
            ]
        );
    }

    /// A redial starts the fold over but keeps what was sealed: a print for a
    /// minute closed before the drop stays dropped, and the next print forms
    /// its minute from itself alone.
    #[tokio::test(start_paused = true)]
    async fn a_redial_keeps_the_sealed_minute_dropped() {
        let (core, mut rx) = seeded().await;
        hear(&core, &coin_trade(31, "05", 100.0, "0.1")).await;
        hear(&core, &coin_bar(31, 101.0)).await;
        hear(&core, &coin_trade(32, "05", 103.0, "0.1")).await;
        reset_aggregators(&core).await;
        hear(&core, &coin_trade(31, "59", 999.0, "5")).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &coin_trade(32, "40", 105.0, "0.2")).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m, 100.0, 100.0, 100.0, 100.0, 0.1, false),
                (m, 100.0, 102.0, 99.0, 101.0, 0.5, true),
                (m + 60, 103.0, 103.0, 103.0, 103.0, 0.1, false),
                (m + 60, 105.0, 105.0, 105.0, 105.0, 0.2, false),
            ]
        );
    }

    /// After a quiet minute a pair's next print forms at once; the quiet
    /// minute's bar lands after it, closed.
    #[tokio::test(start_paused = true)]
    async fn a_crypto_minute_after_a_quiet_one_forms_before_its_bar() {
        let (core, mut rx) = seeded().await;
        hear(&core, &coin_trade(31, "05", 100.0, "0.1")).await;
        hear(&core, &coin_bar(31, 101.0)).await;
        hear(&core, &coin_trade(33, "00.5", 103.0, "0.2")).await;
        hear(&core, &coin_bar(32, 101.5)).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m, 100.0, 100.0, 100.0, 100.0, 0.1, false),
                (m, 100.0, 102.0, 99.0, 101.0, 0.5, true),
                (m + 120, 103.0, 103.0, 103.0, 103.0, 0.2, false),
                (m + 60, 100.0, 102.0, 99.0, 101.5, 0.5, true),
            ]
        );
    }

    /// A pair's first print after subscribing forms its minute at once; the
    /// bar before it, which may already be on the wire, lands after it.
    #[tokio::test(start_paused = true)]
    async fn the_first_crypto_minute_forms_before_the_bar_before_it() {
        let core =
            Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()).beside(Feed::Crypto));
        let mut rx = core.hold_bars("BTC/USD".into()).await.expect("held");
        hear(&core, &coin_trade(31, "00.2", 100.0, "0.1")).await;
        hear(&core, &coin_bar(30, 99.5)).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m, 100.0, 100.0, 100.0, 100.0, 0.1, false),
                (m - 60, 100.0, 102.0, 99.0, 99.5, 0.5, true),
            ]
        );
    }

    /// A stock's bars hold its `trades` on the overnight socket too, which asks
    /// BOATS first and Alpaca's `overnight` on a 409, and lets go with them.
    #[tokio::test]
    async fn an_equity_symbol_holds_the_overnight_tapes_trades() {
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        let night = core.night.clone().expect("the equity tape has a night");
        assert_eq!(night.feed, Feed::Boats);
        assert!(Feed::Boats.path().ends_with("/v1beta1/boats"));
        assert_eq!(Feed::Boats.downgrade(), Some(Feed::Overnight));
        assert!(Feed::Overnight.path().ends_with("/v1beta1/overnight"));
        assert_eq!(Feed::Overnight.downgrade(), None);
        assert_eq!(Feed::Overnight.bar_channels(), &[Channel::Trades]);

        let _bars = core.hold_bars("AAPL".into()).await.expect("held");
        let _again = core.hold_bars("AAPL".into()).await.expect("held");
        assert_eq!(
            controls(&night).await,
            vec![(true, Channel::Trades, "AAPL".into())]
        );
        core.unsubscribe("AAPL").await;
        assert_eq!(
            controls(&night).await,
            vec![(false, Channel::Trades, "AAPL".into())]
        );
    }

    /// The overnight socket's prints move the same symbol's minute the day
    /// tape forms, on the one bar channel.
    #[tokio::test(start_paused = true)]
    async fn the_overnight_tapes_trades_form_the_same_minutes() {
        let core = Arc::new(LiveCore::new(crate::test_login(), STREAM_URL.into()));
        let night = core.night.clone().expect("the equity tape has a night");
        let mut rx = core.hold_bars("AAPL".into()).await.expect("held");
        hear(&night, &stock_trade("05", 100.0, 100)).await;
        tokio::time::advance(Duration::from_millis(300)).await;
        hear(&core, &stock_trade("20", 101.0, 200)).await;
        let m = AAPL_MINUTE;
        assert_eq!(
            drained(&mut rx),
            vec![
                (m, 100.0, 100.0, 100.0, 100.0, 100.0, false),
                (m, 100.0, 101.0, 100.0, 101.0, 300.0, false),
            ]
        );
    }

    /// A socket that answers the handshake and then says nothing (a half-open
    /// connection after sleep or a network change) is redialled.
    #[tokio::test]
    async fn a_silent_socket_is_redialled() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("ws://{}", listener.local_addr().unwrap());
        let core = Arc::new(LiveCore::new(crate::test_login(), host));
        let rx = core.control_rx.lock().await.take().unwrap();
        tokio::spawn(ws_main_loop(core.clone(), rx, Duration::from_millis(300)));

        let (tcp, _) = listener.accept().await.unwrap();
        let mut silent = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let success = |msg: &str| Message::text(format!(r#"[{{"T":"success","msg":"{msg}"}}]"#));
        silent.send(success("connected")).await.unwrap();
        silent.next().await.unwrap().unwrap();
        silent.send(success("authenticated")).await.unwrap();

        // Past this a wait is a hang, not a slow machine.
        let redial = tokio::time::timeout(Duration::from_secs(60), listener.accept()).await;
        assert!(redial.is_ok(), "a silent socket is redialled");
        drop(silent);
    }

    /// The overnight socket dials with a symbol held from 20:00 ET to 04:00 ET
    /// and its late trades' quarter hour, the nights before a session day only.
    #[test]
    fn the_overnight_socket_dials_only_at_night() {
        let at = |s: &str| s.parse::<jiff::Timestamp>().expect("an instant");
        for (instant, want) in [
            ("2026-11-04T03:00:00Z", true),  // Tue 22:00 ET
            ("2026-11-04T09:10:00Z", true),  // Wed 04:10 ET, the tail
            ("2026-11-04T09:15:00Z", false), // Wed 04:15 ET
            ("2026-11-04T15:00:00Z", false), // Wed 10:00 ET
            ("2026-11-04T00:59:00Z", false), // Tue 19:59 ET
            ("2026-11-07T17:00:00Z", false), // Sat 12:00 ET
            ("2026-11-07T02:00:00Z", false), // Fri 21:00 ET
            ("2026-11-26T03:00:00Z", false), // the eve of Thanksgiving
        ] {
            assert_eq!(dials_at_night(true, at(instant)), want, "{instant}");
        }
        assert!(!dials_at_night(false, at("2026-11-04T03:00:00Z")));
    }
}
