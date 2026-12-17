//! Alpaca Markets `MarketData` provider — REST historical + WS live stream.
//!
//! The consolidated tape or nothing: equity history asks `feed=sip`, a `24h`
//! read adding `boats` for Blue Ocean's night ([`HistoryFeed`]); a snapshot
//! falls to `delayed_sip` and the WS path from `/v2/sip` to `/v2/delayed_sip`
//! on a 409. No single-exchange feed stands in for SIP's hours
//! (`plugins/alpaca/README.md` names it): one exchange is incomplete at any
//! price.
//!
//! Implements `taji_plugin::vendor::brokerage::HistoricalData` for the Alpaca REST surface
//! at `data.alpaca.markets/v2/stocks/{bars,trades}` (an OCC contract's or a
//! crypto pair's bars on their own endpoints, by the symbol's shape) and
//! `LiveStream` for
//! `stream.data.alpaca.markets`. The live path subscribes to the trade
//! channel and aggregates client-side via `AlpacaBarAggregator`
//! (see `aggregator.rs` and `live.rs`); the WS bar channel is NOT used in
//! production (~1s emit lag conflicts with downstream EOD timers).

#![forbid(unsafe_code)]

pub mod aggregator;
pub mod corporate_actions;
pub mod exec;
mod forming;
pub mod link;
pub mod live;
mod offer;
pub mod ratelimit;
pub mod reads;
pub mod source;
pub mod venue;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use chrono::{DateTime, Utc};
use log::{debug, info, warn};
use ratelimit::Sent;
use reqwest::Client;
use rust_decimal::Decimal;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::queue::Kind;
use taji_plugin::vendor::brokerage::traits::{ManyRaw, Raw, RawBars};
use taji_plugin::vendor::brokerage::{
    BrokerageError, EquitySession, HistoricalData, Instrument, InstrumentClass, Subject, Trade,
    private,
};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, px};
use tokio::time::{Duration, sleep};

/// The venue's id: the hub provider, the vault venue and the plugin.
pub const ID: &str = "alpaca";

/// The venue, by the id this plugin registers it under.
pub fn venue() -> taji_plugin::vendor::types::Venue {
    taji_plugin::vendor::types::Venue::register(ID).expect("a venue id")
}

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

/// The plugin a binary composes: `taji::Kernel::new().add(taji_alpaca::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(source::Alpaca::default);
        b.venue(venue::Arm);
        b.auth(link::Auth);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

/// The record's field names for the key pair.
pub const KEY: &str = "key";
pub const SECRET: &str = "secret";
/// The market-data hosts every login on the pair is granted.
pub const HOSTS: &[&str] = &["data.alpaca.markets", "stream.data.alpaca.markets"];

/// A login on a synthetic pair, granted 127.0.0.1 only.
#[cfg(test)]
pub(crate) fn test_login() -> Login {
    taji_plugin::vendor::brokerage::egress::harness::fixed(
        "alpaca",
        &["key"],
        &[(KEY, "k"), (SECRET, "s")],
    )
    .1
}

/// The market-data host.
const DATA_URL: &str = "https://data.alpaca.markets";
const BARS_PATH: &str = "/v2/stocks/bars";
/// `OptionBars` and `CryptoBars`: the same `{bars: {symbol: [...]}}` page as
/// `StockBars`, with no `feed` or `adjustment`.
const OPTION_BARS_PATH: &str = "/v1beta1/options/bars";
/// Crypto data's location: `us-1` (Kraken US), not Alpaca's own venue `us`,
/// which printed BTC/USD once in 3 minutes to `us-1`'s 24 a minute
/// (2026-10-27, `plugins/alpaca/README.md`). Orders still fill on `us`.
pub(crate) const CRYPTO_PATH: &str = "/v1beta3/crypto/us-1";
const TRADES_PATH: &str = "/v2/stocks/trades";
/// The paper trading host. Paper and live keys are separate pairs, so a trading-host read goes
/// to the host of the key it carries.
pub const PAPER_TRADING_URL: &str = "https://paper-api.alpaca.markets";
/// The live trading host.
pub const LIVE_TRADING_URL: &str = "https://api.alpaca.markets";
/// Under the 70–75 s every Alpaca REST host closes an idle connection after
/// (`plugins/alpaca/README.md`).
pub const WARM_EVERY: Duration = Duration::from_secs(60);
const MAX_RETRIES: u32 = 5;
const BARS_PER_PAGE: u32 = 10_000;
/// Symbols per `/v2/stocks/bars` request in [`AlpacaClient::get_bars_multi`].
///
/// CHOSEN, not derived from a documented cap — Alpaca publishes no hard symbol limit for the
/// multi-symbol bars endpoint, and the real constraint is URL length. 100 five-character symbols is
/// roughly a 700-byte query string, an order of magnitude inside any server's URI limit, while still
/// cutting an 8,759-symbol set to 88 batches. Raising it trades margin on that limit for fewer
/// requests; the measured 291-request sweep was taken at this value.
const SYMBOLS_PER_BARS_REQUEST: usize = 100;
const TRADES_PER_PAGE: u32 = 10_000;

static REQUEST_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The equity tape a history read asks, `feed` on `StockBars` and
/// `StockTrades` (docs.alpaca.markets/reference/stockbars): SIP (04:00-20:00
/// ET), or Blue Ocean ATS's night. Never IEX (`plugins/alpaca/README.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryFeed {
    Sip,
    Boats,
}

impl HistoryFeed {
    /// The vendor's `feed` word.
    #[must_use]
    pub const fn vendor(self) -> &'static str {
        match self {
            HistoryFeed::Sip => "sip",
            HistoryFeed::Boats => "boats",
        }
    }
}
static REPORTER_STARTED: OnceLock<()> = OnceLock::new();

/// Background task that logs requests-per-10s every 10s. Idempotent —
/// only starts once per process.
fn start_rate_reporter() {
    REPORTER_STARTED.get_or_init(|| {
        tokio::spawn(async move {
            let mut last = 0u64;
            let mut ticker = tokio::time::interval(Duration::from_secs(10));
            ticker.tick().await; // skip first immediate tick
            loop {
                ticker.tick().await;
                let now = REQUEST_COUNTER.load(Ordering::Relaxed);
                let delta = now - last;
                last = now;
                info!(
                    "Alpaca request rate: {delta} req/10s = {} req/min ({} req/sec)",
                    delta * 6,
                    delta / 10
                );
            }
        });
    });
}

/// Map a Taji [`Adjustment`] to Alpaca's REST `adjustment` query value.
///
/// `SplitSpinoff` sends `split,spin-off`; `Raw`/`Split` send `raw`/`split`;
/// `split,dividend,spin-off` has Alpaca apply the dividend adjustment at the source.
fn alpaca_adjustment(adj: Adjustment) -> &'static str {
    match adj {
        Adjustment::Raw => "raw",
        Adjustment::Split => "split",
        Adjustment::SplitSpinoff => "split,spin-off",
        Adjustment::SplitDividendSpinoff => "split,dividend,spin-off",
    }
}

/// Map a Taji `Timeframe` to Alpaca's interval-string parameter.
fn alpaca_interval(tf: Timeframe) -> Option<&'static str> {
    match tf {
        Timeframe::OneMinute => Some("1Min"),
        Timeframe::FiveMinute => Some("5Min"),
        Timeframe::FifteenMinute => Some("15Min"),
        Timeframe::ThirtyMinute => Some("30Min"),
        Timeframe::OneHour => Some("1Hour"),
        Timeframe::FourHour => Some("4Hour"),
        Timeframe::Daily => Some("1Day"),
        Timeframe::Weekly => Some("1Week"),
        Timeframe::Monthly => Some("1Month"),
        _ => None,
    }
}

#[derive(Deserialize)]
struct BarsResponse {
    bars: Option<HashMap<String, Vec<RawBar>>>,
}

/// A bars page as a batch cuts it: each name's values as sent.
#[derive(Deserialize)]
struct BarsPage<'a> {
    #[serde(borrow)]
    bars: Option<HashMap<String, &'a RawValue>>,
    next_page_token: Option<String>,
}

/// Where a bars page's pagination goes on.
#[derive(Deserialize)]
struct PageToken {
    next_page_token: Option<String>,
}

/// One row of `/v2/assets` — see [`AlpacaClient::list_assets`].
///
/// **Only the fields a listing question and `data/search` need.** The real payload carries a
/// dozen more (`id`, `marginable`, `shortable`, `borrow_status`, `fractionable`, `maintenance_margin_requirement`,
/// `attributes`, ...). Deliberately not modelled: serde ignores unknown fields by default here, so
/// the endpoint may grow without breaking this, and every field named is one a caller actually reads.
///
/// **There is no `is_etf`, because Alpaca does not publish one.** Both a fund and an operating
/// company come back as `class: "us_equity"`. Any consumer that needs the distinction supplies it
/// itself; inventing it here would put a caller's input inside a vendor client.
#[derive(Debug, Clone, Deserialize)]
pub struct AlpacaAsset {
    pub symbol: String,
    /// The asset's official name.
    pub name: String,
    /// The listing venue as Alpaca spells it: `NASDAQ`, `NYSE`, `AMEX`, `ARCA`, `BATS`, `OTC`.
    pub exchange: String,
    /// `us_equity` or `crypto`.
    pub class: String,
    /// `active` or `inactive`.
    pub status: String,
    /// Whether Alpaca will accept an order for it. Distinct from `status`: a listed, active asset
    /// can be untradable on this venue, and a listing scan and an order allow-list want different
    /// answers, so both fields travel and neither is folded into the other here.
    pub tradable: bool,
    /// The borrow and sizing flags `/v2/assets` lists beside each asset.
    pub shortable: Option<bool>,
    /// `easy_to_borrow` or `hard_to_borrow`; omitted for anything but a US equity.
    pub borrow_status: Option<String>,
    pub fractionable: Option<bool>,
    pub marginable: Option<bool>,
    /// A US equity's CUSIP.
    pub cusip: Option<String>,
}

#[derive(Deserialize)]
struct RawBar {
    t: String,  // ISO 8601 timestamp
    o: Decimal, // open
    h: Decimal, // high
    l: Decimal, // low
    c: Decimal, // close
    v: Decimal, // volume; fractional for crypto
    #[serde(default)]
    vw: Decimal, // volume-weighted average price (Alpaca bar-level VWAP)
    n: Option<u64>, // trade count
}

#[derive(Deserialize)]
struct TradesResponse {
    trades: Option<HashMap<String, Vec<RawTrade>>>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct RawTrade {
    t: String,  // ISO 8601 timestamp (nanosecond precision)
    x: String,  // exchange code (single char)
    p: Decimal, // price
    s: u64,     // size
    #[serde(default)]
    c: Vec<String>, // condition codes
    #[serde(default)]
    z: String, // tape (A/B/C)
    #[serde(default)]
    u: Option<String>, // update flag: None=normal, "incorrect"|"canceled"=retracted
}

/// [`Raw::format`] of a bars answer: `{"bars":{"SYM":[...]}}` pages, back to back.
pub const BARS_FORMAT: &str = "alpaca.bars.v1";

/// Alpaca REST + live-WS client. Implements both `HistoricalData` and
/// `LiveStream` → satisfies the sealed `MarketData` supertrait.
pub struct AlpacaClient {
    http: Client,
    /// The pair, sent only as markers.
    login: Login,
    /// The trading host of this key's environment, where `/v2/assets` lives.
    trading_url: String,
    /// The market-data host [`reads`], bars and trades ask, [`DATA_URL`] unless a test names
    /// its own ([`Self::with_data_url`]).
    data_url: String,
    /// The streaming host the live sockets dial, [`live::STREAM_URL`] unless a
    /// test names its own ([`Self::with_stream_url`]).
    stream_url: String,
    /// The key's budgets, shared with every other client on it.
    limits: Arc<ratelimit::RateLimits>,
    /// Live-streaming state. Lazy-initialized on first `subscribe_bars` so
    /// REST-only consumers don't pay the cost.
    live: OnceLock<Arc<live::LiveCore>>,
    /// The crypto socket, beside `live` on the same key, on its first pair.
    crypto_live: OnceLock<Arc<live::LiveCore>>,
    /// The option socket, beside `live` on the same key, on its first contract.
    option_live: OnceLock<Arc<live::LiveCore>>,
}

/// The live socket is the client's: a replaced client that left its WS task
/// running kept the key's ONE stream connection, and the next dial answered
/// `{"T":"error","code":406,…}` for good (measured 2026-09-17, `plugins/alpaca/README.md`).
impl Drop for AlpacaClient {
    fn drop(&mut self) {
        for live in [
            self.live.get(),
            self.crypto_live.get(),
            self.option_live.get(),
        ]
        .into_iter()
        .flatten()
        {
            live.close();
        }
    }
}

impl AlpacaClient {
    /// Build a new client. `trading_url` is the login's own trading host,
    /// [`PAPER_TRADING_URL`] or [`LIVE_TRADING_URL`]. `limits` is the login's
    /// budget set, shared by every client on the login.
    ///
    /// # Panics
    /// Outside a Tokio runtime: the client's request-rate log runs on it.
    pub fn new(login: Login, trading_url: &str, limits: Arc<ratelimit::RateLimits>) -> Self {
        start_rate_reporter();
        Self {
            http: taji_plugin::vendor::brokerage::http::pooled(Client::builder())
                .timeout(Duration::from_secs(30))
                .connect_timeout(Duration::from_secs(5))
                .pool_max_idle_per_host(200)
                .build()
                .expect("invariant: reqwest client builder accepts these defaults"),
            login,
            trading_url: trading_url.to_string(),
            data_url: DATA_URL.to_string(),
            stream_url: live::STREAM_URL.to_string(),
            limits,
            live: OnceLock::new(),
            crypto_live: OnceLock::new(),
            option_live: OnceLock::new(),
        }
    }

    /// This client with `url` as its market-data host for [`reads`], bars and trades.
    #[must_use]
    pub fn with_data_url(mut self, url: &str) -> Self {
        self.data_url = url.to_string();
        self
    }

    /// This client with `url` as the streaming host its live sockets dial.
    #[must_use]
    pub fn with_stream_url(mut self, url: &str) -> Self {
        self.stream_url = url.to_string();
        self
    }

    /// Open or hold `connections` connections to the data host, which serves
    /// HTTP/1.1 only, so a burst of that many reads dials none, and one to
    /// the trading host: as many `/v2/stocks/meta/exchanges` at once on the
    /// data budget, `/v2/clock` on the clock's.
    pub async fn warm(&self, connections: usize) {
        let data = format!("{}/v2/stocks/meta/exchanges", self.data_url);
        let clock = format!("{}/v2/clock", self.trading_url);
        let data = (0..connections.max(1)).map(|_| {
            ratelimit::warm(
                &self.limits,
                &self.login,
                ratelimit::Scope::Data,
                self.http.get(&data),
                &data,
            )
        });
        tokio::join!(
            futures_util::future::join_all(data),
            ratelimit::warm(
                &self.limits,
                &self.login,
                ratelimit::Scope::Clock,
                self.http.get(&clock),
                &clock,
            ),
        );
    }

    /// Lazy-init the live core. Used by the `LiveStream` impl in `live.rs`.
    pub(crate) fn live_core(&self) -> Arc<live::LiveCore> {
        self.live
            .get_or_init(|| {
                self.carried(live::LiveCore::new(
                    self.login.clone(),
                    self.stream_url.clone(),
                ))
            })
            .clone()
    }

    /// `core`, counted in the key's `stream` row.
    fn carried(&self, core: live::LiveCore) -> Arc<live::LiveCore> {
        let core = Arc::new(core);
        self.limits.carry(&core);
        core
    }

    /// The socket `item` streams on: the crypto one for a pair, the option
    /// one for an OCC contract, else the equity tape.
    pub(crate) fn live_core_for(&self, item: &Subject) -> Arc<live::LiveCore> {
        match item.class() {
            Some(InstrumentClass::Crypto) => self
                .crypto_live
                .get_or_init(|| self.carried(self.live_core().beside(live::Feed::Crypto)))
                .clone(),
            Some(InstrumentClass::Option) => self
                .option_live
                .get_or_init(|| self.carried(self.live_core().beside(live::Feed::Opra)))
                .clone(),
            _ => self.live_core(),
        }
    }

    /// Hold `channel` for `item` on the socket `item` streams on, beside
    /// any bars it carries; dropping the [`live::Ticks`] lets go.
    ///
    /// # Errors
    /// `Unsupported` for an item Alpaca names no symbol for, else
    /// [`BrokerageError::Provider`] with the words the socket ended on, once it
    /// has ended for good.
    pub async fn subscribe_ticks(
        &self,
        channel: live::Channel,
        item: &Subject,
    ) -> Result<live::Ticks, BrokerageError> {
        let symbol = spelled(item)?;
        self.live_core_for(item)
            .subscribe_ticks(channel, &symbol)
            .await
    }

    /// `url`'s answers across pagination and the retry envelope, each `decode`d
    /// into itself and the next page's token, then one `request` entry per call.
    async fn raw_pages<P>(
        &self,
        label: &str,
        url: &str,
        decode: impl Fn(&Bytes) -> serde_json::Result<(P, Option<String>)>,
    ) -> Result<(Vec<P>, Vec<serde_json::Value>), BrokerageError> {
        let mut pages = Vec::new();
        let mut request = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let asked = match &page_token {
                Some(token) => {
                    let mut next = reqwest::Url::parse(url)
                        .map_err(|e| BrokerageError::Provider(format!("{url}: {e}")))?;
                    next.query_pairs_mut().append_pair("page_token", token);
                    next.to_string()
                }
                None => url.to_string(),
            };
            let (page, next) = self.fetch_bytes(label, &asked, &decode).await?;
            pages.push(page);
            request.push(request_entry(&asked));
            match next {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => return Ok((pages, request)),
            }
        }
    }

    /// Every page of `url` as Alpaca sent it, kept as `format`.
    pub(crate) async fn answered_raw(
        &self,
        format: &'static str,
        label: &str,
        url: &str,
    ) -> Result<Raw, BrokerageError> {
        let (pages, request) = self
            .raw_pages(label, url, |body| {
                let token: PageToken = serde_json::from_slice(body)?;
                Ok((body.clone(), token.next_page_token))
            })
            .await?;
        Ok(Raw {
            format,
            request,
            pages,
        })
    }

    /// `item`'s bars on `feed` as Alpaca sent them.
    ///
    /// # Errors
    /// A timeframe Alpaca has none of, an item it names no symbol for, or the vendor's
    /// refusal.
    pub async fn feed_raw(
        &self,
        feed: HistoryFeed,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Result<Raw, BrokerageError> {
        let interval = alpaca_interval(timeframe).ok_or_else(|| {
            BrokerageError::Provider(format!("timeframe {timeframe:?} not supported by Alpaca"))
        })?;
        let symbol = &spelled(item)?;
        let start = format_alpaca_timestamp(start);
        // No end-of-window clamp: paid SIP makes bars queryable
        // ~2-3s after each minute closes (per Alpaca support).
        let end = format_alpaca_timestamp(end);
        debug!("{item}: Alpaca {interval} {start} to {end} adj={adjustment:?} feed={feed:?}");
        // `split,spin-off` adjusts for splits and spin-offs but NOT cash dividends:
        // a dividend drop appears as a real price drop.
        let adj = alpaca_adjustment(adjustment);
        let common = format!(
            "symbols={symbol}&timeframe={interval}&start={start}&end={end}&limit={BARS_PER_PAGE}"
        );
        let data = &self.data_url;
        let url = if item.class() == Some(InstrumentClass::Crypto) {
            format!("{data}{CRYPTO_PATH}/bars?{common}")
        } else if item.class() == Some(InstrumentClass::Option) {
            format!("{data}{OPTION_BARS_PATH}?{common}")
        } else {
            let feed = feed.vendor();
            format!("{data}{BARS_PATH}?{common}&feed={feed}&adjustment={adj}")
        };
        self.answered_raw(BARS_FORMAT, symbol, &url).await
    }

    /// `item`'s bars of `session` as Alpaca sent them, its feeds' answers in
    /// turn, a `24h` stock's each cut to its feed's hours ([`own_hours`]).
    async fn session_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Result<Raw, BrokerageError> {
        let stock = item.class() == Some(InstrumentClass::Equity);
        let hour_served = match timeframe {
            Timeframe::OneHour => matches!(session, EquitySession::Extended | EquitySession::H24),
            Timeframe::FourHour => false,
            _ => true,
        };
        if stock && !hour_served {
            return Err(taji_plugin::vendor::brokerage::unserved_tier(
                timeframe, session,
            ));
        }
        let feeds: &[HistoryFeed] = match session {
            EquitySession::Regular | EquitySession::Extended => &[HistoryFeed::Sip],
            EquitySession::H24 => &[HistoryFeed::Sip, HistoryFeed::Boats],
            EquitySession::Pre | EquitySession::Post => {
                return Err(taji_plugin::vendor::brokerage::unserved_session(session));
            }
        };
        let mut raw = empty_raw();
        for feed in feeds {
            let answer = self
                .feed_raw(*feed, item, timeframe, start, end, adjustment)
                .await?;
            raw.request.extend(answer.request);
            if stock && feeds.len() > 1 {
                for page in &answer.pages {
                    raw.pages.push(own_hours(page, *feed)?);
                }
            } else {
                raw.pages.extend(answer.pages);
            }
        }
        Ok(raw)
    }

    /// Fetch bars for MANY symbols in one paginated sweep, keyed by symbol.
    ///
    /// # Why this exists next to `fetch_bars_paginated` rather than replacing it
    ///
    /// `/v2/stocks/bars` is a MULTI-symbol endpoint — `symbols` is a comma-separated list and the
    /// response body is already `{symbol: [bars]}`. `fetch_bars_paginated` passes exactly one symbol
    /// and then indexes the map by it, which is correct and throws away the endpoint's whole point
    /// for any caller that wants a roster.
    ///
    /// Measured on the full listed US-equity roster (8,759 symbols, 2,649,931 daily bars):
    /// **291 requests / 223 s batched**, against roughly 49 minutes as sequential per-symbol calls at
    /// 180 a minute. That difference is the difference between a seat that can
    /// derive its roster at boot and one that cannot.
    ///
    /// # Pagination is ACROSS the batch, not per symbol
    ///
    /// One `next_page_token` covers the whole multi-symbol response, so a page can end mid-symbol and
    /// the next page continues it. Bars are therefore appended per symbol across pages and sorted at
    /// the end, never assumed complete at a page boundary.
    ///
    /// # Errors
    ///
    /// Whatever `fetch_json` surfaces — network, rate-limit exhaustion, or a non-success status.
    pub async fn get_bars_multi(
        &self,
        symbols: &[String],
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Result<std::collections::BTreeMap<String, Vec<OHLCV>>, BrokerageError> {
        let raw = self
            .multi_raw(symbols, timeframe, start, end, adjustment)
            .await?;
        raw.into_iter()
            .map(|(symbol, raw)| {
                let bars = parse_bars(raw.format, &raw.pages, &symbol, false)?;
                Ok((symbol, bars))
            })
            .collect()
    }

    /// [`Self::get_bars_multi`]'s answer as Alpaca sent it, cut per name: a name's
    /// pages are `{"bars":{"SYM":[...]}}` with its values untouched, one per page
    /// that holds it, and its `request` the calls of the chunk it was in.
    async fn multi_raw(
        &self,
        symbols: &[String],
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Result<std::collections::BTreeMap<String, Raw>, BrokerageError> {
        let interval = alpaca_interval(timeframe).ok_or_else(|| {
            BrokerageError::Provider(format!("timeframe {timeframe:?} not supported by Alpaca"))
        })?;
        let start_str = format_alpaca_timestamp(start);
        let end_str = format_alpaca_timestamp(end);
        let adj = alpaca_adjustment(adjustment);

        let mut out: std::collections::BTreeMap<String, Raw> = std::collections::BTreeMap::new();
        // Every requested symbol gets an entry, INCLUDING one the vendor answers nothing for. A
        // caller distinguishing "no bars in this window" from "I forgot to ask" needs the empty
        // vector to exist; leaving it absent would make those two indistinguishable.
        for s in symbols {
            out.entry(s.clone()).or_insert_with(empty_raw);
        }

        for chunk in symbols.chunks(SYMBOLS_PER_BARS_REQUEST) {
            let joined = chunk.join(",");
            // Names the batch, not one symbol: `fetch_bytes`' `symbol` argument is only ever used
            // to render errors, and quoting one arbitrary member of a 100-symbol batch would send
            // a reader looking at the wrong instrument.
            let label = format!(
                "{} symbol(s) from {}",
                chunk.len(),
                chunk.first().map_or("", |s| s.as_str())
            );
            let url = format!(
                "{}{BARS_PATH}?symbols={joined}&timeframe={interval}&start={start_str}&end={end_str}&limit={BARS_PER_PAGE}&feed=sip&adjustment={adj}",
                self.data_url
            );
            let (pages, request) = self
                .raw_pages(&label, &url, |body| {
                    let page: BarsPage<'_> = serde_json::from_slice(body)?;
                    let names = page.bars.into_iter().flatten().map(|(symbol, bars)| {
                        let name = serde_json::to_string(&symbol)?;
                        let cut = format!(r#"{{"bars":{{{name}:{}}}}}"#, bars.get());
                        Ok((symbol, Bytes::from(cut)))
                    });
                    let names = names.collect::<serde_json::Result<Vec<_>>>()?;
                    Ok((names, page.next_page_token))
                })
                .await?;
            for (symbol, page) in pages.into_iter().flatten() {
                out.entry(symbol).or_insert_with(empty_raw).pages.push(page);
            }
            for s in chunk {
                if let Some(raw) = out.get_mut(s) {
                    raw.request.extend(request.iter().cloned());
                }
            }
        }
        Ok(out)
    }

    /// [`HistoricalData::get_bars_adjusted`] on `feed`'s tape, ascending and
    /// deduplicated.
    ///
    /// # Errors
    /// An unsupported timeframe, else whatever `fetch_json` surfaces.
    pub async fn bars_on(
        &self,
        feed: HistoryFeed,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Result<Vec<OHLCV>, BrokerageError> {
        let raw = self
            .feed_raw(feed, item, timeframe, start, end, adjustment)
            .await?;
        parse_item(&raw, item)
    }

    /// [`HistoricalData::fetch_trades`] on `feed`'s tape.
    ///
    /// # Errors
    /// Whatever `fetch_json` surfaces.
    pub async fn trades_on(
        &self,
        feed: HistoryFeed,
        item: &Subject,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<Trade>, BrokerageError> {
        let symbol = &spelled(item)?;
        let start_str = start.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let end_str = end.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        debug!("{symbol}: Alpaca trades {start_str} to {end_str} feed={feed:?}");
        self.fetch_trades_paginated(symbol, &start_str, &end_str, feed)
            .await
    }

    /// Enumerate the tradable asset roster — `/v2/assets`.
    ///
    /// # Why this is on the TRADING host and not `data.alpaca.markets`
    ///
    /// `/v2/assets` is a trading-API endpoint; the data host has no equivalent. It goes to the
    /// client's own trading host: paper and live keys are separate pairs, so a paper host refuses
    /// a live key.
    ///
    /// # Not paginated
    ///
    /// The endpoint returns the whole array in one body — measured at 14,206 active US equities.
    /// There is no `next_page_token` here, unlike every bars/trades call in this file, so a caller
    /// gets the whole population or an error and never a silent prefix.
    ///
    /// # What is NOT filtered here
    ///
    /// Exchange selection is the CALLER's. This returns what Alpaca lists for the given
    /// `status`/`asset_class` pair, and the caller decides which venues its population is defined
    /// over — a vendor client that quietly narrowed a roster would be deciding a caller's input.
    ///
    /// # Errors
    ///
    /// Whatever `fetch_json` surfaces — network, rate-limit exhaustion, or a non-success status.
    pub async fn list_assets(
        &self,
        status: &str,
        asset_class: &str,
    ) -> Result<Vec<AlpacaAsset>, BrokerageError> {
        let url = format!(
            "{}/v2/assets?status={status}&asset_class={asset_class}",
            self.trading_url
        );
        let assets: Vec<AlpacaAsset> = self
            .fetch_json(&format!("assets({status},{asset_class})"), &url)
            .await?;
        Ok(assets)
    }

    /// One asset's whole `/v2/assets/{symbol}` row, as sent. A pair's slash
    /// goes URL-encoded (`BTC%2FUSD`), as the endpoint's reference asks.
    ///
    /// # Errors
    ///
    /// `Unsupported` for an item Alpaca names no symbol for, else whatever
    /// `fetch_json` surfaces.
    pub async fn get_asset(&self, item: &Subject) -> Result<serde_json::Value, BrokerageError> {
        let symbol = &spelled(item)?;
        let url = format!(
            "{}/v2/assets/{}",
            self.trading_url,
            symbol.replace('/', "%2F")
        );
        self.fetch_json(symbol, &url).await
    }

    /// Fetch raw trades across pagination. Mirrors `fetch_bars_paginated`.
    /// No `adjustment` parameter — trades are raw prints. `sort=asc` so
    /// pages arrive in chronological order.
    async fn fetch_trades_paginated(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
        feed: HistoryFeed,
    ) -> Result<Vec<Trade>, BrokerageError> {
        let mut all_trades = Vec::new();
        let mut page_token: Option<String> = None;

        loop {
            let mut url = format!(
                "{}{TRADES_PATH}?symbols={symbol}&start={start}&end={end}&limit={TRADES_PER_PAGE}&feed={}&sort=asc",
                self.data_url,
                feed.vendor()
            );
            if let Some(ref token) = page_token {
                url.push_str(&format!("&page_token={token}"));
            }

            let body: TradesResponse = self.fetch_json(symbol, &url).await?;

            if let Some(trades_map) = body.trades
                && let Some(raw_trades) = trades_map.get(symbol)
            {
                for rt in raw_trades {
                    if let Some(t) = parse_trade(rt) {
                        all_trades.push(t);
                    }
                }
            }

            match body.next_page_token {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => break,
            }
        }

        Ok(all_trades)
    }

    /// [`Self::fetch_bytes`], deserialized.
    pub(crate) async fn fetch_json<T: DeserializeOwned>(
        &self,
        symbol: &str,
        url: &str,
    ) -> Result<T, BrokerageError> {
        self.fetch_bytes(symbol, url, |body| serde_json::from_slice(body))
            .await
    }

    /// HTTP GET through the key's budgets, with `decode` of the body in the
    /// retry envelope. A refusal or a 429 answers `RateLimited` at once; a
    /// timeout, a failed connect, a 5xx or a body-read fault is retried,
    /// re-admitted each attempt.
    async fn fetch_bytes<T>(
        &self,
        symbol: &str,
        url: &str,
        decode: impl Fn(&Bytes) -> serde_json::Result<T>,
    ) -> Result<T, BrokerageError> {
        let mut retries = 0u32;

        loop {
            REQUEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let req = self.http.get(url);
            let scope = ratelimit::scope(url, &self.data_url);
            let resp = match ratelimit::send(&self.limits, &self.login, Kind::Read, scope, req)
                .await
            {
                Ok(r) => r,
                Err(Sent::Held(held) | Sent::Limited(held)) => return Err(held.into()),
                Err(Sent::Refused(why)) => {
                    return Err(BrokerageError::NotSent(format!(
                        "Alpaca request for {symbol}: {why}"
                    )));
                }
                Err(Sent::Transport(e)) if e.is_timeout() || e.is_connect() => {
                    retries += 1;
                    if retries > MAX_RETRIES {
                        return Err(BrokerageError::Network(format!(
                            "Alpaca network error for {symbol} after {MAX_RETRIES} retries: {e}"
                        )));
                    }
                    warn!(
                        "{symbol}: Alpaca network error, retrying ({retries}/{MAX_RETRIES}): {e}"
                    );
                    sleep(Duration::from_secs(2)).await;
                    continue;
                }
                Err(Sent::Transport(e)) => {
                    return Err(BrokerageError::Network(format!(
                        "Alpaca request failed for {symbol}: {e}"
                    )));
                }
                Err(Sent::Lost(why)) => {
                    return Err(BrokerageError::Network(format!(
                        "Alpaca request failed for {symbol}: {why}"
                    )));
                }
            };

            let status = resp.status();

            if status == reqwest::StatusCode::NOT_FOUND
                || status == reqwest::StatusCode::UNPROCESSABLE_ENTITY
            {
                let body = resp.text().await.unwrap_or_default();
                warn!("{symbol}: Alpaca {status} — {body}");
                return Err(BrokerageError::NotFound(format!(
                    "Alpaca: no data for {symbol}: {body}"
                )));
            }

            if status.is_server_error() {
                retries += 1;
                if retries > MAX_RETRIES {
                    return Err(BrokerageError::Provider(format!(
                        "Alpaca server error {status} for {symbol} after {MAX_RETRIES} retries"
                    )));
                }
                let backoff = Duration::from_secs(1 << retries);
                warn!("{symbol}: Alpaca {status}, retrying ({retries}/{MAX_RETRIES})");
                sleep(backoff).await;
                continue;
            }

            if !status.is_success() {
                let body = resp.text().await.unwrap_or_default();
                return Err(BrokerageError::Provider(format!(
                    "Alpaca unexpected {status} for {symbol}: {body}"
                )));
            }

            // A body-read fault is transient; a body that does not decode is
            // permanent, so it is not retried.
            let why = match resp.bytes().await {
                Ok(body) => {
                    return decode(&body).map_err(|e| {
                        BrokerageError::Provider(format!(
                            "Failed to parse Alpaca response for {symbol}: {e}"
                        ))
                    });
                }
                Err(e) if e.is_timeout() || e.is_body() || e.is_decode() => e.to_string(),
                Err(e) => {
                    return Err(BrokerageError::Provider(format!(
                        "Failed to parse Alpaca response for {symbol}: {e}"
                    )));
                }
            };
            retries += 1;
            if retries > MAX_RETRIES {
                return Err(BrokerageError::Network(format!(
                    "Failed to read Alpaca body for {symbol} after {MAX_RETRIES} retries: {why}"
                )));
            }
            warn!("{symbol}: Alpaca body read error, retrying ({retries}/{MAX_RETRIES}): {why}");
            sleep(Duration::from_secs(2)).await;
        }
    }
}

// `Sealed` opt-in: with the `LiveStream` impl in `live.rs` the blanket
// `impl<T> MarketData for T` makes this client a `MarketData`.
impl private::Sealed for AlpacaClient {}

impl HistoricalData for AlpacaClient {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        // The default fetch is the `split,spin-off` basis; the adjusted variant is
        // the single implementation site.
        self.get_bars_adjusted(item, timeframe, start, end, Adjustment::SplitSpinoff)
    }

    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move {
            self.bars_on(HistoryFeed::Sip, &item, timeframe, start, end, adjustment)
                .await
        })
    }

    fn batch(&self) -> usize {
        SYMBOLS_PER_BARS_REQUEST
    }

    /// `/v2/assets/{symbol}`, a stock's or a pair's: 404 is no such symbol
    /// (`asset not found for ZZQXJ`, probed 2026-10-21), while the bars
    /// endpoint answers one 200 and empty.
    fn listed(&self, item: &Subject) -> Pin<Box<dyn Future<Output = Option<bool>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move {
            if !matches!(
                item.class(),
                Some(InstrumentClass::Equity | InstrumentClass::Crypto)
            ) {
                return None;
            }
            match self.get_asset(&item).await {
                Ok(_) => Some(true),
                Err(BrokerageError::NotFound(_)) => Some(false),
                Err(_) => None,
            }
        })
    }

    /// The stocks of `items` off the multi-symbol `StockBars` wire
    /// ([`AlpacaClient::get_bars_multi`]), each by its index in `items`. An
    /// option or a pair is left out, so the caller reads it alone.
    fn get_bars_many<'a>(
        &'a self,
        items: &'a [Subject],
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> taji_plugin::vendor::brokerage::traits::ManyBars<'a> {
        Box::pin(async move {
            let stocks = stocks_of(items);
            if stocks.is_empty() {
                return Ok(Vec::new());
            }
            let symbols: Vec<String> = stocks.iter().map(|(_, s)| s.clone()).collect();
            let mut found = self
                .get_bars_multi(&symbols, timeframe, start, end, adjustment)
                .await?;
            Ok(stocks
                .into_iter()
                .map(|(i, s)| (i, found.remove(&s).unwrap_or_default()))
                .collect())
        })
    }

    /// [`Self::get_bars_many`] as Alpaca sent it, each name's pages its own.
    fn get_bars_many_raw<'a>(
        &'a self,
        items: &'a [Subject],
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Option<ManyRaw<'a>> {
        Some(Box::pin(async move {
            let stocks = stocks_of(items);
            if stocks.is_empty() {
                return Ok(Vec::new());
            }
            let symbols: Vec<String> = stocks.iter().map(|(_, s)| s.clone()).collect();
            let mut found = self
                .multi_raw(&symbols, timeframe, start, end, adjustment)
                .await?;
            Ok(stocks
                .into_iter()
                .map(|(i, s)| (i, found.remove(&s).unwrap_or_else(empty_raw)))
                .collect())
        }))
    }

    /// SIP carries the regular and extended sessions; `24h` is SIP's day and
    /// Blue Ocean's night as one ascending series ([`own_hours`]).
    ///
    /// A stock's `1Hour` sits on whole hours with no session parameter: Taji's
    /// for the extended (04:00 ET) and `24h` sessions, not the regular one
    /// (09:30). Its `4Hour` counts from midnight UTC, 03:00 ET in winter, so
    /// Taji's in no session. Those refuse and the hub folds. A pair's are the
    /// vendor's UTC grid, Taji's.
    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move {
            let raw = self
                .session_raw(&item, timeframe, start, end, adjustment, session)
                .await?;
            parse_item(&raw, &item)
        })
    }

    /// [`Self::get_bars_session`] as Alpaca sent it.
    fn get_bars_session_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Option<RawBars<'_>> {
        let item = item.clone();
        Some(Box::pin(async move {
            self.session_raw(&item, timeframe, start, end, adjustment, session)
                .await
        }))
    }

    /// A tenth of the key's data budget a minute: 20 on Basic, 1,000 on Algo
    /// Trader Plus once a reply re-seats it.
    fn reach_share(&self, _item: &Subject) -> usize {
        let quota = self.limits.budget(ratelimit::Scope::Data).spend().quota;
        quota.map_or(
            taji_plugin::vendor::brokerage::REACH_SHARE,
            taji_plugin::vendor::brokerage::minute_share,
        )
    }

    fn fetch_trades(
        &self,
        item: &Subject,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Trade>, BrokerageError>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move { self.trades_on(HistoryFeed::Sip, &item, start, end).await })
    }
}

/// Format a Unix-seconds timestamp as Alpaca's RFC-3339 string. The input
/// is treated as a hard precondition — callers must pass a valid seconds-
/// since-epoch i64 (anything `DateTime::from_timestamp` can build). If you
/// reach this `expect`, the caller has a bug.
fn format_alpaca_timestamp(secs: i64) -> String {
    DateTime::<Utc>::from_timestamp(secs, 0)
        .map(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .expect("format_alpaca_timestamp: invalid Unix-seconds timestamp")
}

/// `item` as Alpaca spells it: a stock bare, an option its OCC contract, a
/// pair `BTC/USD`; `None` for any other.
#[must_use]
pub fn spell(item: &Subject) -> Option<String> {
    match item {
        Subject::Instrument(
            Instrument::Equity { .. } | Instrument::Option { .. } | Instrument::Crypto { .. },
        ) => Some(item.key()),
        _ => None,
    }
}

/// [`spell`], or why Alpaca names no such symbol.
fn spelled(item: &Subject) -> Result<String, BrokerageError> {
    spell(item)
        .ok_or_else(|| BrokerageError::Unsupported(format!("alpaca has no symbol for {item}")))
}

/// Parse an Alpaca trade-print into the canonical `Trade` struct.
fn parse_trade(rt: &RawTrade) -> Option<Trade> {
    let ts_ns = parse_rfc3339_nanos(&rt.t)?;
    let exchange = rt.x.chars().next()?;
    let tape = rt.z.chars().next().unwrap_or(' ');
    Some(Trade {
        timestamp_ns: ts_ns,
        exchange,
        price: rt.p,
        size: rt.s,
        conditions: rt.c.clone(),
        tape,
        update_status: rt.u.clone(),
    })
}

/// Parse an RFC 3339 timestamp string to nanoseconds since Unix epoch.
/// Alpaca emits timestamps with up to 9 fractional-second digits (e.g.
/// "2024-12-09T13:30:00.123456789Z"); preserve full ns precision.
fn parse_rfc3339_nanos(s: &str) -> Option<i64> {
    let dt = chrono::DateTime::parse_from_rfc3339(s).ok()?;
    let secs = dt.timestamp();
    let nanos = i64::from(dt.timestamp_subsec_nanos());
    secs.checked_mul(1_000_000_000)?.checked_add(nanos)
}

/// The stocks of `items`, each by its index.
fn stocks_of(items: &[Subject]) -> Vec<(usize, String)> {
    items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            Subject::Instrument(Instrument::Equity { symbol }) => Some((i, symbol.clone())),
            _ => None,
        })
        .collect()
}

fn empty_raw() -> Raw {
    Raw {
        format: BARS_FORMAT,
        request: Vec::new(),
        pages: Vec::new(),
    }
}

/// `url`, a GET's `request` entry. The key travels in headers, never here.
fn request_entry(url: &str) -> serde_json::Value {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let params: serde_json::Map<String, serde_json::Value> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.to_string(), value.into()))
        .collect();
    serde_json::json!({"method": "GET", "url": path, "params": params})
}

/// `page` of `feed` in a `24h` read, cut to the feed's own hours: Blue Ocean's
/// the overnight session ([`taji_plugin::vendor::brokerage::calendar::overnight`]), SIP's the
/// rest. SIP prints a few trades at 23:00 and 00:00 while Blue Ocean holds the
/// whole hour, so a bar both answer is the one of the feed whose hours it is
/// in. Each bar's text is kept as sent.
fn own_hours(page: &Bytes, feed: HistoryFeed) -> Result<Bytes, BrokerageError> {
    #[derive(Deserialize, Serialize)]
    struct Page<'a> {
        #[serde(borrow)]
        bars: Option<HashMap<String, Vec<&'a RawValue>>>,
        next_page_token: Option<String>,
    }
    #[derive(Deserialize)]
    struct Stamp {
        t: String,
    }
    let bad = |e: serde_json::Error| BrokerageError::Provider(format!("Alpaca bars page: {e}"));
    let mut cut: Page = serde_json::from_slice(page).map_err(bad)?;
    for bars in cut.bars.iter_mut().flat_map(HashMap::values_mut) {
        bars.retain(|bar| {
            serde_json::from_str::<Stamp>(bar.get())
                .ok()
                .and_then(|stamp| DateTime::parse_from_rfc3339(&stamp.t).ok())
                .and_then(|t| jiff::Timestamp::from_second(t.timestamp()).ok())
                .is_none_or(|t| {
                    taji_plugin::vendor::brokerage::calendar::overnight(t)
                        == (feed == HistoryFeed::Boats)
                })
        });
    }
    serde_json::to_vec(&cut).map(Bytes::from).map_err(bad)
}

fn parse_item(raw: &Raw, item: &Subject) -> Result<Vec<OHLCV>, BrokerageError> {
    let coin = item.class() == Some(InstrumentClass::Crypto);
    parse_bars(raw.format, &raw.pages, &spelled(item)?, coin)
}

/// `symbol`'s bars in `format`'s `pages`, ascending and deduplicated, the first
/// answer of a minute kept: a live read's and a replay's one parse. A body holds
/// its pages back to back, so each entry of `pages` may be several JSON values.
///
/// # Errors
/// A format this does not read, a body that is not bars, or a negative volume.
pub fn parse_bars(
    format: &str,
    pages: &[Bytes],
    symbol: &str,
    coin: bool,
) -> Result<Vec<OHLCV>, BrokerageError> {
    if format != BARS_FORMAT {
        return Err(BrokerageError::Provider(format!(
            "alpaca reads no {format}"
        )));
    }
    let mut bars = Vec::new();
    for body in pages {
        for page in serde_json::Deserializer::from_slice(body).into_iter::<BarsResponse>() {
            let page = page
                .map_err(|e| BrokerageError::Provider(format!("Alpaca bars of {symbol}: {e}")))?;
            for raw in page.bars.iter().filter_map(|names| names.get(symbol)) {
                for rb in raw {
                    bars.extend(parse_bar(rb, coin)?);
                }
            }
        }
    }
    // Pages can overlap at a boundary and a caller is entitled to one ascending,
    // deduplicated series.
    bars.sort_by_key(|b: &OHLCV| b.time);
    bars.dedup_by_key(|b| b.time);
    Ok(bars)
}

/// Convert an Alpaca raw bar (timestamp ms via ISO-8601) into the
/// canonical engine `OHLCV` (timestamp UTC seconds). This is the single
/// conversion site for the Bar→OHLCV unit shift; `None` for an unreadable
/// time or an all-zero bar.
///
/// # Errors
/// A negative volume.
fn parse_bar(rb: &RawBar, coin: bool) -> Result<Option<OHLCV>, BrokerageError> {
    let Ok(ts) = chrono::DateTime::parse_from_rfc3339(&rb.t) else {
        return Ok(None);
    };
    if [rb.o, rb.h, rb.l, rb.c].iter().all(Decimal::is_zero) {
        return Ok(None);
    }
    let volume = px::count("alpaca", rb.v, coin).map_err(BrokerageError::Provider)?;
    Ok(Some(OHLCV {
        time: ts.timestamp(),
        open: rb.o,
        high: rb.h,
        low: rb.l,
        close: rb.c,
        volume,
        vwap: (rb.vw > Decimal::ZERO).then_some(rb.vw),
        trade_count: rb.n.map(Decimal::from),
        ..OHLCV::default()
    }))
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> Subject {
        text.parse().expect("an item")
    }
    use super::*;
    use taji_plugin::vendor::brokerage::DataProduct;

    fn d(v: f64) -> Decimal {
        px::from_f64(v).unwrap()
    }

    /// A client's data and streaming hosts are the ones a login on the pair
    /// is granted, and nothing else is; the trading hosts are the venue arm's.
    #[tokio::test]
    async fn every_url_the_client_dials_is_on_a_declared_host() {
        fn host(url: &str) -> &str {
            url.split_once("://").map_or(url, |(_, rest)| rest)
        }
        let client = AlpacaClient::new(test_login(), PAPER_TRADING_URL, Arc::default());
        assert_eq!(
            HOSTS,
            [host(&client.data_url), host(&client.stream_url)].as_slice()
        );
    }

    #[test]
    fn parse_bar_converts_ms_to_seconds() {
        let raw = RawBar {
            t: "2024-12-09T13:30:00Z".to_string(),
            o: d(100.0),
            h: d(101.0),
            l: d(99.0),
            c: d(100.5),
            v: d(12_345.0),
            vw: d(100.25),
            n: Some(42),
        };
        let bar = parse_bar(&raw, false).unwrap().expect("valid bar");
        // 2024-12-09T13:30:00Z = 1733751000 seconds since epoch.
        assert_eq!(bar.time, 1_733_751_000);
        assert_eq!(bar.open, d(100.0));
        assert_eq!(bar.volume, d(12_345.0));
        assert_eq!(bar.vwap, Some(d(100.25)));
        assert_eq!(bar.trade_count, Some(d(42.0)));
        // A stock's and a contract's bars are one shape (`StockBars`, `OptionBars`).
        for class in [InstrumentClass::Equity, InstrumentClass::Option] {
            source::tests::holds(class, DataProduct::Bars, std::slice::from_ref(&bar));
        }
    }

    #[test]
    fn parse_bar_keeps_the_trade_count() {
        let resp: BarsResponse = serde_json::from_str(
            r#"{"bars":{"BTC/USD":[{"c":50000.5,"h":51000.5,"l":49000.5,"n":100,"o":50000,"t":"2026-09-18T00:00:00Z","v":2.75,"vw":50000.25}]},"next_page_token":null}"#,
        )
        .expect("a crypto page parses");
        let bar = parse_bar(&resp.bars.expect("bars")["BTC/USD"][0], true)
            .unwrap()
            .expect("a bar");
        assert_eq!(bar.trade_count, Some(Decimal::from(100)));
        assert_eq!((bar.up_volume, bar.down_volume), (None, None));
        source::tests::holds(InstrumentClass::Crypto, DataProduct::Bars, &[bar]);
    }

    /// Crypto volume is fractional (`CryptoBars`, measured 2026-09-23).
    #[test]
    fn a_fractional_volume_parses() {
        let resp: BarsResponse = serde_json::from_str(
            r#"{"bars":{"BTC/USD":[{"c":50000.5,"h":51000.5,"l":49000.5,"n":100,"o":50000,"t":"2026-09-18T00:00:00Z","v":2.75,"vw":50000.25}]},"next_page_token":null}"#,
        )
        .expect("a crypto page parses");
        let bars = resp.bars.expect("bars");
        let bar = parse_bar(&bars["BTC/USD"][0], true)
            .unwrap()
            .expect("a bar");
        assert_eq!(bar.volume, "2.75".parse::<Decimal>().unwrap());
        assert_eq!(
            parse_bar(&bars["BTC/USD"][0], false)
                .unwrap()
                .map(|b| b.volume),
            Some(Decimal::from(3))
        );
    }

    /// A price f64 cannot hold reads as the text Alpaca sent.
    #[test]
    fn a_price_reads_exactly() {
        let resp: BarsResponse = serde_json::from_str(
            r#"{"bars":{"AAPL":[{"c":1234.5678901,"h":1234.5678901,"l":0.3,"o":0.1,"t":"2026-09-18T13:30:00Z","v":100,"vw":0.30000000000000004}]},"next_page_token":null}"#,
        )
        .expect("a page parses");
        let bar = parse_bar(&resp.bars.expect("bars")["AAPL"][0], false)
            .unwrap()
            .expect("a bar");
        assert_eq!(bar.close.to_string(), "1234.5678901");
        assert_eq!(bar.open.to_string(), "0.1");
        assert_eq!(
            bar.vwap.map(|v| v.to_string()).as_deref(),
            Some("0.30000000000000004")
        );
    }

    #[test]
    fn parse_bar_vw_zero_maps_to_none() {
        let raw = RawBar {
            t: "2024-12-09T13:30:00Z".to_string(),
            o: d(100.0),
            h: d(101.0),
            l: d(99.0),
            c: d(100.5),
            v: d(12_345.0),
            vw: d(0.0), // Alpaca returns 0 for bars with no volume-eligible trades
            n: None,
        };
        let bar = parse_bar(&raw, false).unwrap().expect("valid bar");
        assert_eq!(bar.vwap, None);
    }

    #[test]
    fn parse_bar_rejects_all_zero_ohlc() {
        let raw = RawBar {
            t: "2024-12-09T13:30:00Z".to_string(),
            o: d(0.0),
            h: d(0.0),
            l: d(0.0),
            c: d(0.0),
            v: d(0.0),
            vw: d(0.0),
            n: None,
        };
        assert_eq!(parse_bar(&raw, false).unwrap(), None);
    }

    #[test]
    fn parse_trade_extracts_exchange_and_tape() {
        let raw = RawTrade {
            t: "2024-12-09T13:30:00.123456789Z".to_string(),
            x: "D".to_string(),
            p: d(100.5),
            s: 100,
            c: vec!["@".to_string(), "T".to_string()],
            z: "A".to_string(),
            u: None,
        };
        let trade = parse_trade(&raw).expect("valid trade");
        assert_eq!(trade.exchange, 'D');
        assert_eq!(trade.tape, 'A');
        assert_eq!(trade.price, d(100.5));
        assert_eq!(trade.size, 100);
        // 2024-12-09T13:30:00.123456789Z preserved at ns precision.
        assert_eq!(trade.timestamp_ns, 1_733_751_000_123_456_789);
        assert_eq!(trade.conditions, vec!["@", "T"]);
    }

    #[test]
    fn alpaca_adjustment_maps_bases() {
        // SplitSpinoff MUST stay `split,spin-off`: a change silently re-bases every
        // stored daily bar.
        assert_eq!(
            alpaca_adjustment(Adjustment::SplitSpinoff),
            "split,spin-off"
        );
        assert_eq!(alpaca_adjustment(Adjustment::Split), "split");
        assert_eq!(alpaca_adjustment(Adjustment::Raw), "raw");
    }

    #[test]
    fn alpaca_adjustment_maps_split_dividend_spinoff() {
        assert_eq!(
            alpaca_adjustment(Adjustment::SplitDividendSpinoff),
            "split,dividend,spin-off"
        );
    }

    #[test]
    fn alpaca_interval_maps_known_timeframes() {
        assert_eq!(alpaca_interval(Timeframe::OneMinute), Some("1Min"));
        assert_eq!(alpaca_interval(Timeframe::FifteenMinute), Some("15Min"));
        assert_eq!(alpaca_interval(Timeframe::OneHour), Some("1Hour"));
        assert_eq!(alpaca_interval(Timeframe::Daily), Some("1Day"));
        assert_eq!(alpaca_interval(Timeframe::Weekly), Some("1Week"));
    }

    /// A loopback vendor answering `body` to each of `n` requests, sending
    /// each request line back.
    fn stub(n: usize, body: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
        stub_replies(vec![(200, body); n])
    }

    /// [`stub`] answering `replies` in turn.
    fn stub_replies(
        replies: Vec<(u16, &'static str)>,
    ) -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (stream, (status, body)) in listener.incoming().zip(replies) {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut header = String::new();
                while reader.read_line(&mut header).unwrap_or(0) > 2 {
                    header.clear();
                }
                let _ = tx.send(line.trim_end().to_string());
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            }
        });
        (base, rx)
    }

    /// A pair's bars, snapshot, trades and quotes are asked of `us-1`, the
    /// location that prints (its stream: `live`'s `a_pair_streams_on_the_crypto_socket`).
    #[tokio::test(flavor = "current_thread")]
    async fn a_pairs_data_reads_us_1() {
        let (base, lines) = stub(
            4,
            r#"{"bars":{},"snapshots":{},"trades":{},"quotes":{},"next_page_token":null}"#,
        );
        let c = AlpacaClient::new(
            crate::test_login(),
            PAPER_TRADING_URL,
            Arc::new(ratelimit::RateLimits::new()),
        )
        .with_data_url(&base);
        let pair = "BTC/USD".to_string();
        c.get_bars(
            &it("crypto:BTC/USD"),
            Timeframe::OneMinute,
            1_790_000_000,
            1_790_003_600,
        )
        .await
        .unwrap();
        c.snapshots(InstrumentClass::Crypto, std::slice::from_ref(&pair))
            .await
            .unwrap();
        let (start, end) = ("2026-10-27T00:00:00Z", "2026-10-27T00:01:00Z");
        c.trades_of(InstrumentClass::Crypto, &pair, start, end)
            .await
            .unwrap();
        c.quotes_of(InstrumentClass::Crypto, &pair, start, end, None)
            .await
            .unwrap();
        let asked: Vec<String> = lines.try_iter().collect();
        assert_eq!(asked.len(), 4, "{asked:?}");
        for (line, read) in asked.iter().zip(["bars", "snapshots", "trades", "quotes"]) {
            let path = format!("GET /v1beta3/crypto/us-1/{read}?");
            assert!(line.starts_with(&path), "{asked:?}");
        }
    }

    /// A pair's asset row is asked on the trading host with its slash encoded.
    #[tokio::test(flavor = "current_thread")]
    async fn a_pair_asks_its_asset_with_the_slash_encoded() {
        let (base, lines) = stub(1, r#"{"symbol":"BTC/USD","price_increment":"1"}"#);
        let c = AlpacaClient::new(
            crate::test_login(),
            &base,
            Arc::new(ratelimit::RateLimits::new()),
        );
        let row = c.get_asset(&it("crypto:BTC/USD")).await.unwrap();
        assert_eq!(row["price_increment"], "1");
        assert_eq!(lines.recv().unwrap(), "GET /v2/assets/BTC%2FUSD HTTP/1.1");
    }

    /// The night's tape is Blue Ocean ATS, `feed=boats` on the equity bars
    /// and trades endpoints (docs.alpaca.markets/reference/stockbars); the
    /// trait's reads stay on SIP but for the `24h` session's bars, which ask
    /// SIP and then Blue Ocean.
    #[tokio::test(flavor = "current_thread")]
    async fn boats_reads_ask_boats_and_a_24h_read_asks_sip_then_boats() {
        let (base, lines) = stub(5, r#"{"bars":{},"trades":{},"next_page_token":null}"#);
        let c = AlpacaClient::new(
            crate::test_login(),
            PAPER_TRADING_URL,
            Arc::new(ratelimit::RateLimits::new()),
        )
        .with_data_url(&base);
        let (from, to) = (1_790_000_000, 1_790_003_600);
        c.bars_on(
            HistoryFeed::Boats,
            &it("equity:AAPL"),
            Timeframe::OneMinute,
            from,
            to,
            Adjustment::SplitSpinoff,
        )
        .await
        .unwrap();
        let at = |s| DateTime::<Utc>::from_timestamp(s, 0).unwrap();
        c.trades_on(HistoryFeed::Boats, &it("equity:AAPL"), at(from), at(to))
            .await
            .unwrap();
        c.get_bars(&it("equity:AAPL"), Timeframe::OneMinute, from, to)
            .await
            .unwrap();
        c.get_bars_session(
            &it("equity:AAPL"),
            Timeframe::OneMinute,
            from,
            to,
            Adjustment::SplitSpinoff,
            EquitySession::H24,
        )
        .await
        .unwrap();
        let asked: Vec<String> = lines.try_iter().collect();
        assert!(asked[0].starts_with("GET /v2/stocks/bars?"), "{asked:?}");
        assert!(asked[0].contains("&feed=boats&"), "{asked:?}");
        assert!(asked[1].starts_with("GET /v2/stocks/trades?"), "{asked:?}");
        assert!(asked[1].contains("&feed=boats&"), "{asked:?}");
        assert!(asked[2].contains("&feed=sip&"), "{asked:?}");
        assert!(asked[3].contains("&feed=sip&"), "{asked:?}");
        assert!(asked[4].contains("&feed=boats&"), "{asked:?}");
    }

    /// A stock's 1h is asked for the extended and `24h` sessions and its 4h in
    /// none; the rest refuse before any request, a pair's goes to the crypto
    /// path in any session.
    #[tokio::test(flavor = "current_thread")]
    async fn a_stocks_hour_tiers_are_asked_where_they_sit_on_tajis_grid() {
        let (base, lines) = stub(5, r#"{"bars":{},"next_page_token":null}"#);
        let c = AlpacaClient::new(
            crate::test_login(),
            PAPER_TRADING_URL,
            Arc::new(ratelimit::RateLimits::new()),
        )
        .with_data_url(&base);
        let (from, to) = (1_790_000_000, 1_790_086_400);
        let ask = |item: &str, tf, session| {
            c.get_bars_session(&it(item), tf, from, to, Adjustment::SplitSpinoff, session)
        };
        assert!(
            ask("equity:AAPL", Timeframe::OneHour, EquitySession::Regular)
                .await
                .is_err()
        );
        for session in [
            EquitySession::Regular,
            EquitySession::Extended,
            EquitySession::H24,
        ] {
            assert!(
                ask("equity:AAPL", Timeframe::FourHour, session)
                    .await
                    .is_err()
            );
        }
        ask("equity:AAPL", Timeframe::OneHour, EquitySession::Extended)
            .await
            .unwrap();
        ask("equity:AAPL", Timeframe::OneHour, EquitySession::H24)
            .await
            .unwrap();
        ask(
            "crypto:BTC/USD",
            Timeframe::FourHour,
            EquitySession::Regular,
        )
        .await
        .unwrap();
        let asked: Vec<String> = lines.try_iter().collect();
        assert_eq!(asked.len(), 4, "{asked:?}");
        assert!(asked[0].contains("timeframe=1Hour") && asked[0].contains("&feed=sip&"));
        assert!(asked[1].contains("timeframe=1Hour") && asked[1].contains("&feed=sip&"));
        assert!(asked[2].contains("timeframe=1Hour") && asked[2].contains("&feed=boats&"));
        assert!(asked[3].contains("/crypto/") && asked[3].contains("timeframe=4Hour"));
    }

    /// A `24h` read is SIP's minutes from 04:00 to 20:00 ET and Blue Ocean's
    /// overnight in one ascending series: a minute both answer is the one of
    /// the feed whose hours it is in, and a feed's minute outside its hours
    /// is dropped. The pull keeps each feed's page cut so.
    #[tokio::test(flavor = "current_thread")]
    async fn a_24h_read_merges_sip_and_boats_by_time() {
        let (base, _lines) = stub_replies(vec![
            (
                200,
                r#"{"bars":{"AAPL":[{"t":"2026-09-15T19:59:00Z","o":1,"h":1,"l":1,"c":1,"v":1},{"t":"2026-09-16T00:00:00Z","o":2,"h":2,"l":2,"c":2,"v":2},{"t":"2026-09-16T03:00:00Z","o":6,"h":6,"l":6,"c":6,"v":6}]},"next_page_token":null}"#,
            ),
            (
                200,
                r#"{"bars":{"AAPL":[{"t":"2026-09-16T00:00:00Z","o":9,"h":9,"l":9,"c":9,"v":9},{"t":"2026-09-16T01:00:00Z","o":3,"h":3,"l":3,"c":3,"v":3},{"t":"2026-09-15T00:30:00Z","o":4,"h":4,"l":4,"c":4,"v":4},{"t":"2026-09-15T19:00:00Z","o":5,"h":5,"l":5,"c":5,"v":5}]},"next_page_token":null}"#,
            ),
        ]);
        let c = AlpacaClient::new(
            crate::test_login(),
            PAPER_TRADING_URL,
            Arc::new(ratelimit::RateLimits::new()),
        )
        .with_data_url(&base);
        let raw = c
            .get_bars_session_raw(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                1_789_430_000,
                1_789_530_000,
                Adjustment::SplitSpinoff,
                EquitySession::H24,
            )
            .unwrap()
            .await
            .unwrap();
        let bars = parse_item(&raw, &it("equity:AAPL")).unwrap();
        let got: Vec<(i64, Decimal)> = bars.iter().map(|b| (b.time, b.close)).collect();
        assert_eq!(
            got,
            vec![
                (1_789_432_200, Decimal::from(4)),
                (1_789_502_340, Decimal::from(1)),
                (1_789_516_800, Decimal::from(9)),
                (1_789_520_400, Decimal::from(3)),
            ]
        );
    }

    /// Many stocks' bars are one `StockBars` request naming them all, answered
    /// per symbol in the asked order; a pair is left to its own read.
    #[tokio::test(flavor = "current_thread")]
    async fn many_stocks_are_one_multi_symbol_request() {
        let (base, lines) = stub(
            1,
            r#"{"bars":{"B":[{"t":"2026-09-15T04:00:00Z","o":2,"h":2,"l":2,"c":2,"v":1}],"A":[{"t":"2026-09-15T04:00:00Z","o":1,"h":1,"l":1,"c":1,"v":1}]},"next_page_token":null}"#,
        );
        let c = AlpacaClient::new(
            crate::test_login(),
            PAPER_TRADING_URL,
            Arc::new(ratelimit::RateLimits::new()),
        )
        .with_data_url(&base);
        assert_eq!(c.batch(), 100);
        let items = [it("equity:A"), it("equity:B"), it("crypto:BTC/USD")];
        let got = c
            .get_bars_many(
                &items,
                Timeframe::Daily,
                1_789_430_400,
                1_789_516_800,
                Adjustment::SplitSpinoff,
            )
            .await
            .unwrap();
        let closes: Vec<(usize, Vec<Decimal>)> = got
            .into_iter()
            .map(|(i, bars)| (i, bars.iter().map(|b| b.close).collect()))
            .collect();
        assert_eq!(closes, [(0, vec![d(1.0)]), (1, vec![d(2.0)])]);
        let asked: Vec<String> = lines.try_iter().collect();
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert!(
            asked[0].starts_with("GET /v2/stocks/bars?symbols=A,B&"),
            "{asked:?}"
        );
    }

    /// A 429 is the venue's answer, not a pause: one request, `RateLimited`.
    #[tokio::test(flavor = "current_thread")]
    async fn a_bars_read_answers_rate_limited_on_the_first_429() {
        let (base, lines) = stub_replies(vec![
            (429, r#"{"message":"too many requests"}"#),
            (200, r#"{"bars":{},"next_page_token":null}"#),
        ]);
        let c = AlpacaClient::new(
            crate::test_login(),
            PAPER_TRADING_URL,
            Arc::new(ratelimit::RateLimits::new()),
        )
        .with_data_url(&base);
        let err = c
            .get_bars(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                1_790_000_000,
                1_790_003_600,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::RateLimited { .. }), "{err:?}");
        assert_eq!(lines.try_iter().count(), 1, "never resent");
    }

    /// A body that does not decode will not decode on a retry: `Provider` at
    /// once, one request.
    #[tokio::test(flavor = "current_thread")]
    async fn a_body_that_does_not_decode_is_provider_without_a_retry() {
        let (base, lines) = stub(1, r#"{"bars":"not a map"}"#);
        let c = AlpacaClient::new(
            crate::test_login(),
            PAPER_TRADING_URL,
            Arc::new(ratelimit::RateLimits::new()),
        )
        .with_data_url(&base);
        let err = c
            .get_bars(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                1_790_000_000,
                1_790_003_600,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)), "{err:?}");
        assert_eq!(lines.try_iter().count(), 1, "never resent");
    }

    /// A refused connect is retried, and each attempt draws the budget again.
    #[tokio::test(flavor = "current_thread")]
    async fn a_transport_fault_re_admits_each_attempt() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        let limits = Arc::new(ratelimit::RateLimits::new());
        let c = AlpacaClient::new(crate::test_login(), PAPER_TRADING_URL, limits.clone())
            .with_data_url(&base);
        let err = c
            .get_bars(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                1_790_000_000,
                1_790_003_600,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Network(_)), "{err:?}");
        assert_eq!(
            limits.budget(ratelimit::Scope::Data).spend().used,
            MAX_RETRIES + 1
        );
    }

    #[tokio::test]
    async fn warm_sends_a_metadata_get_per_data_connection_and_one_clock_get() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let (data, trading) = (MockServer::start().await, MockServer::start().await);
        for server in [&data, &trading] {
            Mock::given(matchers::any())
                .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
                .mount(server)
                .await;
        }
        let limits = Arc::new(ratelimit::RateLimits::new());
        AlpacaClient::new(crate::test_login(), &trading.uri(), limits.clone())
            .with_data_url(&data.uri())
            .warm(3)
            .await;
        async fn sent(server: &MockServer) -> Vec<String> {
            server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .map(|r| format!("{} {}", r.method, r.url.path()))
                .collect()
        }
        assert_eq!(sent(&data).await, ["GET /v2/stocks/meta/exchanges"; 3]);
        assert_eq!(sent(&trading).await, ["GET /v2/clock"]);
        assert_eq!(limits.budget(ratelimit::Scope::Data).spend().used, 3);
        assert_eq!(limits.budget(ratelimit::Scope::Clock).spend().used, 1);
    }

    /// The client asks gzip of every host, bars included: the data host serves it.
    #[tokio::test]
    async fn the_client_asks_for_gzip() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        Mock::given(matchers::any())
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        let limits = Arc::new(ratelimit::RateLimits::new());
        AlpacaClient::new(crate::test_login(), &server.uri(), limits)
            .with_data_url(&server.uri())
            .warm(1)
            .await;
        for request in server.received_requests().await.unwrap() {
            let asked = request.headers.get("accept-encoding").unwrap();
            assert!(asked.to_str().unwrap().contains("gzip"), "{asked:?}");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn alpaca_client_is_market_data() {
        // Compile-time proof that `AlpacaClient: HistoricalData + LiveStream
        // + Sealed` and therefore satisfies the blanket `MarketData` impl.
        // `AlpacaClient::new` spawns the request-rate reporter, so the test
        // needs a Tokio runtime in scope.
        fn _accepts<T: taji_plugin::vendor::brokerage::MarketData>(_: &T) {}
        let rl = Arc::new(ratelimit::RateLimits::new());
        let c = AlpacaClient::new(crate::test_login(), PAPER_TRADING_URL, rl);
        _accepts(&c);
    }

    /// `OptionBars` is asked daily for the contracts together, its pages followed
    /// as sent; 101 contracts are refused unsent.
    #[tokio::test]
    async fn option_bars_ask_the_contracts_together() {
        use wiremock::matchers::{method, path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1beta1/options/bars"))
            .and(query_param("symbols", "SPY241205C00600000,SPY241205P00600000"))
            .and(query_param("timeframe", "1Day"))
            .and(query_param("start", "2024-12-02T05:00:00Z"))
            .and(query_param("end", "2024-12-04T05:00:00Z"))
            .and(query_param("limit", "10000"))
            .and(query_param("sort", "asc"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"bars":{"SPY241205C00600000":[{"t":"2024-12-02T05:00:00Z","v":10}]},"next_page_token":null}"#,
            ))
            .expect(1)
            .mount(&server)
            .await;
        let client = AlpacaClient::new(
            crate::test_login(),
            PAPER_TRADING_URL,
            Arc::new(ratelimit::RateLimits::new()),
        )
        .with_data_url(&server.uri());
        let contracts = ["SPY241205C00600000", "SPY241205P00600000"].map(String::from);
        let raw = client
            .option_bars_raw(&contracts, 1_733_115_600, 1_733_288_400)
            .await
            .expect("answered");
        assert_eq!(raw.pages.len(), 1);
        let many = vec!["SPY241205C00600000".to_string(); 101];
        assert!(client.option_bars_raw(&many, 0, 1).await.is_err());
    }

    /// A batch is cut per name with its values as sent, in page order, and the
    /// parse of that cut is the batch read's answer.
    #[tokio::test]
    async fn a_batch_answers_each_name_its_own_pages_untouched() {
        use wiremock::matchers::{method, path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        const FIRST: &str = r#"[{"t":"2024-01-02T05:00:00Z", "o":10.50,"h":11,"l":9,"c":10,"v":100,"n":5,"vw":10}]"#;
        const SECOND: &str =
            r#"[{"t":"2024-01-03T05:00:00Z","o":12,"h":13,"l":11,"c":12,"v":100,"n":5,"vw":12}]"#;
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v2/stocks/bars"))
            .and(query_param("page_token", "next"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"bars":{{"AAPL":{SECOND}}},"next_page_token":null}}"#
            )))
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v2/stocks/bars"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"bars":{{"AAPL":{FIRST},"MSFT":{SECOND}}},"next_page_token":"next"}}"#
            )))
            .mount(&server)
            .await;
        let client = AlpacaClient::new(
            crate::test_login(),
            PAPER_TRADING_URL,
            Arc::new(ratelimit::RateLimits::new()),
        )
        .with_data_url(&server.uri());
        let items = [it("equity:AAPL"), it("equity:ZZZZ"), it("equity:MSFT")];
        let (from, to) = (1_704_153_600, 1_704_326_400);
        let raw = client
            .get_bars_many_raw(&items, Timeframe::Daily, from, to, Adjustment::Raw)
            .expect("offered")
            .await
            .expect("answered");
        let pages = |i: usize| -> Vec<String> {
            raw[i]
                .1
                .pages
                .iter()
                .map(|page| String::from_utf8(page.to_vec()).expect("text"))
                .collect()
        };
        assert_eq!(raw[0].0, 0);
        assert_eq!(
            pages(0),
            [
                format!(r#"{{"bars":{{"AAPL":{FIRST}}}}}"#),
                format!(r#"{{"bars":{{"AAPL":{SECOND}}}}}"#),
            ]
        );
        assert!(pages(1).is_empty(), "a name with no bars has an entry");
        assert_eq!(pages(2), [format!(r#"{{"bars":{{"MSFT":{SECOND}}}}}"#)]);
        let request = serde_json::Value::from(raw[0].1.request.clone());
        assert_eq!(request[0]["method"], "GET");
        assert!(
            request[0]["url"]
                .as_str()
                .expect("url")
                .ends_with("/v2/stocks/bars")
        );
        assert_eq!(request[0]["params"]["feed"], "sip");
        assert_eq!(request[1]["params"]["page_token"], "next");
        assert!(!request.to_string().contains("SECRET"));

        let parsed = parse_bars(raw[0].1.format, &raw[0].1.pages, "AAPL", false).expect("bars");
        let read = client
            .get_bars_many(&items, Timeframe::Daily, from, to, Adjustment::Raw)
            .await
            .expect("answered");
        assert_eq!(parsed.len(), 2);
        assert_eq!(read[0].1, parsed);
    }

    #[test]
    fn parse_bars_reads_pages_back_to_back_and_refuses_what_it_cannot() {
        const A: &str = r#"{"bars":{"AAPL":[{"t":"2024-01-03T05:00:00Z","o":2,"h":2,"l":2,"c":2,"v":1}]},"next_page_token":"x"}"#;
        const B: &str = r#"{"bars":{"AAPL":[{"t":"2024-01-02T05:00:00Z","o":1,"h":1,"l":1,"c":1,"v":1}, {"t":"2024-01-03T05:00:00Z","o":3,"h":3,"l":3,"c":3,"v":1}],"MSFT":[]}}"#;
        let body = Bytes::from(format!("{A}{B}"));
        let bars = parse_bars(BARS_FORMAT, &[body], "AAPL", false).expect("bars");
        let times: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
        assert_eq!(times, [1_704_171_600, 1_704_258_000]);
        assert_eq!(bars[1].open, Decimal::from(2), "the first answer of a time");
        assert!(parse_bars(BARS_FORMAT, &[Bytes::from_static(b"{nope")], "AAPL", false).is_err());
        assert!(parse_bars("alpaca.bars.v0", &[], "AAPL", false).is_err());
    }
}
