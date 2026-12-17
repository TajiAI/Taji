//! dxLink on the md socket: the frames the web app sends, one connection's
//! handshake, and the rows it answers.
//!
//! The protocol is dxFeed's; every frame
//! here is one the web app sent in the 2026-11-04 HAR, `Greeks`, `Summary`,
//! `Configuration`, `Underlying` and `Series` in the 2026-12-03 one. One `FEED` channel per event
//! kind, data `FULL` (an object per row, keyed by field), the server
//! aggregating at 250 ms, `Greeks` and `Configuration` at 1 s. A number the vendor has none for is the string
//! `"NaN"`, read as absent.

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::egress::{self, SendError, Ws};
use taji_plugin::vendor::brokerage::{BrokerageError, InstrumentClass};
use taji_plugin::vendor::types::{OHLCV, Timeframe, px};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;

use super::client::{DXLINK_TOKEN, SPENT, WebClient};

/// The dxLink version the web app names (`0.1-DXF-JS/0.5.1`).
const VERSION: &str = "0.1-DXF-JS/0.5.1";

/// Seconds either side may stay silent; a [`keepalive`] goes at half.
pub const KEEPALIVE_SECS: u64 = 60;

/// The `acceptKeepaliveTimeout` [`setup`] sends: a socket this long without a
/// frame of any kind is dead (a half-open TCP sends nothing and no error).
pub const SILENCE: Duration = Duration::from_secs(KEEPALIVE_SECS);

/// How long the socket may take to answer one handshake step.
pub(super) const HANDSHAKE: Duration = Duration::from_secs(10);

/// `AUTH_STATE UNAUTHORIZED` comes once before `AUTHORIZED`; only one that
/// stands this long refuses the token.
const AUTHORIZING: Duration = Duration::from_secs(5);

/// The event kinds Taji reads, one `FEED` channel each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Quote,
    Trade,
    /// A print outside regular hours.
    TradeEth,
    Candle,
    /// `Candle` snapshots for history reads, on a channel of their own: a
    /// row on it never reaches a live consumer of the same `eventSymbol`.
    History,
    /// One order of a book ([`Entry::source`]): the book is the hub's to keep.
    Order,
    /// An option's IV and greeks, dxFeed's Black-Scholes.
    Greeks,
    /// A day's open, high, low and close, an option's open interest.
    Summary,
    /// An underlying's option statistics ([`Entry::optstat`]), one row its
    /// whole snapshot, the figures in its `attachment`.
    Configuration,
    /// An underlying's 30-day IV and its day's call and put volume.
    Underlying,
    /// The IV of each option expiration.
    Series,
}

impl Kind {
    pub const ALL: [Self; 11] = [
        Self::Quote,
        Self::Trade,
        Self::TradeEth,
        Self::Candle,
        Self::History,
        Self::Order,
        Self::Greeks,
        Self::Summary,
        Self::Configuration,
        Self::Underlying,
        Self::Series,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Quote => "Quote",
            Self::Trade => "Trade",
            Self::TradeEth => "TradeETH",
            Self::Candle | Self::History => "Candle",
            Self::Order => "Order",
            Self::Greeks => "Greeks",
            Self::Summary => "Summary",
            Self::Configuration => "Configuration",
            Self::Underlying => "Underlying",
            Self::Series => "Series",
        }
    }

    /// A row's kind by its `eventType`: a `Candle` row is [`Kind::Candle`]
    /// whatever its channel.
    #[must_use]
    pub fn of_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The kind whose channel `channel` is.
    #[must_use]
    pub fn on(channel: u64) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.channel() == channel)
    }

    /// The kind's channel: odd, as the client's are.
    #[must_use]
    pub const fn channel(self) -> u64 {
        match self {
            Self::Quote => 1,
            Self::Trade => 3,
            Self::TradeEth => 5,
            Self::Candle => 7,
            Self::History => 9,
            Self::Order => 11,
            Self::Greeks => 13,
            Self::Summary => 15,
            Self::Configuration => 17,
            Self::Underlying => 19,
            Self::Series => 21,
        }
    }

    /// The fields asked: the web app's, a print's `size`, and a Summary's
    /// `dayId` and close type.
    const fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Quote => &[
                "askPrice",
                "askSize",
                "askTime",
                "bidPrice",
                "bidSize",
                "bidTime",
                "eventSymbol",
                "eventType",
            ],
            Self::Trade | Self::TradeEth => &[
                "price",
                "size",
                "dayVolume",
                "eventSymbol",
                "eventType",
                "time",
            ],
            Self::Candle | Self::History => &[
                "close",
                "eventFlags",
                "eventSymbol",
                "eventType",
                "eventTime",
                "high",
                "impVolatility",
                "low",
                "open",
                "openInterest",
                "time",
                "volume",
                "vwap",
                "sequence",
                "count",
            ],
            Self::Order => &[
                "eventFlags",
                "eventSymbol",
                "eventType",
                "index",
                "side",
                "sequence",
                "price",
                "size",
                "time",
            ],
            Self::Greeks => &[
                "delta",
                "eventSymbol",
                "eventType",
                "gamma",
                "volatility",
                "rho",
                "theta",
                "time",
                "vega",
            ],
            Self::Summary => &[
                "dayClosePrice",
                "dayLowPrice",
                "dayOpenPrice",
                "dayHighPrice",
                "eventSymbol",
                "eventType",
                "prevDayClosePrice",
                "prevDayVolume",
                "openInterest",
                "dayId",
                "dayClosePriceType",
            ],
            Self::Configuration => &["eventSymbol", "eventType", "attachment"],
            Self::Underlying => &[
                "callVolume",
                "eventSymbol",
                "eventType",
                "putVolume",
                "time",
                "volatility",
            ],
            Self::Series => &["eventSymbol", "eventType", "expiration", "volatility"],
        }
    }

    /// The server's aggregation period in seconds.
    const fn aggregation(self) -> f64 {
        match self {
            Self::Greeks | Self::Configuration => 1.0,
            _ => 0.25,
        }
    }
}

/// The attribute naming a futures root's stitched series, on its candles and
/// its prints alike (the 2026-11-05 HAR).
pub const ROOT_SERIES: &str = "cfmc=category";

/// What a symbol's candles are asked as: an instrument of its class, or a
/// futures root's continuous series (`/MNQ:XCME`), the web app's chart of a front.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Series {
    Instrument(InstrumentClass),
    FuturesRoot,
}

impl Series {
    #[must_use]
    pub const fn class(self) -> InstrumentClass {
        match self {
            Self::Instrument(class) => class,
            Self::FuturesRoot => InstrumentClass::Future,
        }
    }
}

/// One subscription entry. A candle's carries the `fromTime` and
/// `instrumentType` it was added with, which its `remove` must repeat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub symbol: String,
    pub candle: Option<(i64, &'static str)>,
    /// An `Order`'s book: without one the server sends no orders, and a
    /// `remove` must repeat it.
    pub source: Option<&'static str>,
}

impl Entry {
    #[must_use]
    pub fn new(kind: Kind, symbol: impl Into<String>) -> Self {
        Self {
            kind,
            symbol: symbol.into(),
            candle: None,
            source: None,
        }
    }

    /// `root`'s option statistics (`SPX{type=optstat}`), `root` its bare
    /// spelling.
    #[must_use]
    pub fn optstat(root: &str) -> Self {
        Self::new(Kind::Configuration, format!("{root}{{type=optstat}}"))
    }

    /// `symbol`'s book off `source` (`NTV`, `AGGREGATE`, `GLBX`).
    #[must_use]
    pub fn order(symbol: impl Into<String>, source: &'static str) -> Self {
        Self {
            source: Some(source),
            ..Self::new(Kind::Order, symbol)
        }
    }

    /// `symbol`'s `timeframe` candles from `from_ms` (epoch ms), as `series`
    /// is asked for them; `None` for a period or a class not served.
    #[must_use]
    pub fn candles(
        symbol: &str,
        series: Series,
        timeframe: Timeframe,
        from_ms: i64,
    ) -> Option<Self> {
        Some(Self {
            kind: Kind::Candle,
            symbol: format!("{symbol}{}", candle_suffix(series, timeframe)?),
            candle: Some((from_ms, instrument_type(series)?)),
            source: None,
        })
    }

    /// The entry as a `FEED_SUBSCRIPTION` carries it.
    #[must_use]
    pub fn json(&self) -> Value {
        let mut entry = json!({"type": self.kind.name(), "symbol": self.symbol});
        if let Some(source) = self.source {
            entry["source"] = source.into();
        }
        if let Some((from_ms, instrument)) = self.candle {
            entry["fromTime"] = from_ms.into();
            entry["instrumentType"] = instrument.into();
        }
        entry
    }
}

/// A candle symbol's attributes: the period, one minute `=m` as the web app asks it
/// on both live and history (`=1m` answers no row, measured 2026-11-06), an
/// equity's, an index's or a future's intraday `tho=false` (every session),
/// and `a=m`, periods aligned to midnight (the 2026-11-05 HAR). A futures
/// root's is the web app's frame on every period, daily too:
/// `tho=false,a=m,cfmc=category`. A crypto pair's trades 24/7: no `tho`. No
/// `price`: dxFeed's default is `last`.
fn candle_suffix(series: Series, timeframe: Timeframe) -> Option<String> {
    let period = match timeframe {
        Timeframe::OneMinute => "m",
        Timeframe::FiveMinute => "5m",
        Timeframe::ThirtyMinute => "30m",
        Timeframe::OneHour => "h",
        Timeframe::FourHour => "4h",
        Timeframe::Daily => "d",
        _ => return None,
    };
    let class = match series {
        Series::FuturesRoot => {
            return Some(format!("{{={period},tho=false,a=m,{ROOT_SERIES}}}"));
        }
        Series::Instrument(class) => class,
    };
    let every_session = timeframe.is_intraday()
        && matches!(
            class,
            InstrumentClass::Equity | InstrumentClass::Index | InstrumentClass::Future
        );
    let hours = if every_session { ",tho=false" } else { "" };
    Some(format!("{{={period}{hours},a=m}}"))
}

/// A candle entry's `instrumentType`, `None` for a class the socket charts
/// none of: `equity`, `option`, `crypto` and a root's `futures_product` are
/// the web app's; `index` and a dated contract's `future` the socket answers too.
const fn instrument_type(series: Series) -> Option<&'static str> {
    match series {
        Series::FuturesRoot => Some("futures_product"),
        Series::Instrument(InstrumentClass::Equity) => Some("equity"),
        Series::Instrument(InstrumentClass::Option) => Some("option"),
        Series::Instrument(InstrumentClass::Index) => Some("index"),
        Series::Instrument(InstrumentClass::Future) => Some("future"),
        Series::Instrument(InstrumentClass::Crypto) => Some("crypto"),
        Series::Instrument(InstrumentClass::FutureOption | InstrumentClass::Forex) => None,
    }
}

#[must_use]
pub fn setup() -> Value {
    json!({
        "type": "SETUP",
        "channel": 0,
        "version": VERSION,
        "keepaliveTimeout": KEEPALIVE_SECS,
        "acceptKeepaliveTimeout": KEEPALIVE_SECS,
    })
}

#[must_use]
pub fn auth(token: &str) -> Value {
    json!({"type": "AUTH", "channel": 0, "token": token})
}

#[must_use]
pub fn keepalive() -> Value {
    json!({"type": "KEEPALIVE", "channel": 0})
}

#[must_use]
pub fn channel_request(kind: Kind) -> Value {
    json!({
        "type": "CHANNEL_REQUEST",
        "channel": kind.channel(),
        "service": "FEED",
        "parameters": {"contract": "AUTO"},
    })
}

#[must_use]
pub fn feed_setup(kind: Kind) -> Value {
    json!({
        "type": "FEED_SETUP",
        "channel": kind.channel(),
        "acceptAggregationPeriod": kind.aggregation(),
        "acceptEventFields": {kind.name(): kind.fields()},
    })
}

/// One `FEED_SUBSCRIPTION` on `kind`'s channel; `reset` drops whatever the
/// channel held first.
#[must_use]
pub fn subscription(kind: Kind, add: &[Entry], remove: &[Entry], reset: bool) -> Value {
    let mut frame = json!({"type": "FEED_SUBSCRIPTION", "channel": kind.channel()});
    if reset {
        frame["reset"] = true.into();
    }
    if !add.is_empty() {
        frame["add"] = add.iter().map(Entry::json).collect();
    }
    if !remove.is_empty() {
        frame["remove"] = remove.iter().map(Entry::json).collect();
    }
    frame
}

/// A server frame, as far as a session acts on it.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// `FEED_DATA` rows, `FULL` objects, and the channel they came on.
    Rows {
        channel: u64,
        rows: Vec<Value>,
    },
    Keepalive,
    /// `AUTH_STATE`: `true` for `AUTHORIZED`.
    Authorized(bool),
    Opened(u64),
    /// `CHANNEL_CLOSED`: the server ended the channel.
    Closed(u64),
    Error {
        channel: u64,
        words: String,
    },
    /// Anything else (`SETUP`, …).
    Other,
}

/// One text frame. A frame that is not a JSON object is [`Frame::Other`].
#[must_use]
pub fn frame(text: &str) -> Frame {
    let Ok(frame) = serde_json::from_str::<Value>(text) else {
        return Frame::Other;
    };
    let channel = frame["channel"].as_u64().unwrap_or_default();
    match frame["type"].as_str().unwrap_or_default() {
        "FEED_DATA" => Frame::Rows {
            channel,
            rows: frame["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| row.is_object())
                .cloned()
                .collect(),
        },
        "KEEPALIVE" => Frame::Keepalive,
        "AUTH_STATE" => Frame::Authorized(frame["state"] == "AUTHORIZED"),
        "CHANNEL_OPENED" => Frame::Opened(channel),
        "CHANNEL_CLOSED" => Frame::Closed(channel),
        "ERROR" => Frame::Error {
            channel,
            words: format!(
                "{}: {}",
                frame["error"].as_str().unwrap_or_default(),
                frame["message"].as_str().unwrap_or_default()
            ),
        },
        _ => Frame::Other,
    }
}

/// A row's `eventType` and `eventSymbol`.
#[must_use]
pub fn keyed(row: &Value) -> Option<(Kind, &str)> {
    Some((
        Kind::of_name(row["eventType"].as_str()?)?,
        row["eventSymbol"].as_str()?,
    ))
}

/// A row's dxFeed `eventFlags`, as a snapshot reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Flags(u64);

impl Flags {
    const PENDING: u64 = 0x01;
    const REMOVE: u64 = 0x02;
    const BEGIN: u64 = 0x04;
    const END: u64 = 0x08;
    const SNIP: u64 = 0x10;

    #[must_use]
    pub fn of(row: &Value) -> Self {
        Self(row["eventFlags"].as_u64().unwrap_or_default())
    }

    /// The snapshot begins here: what was collected before it is void.
    #[must_use]
    pub const fn begins(self) -> bool {
        self.0 & Self::BEGIN != 0
    }

    /// The snapshot's last row, snipped or not.
    #[must_use]
    pub const fn closes(self) -> bool {
        self.0 & (Self::END | Self::SNIP) != 0
    }

    /// A transaction's row but its last.
    #[must_use]
    pub const fn pending(self) -> bool {
        self.0 & Self::PENDING != 0
    }

    /// The snapshot is whole: its last row, with nothing pending.
    #[must_use]
    pub const fn ends(self) -> bool {
        self.closes() && !self.pending()
    }

    /// It ended at the vendor's reach, not the read's start.
    #[must_use]
    pub const fn snipped(self) -> bool {
        self.0 & Self::SNIP != 0
    }

    /// A removal or an end marker: no bar.
    #[must_use]
    pub const fn sentinel(self) -> bool {
        self.0 & Self::REMOVE != 0
    }
}

/// A `Candle` row: the instrument's symbol (the attributes cut off), and its
/// bar, `None` for a removal or the snapshot's end marker (`NaN` prices).
/// `eventTime` is always 0 here, so the bar's start is `time`.
#[must_use]
pub fn candle(row: &Value) -> Option<(&str, Option<OHLCV>)> {
    let (Kind::Candle, symbol) = keyed(row)? else {
        return None;
    };
    let symbol = symbol.split_once('{').map_or(symbol, |(base, _)| base);
    Some((
        symbol,
        (!Flags::of(row).sentinel()).then(|| bar(row)).flatten(),
    ))
}

/// A candle's bar. A mark candle's or an index's volume is `NaN`, read as 0
/// as Massive's index bars are; a negative one is no bar.
fn bar(row: &Value) -> Option<OHLCV> {
    let volume = px::from_json(&row["volume"]).unwrap_or_default();
    let volume = px::count("robinhood-web", volume, false)
        .map_err(|e| log::warn!("{e}"))
        .ok()?;
    Some(OHLCV {
        time: row["time"].as_i64()?.div_euclid(1000),
        open: px::from_json(&row["open"])?,
        high: px::from_json(&row["high"])?,
        low: px::from_json(&row["low"])?,
        close: px::from_json(&row["close"])?,
        volume,
        vwap: px::from_json(&row["vwap"]),
        trade_count: px::from_json(&row["count"]).filter(|n| !n.is_zero()),
        ..OHLCV::default()
    })
}

/// Why a connection ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lost {
    /// A redial may cure it.
    Again(String),
    /// None will: the sign-in is spent ([`SPENT`]) or the venue named a socket
    /// off the fence.
    Over(String),
}

impl Lost {
    /// Whether it ended on the spent sign-in.
    #[must_use]
    pub fn spent(&self) -> bool {
        matches!(self, Self::Over(why) if why == SPENT)
    }
}

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Again(why) | Self::Over(why) => f.write_str(why),
        }
    }
}

/// One authorized connection with every [`Kind`]'s channel open, and when
/// it last heard a frame.
pub struct Conn(Ws, Instant);

impl Conn {
    /// Dial, `SETUP`, `AUTH` (its token the login's marker, swapped toward
    /// the dialled host only), and open and set up a channel per kind.
    ///
    /// # Errors
    /// [`Lost::Over`] for a spent sign-in, a socket off the fence or a host
    /// the login was not granted, else [`Lost::Again`].
    pub async fn open(client: &WebClient) -> Result<Self, Lost> {
        let mut socket = client.dial().await.map_err(|e| match e {
            BrokerageError::Auth(why) if why == SPENT => Lost::Over(why),
            BrokerageError::Unsupported(why) => Lost::Over(why),
            e => Lost::Again(e.to_string()),
        })?;
        let lost = |e: SendError| match e {
            SendError::Refused(why) => Lost::Over(why),
            e => Lost::Again(format!("robinhood-web md socket: {e}")),
        };
        (socket.ws().send(Message::text(setup().to_string())).await)
            .map_err(|e| lost(SendError::Socket(e)))?;
        let token = client.login().secret(DXLINK_TOKEN).to_string();
        (socket
            .authenticate(egress::Frame::Json(auth(&token).to_string()))
            .await)
            .map_err(lost)?;
        let mut conn = Self(socket.into_ws(), Instant::now());
        if let Err(lost) = conn.authorized().await {
            client.forget_stream_token().await;
            return Err(lost);
        }
        for kind in Kind::ALL {
            conn.send(&channel_request(kind)).await?;
        }
        let mut opened = Vec::new();
        let deadline = Instant::now() + HANDSHAKE;
        while opened.len() < Kind::ALL.len() {
            match conn.until(deadline).await? {
                Frame::Opened(channel) => opened.push(channel),
                Frame::Error { words, .. } => return Err(Lost::Again(words)),
                _ => {}
            }
        }
        for kind in Kind::ALL {
            conn.send(&feed_setup(kind)).await?;
        }
        Ok(conn)
    }

    /// Wait for `AUTHORIZED`: an `UNAUTHORIZED` gives it [`AUTHORIZING`] more.
    async fn authorized(&mut self) -> Result<(), Lost> {
        let mut deadline = Instant::now() + HANDSHAKE;
        loop {
            match self.until(deadline).await? {
                Frame::Authorized(true) => return Ok(()),
                Frame::Authorized(false) => {
                    deadline = deadline.min(Instant::now() + AUTHORIZING);
                }
                Frame::Error { words, .. } => return Err(Lost::Again(words)),
                _ => {}
            }
        }
    }

    async fn until(&mut self, deadline: Instant) -> Result<Frame, Lost> {
        tokio::time::timeout_at(deadline, self.next())
            .await
            .map_err(|_| Lost::Again("robinhood-web: the md socket's handshake timed out".into()))?
    }

    /// # Errors
    /// The socket would not take it.
    pub async fn send(&mut self, frame: &Value) -> Result<(), Lost> {
        self.0
            .send(Message::text(frame.to_string()))
            .await
            .map_err(|e| Lost::Again(format!("robinhood-web md socket: {e}")))
    }

    /// The next frame; a ping is answered on the way.
    ///
    /// # Errors
    /// The socket ended.
    pub async fn next(&mut self) -> Result<Frame, Lost> {
        loop {
            let message = self
                .0
                .next()
                .await
                .ok_or_else(|| Lost::Again("robinhood-web md socket ended".into()))?
                .map_err(|e| Lost::Again(format!("robinhood-web md socket: {e}")))?;
            self.1 = Instant::now();
            match message {
                Message::Text(text) => return Ok(frame(text.as_str())),
                Message::Ping(p) => self
                    .0
                    .send(Message::Pong(p))
                    .await
                    .map_err(|e| Lost::Again(format!("robinhood-web md socket: {e}")))?,
                Message::Close(c) => {
                    return Err(Lost::Again(format!(
                        "robinhood-web md socket closed: {c:?}"
                    )));
                }
                _ => {}
            }
        }
    }

    #[must_use]
    pub fn heard(&self) -> Instant {
        self.1
    }

    pub async fn close(mut self) {
        let _ = self.0.close(None).await;
    }
}

#[cfg(test)]
mod tests;
