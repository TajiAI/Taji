//! Yahoo Finance through the Python library yfinance, called in a worker
//! process ([`Worker`]), and its streamer's socket in Rust
//! ([`stream`]); the only code that calls Yahoo. Keyless; yfinance's own
//! headers stand (`plugins/yahoo/README.md`). They are served as the hub's
//! `yahoo` provider by [`source::Yahoo`], the source this plugin registers.

#![forbid(unsafe_code)]

mod offer;
pub mod source;
pub mod stream;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use bytes::Bytes;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::ProviderId;
use taji_plugin::vendor::python::{Module, Worker};
use taji_plugin::vendor::releases::Event;
use taji_plugin::vendor::types::{OHLCV, Timeframe};
use tokio::sync::OnceCell;

/// The plugin a binary composes: `taji::Kernel::new().add(taji_yahoo::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(source::Yahoo::default);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

/// The id this plugin registers its source under.
pub const ID: &str = "yahoo";

/// The provider [`ID`] names.
#[must_use]
pub fn provider() -> ProviderId {
    ProviderId::register(ID).expect("a provider id")
}

const YAHOO: &str = include_str!("yahoo.py");

/// One request's bound.
const TIMEOUT: Duration = Duration::from_secs(30);
/// `init`'s, the worker's own: it starts Python and imports yfinance, off a
/// cold disk the first time.
const INIT: Duration = Duration::from_secs(600);
/// Default hold after a Yahoo 429 (`YFRateLimitError`).
const RETRY_AFTER: Duration = Duration::from_secs(60);
const RATE_LIMITED_PREFIX: &str = "rate_limited:";

/// Extract the retry-after window in ms if `err` is a typed Yahoo rate-limit refusal.
pub(crate) fn rate_limited_ms(err: &str) -> Option<u64> {
    let rest = err.strip_prefix(RATE_LIMITED_PREFIX)?;
    let (ms, _) = rest.split_once(':')?;
    ms.parse().ok()
}

fn is_rate_limit(err: &str) -> bool {
    err.contains("TAJI_RATE_LIMITED")
        || err.contains("YFRateLimitError")
        || err.contains("Too Many Requests")
}

fn format_rate_limited(retry_after_ms: u64, detail: &str) -> String {
    format!("{RATE_LIMITED_PREFIX}{retry_after_ms}:{detail}")
}

/// Shared backoff hold on Yahoo after a 429 so concurrent callers do not keep
/// hammering the worker while rate-limited.
struct RateHold {
    until: Mutex<Option<Instant>>,
    window: Duration,
}

impl RateHold {
    fn new(window: Duration) -> Self {
        Self {
            until: Mutex::new(None),
            window,
        }
    }

    fn check(&self) -> Result<(), String> {
        let now = Instant::now();
        let guard = self
            .until
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(until) = *guard
            && until > now
        {
            let remaining_ms = (until - now).as_millis().min(u128::from(u64::MAX)) as u64;
            return Err(format_rate_limited(
                remaining_ms.max(1),
                "yahoo rate limited",
            ));
        }
        Ok(())
    }

    fn note_error(&self, err: String) -> String {
        if is_rate_limit(&err) {
            let until = Instant::now() + self.window;
            let mut guard = self
                .until
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *guard = Some(until);
            format_rate_limited(self.window.as_millis() as u64, &err)
        } else {
            err
        }
    }
}

/// What the worker may reach: Yahoo's hosts as yfinance 1.8.0 calls them.
pub const HOSTS: &[&str] = &[
    "query1.finance.yahoo.com",
    "query2.finance.yahoo.com",
    "finance.yahoo.com",
    "fc.yahoo.com",
    "guce.yahoo.com",
    "consent.yahoo.com",
];

/// A symbol's `Ticker.info` figures, as Yahoo states them: an unknown symbol
/// is every figure `None`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Info {
    /// As asked, in Yahoo's spelling (`BRK-B`).
    pub symbol: String,
    pub market_cap: Option<f64>,
    pub pe: Option<f64>,
    pub pb: Option<f64>,
    pub eps_ttm: Option<f64>,
    pub beta: Option<f64>,
    pub shares_outstanding: Option<f64>,
    pub float_shares: Option<f64>,
    pub high_52w: Option<f64>,
    pub low_52w: Option<f64>,
    pub avg_volume_10d: Option<f64>,
    pub avg_volume_3m: Option<f64>,
    /// In percent: `0.31` is 0.31 %.
    pub dividend_yield: Option<f64>,
    /// The annual dividend per share.
    pub dividend_rate: Option<f64>,
    /// Midnight UTC of the ex-dividend day.
    pub ex_dividend_utc: Option<i64>,
    /// The next earnings window's start.
    pub earnings_utc: Option<i64>,
    pub employees: Option<i64>,
    pub ceo: Option<String>,
    /// The exchange's IANA zone.
    pub time_zone: Option<String>,
    /// The price's decimals.
    pub price_hint: Option<i64>,
    /// A continuous future's front contract (`ESZ26.CME` for `ES=F`).
    pub underlying_symbol: Option<String>,
    /// `longName`; a future states only its `short_name`.
    pub name: Option<String>,
    pub short_name: Option<String>,
    /// `EQUITY`, `ETF`, `MUTUALFUND`, `INDEX`, `FUTURE`, `CRYPTOCURRENCY`, `OPTION`.
    pub quote_type: Option<String>,
    /// Yahoo's exchange code (`NMS`, `NYQ`, `PCX`, `CME`).
    pub exchange: Option<String>,
    pub currency: Option<String>,
    pub sector: Option<String>,
    pub industry: Option<String>,
    pub summary: Option<String>,
    pub website: Option<String>,
    pub city: Option<String>,
    pub state: Option<String>,
    /// The country's name (`United States`).
    pub country: Option<String>,
}

/// A bars read's interval: Yahoo's 1m reaches 30 days back, 8 days a request;
/// 5m and 30m reach 60 days, `60m` and `4h` 730. Yahoo counts `60m` and `4h`
/// from the session's open, so `prepost` hours break at 09:30 and are refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interval {
    OneMinute,
    FiveMinute,
    ThirtyMinute,
    Hour,
    FourHour,
    Daily,
}

impl Interval {
    /// The size Yahoo is asked `timeframe` bars in, `None` where it has none.
    #[must_use]
    pub fn of(timeframe: Timeframe) -> Option<Self> {
        match timeframe {
            Timeframe::OneMinute => Some(Self::OneMinute),
            Timeframe::FiveMinute => Some(Self::FiveMinute),
            Timeframe::ThirtyMinute => Some(Self::ThirtyMinute),
            Timeframe::OneHour => Some(Self::Hour),
            Timeframe::FourHour => Some(Self::FourHour),
            Timeframe::Daily => Some(Self::Daily),
            _ => None,
        }
    }
}

/// The parser and version of a bars answer kept raw: `yahoo.py`'s JSON text,
/// as [`Client::bars_raw`] returns it and [`parse_bars`] reads it.
pub const BARS_FORMAT: &str = "yahoo.bars.v1";
/// [`Raw::format`](taji_brokerage::traits::Raw) of a `search` answer: one `search` page of [`Client::page`].
pub const SEARCH_FORMAT: &str = "yahoo.search.v1";
/// Of a `screener` answer: one [`Client::screen`] page.
pub const SCREENER_FORMAT: &str = "yahoo.screener.v1";
/// Of an `instrument` answer: one [`Client::listings`] page.
pub const INSTRUMENT_FORMAT: &str = "yahoo.instrument.v1";
/// Of a `fundamentals` answer: the statement's, `info`'s, `shorts`' or `analyst`'s page.
pub const FUNDAMENTALS_FORMAT: &str = "yahoo.fundamentals.v1";
/// Of a `statistics` answer: one `open_interest` page.
pub const STATISTICS_FORMAT: &str = "yahoo.statistics.v1";
/// Of a `news` answer: one [`Client::news`] page.
pub const NEWS_FORMAT: &str = "yahoo.news.v1";
/// Of an `earnings` answer: a symbol's `earnings` page then its
/// `actions`, or the market calendar's pages.
pub const EARNINGS_FORMAT: &str = "yahoo.earnings.v1";
/// Of a `corporate_actions` answer: a symbol's `actions` page, or the
/// splits calendar's pages.
pub const CORPORATE_ACTIONS_FORMAT: &str = "yahoo.corporate_actions.v1";
/// Of an `estimates` answer: one `estimates` page.
pub const ESTIMATES_FORMAT: &str = "yahoo.estimates.v1";
/// Of a `ratings` answer: one `ratings` page.
pub const RATINGS_FORMAT: &str = "yahoo.ratings.v1";
/// Of an `ipos` answer: the offerings calendar's pages.
pub const IPOS_FORMAT: &str = "yahoo.ipos.v1";
/// Of a `chains` answer: the [`Client::chain`] page, or on `strikes=0` the
/// `expiries` page (the listing, no chain fetched), then the `info` page that
/// showed an empty answer to be a listed symbol's, then the hub's own
/// `{"chain_read": {"answered_us": ...}}` document.
pub const CHAINS_FORMAT: &str = "yahoo.chains.v1";

/// A `yahoo.py` call's answer as it entered Rust: Python's JSON text.
#[derive(Debug, Clone)]
pub struct Page {
    pub body: String,
    /// Each yfinance call as `yahoo.py` made it, never a secret.
    pub request: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct Answer<T> {
    answer: T,
}

/// The `answer` of every [`Client::page`] document in `pages`, a page holding
/// one or several back to back (a replay joins them).
///
/// # Errors
/// A document that is not a `T` answer.
pub fn answers<T: serde::de::DeserializeOwned>(pages: &[Bytes]) -> Result<Vec<T>, String> {
    let mut out = Vec::new();
    for page in pages {
        for got in serde_json::Deserializer::from_slice(page).into_iter::<Answer<T>>() {
            out.push(got.map_err(|e| format!("yahoo answer: {e}"))?.answer);
        }
    }
    Ok(out)
}

/// The one answer a single-call product keeps.
///
/// # Errors
/// As [`answers`], or a body that holds none.
pub fn answer<T: serde::de::DeserializeOwned>(pages: &[Bytes]) -> Result<T, String> {
    answers(pages)?
        .into_iter()
        .next()
        .ok_or_else(|| "yahoo: no answer".to_string())
}

/// A market calendar's rows in `pages` ([`Client::calendar_pages`]), a row on
/// two pages once.
///
/// # Errors
/// As [`answers`].
pub fn listed<T: PartialEq + serde::de::DeserializeOwned>(
    pages: &[Bytes],
) -> Result<Listed<T>, String> {
    let mut out: Listed<T> = Vec::new();
    for (_, rows) in answers::<(usize, Listed<T>)>(pages)? {
        for row in rows {
            if !out.contains(&row) {
                out.push(row);
            }
        }
    }
    Ok(out)
}

/// One bar off `Ticker.history(auto_adjust=False)`: split-adjusted, rounded
/// to the symbol's `priceHint`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Bar {
    /// A daily bar's exchange-local date at midnight UTC, else its start.
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

/// A symbol's bars over a span, and what dates its forming one.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Bars {
    pub bars: Vec<Bar>,
    /// The price's decimals.
    pub price_hint: Option<i64>,
    /// When the current or next regular session closes.
    pub session_end: Option<i64>,
    /// That session's exchange-local date at midnight UTC.
    pub session_day: Option<i64>,
}

/// One dividend: per share, split-adjusted by every split after it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Dividend {
    /// The ex-date, `YYYY-MM-DD`, as Yahoo dates it.
    pub day: String,
    pub amount: f64,
}

/// One split: new shares per old (`4.0` is 4-for-1, `0.1` 1-for-10).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Split {
    /// The ex-date, `YYYY-MM-DD`.
    pub day: String,
    pub ratio: f64,
}

/// One split off the market's calendar: `new` shares for `old`, as Yahoo
/// states them (`3` for `2`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CalendarSplit {
    /// The payable date, `YYYY-MM-DD`.
    pub day: String,
    pub old: f64,
    pub new: f64,
}

/// A symbol's every dividend and split, ascending.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Actions {
    pub dividends: Vec<Dividend>,
    pub splits: Vec<Split>,
    pub currency: Option<String>,
}

/// One earnings release off Yahoo's calendar page.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Earning {
    /// The report's New York date, `YYYY-MM-DD`.
    pub day: String,
    /// `bmo` or `amc` where Yahoo says so: the market calendar's `Timing`, a
    /// symbol's page its rounded hour (before 9 or from 16).
    pub timing: Option<String>,
    pub estimate: Option<f64>,
    pub actual: Option<f64>,
    /// Yahoo's `Surprise(%)`, in percent.
    pub surprise_pct: Option<f64>,
    /// The next report's `Revenue Average` off `Ticker.calendar`; the market
    /// calendar states none.
    pub revenue_estimate: Option<f64>,
}

/// One offering off Yahoo's IPO calendar, its dates `YYYY-MM-DD` in New
/// York.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Ipo {
    pub company: Option<String>,
    /// As Yahoo shows it (`Nasdaq`, `NYSE American`).
    pub exchange: Option<String>,
    pub filed: Option<String>,
    pub amended: Option<String>,
    pub listing: Option<String>,
    pub price_low: Option<f64>,
    pub price_high: Option<f64>,
    pub offer_price: Option<f64>,
    pub shares: Option<f64>,
    pub currency: Option<String>,
    /// `dealtype`: `Expected` on every row measured (`plugins/yahoo/README.md`).
    pub deal_type: Option<String>,
}

/// A market calendar's rows, each under its Yahoo ticker.
pub type Listed<T> = Vec<(String, T)>;

/// The most pages one calendar day is read in, [`PAGE`] rows each.
pub const PAGES: usize = 20;
/// Yahoo's page cap; a shorter page is the last.
pub const PAGE: usize = 100;

/// One option contract's row as Yahoo serves it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Contract {
    /// OCC, unpadded (`AAPL261030C00200000`).
    pub contract: String,
    /// The last print's instant.
    pub last_trade: Option<i64>,
    pub last: Option<f64>,
    pub bid: Option<f64>,
    pub ask: Option<f64>,
    pub volume: Option<i64>,
    pub open_interest: Option<i64>,
    /// A fraction: `0.25` is 25 %.
    pub iv: Option<f64>,
}

/// An underlying's listed expiries, its price and the contracts of the
/// expiries asked.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Chain {
    /// Every listed expiry, `YYYY-MM-DD`, ascending.
    pub expiries: Vec<String>,
    pub spot: Option<f64>,
    pub rows: Vec<Contract>,
}

/// One statement period: its end, `YYYY-MM-DD` (Yahoo's month end), and
/// each line Yahoo states by its own key (`TotalRevenue`, `CurrentDebt`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Period {
    pub end: String,
    pub lines: BTreeMap<String, f64>,
}

/// One statement's periods, each newest first, and the issuer's reporting
/// currency (`financialCurrency`: `JPY`), `None` where Yahoo states none.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Statements {
    pub annual: Vec<Period>,
    pub quarterly: Vec<Period>,
    pub currency: Option<String>,
}

/// One `yf.Search` quote.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Found {
    /// Yahoo's spelling.
    pub symbol: String,
    /// Yahoo's quote type: `EQUITY`, `ETF`, `INDEX`, `FUTURE`, ….
    pub kind: String,
    pub name: Option<String>,
    /// The venue as Yahoo shows it (`NASDAQ`, `NYSEArca`).
    pub exchange: Option<String>,
}

/// One story off a symbol's news.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Story {
    /// Yahoo's `uuid`.
    pub id: String,
    pub title: String,
    pub publisher: Option<String>,
    pub url: Option<String>,
    /// `providerPublishTime`.
    pub time: i64,
    /// Yahoo's `type`: `STORY`, `VIDEO`, ….
    pub kind: Option<String>,
    /// The thumbnail's original size.
    pub image_url: Option<String>,
    /// Every ticker the story tags, in Yahoo's spelling.
    pub symbols: Vec<String>,
}

/// A symbol's last price and book now.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Quote {
    /// Yahoo's spelling.
    pub symbol: String,
    /// `regularMarketPrice`.
    pub last: Option<f64>,
    /// The last regular-session print's instant.
    pub time: Option<i64>,
    pub bid: Option<f64>,
    pub ask: Option<f64>,
    /// Yahoo's own count, its unit unstated.
    pub bid_size: Option<f64>,
    pub ask_size: Option<f64>,
    /// `exchangeDataDelayedBy`, minutes.
    pub delayed_by: Option<i64>,
    /// `quoteSourceName` (`Nasdaq Real Time Price`, `Delayed Quote`).
    pub source: Option<String>,
    pub price_hint: Option<i64>,
    /// `regularMarketPreviousClose`, `regularMarketChange` and
    /// `regularMarketChangePercent` (in percent): the regular session's, apart
    /// from `preMarketChange` and `postMarketChange`.
    pub prev_close: Option<f64>,
    pub change: Option<f64>,
    pub change_pct: Option<f64>,
    /// The regular session's `regularMarketOpen`, `regularMarketDayHigh`,
    /// `regularMarketDayLow`, `regularMarketPrice` and `regularMarketVolume`,
    /// of the session `time` falls in (yesterday's before the open).
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub close: Option<f64>,
    pub volume: Option<i64>,
}

/// The most pages one economic read asks, [`PAGE`] rows each.
const ECONOMIC_PAGES: usize = 30;

/// Yahoo's cap on a screen's rows.
pub const SCREEN_MAX: usize = 250;

/// One quote off a predefined screen, ranked by its position.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Screened {
    /// Yahoo's spelling.
    pub symbol: String,
    /// Yahoo's `quoteType` (`EQUITY`, `CRYPTOCURRENCY`, `FUTURE`, …).
    pub quote_type: Option<String>,
    pub name: Option<String>,
    pub last: Option<f64>,
    pub change: Option<f64>,
    /// In percent: `22.7` is 22.7 %.
    pub change_pct: Option<f64>,
    pub volume: Option<f64>,
    pub market_cap: Option<f64>,
    /// Yahoo's exchange code.
    pub exchange: Option<String>,
}

/// A symbol's identity keys off `Ticker.info`; an unknown symbol's are all
/// `None`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Listing {
    /// As asked, in Yahoo's spelling.
    pub symbol: String,
    pub quote_type: Option<String>,
    pub exchange: Option<String>,
    /// `fullExchangeName` (`NasdaqGS`).
    pub exchange_name: Option<String>,
    pub currency: Option<String>,
    /// `REGULAR`, `PRE`, `POST`, `CLOSED`, ….
    pub market_state: Option<String>,
    pub time_zone: Option<String>,
    /// A continuous future's front contract.
    pub front: Option<String>,
    /// Yahoo's own trading flag, false for AAPL: not a venue's.
    pub tradeable: Option<bool>,
    pub first_trade_utc: Option<i64>,
    /// A future's last day, midnight UTC.
    pub expire_utc: Option<i64>,
}

/// A symbol's short interest as Yahoo states it: the month's figure and the
/// one before, each with its settlement day (`YYYY-MM-DD`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Shorts {
    pub shares: Option<f64>,
    pub day: Option<String>,
    pub prior_shares: Option<f64>,
    pub prior_day: Option<String>,
    /// `shortRatio`.
    pub days_to_cover: Option<f64>,
    /// `shortPercentOfFloat`, a fraction.
    pub percent_of_float: Option<f64>,
}

/// `analyst_price_targets`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Targets {
    pub current: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub mean: Option<f64>,
    pub median: Option<f64>,
}

/// One `recommendations` row: analysts by rating, `period` a month back
/// (`0m` now, `-1m`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Rating {
    pub period: Option<String>,
    pub strong_buy: Option<i64>,
    pub buy: Option<i64>,
    pub hold: Option<i64>,
    pub sell: Option<i64>,
    pub strong_sell: Option<i64>,
}

/// One `upgrades_downgrades` row, but when it was.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Change {
    pub firm: Option<String>,
    pub to_grade: Option<String>,
    pub from_grade: Option<String>,
    /// `up`, `down`, `main`, `init`, ….
    pub action: Option<String>,
    /// `Raises`, `Lowers`, ….
    pub target_action: Option<String>,
    /// 0 where none is stated, as `prior_target`.
    pub target: Option<f64>,
    pub prior_target: Option<f64>,
}

/// A [`Change`] of `analyst`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Graded {
    /// The grade's date, `YYYY-MM-DD`.
    pub day: String,
    #[serde(flatten)]
    pub change: Change,
}

/// A [`Change`] of `ratings`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Rated {
    /// The action's instant.
    pub at: i64,
    #[serde(flatten)]
    pub change: Change,
}

/// A symbol's analyst coverage: empty for one no analyst covers.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Analyst {
    pub target: Targets,
    pub ratings: Vec<Rating>,
    /// Every one Yahoo lists, newest first.
    pub changes: Vec<Graded>,
}

/// Analysts' consensus of one figure of one period: no figures, or zeros of 0
/// analysts, where none covers it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Consensus {
    pub low: Option<f64>,
    pub mean: Option<f64>,
    pub high: Option<f64>,
    pub analysts: Option<i64>,
    /// The figure's own: TM's EPS is in `USD`, its revenue in `JPY`.
    pub currency: Option<String>,
}

/// One `earningsTrend` period.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Estimate {
    /// `0q`, `+1q`, `0y` or `+1y`.
    pub period: Option<String>,
    /// Its last day, `YYYY-MM-DD`; none, or one years past, on a symbol no
    /// analyst covers.
    pub end: Option<String>,
    pub eps: Consensus,
    pub revenue: Consensus,
}

pub struct Client {
    worker: Worker,
    yahoo: Module,
    /// yfinance's cache set, once a worker; `None` (stubbed) sets none.
    ready: Option<OnceCell<()>>,
    hold: RateHold,
}

impl Client {
    /// Over `worker`, yfinance's cache in its `data/cache`. Nothing is called
    /// until the first request.
    #[must_use]
    pub fn new(worker: Worker) -> Self {
        Self {
            worker,
            yahoo: Module {
                key: "taji_yahoo",
                file: "yahoo.py",
                source: Cow::Borrowed(YAHOO),
            },
            ready: Some(OnceCell::new()),
            hold: RateHold::new(RETRY_AFTER),
        }
    }

    /// A client whose `yahoo.py` has `stubs` appended, which may redefine its
    /// calls or yfinance, with no cache set. Behind
    /// `test-support`, which only a dev-dependency turns on.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn stubbed(worker: Worker, stubs: &str) -> Self {
        Self {
            worker,
            yahoo: Module {
                key: "taji_yahoo",
                file: "yahoo.py",
                source: Cow::Owned(format!("{YAHOO}\n{stubs}")),
            },
            ready: None,
            hold: RateHold::new(RETRY_AFTER),
        }
    }

    /// `yahoo.py`'s `name(*args)`, answered within [`TIMEOUT`].
    async fn call<T: DeserializeOwned>(&self, name: &str, args: Value) -> Result<T, String> {
        self.hold.check()?;
        if let Some(ready) = &self.ready {
            ready.get_or_try_init(|| self.get_ready()).await?;
        }
        (self.worker.call(&self.yahoo, name, args, TIMEOUT).await)
            .map_err(|e| self.hold.note_error(e.to_string()))
    }

    /// yfinance's cache set. A worker restarted since keeps yfinance's own
    /// cache until Taji restarts.
    async fn get_ready(&self) -> Result<(), String> {
        let cache = self.worker.data().join("cache");
        std::fs::create_dir_all(&cache)
            .map_err(|e| format!("yahoo's cache {} ({e})", cache.display()))?;
        let cache = cache.to_string_lossy();
        (self
            .worker
            .call::<Value>(&self.yahoo, "init", json!([cache]), INIT)
            .await)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// `yahoo.py`'s `name` called with `args` and answered as Python's JSON
    /// text, `{"request": [the call], "answer": ...}`: what the hub keeps.
    ///
    /// # Errors
    /// As [`Client::info`].
    pub async fn page(
        &self,
        name: &'static str,
        args: Vec<serde_json::Value>,
    ) -> Result<Page, String> {
        let args = Value::Array(args).to_string();
        let body: String = self.call("page", json!([name, args])).await?;
        let answer: serde_json::Value =
            serde_json::from_str(&body).map_err(|e| format!("yahoo {name}: {e}"))?;
        let request = answer["request"].as_array().cloned().unwrap_or_default();
        Ok(Page { body, request })
    }

    /// [`Client::page`]'s answer, typed.
    async fn one<T: serde::de::DeserializeOwned>(
        &self,
        name: &'static str,
        args: Vec<serde_json::Value>,
    ) -> Result<T, String> {
        let page = self.page(name, args).await?;
        answer(&[Bytes::from(page.body)])
    }

    /// Each of `symbols`' info, in order, Yahoo's spelling.
    ///
    /// # Errors
    /// Why in words: the worker did not start, yfinance raised, or no
    /// answer within the timeout.
    pub async fn info(&self, symbols: &[String]) -> Result<Vec<Info>, String> {
        self.one("info", vec![symbols.into()]).await
    }

    /// `yahoo.py`'s `calendar` of `kind` from `start` up to `end`, one day at a
    /// time, a page per call until one holds under [`PAGE`] rows: each call's
    /// [`Page`], read by [`listed`]. Yahoo sorts a day by market cap, so a cut
    /// day would lose its smallest names.
    ///
    /// # Errors
    /// As [`Client::info`], of any page, or a day still full after [`PAGES`].
    pub async fn calendar_pages(
        &self,
        kind: &'static str,
        start: &str,
        end: &str,
    ) -> Result<Vec<Page>, String> {
        let days: Vec<(String, String)> = self.call("days", json!([start, end])).await?;
        let mut out = Vec::new();
        for (day, next) in days {
            let mut whole = false;
            for page in 0..PAGES {
                let args = vec![
                    kind.into(),
                    day.clone().into(),
                    next.clone().into(),
                    (page * PAGE).into(),
                    PAGE.into(),
                ];
                let got = self.page("calendar", args).await?;
                let (count, _): (usize, serde::de::IgnoredAny) =
                    answer(&[Bytes::from(got.body.clone())])?;
                out.push(got);
                if count < PAGE {
                    whole = true;
                    break;
                }
            }
            if !whole {
                return Err(format!(
                    "yahoo's {kind} calendar on {day} holds over {} rows",
                    PAGES * PAGE
                ));
            }
        }
        Ok(out)
    }

    /// `symbol`'s options expiring in `[first, last]` (`YYYY-MM-DD`); an
    /// unknown symbol lists none.
    ///
    /// # Errors
    /// As [`Client::info`].
    pub async fn chain(&self, symbol: &str, first: &str, last: &str) -> Result<Chain, String> {
        self.one("chain", vec![symbol.into(), first.into(), last.into()])
            .await
    }

    /// `symbols`' quotes now, Yahoo's spelling, off one request; a symbol
    /// Yahoo lists none of is left out.
    ///
    /// # Errors
    /// As [`Client::info`].
    pub async fn quotes(&self, symbols: &[String]) -> Result<Vec<Quote>, String> {
        self.call("quotes", json!([symbols])).await
    }

    /// The stories tagging `symbol` in Yahoo's order, at most `limit` asked
    /// and 25 answered; an unknown symbol has none.
    ///
    /// # Errors
    /// As [`Client::info`].
    pub async fn news(&self, symbol: &str, limit: usize) -> Result<Vec<Story>, String> {
        self.one("news", vec![symbol.into(), limit.into()]).await
    }

    /// Yahoo's economic calendar from UTC date `first` through `last`
    /// (`YYYY-MM-DD`), of `countries` (every one where empty), newest first:
    /// a page per call, until an empty page or [`ECONOMIC_PAGES`]; a Fed
    /// decision's `prior` is [`decided`]'s, a figure of [`LEVELS`] in ones.
    ///
    /// # Errors
    /// As [`Client::info`], for any page.
    pub async fn economic(
        &self,
        first: &str,
        last: &str,
        countries: &[String],
    ) -> Result<Vec<Event>, String> {
        let mut out = Vec::new();
        for page in 0..ECONOMIC_PAGES {
            let rows: Vec<Event> =
                (self.call("economic", json!([first, last, countries, page * PAGE]))).await?;
            if rows.is_empty() {
                break;
            }
            out.extend(rows);
        }
        decided(&mut out);
        Ok(out.into_iter().map(level).collect())
    }

    /// Yahoo's predefined screen `name` (`day_gainers`), at most `count`
    /// quotes in its order.
    ///
    /// # Errors
    /// As [`Client::info`]; `name` outside Yahoo's predefined queries is
    /// Yahoo's refusal.
    pub async fn screen(&self, name: &str, count: usize) -> Result<Vec<Screened>, String> {
        self.one("screen", vec![name.into(), count.into()]).await
    }

    /// Each of `symbols`' identity keys, in order, Yahoo's spelling.
    ///
    /// # Errors
    /// As [`Client::info`].
    pub async fn listings(&self, symbols: &[String]) -> Result<Vec<Listing>, String> {
        self.one("listings", vec![symbols.into()]).await
    }

    /// `symbol`'s short interest; an unknown symbol's is every figure `None`.
    ///
    /// # Errors
    /// As [`Client::info`].
    pub async fn shorts(&self, symbol: &str) -> Result<Shorts, String> {
        self.one("shorts", vec![symbol.into()]).await
    }

    /// `symbol`'s bars over `[start, end)` in Yahoo's spelling, ascending, as
    /// Python's JSON text, which [`parse_bars`] reads: minutes of the extended
    /// session too where `prepost`; a span past Yahoo's reach (or an unknown
    /// symbol) is no bars.
    ///
    /// # Errors
    /// As [`Client::info`].
    pub async fn bars_raw(
        &self,
        symbol: &str,
        interval: Interval,
        start: i64,
        end: i64,
        prepost: bool,
    ) -> Result<Page, String> {
        if prepost && matches!(interval, Interval::Hour | Interval::FourHour) {
            return Err(format!(
                "yahoo's {interval:?} bars of the extended session break at 09:30; fold from 30m"
            ));
        }
        let interval = match interval {
            Interval::OneMinute => "1m",
            Interval::FiveMinute => "5m",
            Interval::ThirtyMinute => "30m",
            Interval::Hour => "60m",
            Interval::FourHour => "4h",
            Interval::Daily => "1d",
        };
        let body: String =
            (self.call("bars", json!([symbol, interval, start, end, prepost]))).await?;
        let answer: serde_json::Value =
            serde_json::from_str(&body).map_err(|e| format!("yahoo bars: {e}"))?;
        let request = answer["request"].as_array().cloned().unwrap_or_default();
        Ok(Page { body, request })
    }
}

/// Yahoo's name of the Fed's rate decision, a trailing `*` aside.
pub(crate) const FED_DECISION: &str = "FOMC Decision Fed Funds Tgt Rate";

/// `name` without the `*` Yahoo marks some with.
fn unmarked(name: &str) -> &str {
    name.trim_end_matches([' ', '*'])
}

/// The US figures that are levels and the ones each is stated in, which no row
/// says (measured 2026-12-22).
const LEVELS: &[(&str, i64)] = &[
    ("Non-Farm Payrolls", 1_000),
    ("Initial Jobless Clm", 1_000),
    ("Cont Jobless Clm", 1_000_000),
    ("Housing Starts Number", 1_000_000),
    ("Building Permits: Number", 1_000_000),
    ("New Home Sales-Units", 1_000_000),
    ("International Trade $", 1_000_000_000),
];

/// `event`, one of [`LEVELS`] in ones.
fn level(event: Event) -> Event {
    let held =
        (LEVELS.iter()).find(|(name, _)| event.country == "US" && unmarked(&event.name) == *name);
    match held {
        Some((_, ones)) => event.counted(Decimal::from(*ones)),
        None => event,
    }
}

/// Each [`FED_DECISION`] of `events` given as `prior` the `actual` of the one
/// before it among them, else none: Yahoo's own is the effective rate, where
/// `actual` is the top of the target range.
fn decided(events: &mut [Event]) {
    let fed = |event: &Event| unmarked(&event.name) == FED_DECISION;
    let decisions: Vec<(i64, Option<String>)> = (events.iter())
        .filter(|event| fed(event))
        .map(|event| (event.time, event.actual.clone()))
        .collect();
    for event in events.iter_mut().filter(|event| fed(event)) {
        event.prior = (decisions.iter())
            .filter(|(time, _)| *time < event.time)
            .max_by_key(|(time, _)| *time)
            .and_then(|(_, actual)| actual.clone());
        event.revised_from = None;
    }
}

/// `format`'s `pages` as bars of `timeframe` inside `[start, end)`, ascending
/// and deduplicated: a live read's and a replay's one parse. A page is one
/// answer of [`Client::bars_raw`] or several back to back (a replay joins
/// them); each is cut at its own `priceHint` decimals, and a daily bar of its
/// session still open at `now` is dropped: it is still forming.
///
/// # Errors
/// A format this does not read, a timeframe Yahoo has no size for, or a page
/// that is not bars answers.
pub fn parse_bars(
    format: &str,
    pages: &[Bytes],
    timeframe: Timeframe,
    (start, end): (i64, i64),
    now: i64,
) -> Result<Vec<OHLCV>, String> {
    if format != BARS_FORMAT {
        return Err(format!("yahoo reads no {format}"));
    }
    let interval =
        Interval::of(timeframe).ok_or_else(|| format!("yahoo has no {timeframe} bars"))?;
    let mut out = Vec::new();
    for page in pages {
        for got in serde_json::Deserializer::from_slice(page).into_iter::<Bars>() {
            let got = got.map_err(|e| format!("yahoo bars: {e}"))?;
            let forming = match (interval, got.session_end, got.session_day) {
                (Interval::Daily, Some(close), Some(day)) if now < close => Some(day),
                _ => None,
            };
            let dp = got
                .price_hint
                .and_then(|hint| u32::try_from(hint).ok())
                .unwrap_or(2);
            let px = |v: f64| {
                v.to_string()
                    .parse::<Decimal>()
                    .ok()
                    .map(|d| d.round_dp(dp))
            };
            out.extend(
                got.bars
                    .iter()
                    .filter(|bar| (start..end).contains(&bar.time))
                    .filter(|bar| forming.is_none_or(|day| bar.time < day))
                    .filter_map(|bar| {
                        Some(OHLCV {
                            time: bar.time,
                            open: px(bar.open)?,
                            high: px(bar.high)?,
                            low: px(bar.low)?,
                            close: px(bar.close)?,
                            volume: bar.volume.to_string().parse().ok()?,
                            ..OHLCV::default()
                        })
                    }),
            );
        }
    }
    out.sort_by_key(|bar| bar.time);
    out.dedup_by_key(|bar| bar.time);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
    use taji_plugin::vendor::releases::Measure;

    use super::*;

    /// A `yfinance.Calendars` over `CALENDAR_DAYS`: each day's earnings at
    /// 20:00 UTC, their `Timing` BMO, AMC, TNS in turn, ordered as Yahoo's, a
    /// span's rows every day inside it; one 3-for-2 split on 2026-10-26.
    const FAKE: &str = r#"
import pandas

CALENDAR_DAYS = {"2026-10-26": 900, "2026-10-27": 900, "2026-10-28": 900, "2026-11-02": 2100}
TIMINGS = ["BMO", "AMC", "TNS"]


def rows_page(rows, index, limit, offset):
    return pandas.DataFrame(rows[offset:offset + limit]).set_index(index) if rows[offset:] else pandas.DataFrame()


class yfinance:
    class Calendars:
        def __init__(self, start, end):
            self.days = [d for d in CALENDAR_DAYS if start <= d < end]

        def get_earnings_calendar(self, filter_most_active, limit, offset):
            rows = [{"Symbol": f"S{day}-{i}", "Event Start Date": pandas.Timestamp(f"{day}T20:00:00Z"),
                     "Timing": TIMINGS[i % 3], "EPS Estimate": 1.0, "Reported EPS": None,
                     "Surprise(%)": [4.25, -1.5, None][i % 3]}
                    for day in self.days for i in range(CALENDAR_DAYS[day])]
            return rows_page(rows, "Symbol", limit, offset)

        def get_splits_calendar(self, limit, offset):
            rows = [{"Symbol": "ABC", "Payable On": pandas.Timestamp(f"{day}T13:30:00Z"),
                     "Old Share Worth": 2.0, "Share Worth": 3.0} for day in self.days if day == "2026-10-26"]
            return rows_page(rows, "Symbol", limit, offset)
"#;

    /// A `yfinance.Ticker` whose `history` logs `(interval, start, end)` into
    /// `CALLS`, which `calls()` answers, and answers no rows.
    const FAKE_BARS: &str = r#"
import pandas

CALLS = []


def calls():
    return CALLS


class yfinance:
    class Ticker:
        history_metadata = {}

        def __init__(self, symbol):
            pass

        def history(self, start, end, interval, **_):
            CALLS.append((interval, start, end))
            return pandas.DataFrame()
"#;

    /// A `yfinance.Ticker` whose daily rows end at a day Yahoo has not settled
    /// (Close NaN), its chart's `regularMarketPrice` that day's last regular
    /// price: `SETTLED`'s day is before the current session, `OPEN`'s is the
    /// current one, closing an hour from now.
    const FAKE_UNSETTLED: &str = r#"
import time
import pandas

NY = "America/New_York"


class yfinance:
    class Ticker:
        def __init__(self, symbol):
            now = pandas.Timestamp(time.time(), unit="s", tz="UTC")
            if symbol == "SETTLED":
                day, current, end = pandas.Timestamp("2026-09-15"), pandas.Timestamp("2026-09-16"), None
            else:
                day = current = pandas.Timestamp(now.tz_convert(NY).date())
                end = now + pandas.Timedelta(hours=1)
            end = end or pandas.Timestamp(f"{current.date()} 16:00", tz=NY)
            self.days = [(day - pandas.Timedelta(days=1)).tz_localize(NY), day.tz_localize(NY)]
            self.history_metadata = {
                "priceHint": 2, "regularMarketPrice": 688.57,
                "regularMarketTime": pandas.Timestamp(f"{day.date()} 16:00", tz=NY) if end < now
                else now - pandas.Timedelta(minutes=1),
                "currentTradingPeriod": {"regular": {"end": end.tz_convert(NY)}},
            }

        def history(self, **_):
            nan = float("nan")
            return pandas.DataFrame({"Open": [697.0, 690.0], "High": [699.0, 691.0], "Low": [696.0, 687.0],
                                     "Close": [697.43, nan], "Volume": [1e6, 9e5]}, index=self.days)
"#;

    /// A `yfinance.Ticker` read on 2026-12-01 whose hours lack prices:
    /// `HALF`'s, 2026-11-25's 11:30 (its second half unpriced at 30m too) and
    /// 12:30, the half day 2026-11-27's 12:30, and 2025-11-28's, past 30m's
    /// reach; `WHOLE`'s none. A row with no price is dropped but where
    /// `keepna`, as yfinance's.
    const FAKE_EMPTY_HOURS: &str = r#"
import pandas

NAN = float("nan")


class taji:
    now = staticmethod(lambda: 1_796_083_200)


def frame(rows, start, end, keepna):
    rows = {pandas.Timestamp(at, tz="America/New_York"): row for at, row in rows.items()}
    rows = {at: row for at, row in rows.items()
            if start <= at.timestamp() < end and (keepna or row[0] == row[0])}
    return pandas.DataFrame.from_dict(rows, orient="index", columns=["Open", "High", "Low", "Close", "Volume"])


class yfinance:
    class Ticker:
        history_metadata = {"priceHint": 2}

        def __init__(self, symbol):
            self.lacks = symbol == "HALF"

        def history(self, start, end, interval, keepna=False, **_):
            def priced(row):
                return (NAN, NAN, NAN, NAN, 0) if self.lacks else row
            hours = {
                "2025-11-28 11:30": (5.0, 5.0, 5.0, 5.0, 1), "2025-11-28 12:30": priced((6.0, 6.0, 6.0, 6.0, 1)),
                "2026-11-25 10:30": (10.0, 12.0, 9.0, 11.0, 100), "2026-11-25 11:30": priced((11.0, 11.0, 11.0, 11.0, 1)),
                "2026-11-25 12:30": priced((11.0, 11.0, 11.0, 11.0, 1)), "2026-11-25 13:30": (14.0, 15.0, 13.0, 14.5, 100),
                "2026-11-27 11:30": (20.0, 21.0, 19.0, 20.5, 100), "2026-11-27 12:30": priced((20.0, 20.0, 20.0, 20.0, 1)),
            }
            halves = {
                "2026-11-25 11:30": (11.0, 11.5, 10.5, 11.2, 10), "2026-11-25 12:00": (NAN, NAN, NAN, NAN, 0),
                "2026-11-25 12:30": (12.0, 13.5, 11.8, 13.0, 30), "2026-11-25 13:00": (13.1, 14.0, 12.9, 13.9, 40),
                "2026-11-27 12:30": (20.4, 22.0, 20.1, 21.7, 50),
            }
            return frame({"60m": hours, "30m": halves}[interval], start, end, keepna)
"#;

    /// An hour Yahoo lists with no price is built from its 30m bars where each
    /// is priced: two inside a session, a half day's one before the close. One
    /// lacking a half, or past 30m's reach, is no bar; and with every hour
    /// priced 30m is not asked.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn an_empty_hour_is_built_from_its_half_hours() {
        let client = faked_with(FAKE_EMPTY_HOURS);
        let read = |symbol| {
            let client = &client;
            async move {
                // From 2025-11-01.
                let span = (1_761_955_200, 1_796_083_200);
                let page = (client.bars_raw(symbol, Interval::Hour, span.0, span.1, false))
                    .await
                    .expect("bars");
                let sizes: Vec<String> = (page.request.iter())
                    .map(|call| {
                        call["params"]["interval"]
                            .as_str()
                            .unwrap_or("")
                            .to_string()
                    })
                    .collect();
                let bars = parse_bars(
                    BARS_FORMAT,
                    &[Bytes::from(page.body)],
                    Timeframe::OneHour,
                    span,
                    span.1,
                )
                .expect("parsed");
                (bars, sizes)
            }
        };
        let (bars, sizes) = read("HALF").await;
        let shown: Vec<(i64, String)> = (bars.iter())
            .map(|b| {
                let row = [b.open, b.high, b.low, b.close, b.volume].map(|v| v.to_string());
                (b.time, row.join(" "))
            })
            .collect();
        let row = |time: i64, row: &str| (time, row.to_string());
        assert_eq!(
            shown,
            [
                row(1_764_347_400, "5 5 5 5 1"),
                row(1_795_620_600, "10 12 9 11 100"),
                row(1_795_627_800, "12 14 11.8 13.9 70"),
                row(1_795_631_400, "14 15 13 14.5 100"),
                row(1_795_797_000, "20 21 19 20.5 100"),
                row(1_795_800_600, "20.4 22 20.1 21.7 50"),
            ]
        );
        assert_eq!(sizes, ["60m", "60m", "30m"], "one 30m call");
        let (bars, sizes) = read("WHOLE").await;
        assert_eq!((bars.len(), sizes), (8, vec!["60m".into(), "60m".into()]));
    }

    /// The Fed decision's `prior` is the decision before it in the answer, the
    /// same figure as `actual`, else none: Yahoo states the effective rate
    /// there. Any other release keeps Yahoo's.
    #[tokio::test]
    async fn a_fed_decisions_prior_is_the_decision_before_it() {
        let row = |name: &str, time: i64, actual: Option<&str>, prior: &str| {
            json!({"name": name, "country": "US", "time": time, "period": null, "actual": actual,
                "estimate": null, "prior": prior, "revised_from": "3.10"})
        };
        let fed = "FOMC Decision Fed Funds Tgt Rate*";
        let rows = json!([
            row(fed, 3_000, None, "3.63"),
            row(fed, 2_000, Some("3.75"), "3.38"),
            row("Chicago PMI", 2_000, Some("50.1"), "49.6"),
            row(fed, 1_000, Some("3.50"), "3.13"),
        ]);
        let worker = taji_python::Worker::fake(move |_, _, args| {
            let first = args[3] == 0;
            Ok(if first { rows.clone() } else { json!([]) })
        });
        let events = (Client::stubbed(worker, "").economic("2026-10-01", "2026-12-31", &[]))
            .await
            .expect("the calendar");
        let priors: Vec<(i64, Option<&str>, Option<&str>)> = (events.iter())
            .map(|e| (e.time, e.prior.as_deref(), e.revised_from.as_deref()))
            .collect();
        assert_eq!(
            priors,
            [
                (3_000, Some("3.75"), None),
                (2_000, Some("3.50"), None),
                (2_000, Some("49.6"), Some("3.10")),
                (1_000, None, None),
            ]
        );
    }

    /// A level is in ones off the scale Yahoo states it in, and says it is a
    /// count; another country's of the same name and a percent are as stated.
    #[tokio::test]
    async fn a_level_is_in_ones() {
        let row = |name: &str, country: &str, actual: &str| {
            json!({"name": name, "country": country, "time": 1_000, "period": null,
                "actual": actual, "estimate": null, "prior": null, "revised_from": null})
        };
        let rows = json!([
            row("Initial Jobless Clm *", "US", "210"),
            row("Housing Starts Number", "US", "1.31"),
            row("International Trade $", "US", "-98.7"),
            row("Housing Starts Number", "CA", "1.31"),
            row("Unemployment Rate", "US", "4.2"),
        ]);
        let worker = taji_python::Worker::fake(move |_, _, args| {
            Ok(if args[3] == 0 {
                rows.clone()
            } else {
                json!([])
            })
        });
        let events = (Client::stubbed(worker, "").economic("2026-10-01", "2026-12-31", &[]))
            .await
            .expect("the calendar");
        let stated: Vec<_> = (events.iter())
            .map(|e| (e.actual.as_deref().unwrap_or_default(), e.measure))
            .collect();
        let count = Some(Measure::Count);
        assert_eq!(
            stated,
            [
                ("210000", count),
                ("1310000", count),
                ("-98700000000", count),
                ("1.31", None),
                ("4.2", None),
            ]
        );
    }

    /// A settled day's row with no Close takes Yahoo's own close for it, the
    /// chart's `regularMarketPrice`; the current session's stays out until it
    /// ends.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_settled_day_with_no_close_takes_yahoos_close() {
        let client = faked_with(FAKE_UNSETTLED);
        let now = taji_plugin::clock::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or_default());
        let read = |symbol| {
            let client = &client;
            async move {
                let page = (client.bars_raw(symbol, Interval::Daily, 0, now + 2 * DAY, false))
                    .await
                    .expect("bars");
                serde_json::from_str::<Bars>(&page.body).expect("bars").bars
            }
        };
        let settled = read("SETTLED").await;
        let closes: Vec<(i64, f64)> = settled.iter().map(|b| (b.time, b.close)).collect();
        assert_eq!(closes, [(1_789_344_000, 697.43), (1_789_430_400, 688.57)]);
        assert_eq!(read("OPEN").await.len(), 1, "today's is still forming");
    }

    /// A `yfinance.Ticker` with one dividend and no split.
    const FAKE_ACTIONS: &str = r#"
import pandas


class yfinance:
    class Ticker:
        history_metadata = {"currency": "USD"}

        def __init__(self, symbol):
            stamp = pandas.Timestamp("2024-01-03 09:30", tz="America/New_York")
            self.dividends = pandas.Series([0.24], index=[stamp])
            self.splits = pandas.Series([], dtype=float)
"#;

    /// A `yfinance.Ticker` one analyst covers, but `NONE`, which none does.
    const FAKE_COVERED: &str = r#"
import pandas


class yfinance:
    class Ticker:
        def __init__(self, symbol):
            self._analysis = self
            self.covered = symbol != "NONE"
            index = pandas.to_datetime(pandas.Index([1_790_904_600]), unit="s")
            self.upgrades_downgrades = pandas.DataFrame(
                {"Firm": ["Up Co"], "ToGrade": ["Buy"], "FromGrade": [""], "Action": ["up"],
                 "priceTargetAction": ["Raises"], "currentPriceTarget": [120.5], "priorPriceTarget": [0.0]},
                index=index) if self.covered else pandas.DataFrame()

        def _fetch_earnings_trend(self, methodology):
            def of(raw, currency, name):
                return {"avg": {"raw": raw, "fmt": "-"}, "low": {"raw": raw - 1}, "high": {"raw": raw + 1},
                        "numberOfAnalysts": {"raw": 3}, "growth": {}, name: currency}
            blank = {"avg": {}, "low": {}, "high": {}, "numberOfAnalysts": {}, "earningsCurrency": None}
            trend = [{"period": p, "endDate": "2026-12-31", "earningsEstimate": of(2.5, "USD", "earningsCurrency"),
                      "revenueEstimate": of(500, "JPY", "revenueCurrency")} for p in ("0q", "+1q", "0y", "+1y", "+5y")]
            trend[1] |= {"endDate": None, "earningsEstimate": blank}
            return {"trend": trend} if self.covered else {}
"#;

    /// An estimate is its period's end and each figure's `raw` in its own
    /// currency, the first four periods alone, a blank figure none; a rating is
    /// at its row's UTC instant, a blank grade none; neither is a refusal for a
    /// symbol nobody covers.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn an_estimate_is_the_trends_raw_figures_and_a_rating_at_its_utc_instant() {
        let client = faked_with(FAKE_COVERED);
        let estimates = async |symbol: &str| {
            (client
                .one::<Vec<Estimate>>("estimates", vec![symbol.into()])
                .await)
                .expect("a trend")
        };
        let got = estimates("SYNA").await;
        let periods: Vec<_> = got.iter().filter_map(|e| e.period.as_deref()).collect();
        assert_eq!(periods, ["0q", "+1q", "0y", "+1y"]);
        let of = |mean: f64, currency: &str| Consensus {
            low: Some(mean - 1.0),
            mean: Some(mean),
            high: Some(mean + 1.0),
            analysts: Some(3),
            currency: Some(currency.into()),
        };
        assert_eq!(got[0].end.as_deref(), Some("2026-12-31"));
        assert_eq!(
            (&got[0].eps, &got[0].revenue),
            (&of(2.5, "USD"), &of(500.0, "JPY"))
        );
        assert_eq!((&got[1].end, &got[1].eps), (&None, &Consensus::default()));
        assert!(estimates("NONE").await.is_empty());

        let ratings = async |symbol: &str| {
            (client
                .one::<Vec<Rated>>("ratings", vec![symbol.into()])
                .await)
                .expect("the changes")
        };
        let change = Change {
            firm: Some("Up Co".into()),
            to_grade: Some("Buy".into()),
            from_grade: None,
            action: Some("up".into()),
            target_action: Some("Raises".into()),
            target: Some(120.5),
            prior_target: Some(0.0),
        };
        let at = 1_790_904_600;
        assert_eq!(ratings("SYNA").await, [Rated { at, change }]);
        assert!(ratings("NONE").await.is_empty());
    }

    /// A client whose `yahoo.py` calls [`FAKE`] for yfinance.
    fn faked() -> Faked {
        faked_with(FAKE)
    }

    /// A client on a worker of its own, which ends with it.
    struct Faked {
        client: Client,
        _data: tempfile::TempDir,
    }

    impl std::ops::Deref for Faked {
        type Target = Client;

        fn deref(&self) -> &Client {
            &self.client
        }
    }

    /// [`Client::calendar_pages`]' rows of `kind`, as the hub reads them.
    async fn calendar<T: PartialEq + serde::de::DeserializeOwned>(
        client: &Client,
        kind: &'static str,
        start: &str,
        end: &str,
    ) -> Result<Listed<T>, String> {
        let pages = client.calendar_pages(kind, start, end).await?;
        let pages: Vec<Bytes> = pages.into_iter().map(|p| Bytes::from(p.body)).collect();
        listed(&pages)
    }

    /// A client on the repo's Python whose `yahoo.py` has `stubs` appended:
    /// a fake `yfinance` in place of the library.
    fn faked_with(stubs: &str) -> Faked {
        let data = tempfile::tempdir().expect("a data dir");
        let worker = Worker::direct(&taji_python::dev_home(), &[], data.path()).expect("a worker");
        Faked {
            client: Client::stubbed(worker, stubs),
            _data: data,
        }
    }

    /// A worker's client imports yfinance and sets its cache before its first
    /// call.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_client_readies_its_worker_before_its_first_call() {
        let data = tempfile::tempdir().expect("a data dir");
        let worker = Worker::direct(&taji_python::dev_home(), &[], data.path()).expect("a worker");
        let pages = Client::new(worker)
            .calendar_pages("earnings", "2026-10-26", "2026-10-26")
            .await
            .expect("no day asked");
        assert!(pages.is_empty());
        assert!(data.path().join("cache").is_dir());
    }

    /// A worker which answers its call named `slow` after twice [`TIMEOUT`],
    /// any other at once.
    struct Slow {
        slow: &'static str,
        data: std::path::PathBuf,
    }

    impl taji_python::Run for Slow {
        fn send(
            &self,
            _: &'static str,
            body: Value,
        ) -> taji_python::BoxFuture<'_, Result<Value, (u16, String, String)>> {
            Box::pin(async move {
                if body["name"] == self.slow {
                    tokio::time::sleep(TIMEOUT * 2).await;
                }
                Ok(Value::Null)
            })
        }

        fn data(&self) -> std::path::PathBuf {
            self.data.clone()
        }
    }

    /// The first call waits out a slow `import yfinance`, which is `init`'s;
    /// a request keeps its own bound.
    #[tokio::test(start_paused = true)]
    async fn init_outlasts_a_requests_bound() {
        let dir = tempfile::tempdir().expect("a data dir");
        let late = "taji_yahoo.page did not answer in 30 s".to_string();
        for (slow, want) in [("init", Ok(Value::Null)), ("page", Err(late))] {
            let data = dir.path().to_path_buf();
            let client = Client::new(Worker::over(std::sync::Arc::new(Slow { slow, data })));
            assert_eq!(
                client.call::<Value>("page", json!([])).await,
                want,
                "{slow}"
            );
        }
    }

    /// Each interval is asked in Yahoo's word and to its own reach: 1m in
    /// 7-day pieces, 5m and 30m whole from at most 60 days back, nothing past
    /// it; `60m` and `4h` whole within 730 days, and refused for the extended
    /// session before any call.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn an_interval_is_asked_in_its_word_and_reach() {
        const DAY: i64 = 86_400;
        let client = faked_with(FAKE_BARS);
        let now = taji_plugin::clock::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or_default());
        for interval in [
            Interval::OneMinute,
            Interval::FiveMinute,
            Interval::ThirtyMinute,
        ] {
            client
                .bars_raw("SPY", interval, now - 20 * DAY, now, false)
                .await
                .expect("20 days");
        }
        for interval in [Interval::FiveMinute, Interval::ThirtyMinute] {
            client
                .bars_raw("SPY", interval, now - 90 * DAY, now - 70 * DAY, false)
                .await
                .expect("past the reach");
            client
                .bars_raw("SPY", interval, now - 90 * DAY, now, false)
                .await
                .expect("clamped");
        }
        for interval in [Interval::Hour, Interval::FourHour] {
            client
                .bars_raw("SPY", interval, now - 20 * DAY, now, false)
                .await
                .expect("20 days");
            let refused = client
                .bars_raw("SPY", interval, now - 20 * DAY, now, true)
                .await
                .expect_err("extended");
            assert!(refused.contains("09:30"), "{refused}");
        }
        let calls: Vec<(String, i64, i64)> = client.call("calls", json!([])).await.expect("calls");
        let words: Vec<&str> = calls.iter().map(|c| c.0.as_str()).collect();
        assert_eq!(
            words,
            ["1m", "1m", "1m", "5m", "30m", "5m", "30m", "60m", "4h"],
            "{calls:?}"
        );
        assert_eq!(calls[3].2 - calls[3].1, 20 * DAY);
        for clamped in &calls[5..7] {
            assert!(now - 60 * DAY < clamped.1 && clamped.1 <= now - 60 * DAY + 120);
            assert_eq!(clamped.2, now);
        }
        assert_eq!(calls[7].2 - calls[7].1, 20 * DAY);
    }

    /// A span is read a day at a time, each day whole: three days of 900
    /// rows are 2,700, past what one span's pages held. Timing is Yahoo's
    /// `Timing`: BMO and AMC, anything else none; a surprise its `Surprise(%)`,
    /// none where the cell is empty. A day still full after [`PAGES`] is
    /// refused by name, never cut.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn earnings_are_read_a_whole_day_at_a_time_or_refused_by_its_name() {
        let client = faked();
        let got = calendar::<Earning>(&client, "earnings", "2026-10-26", "2026-10-29")
            .await
            .expect("the days");
        assert_eq!(got.len(), 2_700);
        assert_eq!(
            got.iter().filter(|(_, e)| e.day == "2026-10-28").count(),
            900
        );
        let timings: Vec<Option<&str>> =
            got[..3].iter().map(|(_, e)| e.timing.as_deref()).collect();
        assert_eq!(timings, [Some("bmo"), Some("amc"), None]);
        let surprises: Vec<Option<f64>> = got[..3].iter().map(|(_, e)| e.surprise_pct).collect();
        assert_eq!(surprises, [Some(4.25), Some(-1.5), None]);
        let refused = calendar::<Earning>(&client, "earnings", "2026-11-02", "2026-11-03")
            .await
            .expect_err("a cut day");
        assert!(refused.contains("2026-11-02"), "{refused}");
    }

    /// A split is Yahoo's two share counts, unchanged.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_split_is_yahoos_share_counts() {
        let got = calendar::<CalendarSplit>(&faked().client, "splits", "2026-10-26", "2026-10-27")
            .await
            .expect("a day");
        assert_eq!(
            got,
            [(
                "ABC".to_string(),
                CalendarSplit {
                    day: "2026-10-26".into(),
                    old: 2.0,
                    new: 3.0
                }
            )]
        );
    }

    const DAY: i64 = 86_400;

    /// A replay hands several answers back to back in one body; each is cut at
    /// its own decimals and a minute held twice is one. A pair's bar is Yahoo's
    /// `EURUSD=X` row at its four `priceHint` decimals, volume 0 as Yahoo states
    /// it (probed 2026-10-31).
    #[test]
    fn a_body_is_read_document_by_document_each_at_its_own_decimals() {
        let doc = |hint: i64, times: &[i64], close: f64| {
            let bars: Vec<_> = times
                .iter()
                .map(|t| {
                    serde_json::json!({"time": t, "open": 1.0, "high": 2.0, "low": 0.5,
                        "close": close, "volume": 3.0})
                })
                .collect();
            serde_json::json!({"request": [], "bars": bars, "price_hint": hint,
                "session_end": null, "session_day": null})
            .to_string()
        };
        let joined = format!(
            "{}{}\n{}",
            doc(2, &[60, 120], 1.234_56),
            doc(4, &[120, 180], 1.234_56),
            doc(2, &[240], 9.0)
        );
        let bars = parse_bars(
            BARS_FORMAT,
            &[Bytes::from(joined)],
            Timeframe::OneMinute,
            (0, 1_000),
            0,
        )
        .expect("parsed");
        let at: Vec<(i64, String)> = bars.iter().map(|b| (b.time, b.close.to_string())).collect();
        assert_eq!(
            at,
            [
                (60, "1.23".into()),
                (120, "1.23".into()),
                (180, "1.2346".into()),
                (240, "9".into())
            ]
        );
        // One candle shape serves every class Yahoo charts.
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Index,
            InstrumentClass::Future,
            InstrumentClass::Crypto,
            InstrumentClass::Forex,
            InstrumentClass::Option,
        ] {
            source::tests::holds(class, DataProduct::Bars, &bars);
        }
        let page = Bytes::from(
            serde_json::json!({
                "request": [],
                "bars": [{"time": 1_793_030_400, "open": 1.1625, "high": 1.1631, "low": 1.1618,
                    "close": 1.162_800_000_1, "volume": 0.0}],
                "price_hint": 4, "session_end": null, "session_day": null
            })
            .to_string(),
        );
        let bars = parse_bars(BARS_FORMAT, &[page], Timeframe::OneMinute, (0, i64::MAX), 0)
            .expect("parsed");
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].close, "1.1628".parse::<Decimal>().unwrap());
        assert_eq!(bars[0].volume, Decimal::ZERO);
        let none = Timeframe::Daily;
        assert!(parse_bars("yahoo.bars.v0", &[], none, (0, 1), 0).is_err());
        let torn = [Bytes::from_static(b"{nope")];
        assert!(parse_bars(BARS_FORMAT, &torn, none, (0, 1), 0).is_err());
    }

    /// A daily bar is kept to the span at its `priceHint` decimals; today's,
    /// before the session closes, is dropped, and kept once it has.
    #[test]
    fn a_daily_bar_still_forming_is_dropped() {
        let (today, close) = (1_792_972_800, 1_793_044_800);
        let bar = |time: i64, close: f64| {
            serde_json::json!({"time": time, "open": 1.0, "high": 2.0, "low": 0.5,
                "close": close, "volume": 100.0})
        };
        let page = Bytes::from(
            serde_json::json!({
                "request": [],
                "bars": [bar(today - 2 * DAY, 100.500_000_000_1), bar(today - DAY, 100.25), bar(today, 190.0)],
                "price_hint": 2, "session_end": close, "session_day": today
            })
            .to_string(),
        );
        let read = |timeframe, span, now| {
            parse_bars(
                BARS_FORMAT,
                std::slice::from_ref(&page),
                timeframe,
                span,
                now,
            )
            .expect("parsed")
        };
        let days = |timeframe, span, now| -> Vec<i64> {
            read(timeframe, span, now).iter().map(|b| b.time).collect()
        };
        let span = (today - DAY, today + DAY);
        assert_eq!(days(Timeframe::Daily, span, close - 1), [today - DAY]);
        assert_eq!(days(Timeframe::Daily, span, close), [today - DAY, today]);
        let all = read(Timeframe::Daily, (0, today), close);
        assert_eq!(all[0].close, "100.5".parse::<Decimal>().unwrap());
        // A minute bar is never a day's forming one.
        assert_eq!(days(Timeframe::OneMinute, span, close - 1).len(), 2);
    }

    #[test]
    fn yahoo_is_asked_1m_5m_30m_1h_4h_and_daily_in_their_own_size() {
        for (timeframe, interval) in [
            (Timeframe::OneMinute, Some(Interval::OneMinute)),
            (Timeframe::FiveMinute, Some(Interval::FiveMinute)),
            (Timeframe::ThirtyMinute, Some(Interval::ThirtyMinute)),
            (Timeframe::OneHour, Some(Interval::Hour)),
            (Timeframe::FourHour, Some(Interval::FourHour)),
            (Timeframe::Daily, Some(Interval::Daily)),
            (Timeframe::FifteenMinute, None),
        ] {
            assert_eq!(Interval::of(timeframe), interval, "{timeframe}");
        }
    }

    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_page_is_pythons_json_and_the_call_it_made() {
        let client = faked_with(FAKE_ACTIONS);
        let page = client
            .page("actions", vec!["AAPL".into()])
            .await
            .expect("a page");
        assert_eq!(
            page.request,
            [serde_json::json!({"method": "yfinance", "url": "actions",
                "params": {"symbol": "AAPL"}})]
        );
        let body = Bytes::from(page.body);
        let got: Actions = answer(std::slice::from_ref(&body)).expect("actions");
        assert_eq!(
            got.dividends,
            [Dividend {
                day: "2024-01-03".into(),
                amount: 0.24
            }]
        );
        assert_eq!(got.currency.as_deref(), Some("USD"));
        let joined = Bytes::from([body.as_ref(), body.as_ref()].concat());
        assert_eq!(answers::<Actions>(&[joined]).expect("two").len(), 2);
        assert!(client.page("bars", Vec::new()).await.is_err());
    }

    #[test]
    fn rate_limit_error_is_recognised_and_holds_client() {
        let hold = RateHold::new(Duration::from_secs(60));
        assert!(hold.check().is_ok());
        let mapped = hold.note_error(
            "TAJI_RATE_LIMITED: Too Many Requests. Rate limited. Try after a while.".into(),
        );
        let ms = rate_limited_ms(&mapped).expect("must classify as rate limited");
        assert!(ms >= 55_000, "expected ~60s retry window, got {ms}");
        let held = hold
            .check()
            .expect_err("must hold subsequent calls during backoff");
        assert!(
            rate_limited_ms(&held).is_some(),
            "held error must also classify as rate limited: {held}"
        );
        let plain = hold.note_error("some other error".into());
        assert!(rate_limited_ms(&plain).is_none());
    }
}
