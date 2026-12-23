//! Massive (formerly Polygon.io) over plain HTTP: bars at 1m and daily, 5m and
//! 30m for every class but the index, 1h for equities, crypto, futures and
//! forex, 4h for equities and crypto, behind `taji_brokerage::HistoricalData` — equities,
//! OCC options (`O:`), indices (`I:`), crypto (`X:`) and forex (`C:`) off `/v2/aggs`, dated futures off
//! `/futures/v1/aggs` — the REST products in `products` and the reference
//! reads in `reference`, each paged by `next_url`. [`MassiveClient::probe_class`]
//! asks one class of the key's plans, one minute-aggregate GET;
//! the WebSocket feeds are [`live`]. Paths and parameters are
//! `api.massive.com/openapi`'s; the bearer header is `massive-com/client-python`
//! `massive/rest/base.py`'s (`plugins/massive/README.md`). They are served as
//! the hub's `massive` provider by [`source::Massive`], the source this
//! plugin registers.

#![forbid(unsafe_code)]

pub mod live;
mod offer;
mod products;
mod ratelimit;
mod reference;
pub mod source;

pub use products::{
    ChainFilter, FlowPages, chain_snapshots, instrument_row, search_rows, stamp_key,
    statistics_row, status_rows,
};
pub use ratelimit::rate_limits;
pub use reference::{
    KINDS, action_rows, earning_rows, fundamental_rows, ipo_rows, news_rows, open_interest_rows,
    screener_rows, settlement_rows,
};

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use chrono::{Datelike, NaiveDate, Weekday};
use serde_json::Value;
use taji_plugin::vendor::brokerage::queue::{self, Charge, Kind};
use taji_plugin::vendor::brokerage::traits::{Raw, RawBars};
use taji_plugin::vendor::brokerage::{
    Access, BrokerageError, EquitySession, HistoricalData, Instrument, InstrumentClass, Subject,
    unserved_session,
};

use ratelimit::MassiveLimits;
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, px};

/// The provider's id: the hub provider and the plugin.
pub const ID: &str = "massive";

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

/// The plugin a binary composes: `taji::Kernel::new().add(taji_massive::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(source::Massive::default);
        b.mark(include_bytes!("../ui/mark.png").as_slice());
    }
}

pub const BASE_URL: &str = "https://api.massive.com";

/// The field a data key is admitted under.
const KEY: &str = "key";

/// Every class a key can be entitled to here.
pub const CLASSES: [InstrumentClass; 6] = [
    InstrumentClass::Equity,
    InstrumentClass::Option,
    InstrumentClass::Index,
    InstrumentClass::Future,
    InstrumentClass::Crypto,
    InstrumentClass::Forex,
];

/// The page size: the spec's maximum.
const LIMIT: u32 = 50_000;

/// How long one probe GET may take before its class reads unknown.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// A 429 that names no `Retry-After`: the Basic window.
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// The most windows one bars read cuts its span into; past it the read is
/// refused before any GET (22 years of 1m would be 268 of them).
const WINDOWS: i64 = 64;

/// The most pages one read follows `next_url` through.
const PAGES: usize = 64;

/// One GET's bound: a read holds the hub's store while it waits.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Under the ~75 s the API host closes an idle connection after
/// (`plugins/massive/README.md`).
pub const WARM_EVERY: Duration = Duration::from_secs(60);

/// [`Raw::format`] of a bars answer: `/v2/aggs` or `/futures/v1/aggs` pages, back to back.
pub const BARS_FORMAT: &str = "massive.bars.v1";

/// [`Raw::format`] of each REST product past bars: the vendor's pages, back to
/// back, `massive.<product>.v1`.
pub const SEARCH_FORMAT: &str = "massive.search.v1";
pub const INSTRUMENT_FORMAT: &str = "massive.instrument.v1";
pub const STATUS_FORMAT: &str = "massive.status.v1";
pub const STATISTICS_FORMAT: &str = "massive.statistics.v1";
pub const CORPORATE_ACTIONS_FORMAT: &str = "massive.corporate_actions.v1";
pub const NEWS_FORMAT: &str = "massive.news.v1";
pub const FUNDAMENTALS_FORMAT: &str = "massive.fundamentals.v1";
pub const EARNINGS_FORMAT: &str = "massive.earnings.v1";
pub const SCREENER_FORMAT: &str = "massive.screener.v1";
pub const IPOS_FORMAT: &str = "massive.ipos.v1";
/// The chain snapshot's pages, then the hub's own last value (`chain_read`).
pub const CHAINS_FORMAT: &str = "massive.chains.v1";

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

/// One login's client. Every client on the login shares its per-class
/// budgets ([`ratelimit`]), so the probe and the reads count against one set.
/// Its key leaves only as a marker, through its `login`.
#[derive(Clone)]
pub struct MassiveClient {
    login: Login,
    base_url: String,
    http: reqwest::Client,
    probe_timeout: Duration,
    limits: Arc<MassiveLimits>,
}

impl MassiveClient {
    #[must_use]
    pub fn new(login: Login, base_url: &str) -> Self {
        let base_url = base_url.trim_end_matches('/').to_string();
        Self {
            limits: ratelimit::limits_for(&base_url, &login),
            login,
            base_url,
            http: taji_plugin::vendor::brokerage::http::pooled(reqwest::Client::builder())
                .timeout(REQUEST_TIMEOUT)
                .build()
                .expect("invariant: reqwest client builder accepts a timeout"),
            probe_timeout: PROBE_TIMEOUT,
        }
    }

    #[must_use]
    pub fn with_probe_timeout(mut self, timeout: Duration) -> Self {
        self.probe_timeout = timeout;
        self
    }

    /// What the key's plan serves of `class`, one minute-aggregate GET on the
    /// latest weekday two or more days back: `History` on a 200, rows or none,
    /// `Refused` on any other answer but a 429, `None` unknown (a 429, a
    /// timeout, or no answer); the vendor's words for each non-200.
    pub async fn probe_class(&self, class: InstrumentClass) -> (Option<Access>, Option<String>) {
        let url = self.probe_url(
            class,
            probe_day(
                chrono::DateTime::<chrono::Utc>::from(taji_plugin::clock::system_now())
                    .date_naive(),
            ),
        );
        let budget = ratelimit::class_of(&url[self.base_url.len()..]);
        if let Err(held) = queue::admit(Kind::Read, vec![Charge::one(self.limits.budget(budget))]) {
            return (None, Some(format!("429: {held}")));
        }
        let answer = self
            .authorized(self.http.get(url).timeout(self.probe_timeout))
            .await;
        match answer {
            Err(_) => (None, None),
            Ok(resp) if resp.status().is_success() => (Some(Access::History), None),
            Ok(resp) => {
                let status = resp.status().as_u16();
                if status == 429 {
                    self.limits.throttled(budget, retry_after(&resp));
                }
                let words = Some(format!(
                    "{status}: {}",
                    words(&resp.text().await.unwrap_or_default())
                ));
                if status == 429 {
                    (None, words)
                } else {
                    (Some(Access::Refused), words)
                }
            }
        }
    }

    /// `class` held at Basic's GET budget from now on: its socket refused the
    /// key, and every paid plan streams.
    pub(crate) fn basic(&self, class: InstrumentClass) {
        self.limits.basic(ratelimit::Class::of(class));
    }

    fn probe_url(&self, class: InstrumentClass, day: NaiveDate) -> String {
        let base = &self.base_url;
        let ticker = match class {
            InstrumentClass::Future => {
                // A quarterly expires mid-month, so the contract comes off a
                // month ahead: the front one still listed on the probe day.
                let front = day + chrono::Duration::days(30);
                let code = ['H', 'M', 'U', 'Z'][((front.month() - 1) / 3) as usize];
                let next = day.succ_opt().unwrap_or(day);
                return format!(
                    "{base}/futures/v1/aggs/ES{code}{}?resolution=1min&window_start.gte={day}&window_start.lt={next}&limit=1",
                    front.year().rem_euclid(10)
                );
            }
            InstrumentClass::Option => format!("O:SPY{}C00500000", day.format("%y%m%d")),
            InstrumentClass::Index => "I:SPX".into(),
            InstrumentClass::Crypto => "X:BTCUSD".into(),
            InstrumentClass::Forex => "C:EURUSD".into(),
            _ => "AAPL".into(),
        };
        format!("{base}/v2/aggs/ticker/{ticker}/range/1/minute/{day}/{day}?limit=1")
    }

    /// Bars of `symbol` at 1m, 5m, 30m or daily over `[start, end)`, cut into
    /// windows of at most 50,000 base aggregates each (minutes 30 d, hours
    /// 365 d, daily 10 y), every page of each. 5m and 30m are the vendor's own
    /// for every class but the index, whose plan refuses them; 1h and 4h for a
    /// stock or a coin, 1h alone for a future or a forex pair.
    async fn bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Result<Vec<OHLCV>, BrokerageError> {
        let raw = self
            .bars_raw(item, timeframe, start, end, adjustment)
            .await?;
        let mut bars = parse_bars(raw.format, &raw.pages, item, timeframe)?;
        // `to` is inclusive at the vendor; the ask is half-open.
        bars.retain(|bar| (start..end).contains(&bar.time));
        Ok(bars)
    }

    /// [`bars`](Self::bars)' answer as the vendor sent it: every page of every
    /// window, in order.
    async fn bars_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Result<Raw, BrokerageError> {
        let class = products::class_of(item)?;
        let (multiplier, timespan, resolution, width) = match timeframe {
            // A day of seconds is 86,400 rows, paged by `next_url` from `limit`.
            Timeframe::OneSecond => (1, "second", "1sec", 86_400),
            Timeframe::OneMinute => (1, "minute", "1min", 30 * 86_400),
            Timeframe::FiveMinute | Timeframe::ThirtyMinute if class == InstrumentClass::Index => {
                return Err(BrokerageError::Unsupported(format!(
                    "massive: {timeframe:?} bars are not served for {class:?}"
                )));
            }
            Timeframe::FiveMinute => (5, "minute", "5min", 30 * 86_400),
            Timeframe::ThirtyMinute => (30, "minute", "30min", 30 * 86_400),
            // The vendor's clock hours from the session's open; a future's and a
            // pair's 4h count from NY midnight, off Taji's UTC grid, so only
            // their 1h.
            Timeframe::OneHour
                if matches!(
                    class,
                    InstrumentClass::Equity
                        | InstrumentClass::Crypto
                        | InstrumentClass::Future
                        | InstrumentClass::Forex
                ) =>
            {
                (1, "hour", "1hour", 365 * 86_400)
            }
            Timeframe::FourHour
                if matches!(class, InstrumentClass::Equity | InstrumentClass::Crypto) =>
            {
                (4, "hour", "4hour", 365 * 86_400)
            }
            Timeframe::Daily => (1, "day", "1session", 3_653 * 86_400),
            other => {
                return Err(BrokerageError::Provider(format!(
                    "massive serves 1s, 1m, 5m, 30m, 1h and daily bars (4h of stocks and coins), not \
                     {other:?} of {class:?}"
                )));
            }
        };
        let ticker = spell(item).ok_or_else(|| unspelled(item))?;
        let daily = timeframe == Timeframe::Daily;
        let windows = (end - start + width - 1) / width;
        if windows > WINDOWS {
            return Err(BrokerageError::Unsupported(format!(
                "massive: {item} {timespan} bars over {} days are {windows} windows, {WINDOWS} at most",
                (end - start) / 86_400
            )));
        }
        let adjusted = match (class, adjustment) {
            (InstrumentClass::Index | InstrumentClass::Future, _) => "",
            (_, Adjustment::Raw) => "&adjusted=false",
            (_, Adjustment::Split) => "&adjusted=true",
            (_, other) => {
                return Err(BrokerageError::Provider(format!(
                    "massive serves raw or split prices, not {other:?}"
                )));
            }
        };
        let base = &self.base_url;
        let mut raw = Raw {
            format: BARS_FORMAT,
            request: Vec::new(),
            pages: Vec::new(),
        };
        let mut from = start;
        while from < end {
            let to = (from + width).min(end);
            let url = if class == InstrumentClass::Future {
                // A session candle starts the evening before the date it
                // settles on, which is the date it is kept under.
                let gte = if daily { from - 86_400 } else { from };
                format!(
                    "{base}/futures/v1/aggs/{ticker}?resolution={resolution}&window_start.gte={}&window_start.lt={}&sort=window_start.asc&limit={LIMIT}",
                    i128::from(gte) * 1_000_000_000,
                    i128::from(to) * 1_000_000_000
                )
            } else {
                format!(
                    "{base}/v2/aggs/ticker/{ticker}/range/{multiplier}/{timespan}/{}/{}?sort=asc&limit={LIMIT}{adjusted}",
                    from * 1000,
                    to * 1000
                )
            };
            self.walk(&url, |url, body, _| {
                raw.request.push(request_entry(url));
                raw.pages.push(Bytes::from(body));
            })
            .await?;
            from = to;
        }
        Ok(raw)
    }

    /// `page` of each answer from `url` on, given the url asked, the body as it
    /// came and the body read: the walk ends at the first answer without a
    /// `next_url` or naming itself, and at [`PAGES`] pages.
    async fn walk(
        &self,
        url: &str,
        mut page: impl FnMut(&str, String, &mut Value),
    ) -> Result<(), BrokerageError> {
        let mut url = url.to_string();
        for _ in 0..PAGES {
            let (status, text) = self.send(&url).await?;
            let mut body = answer(status, &text)?;
            page(&url, without_key(text, &body), &mut body);
            match body["next_url"].as_str() {
                Some(next) => {
                    let next = self.rebase(next)?;
                    if next == url {
                        return Ok(());
                    }
                    url = next;
                }
                None => return Ok(()),
            }
        }
        Err(BrokerageError::Unsupported(format!(
            "massive: more than {PAGES} pages; narrow the ask"
        )))
    }

    /// `next_url`'s path and cursor on this client's own host, any `apiKey`
    /// dropped, so the key only ever goes in the header, where configured.
    fn rebase(&self, next: &str) -> Result<String, BrokerageError> {
        let next = reqwest::Url::parse(next)
            .map_err(|e| BrokerageError::Provider(format!("massive next_url unread: {e}")))?;
        let mut url = reqwest::Url::parse(&format!("{}{}", self.base_url, next.path()))
            .map_err(|e| BrokerageError::Provider(format!("massive next_url unread: {e}")))?;
        let pairs: Vec<_> = next
            .query_pairs()
            .filter(|(k, _)| !k.eq_ignore_ascii_case("apikey"))
            .collect();
        if !pairs.is_empty() {
            url.query_pairs_mut().extend_pairs(pairs);
        }
        Ok(url.into())
    }

    /// One GET, admitted on its class's budget and sent once: a refusal or a
    /// 429 is `RateLimited` at once, and a 429 holds the class.
    async fn get(&self, url: &str) -> Result<Value, BrokerageError> {
        let (status, body) = self.send(url).await?;
        answer(status, &body)
    }

    /// [`get`](Self::get) into `raw`, which keeps the request and the page as sent.
    async fn fetch(&self, raw: &mut Raw, url: &str) -> Result<Value, BrokerageError> {
        let (status, text) = self.send(url).await?;
        let body = answer(status, &text)?;
        raw.request.push(request_entry(url));
        raw.pages.push(Bytes::from(without_key(text, &body)));
        Ok(body)
    }

    /// [`walk`](Self::walk) from `url` into `raw`: each page's request and body.
    async fn pages_into(&self, raw: &mut Raw, url: &str) -> Result<(), BrokerageError> {
        self.walk(url, |url, text, _| {
            raw.request.push(request_entry(url));
            raw.pages.push(Bytes::from(text));
        })
        .await
    }

    /// [`fetch`](Self::fetch) of a one-ticker reference read, the vendor's own
    /// 404 `NOT_FOUND` kept as the `Refused` that [`unlisted`] reads, its request
    /// kept too.
    async fn reference_into(&self, raw: &mut Raw, url: &str) -> Result<Value, BrokerageError> {
        let (status, text) = self.send(url).await?;
        raw.request.push(request_entry(url));
        if status == 404
            && serde_json::from_str::<Value>(&text).is_ok_and(|v| v["status"] == "NOT_FOUND")
        {
            return Err(BrokerageError::Refused { status, body: text });
        }
        let body = answer(status, &text)?;
        raw.pages.push(Bytes::from(without_key(text, &body)));
        Ok(body)
    }

    /// Whether [`warm`](Self::warm) may spend: the reference budget is known
    /// to be above Basic's 5 a minute, where a warm cannot stall a user's read.
    #[must_use]
    pub fn warms(&self) -> bool {
        self.limits.paid(ratelimit::Class::Reference)
    }

    /// Open or hold the connection to the API host: `GET /v1/marketstatus/now`,
    /// on the reference budget, only while [`warms`](Self::warms). A failure
    /// is logged at debug.
    pub async fn warm(&self) {
        if !self.warms() {
            return;
        }
        if let Err(e) = self
            .get(&format!("{}/v1/marketstatus/now", self.base_url))
            .await
        {
            log::debug!("massive: warm: {e}");
        }
    }

    /// [`get`](Self::get)'s send: the status and body of any answer but a 429.
    async fn send(&self, url: &str) -> Result<(u16, String), BrokerageError> {
        let class = ratelimit::class_of(url.strip_prefix(&self.base_url).unwrap_or(url));
        queue::admit(Kind::Read, vec![Charge::one(self.limits.budget(class))])?;
        let resp = self.authorized(self.http.get(url)).await?;
        let status = resp.status().as_u16();
        if status == 429 {
            let wait = retry_after(&resp);
            self.limits.throttled(class, wait);
            return Err(BrokerageError::RateLimited {
                retry_after_ms: wait.as_millis() as u64,
            });
        }
        let body = resp
            .text()
            .await
            .map_err(|e| BrokerageError::Network(e.without_url().to_string()))?;
        Ok((status, body))
    }

    /// `rb` sent once with the key's marker as its bearer.
    async fn authorized(
        &self,
        rb: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, BrokerageError> {
        self.login
            .send(rb.bearer_auth(self.login.secret(KEY)))
            .await
            .map_err(|e| BrokerageError::Network(e.to_string()))
    }

    /// Whether the vendor lists `symbol`, off its one-ticker reference read
    /// (a contract's `as_of` its expiry, so an expired one resolves). `Some(false)`
    /// only on the vendor's own `NOT_FOUND` (a 404 body or a futures list with
    /// no such ticker); a refusal, 429, failure or unread body is `None`.
    async fn lists(&self, item: &Subject) -> Option<bool> {
        let t = products::path_ticker(item).ok()?;
        let class = products::class_of(item).ok()?;
        let url = match class {
            InstrumentClass::Option => self
                .url(
                    &format!("/v3/reference/options/contracts/{t}"),
                    &[("as_of", products::occ_expiry(&t)?)],
                )
                .ok()?,
            InstrumentClass::Future => self.url("/futures/v1/contracts", &[("ticker", t)]).ok()?,
            InstrumentClass::FutureOption | InstrumentClass::Forex => return None,
            _ => self.url(&format!("/v3/reference/tickers/{t}"), &[]).ok()?,
        };
        let (status, body) = self.send(&url).await.ok()?;
        let body: Value = serde_json::from_str(&body).ok()?;
        match status {
            404 => (body["status"] == "NOT_FOUND").then_some(false),
            200 if class == InstrumentClass::Future => {
                let rows = body["results"].as_array()?;
                Some(rows.first().is_some_and(|row| row["error"] != "NOT_FOUND"))
            }
            200 => body["results"].is_object().then_some(true),
            _ => None,
        }
    }
}

/// A non-429 answer as a body, else the refusal or failure it is.
fn answer(status: u16, body: &str) -> Result<Value, BrokerageError> {
    match status {
        200..=299 => serde_json::from_str(body)
            .map_err(|e| BrokerageError::Provider(format!("massive body unread: {e}"))),
        401 | 403 => Err(BrokerageError::Refused {
            status,
            body: body.to_string(),
        }),
        _ => Err(BrokerageError::Provider(format!(
            "{status}: {}",
            words(body)
        ))),
    }
}

/// A 429's `Retry-After` seconds, else [`RETRY_AFTER`].
fn retry_after(resp: &reqwest::Response) -> Duration {
    resp.headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
        .map_or(RETRY_AFTER, Duration::from_secs)
}

/// The vendor's words when `e` is the plan's refusal — a 403 `NOT_AUTHORIZED`,
/// a timeframe or product the key's plan lacks — which another provider may
/// still answer. Any other refusal is not the plan's.
#[must_use]
pub fn plan(e: &BrokerageError) -> Option<String> {
    match e {
        BrokerageError::Refused { status: 403, body }
            if serde_json::from_str::<Value>(body)
                .is_ok_and(|v| v["status"] == "NOT_AUTHORIZED") =>
        {
            Some(words(body))
        }
        _ => None,
    }
}

/// Whether `e` is the vendor's own 404 `NOT_FOUND` for a one-ticker reference
/// read ([`MassiveClient::reference`]): the symbol is not listed. Any other 404
/// is a plain failure.
#[must_use]
pub fn unlisted(e: &BrokerageError) -> bool {
    matches!(e, BrokerageError::Refused { status: 404, .. })
}

/// The latest weekday at least two days before `today`.
fn probe_day(today: NaiveDate) -> NaiveDate {
    let mut day = today - chrono::Days::new(2);
    while matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
        day = day.pred_opt().unwrap_or(day);
    }
    day
}

/// The vendor's own sentence out of an error body, else the body cut short.
#[must_use]
pub fn words(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            ["error", "message"]
                .into_iter()
                .find_map(|k| v[k].as_str().map(str::to_string))
        })
        .unwrap_or_else(|| body.trim().chars().take(200).collect())
}

/// `item` as Massive spells it: an equity bare, an option `O:` and its OCC
/// contract unpadded, `index:SPX` `I:SPX`, `crypto:BTC/USD` `X:BTCUSD`,
/// `forex:EUR/USD` `C:EURUSD`, a dated future with one year digit (`MNQZ26`
/// `MNQZ6`). `None` for a continuous future, a future option, a parent, a
/// spread or a series.
#[must_use]
pub fn spell(item: &Subject) -> Option<String> {
    let Subject::Instrument(instrument) = item else {
        return None;
    };
    let key = item.key();
    match instrument {
        Instrument::Equity { symbol } => Some(symbol.clone()),
        Instrument::Option { .. } => Some(format!("O:{key}")),
        Instrument::Index { symbol } => Some(format!("I:{}", symbol.trim_start_matches('$'))),
        Instrument::Crypto { pair } => Some(format!("X:{}", pair.replace('/', ""))),
        Instrument::Forex { pair } => Some(format!("C:{}", pair.replace('/', ""))),
        Instrument::Future { .. } => {
            let digits = key.bytes().rev().take_while(u8::is_ascii_digit).count();
            let head = &key[..key.len() - digits];
            Some(format!("{head}{}", &key[key.len() - 1..]))
        }
        Instrument::FutureOption { .. } => None,
    }
}

/// Why `item` has no Massive ticker: a continuous future's is
/// [`BrokerageError::NoContinuous`], Massive listing contracts alone.
#[must_use]
pub fn unspelled(item: &Subject) -> BrokerageError {
    let why = format!("massive has no ticker for {item}");
    match item {
        Subject::Continuous { .. } => BrokerageError::NoContinuous(why),
        _ => BrokerageError::Unsupported(why),
    }
}

/// [`spell`] as the socket spells it: a crypto pair `BTC-USD`, where REST
/// has `X:BTCUSD`.
#[must_use]
pub fn ws_spell(item: &Subject) -> Option<String> {
    match item {
        Subject::Instrument(Instrument::Crypto { pair }) => Some(pair.replace('/', "-")),
        _ => spell(item),
    }
}

/// The quote currencies a pair written without a separator (`BTCUSD`) is
/// split on, longest first so `USDT` is not read as `USD`.
const QUOTES: [&str; 7] = ["USDT", "USDC", "USD", "EUR", "GBP", "BTC", "ETH"];

/// A crypto ticker the vendor answers (`X:BTCUSD`, `BTC-USD`) as Taji's pair
/// `BTC/USD`; `None` for one it cannot split.
#[must_use]
pub fn vendor_pair(ticker: &str) -> Option<String> {
    let pair = ticker.trim().to_uppercase();
    let pair = pair.strip_prefix("X:").unwrap_or(&pair);
    let (base, quote) = pair.split_once(['/', '-']).or_else(|| {
        QUOTES
            .iter()
            .find_map(|quote| Some((pair.strip_suffix(quote)?, *quote)))
    })?;
    let letters = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric());
    (letters(base) && letters(quote)).then(|| format!("{base}/{quote}"))
}

/// An empty answer in `format`, for a read's calls to fill.
fn raw_of(format: &'static str) -> Raw {
    Raw {
        format,
        request: Vec::new(),
        pages: Vec::new(),
    }
}

/// Every JSON value of `pages`: a body holds its pages back to back, so each
/// entry may be several.
///
/// # Errors
/// A body that is not JSON.
pub(crate) fn docs(pages: &[Bytes]) -> Result<Vec<Value>, BrokerageError> {
    let mut values = Vec::new();
    for body in pages {
        for value in serde_json::Deserializer::from_slice(body).into_iter::<Value>() {
            values.push(value.map_err(|e| BrokerageError::Provider(format!("massive body: {e}")))?);
        }
    }
    Ok(values)
}

/// `doc[key]`, taken; `Null` where `doc` holds none.
pub(crate) fn take(doc: &mut Value, key: &str) -> Value {
    doc.get_mut(key).map(Value::take).unwrap_or_default()
}

/// Every page's `results` array in `pages`, joined.
///
/// # Errors
/// As [`docs`].
pub(crate) fn results(pages: &[Bytes]) -> Result<Vec<Value>, BrokerageError> {
    let mut rows = Vec::new();
    for mut doc in docs(pages)? {
        if let Value::Array(page) = take(&mut doc, "results") {
            rows.extend(page);
        }
    }
    Ok(rows)
}

/// `text`, a stored page whose `next_url` names an `apiKey` rewritten without it:
/// the key travels in the header, never in a body kept.
fn without_key(text: String, body: &Value) -> String {
    let Some(sent) = body["next_url"].as_str() else {
        return text;
    };
    let Ok(mut next) = reqwest::Url::parse(sent) else {
        return text;
    };
    let all: Vec<_> = next
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let kept: Vec<_> = all
        .iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("apikey"))
        .collect();
    if kept.len() == all.len() {
        return text;
    }
    next.set_query(None);
    if !kept.is_empty() {
        next.query_pairs_mut().extend_pairs(kept);
    }
    let (sent, clean) = (
        Value::from(sent).to_string(),
        Value::from(String::from(next)),
    );
    if text.contains(&sent) {
        return text.replacen(&sent, &clean.to_string(), 1);
    }
    // The vendor escaped it differently: the bytes cannot stay, the key cannot.
    let mut body = body.clone();
    body["next_url"] = clean;
    body.to_string()
}

/// `url`, a GET's `request` entry. The key travels in the header, never here.
fn request_entry(url: &str) -> Value {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let params: serde_json::Map<String, Value> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.to_string(), value.into()))
        .collect();
    serde_json::json!({"method": "GET", "url": path, "params": params})
}

/// `item`'s bars of `timeframe` in `format`'s `pages`, ascending and
/// deduplicated: a live read's and a replay's one parse. A body holds its pages
/// back to back, so each entry of `pages` may be several JSON values.
///
/// # Errors
/// A format this does not read, an item or body that is not bars, or a
/// fractional volume but a pair's.
pub fn parse_bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    timeframe: Timeframe,
) -> Result<Vec<OHLCV>, BrokerageError> {
    if format != BARS_FORMAT {
        return Err(BrokerageError::Provider(format!(
            "massive reads no {format}"
        )));
    }
    let class = products::class_of(item)?;
    let daily = timeframe == Timeframe::Daily;
    let mut bars = Vec::new();
    for body in pages {
        for page in serde_json::Deserializer::from_slice(body).into_iter::<Value>() {
            let page =
                page.map_err(|e| BrokerageError::Provider(format!("massive bars of {item}: {e}")))?;
            for row in page["results"].as_array().into_iter().flatten() {
                bars.push(row_bar(row, class, daily)?);
            }
        }
    }
    bars.sort_by_key(|bar| bar.time);
    bars.dedup_by_key(|bar| bar.time);
    Ok(bars)
}

/// One row of `class`'s aggregates, its volume [`px::count`]ed.
///
/// # Errors
/// A row unread, or a fractional volume but a pair's.
fn row_bar(row: &Value, class: InstrumentClass, daily: bool) -> Result<OHLCV, BrokerageError> {
    let mut bar = if class == InstrumentClass::Future {
        future_bar(row, daily)
    } else {
        aggs_bar(row)
    }
    .ok_or_else(|| BrokerageError::Provider(format!("massive bar unread: {row}")))?;
    bar.volume = px::count("massive", bar.volume, class == InstrumentClass::Crypto)
        .map_err(BrokerageError::Provider)?;
    Ok(bar)
}

/// One `/v2/aggs` row: `t` epoch ms; an index carries no `v`.
fn aggs_bar(row: &Value) -> Option<OHLCV> {
    Some(OHLCV {
        time: row["t"].as_i64()? / 1000,
        open: px::from_json(&row["o"])?,
        high: px::from_json(&row["h"])?,
        low: px::from_json(&row["l"])?,
        close: px::from_json(&row["c"])?,
        volume: px::from_json(&row["v"]).unwrap_or_default(),
        vwap: px::from_json(&row["vw"]),
        trade_count: px::from_json(&row["n"]), // `n`: trades in the bar
        ..OHLCV::default()
    })
}

/// One `/futures/v1/aggs` row: `window_start` epoch ns, a session candle at
/// its `session_end_date`'s UTC midnight.
fn future_bar(row: &Value, daily: bool) -> Option<OHLCV> {
    let time = if daily {
        NaiveDate::parse_from_str(row["session_end_date"].as_str()?, "%Y-%m-%d")
            .ok()?
            .and_hms_opt(0, 0, 0)?
            .and_utc()
            .timestamp()
    } else {
        row["window_start"].as_i64()?.div_euclid(1_000_000_000)
    };
    Some(OHLCV {
        time,
        open: px::from_json(&row["open"])?,
        high: px::from_json(&row["high"])?,
        low: px::from_json(&row["low"])?,
        close: px::from_json(&row["close"])?,
        volume: px::from_json(&row["volume"])?,
        vwap: None,
        trade_count: px::from_json(&row["transactions"]),
        ..OHLCV::default()
    })
}

/// Whether `session` of `item` at `timeframe` is one Massive's aggregates hold.
fn session_served(
    item: &Subject,
    timeframe: Timeframe,
    session: EquitySession,
) -> Result<(), BrokerageError> {
    if session == EquitySession::H24 {
        return Err(unserved_session(session));
    }
    // An hour of a stock holds pre- and post-market minutes no store can
    // cut, so only the extended session's are Taji's.
    if matches!(timeframe, Timeframe::OneHour | Timeframe::FourHour)
        && item.class() == Some(InstrumentClass::Equity)
        && session != EquitySession::Extended
    {
        return Err(taji_plugin::vendor::brokerage::unserved_tier(
            timeframe, session,
        ));
    }
    Ok(())
}

impl HistoricalData for MassiveClient {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        self.get_bars_adjusted(item, timeframe, start, end, Adjustment::Raw)
    }

    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        let item = item.clone();
        Box::pin(async move { self.bars(&item, timeframe, start, end, adjustment).await })
    }

    /// Stock minute aggregates carry the pre- and post-market rows; the
    /// store cuts them to the session asked.
    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        if let Err(e) = session_served(item, timeframe, session) {
            return Box::pin(async move { Err(e) });
        }
        self.get_bars_adjusted(item, timeframe, start, end, adjustment)
    }

    /// [`get_bars_session`](Self::get_bars_session) as the vendor sent it.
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
            session_served(&item, timeframe, session)?;
            self.bars_raw(&item, timeframe, start, end, adjustment)
                .await
        }))
    }

    fn listed(&self, item: &Subject) -> Pin<Box<dyn Future<Output = Option<bool>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move { self.lists(&item).await })
    }

    fn reach_share(&self, item: &Subject) -> usize {
        self.limits.reach_share(item.class())
    }
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use rust_decimal::Decimal;
    use serde_json::json;
    use wiremock::matchers::{header, method, path, path_regex, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use std::collections::BTreeMap;
    use taji_plugin::vendor::brokerage::DataProduct;
    use taji_plugin::vendor::brokerage::egress::Grant;
    use taji_plugin::vendor::brokerage::egress::harness::fixed;

    /// Past this a wait is a hang, not a slow machine.
    pub(crate) const HANG: Duration = Duration::from_secs(60);

    const KEY: &str = "mk-FAKE-0000";
    /// 2024-01-02 14:30 UTC, 09:30 ET.
    const OPEN: i64 = 1_704_205_800;

    /// The one login on [`KEY`], as one process table holds it.
    static LOGIN: std::sync::LazyLock<Login> =
        std::sync::LazyLock::new(|| fixed("massive", &["key"], &[("key", KEY)]).1);

    pub(crate) fn client(server: &MockServer) -> MassiveClient {
        MassiveClient::new(LOGIN.clone(), &server.uri())
    }

    /// What one `warm` sends on a client whose reference budget is `quota`
    /// (`None`: unlimited, unknown), and whether it `warms`.
    async fn warmed(quota: Option<u32>) -> (bool, Vec<String>) {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(&server)
            .await;
        let client = client(&server);
        let reference = client.limits.budget(ratelimit::Class::Reference);
        if let Some(quota) = quota {
            reference.set_quota(quota, Duration::from_secs(60));
        }
        let warms = client.warms();
        client.warm().await;
        let sent = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| format!("{} {}", r.method, r.url.path()))
            .collect();
        (warms, sent)
    }

    #[tokio::test]
    async fn a_paid_reference_budget_warms_with_only_the_market_status_get() {
        assert_eq!(
            warmed(Some(100)).await,
            (true, vec!["GET /v1/marketstatus/now".to_string()])
        );
    }

    #[tokio::test]
    async fn a_basic_or_unknown_reference_budget_never_warms() {
        assert_eq!(warmed(Some(5)).await, (false, vec![]));
        assert_eq!(warmed(None).await, (false, vec![]));
    }

    #[test]
    fn an_item_is_spelled_as_massive_spells_it() {
        let spelled = |item: &str| spell(&it(item));
        assert_eq!(spelled("equity:aapl").as_deref(), Some("AAPL"));
        assert_eq!(
            spelled("option:SPY251219C00650000").as_deref(),
            Some("O:SPY251219C00650000")
        );
        assert_eq!(
            spelled("option:SPXW  260925P05000000").as_deref(),
            Some("O:SPXW260925P05000000")
        );
        assert_eq!(spelled("index:SPX").as_deref(), Some("I:SPX"));
        assert_eq!(spelled("index:NDX").as_deref(), Some("I:NDX"));
        assert_eq!(spelled("crypto:BTC/USD").as_deref(), Some("X:BTCUSD"));
        assert_eq!(spelled("forex:EUR/USD").as_deref(), Some("C:EURUSD"));
        assert_eq!(spelled("future:MNQZ26").as_deref(), Some("MNQZ6"));
        for none in [
            "continuous:@ES",
            "continuous:ES1!",
            "future_option:NQZ26 C30750",
        ] {
            assert_eq!(spelled(none), None, "{none}");
        }
    }

    #[test]
    fn the_probe_day_is_a_weekday_two_or_more_days_back() {
        let day = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        // Monday → Saturday → Friday.
        assert_eq!(probe_day(day("2026-09-28")), day("2026-09-25"));
        assert_eq!(probe_day(day("2026-09-30")), day("2026-09-28"));
    }

    #[test]
    fn the_futures_probe_asks_the_front_contract_still_listed() {
        let (_, login) = fixed("massive", &["key"], &[("key", "k")]);
        let client = MassiveClient::new(login, "http://h");
        let url = |d: &str| {
            let day = NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap();
            client.probe_url(InstrumentClass::Future, day)
        };
        assert!(url("2026-09-25").contains("/futures/v1/aggs/ESZ6?"));
        assert!(
            url("2026-09-25").contains("window_start.gte=2026-09-25&window_start.lt=2026-09-26")
        );
        assert!(url("2026-12-28").contains("/futures/v1/aggs/ESH7?"));
    }

    #[tokio::test]
    async fn bars_follow_next_url_across_pages() {
        let server = MockServer::start().await;
        let second = format!(
            "{}/v2/aggs/ticker/AAPL/range/1/minute/cursor?cursor=abc",
            server.uri()
        );
        Mock::given(method("GET"))
            .and(path(format!(
                "/v2/aggs/ticker/AAPL/range/1/minute/{}/{}",
                OPEN * 1000,
                (OPEN + 180) * 1000
            )))
            .and(query_param("adjusted", "false"))
            .and(query_param("limit", "50000"))
            .and(header("authorization", format!("Bearer {KEY}").as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "OK",
                "results": [{"t": OPEN * 1000, "o": 1.0, "h": 2.0, "l": 0.5, "c": 1.5, "v": 100.0, "vw": 1.2, "n": 42}],
                "next_url": second.replace(&server.uri(), "https://api.massive.com"),
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v2/aggs/ticker/AAPL/range/1/minute/cursor"))
            .and(query_param("cursor", "abc"))
            .and(header("authorization", format!("Bearer {KEY}").as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "OK",
                "results": [
                    {"t": (OPEN + 60) * 1000, "o": 1.5, "h": 2.5, "l": 1.0, "c": 2.0, "v": 50.0},
                    // The vendor's `to` is inclusive; the ask is not.
                    {"t": (OPEN + 180) * 1000, "o": 1.0, "h": 1.0, "l": 1.0, "c": 1.0, "v": 1.0},
                ],
            })))
            .mount(&server)
            .await;
        let bars = client(&server)
            .get_bars_adjusted(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                OPEN,
                OPEN + 180,
                Adjustment::Raw,
            )
            .await
            .expect("two pages");
        assert_eq!(
            bars.iter().map(|b| b.time).collect::<Vec<_>>(),
            [OPEN, OPEN + 60]
        );
        assert_eq!(bars[0].vwap, Some(Decimal::new(12, 1)));
        assert_eq!(bars[1].close, Decimal::from(2));
        assert_eq!(bars[0].trade_count, Some(Decimal::from(42)));
        assert_eq!(bars[1].trade_count, None);
        source::tests::holds(InstrumentClass::Equity, DataProduct::Bars, &bars);
    }

    /// 5m and 30m bars ask `range/{n}/minute`, a future's `resolution={n}min`,
    /// and keep the vendor's start stamp; the index refuses without a GET.
    #[tokio::test]
    async fn coarse_minutes_ask_their_own_size_for_every_class_but_the_index() {
        let server = MockServer::start().await;
        let aggs = [
            ("equity:SPY", "SPY"),
            ("option:SPY261120C00775000", "O:SPY261120C00775000"),
            ("crypto:BTC/USD", "X:BTCUSD"),
            ("forex:EUR/USD", "C:EURUSD"),
        ];
        for n in [5, 30] {
            for (_, ticker) in aggs {
                Mock::given(path(format!(
                    "/v2/aggs/ticker/{ticker}/range/{n}/minute/{}/{}",
                    OPEN * 1000,
                    (OPEN + 3_600) * 1000
                )))
                .and(query_param("adjusted", "false"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "results": [{"t": OPEN * 1000, "o": 1.0, "h": 2.0, "l": 0.5, "c": 1.5, "v": 100.0}]
                })))
                .expect(1)
                .mount(&server)
                .await;
            }
            Mock::given(path("/futures/v1/aggs/ESZ6"))
                .and(query_param("resolution", format!("{n}min").as_str()))
                .respond_with(
                    ResponseTemplate::new(200).set_body_json(json!({"results": [{
                        "window_start": OPEN * 1_000_000_000, "session_end_date": "2024-01-02",
                        "open": 1.0, "high": 2.0, "low": 0.5, "close": 1.5, "volume": 100
                    }]})),
                )
                .expect(1)
                .mount(&server)
                .await;
        }
        let client = client(&server);
        for timeframe in [Timeframe::FiveMinute, Timeframe::ThirtyMinute] {
            let items = aggs
                .map(|(item, _)| item)
                .into_iter()
                .chain(["future:ESZ26"]);
            for item in items {
                let bars = client
                    .get_bars_adjusted(&it(item), timeframe, OPEN, OPEN + 3_600, Adjustment::Raw)
                    .await
                    .expect("a coarse bar");
                assert_eq!(
                    bars.iter().map(|b| b.time).collect::<Vec<_>>(),
                    [OPEN],
                    "{item}"
                );
            }
            assert!(matches!(
                client
                    .get_bars(&it("index:SPX"), timeframe, OPEN, OPEN + 3_600)
                    .await,
                Err(BrokerageError::Unsupported(_))
            ));
        }
        assert!(
            server
                .received_requests()
                .await
                .unwrap_or_default()
                .iter()
                .all(|r| !r.url.path().contains("I:SPX")),
            "no GET for the index"
        );
    }

    /// 1h and 4h ask `range/{n}/hour` for a stock's extended session and a
    /// coin, a forex pair's 1h alone, a future's `resolution=1hour` alone; a
    /// stock's regular and `24h` sessions, a future's and a pair's 4h and every
    /// other class refuse without a GET.
    #[tokio::test]
    async fn hour_tiers_are_asked_only_where_the_vendors_grid_is_tajis() {
        let server = MockServer::start().await;
        let row = json!({"results": [{"t": OPEN * 1000, "o": 1.0, "h": 2.0, "l": 0.5, "c": 1.5, "v": 100.0}]});
        for (ticker, n) in [
            ("SPY", 1),
            ("SPY", 4),
            ("X:BTCUSD", 1),
            ("X:BTCUSD", 4),
            ("C:EURUSD", 1),
        ] {
            Mock::given(path(format!(
                "/v2/aggs/ticker/{ticker}/range/{n}/hour/{}/{}",
                OPEN * 1000,
                (OPEN + 3_600) * 1000
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(&row))
            .expect(1)
            .mount(&server)
            .await;
        }
        Mock::given(path("/futures/v1/aggs/ESZ6"))
            .and(query_param("resolution", "1hour"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"results": [{
                    "window_start": OPEN * 1_000_000_000, "session_end_date": "2024-01-02",
                    "open": 1.0, "high": 2.0, "low": 0.5, "close": 1.5, "volume": 100
                }]})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let client = client(&server);
        let end = OPEN + 3_600;
        for tf in [Timeframe::OneHour, Timeframe::FourHour] {
            for item in ["equity:SPY", "crypto:BTC/USD"] {
                let bars = client
                    .get_bars_session(
                        &it(item),
                        tf,
                        OPEN,
                        end,
                        Adjustment::Raw,
                        if item.starts_with("equity") {
                            EquitySession::Extended
                        } else {
                            EquitySession::Regular
                        },
                    )
                    .await
                    .expect("an hour bar");
                assert_eq!(bars.len(), 1, "{item} {tf:?}");
            }
            for session in [EquitySession::Regular, EquitySession::H24] {
                assert!(
                    client
                        .get_bars_session(
                            &it("equity:SPY"),
                            tf,
                            OPEN,
                            end,
                            Adjustment::Raw,
                            session
                        )
                        .await
                        .is_err(),
                    "{tf:?} {session:?}"
                );
            }
            for item in ["index:SPX", "option:SPY261120C00775000"] {
                assert!(client.get_bars(&it(item), tf, OPEN, end).await.is_err());
            }
        }
        let pair = it("forex:EUR/USD");
        assert_eq!(
            client
                .get_bars(&pair, Timeframe::OneHour, OPEN, end)
                .await
                .expect("a forex hour")
                .len(),
            1
        );
        assert!(
            client
                .get_bars(&pair, Timeframe::FourHour, OPEN, end)
                .await
                .is_err()
        );
        client
            .get_bars(&it("future:ESZ26"), Timeframe::OneHour, OPEN, end)
            .await
            .expect("a future hour");
        assert!(
            client
                .get_bars(&it("future:ESZ26"), Timeframe::FourHour, OPEN, end)
                .await
                .is_err()
        );
    }

    /// A forex pair's daily bar is stamped at UTC midnight and its `v` is a
    /// quote count (2026-10-31, `C:EURUSD`).
    #[tokio::test]
    async fn a_forex_pair_reads_its_aggs_with_the_quote_count_as_volume() {
        let server = MockServer::start().await;
        Mock::given(path_regex("^/v2/aggs/ticker/C:EURUSD/range/1/day/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ticker": "C:EURUSD", "status": "OK",
                "results": [{"v": 1000, "vw": 1.1005, "o": 1.10125, "c": 1.10250,
                    "h": 1.1050, "l": 1.0990, "t": 1_792_454_400_000_i64, "n": 1000}],
            })))
            .expect(1)
            .mount(&server)
            .await;
        let bars = client(&server)
            .get_bars(
                &it("forex:EUR/USD"),
                Timeframe::Daily,
                1_792_454_400,
                1_792_540_800,
            )
            .await
            .expect("a forex day");
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].time, 1_792_454_400);
        assert_eq!(bars[0].open.to_string(), "1.10125");
        assert_eq!(bars[0].volume, Decimal::from(1000));
        source::tests::holds(InstrumentClass::Forex, DataProduct::Bars, &bars);
    }

    /// A price f64 cannot hold reads as its text; a fractional volume is
    /// rounded (half to even) except a pair's.
    #[test]
    fn a_row_reads_exactly_and_a_share_is_whole() {
        let row = |v: f64| json!({"t": OPEN * 1000, "o": 1234.5678901, "h": 1234.5678901, "l": 0.1, "c": 0.3, "v": v});
        let bar = row_bar(&row(100.0), InstrumentClass::Equity, false).unwrap();
        assert_eq!(bar.open.to_string(), "1234.5678901");
        assert_eq!(bar.close.to_string(), "0.3");
        let rounded = |v: f64| {
            row_bar(&row(v), InstrumentClass::Equity, false)
                .unwrap()
                .volume
        };
        assert_eq!(rounded(10.5), Decimal::from(10));
        assert_eq!(rounded(8452.014341), Decimal::from(8452));
        let coin = row_bar(&row(0.25), InstrumentClass::Crypto, false).unwrap();
        assert_eq!(coin.volume, Decimal::new(25, 2));
    }

    #[tokio::test]
    async fn a_future_reads_the_futures_aggs_in_nanoseconds() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/futures/v1/aggs/MNQZ6"))
            .and(query_param("resolution", "1min"))
            .and(query_param(
                "window_start.gte",
                (i128::from(OPEN) * 1_000_000_000).to_string().as_str(),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "OK",
                "results": [{
                    "ticker": "MNQZ6", "window_start": OPEN * 1_000_000_000,
                    "session_end_date": "2024-01-02", "open": 10.0, "high": 11.0,
                    "low": 9.0, "close": 10.5, "transactions": 3, "volume": 7,
                    "dollar_volume": 70.0,
                }],
            })))
            .mount(&server)
            .await;
        let bars = client(&server)
            .get_bars(&it("future:MNQZ26"), Timeframe::OneMinute, OPEN, OPEN + 60)
            .await
            .expect("a future");
        assert_eq!(bars.len(), 1);
        assert_eq!((bars[0].time, bars[0].volume), (OPEN, Decimal::from(7)));
        assert_eq!(bars[0].trade_count, Some(Decimal::from(3)));
        source::tests::holds(InstrumentClass::Future, DataProduct::Bars, &bars);
    }

    /// A second's bars are `range/1/second` and a future's `resolution=1sec`,
    /// asked a day at a time (`api.massive.com/openapi`, fetched 2026-12-06).
    #[tokio::test]
    async fn one_second_bars_ask_the_second_span_and_the_one_sec_resolution() {
        let server = MockServer::start().await;
        let row = json!({"t": OPEN * 1000, "o": 1.0, "h": 2.0, "l": 0.5, "c": 1.5, "v": 7.0});
        let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
        Mock::given(path(format!(
            "/v2/aggs/ticker/AAPL/range/1/second/{}/{}",
            OPEN * 1000,
            (OPEN + 3) * 1000
        )))
        .respond_with(ok(json!({"status": "OK", "results": [row]})))
        .expect(1)
        .mount(&server)
        .await;
        Mock::given(path("/futures/v1/aggs/MNQZ6"))
            .and(query_param("resolution", "1sec"))
            .respond_with(ok(json!({"status": "OK", "results": [{
                "ticker": "MNQZ6", "window_start": OPEN * 1_000_000_000,
                "session_end_date": "2024-01-02", "open": 10.0, "high": 11.0,
                "low": 9.0, "close": 10.5, "transactions": 3, "volume": 7,
            }]})))
            .expect(1)
            .mount(&server)
            .await;
        let read = async |item: &str| {
            client(&server)
                .get_bars(&it(item), Timeframe::OneSecond, OPEN, OPEN + 3)
                .await
                .expect("seconds")
        };
        assert_eq!(read("equity:AAPL").await[0].time, OPEN);
        assert_eq!(read("future:MNQZ26").await[0].time, OPEN);
    }

    /// A contract's, an index's and a pair's aggregates in the keys each path's
    /// schema names (`api.massive.com/openapi`, fetched 2026-12-04): an index
    /// carries `o h l c t` alone.
    #[test]
    fn an_options_an_indexs_and_a_coins_aggregates_fill_what_facts_declares() {
        let page = |row: Value| Bytes::from(json!({"status": "OK", "results": [row]}).to_string());
        let full = json!({"t": OPEN * 1000, "o": 1.0, "h": 2.0, "l": 0.5, "c": 1.5, "v": 100.0, "vw": 1.2, "n": 42});
        let index = json!({"t": OPEN * 1000, "o": 1.0, "h": 2.0, "l": 0.5, "c": 1.5});
        for (class, item, row) in [
            (
                InstrumentClass::Option,
                "option:SPY261218C00600000",
                full.clone(),
            ),
            (InstrumentClass::Index, "index:$SPX", index),
            (InstrumentClass::Crypto, "crypto:BTC/USD", full),
        ] {
            let bars = parse_bars(BARS_FORMAT, &[page(row)], &it(item), Timeframe::OneMinute)
                .expect("a bar");
            source::tests::holds(class, DataProduct::Bars, &bars);
        }
    }

    /// A 429 is the caller's at once: sent once, never slept off, the wait
    /// its `Retry-After`.
    #[tokio::test]
    async fn a_429_answers_rate_limited_at_once_and_is_sent_once() {
        let server = MockServer::start().await;
        Mock::given(path_regex("^/v2/aggs/ticker/AMZN/"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "7"))
            .expect(1)
            .mount(&server)
            .await;
        let read = client(&server)
            .get_bars(&it("equity:AMZN"), Timeframe::OneMinute, OPEN, OPEN + 60)
            .await;
        assert!(
            matches!(
                read,
                Err(BrokerageError::RateLimited {
                    retry_after_ms: 7_000
                })
            ),
            "{read:?}"
        );
        assert_eq!(server.received_requests().await.expect("recorded").len(), 1);
    }

    /// A 403 is the vendor's refusal, the plan's where it says
    /// `NOT_AUTHORIZED`.
    #[tokio::test]
    async fn a_403_is_refused_and_the_plans_refusal_named() {
        let server = MockServer::start().await;
        Mock::given(path_regex("^/v2/aggs/ticker/MSFT/"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "status": "NOT_AUTHORIZED", "message": "Your plan doesn't include this data timeframe."
            })))
            .mount(&server)
            .await;
        Mock::given(path_regex("^/v2/aggs/ticker/TSLA/"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "status": "ERROR", "message": "Unknown API Key"
            })))
            .mount(&server)
            .await;
        let read = async |item: &str| {
            client(&server)
                .get_bars(&it(item), Timeframe::OneMinute, OPEN, OPEN + 60)
                .await
        };
        let refused = read("equity:MSFT").await.expect_err("a plan refusal");
        assert_eq!(
            plan(&refused).as_deref(),
            Some("Your plan doesn't include this data timeframe.")
        );
        let refused = read("equity:TSLA").await.expect_err("a key refusal");
        assert!(matches!(
            refused,
            BrokerageError::Refused { status: 403, .. }
        ));
        assert_eq!(plan(&refused), None, "not the plan's refusal");
    }

    /// A 429 on stocks makes stocks a Basic class; options, never refused,
    /// stay unlimited.
    #[tokio::test]
    async fn a_429_on_one_class_leaves_the_others_unlimited() {
        let server = MockServer::start().await;
        Mock::given(path_regex("^/v2/aggs/ticker/AAPL/"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "30"))
            .mount(&server)
            .await;
        Mock::given(path_regex("^/v2/aggs/ticker/O:SPY"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"results": []})))
            .mount(&server)
            .await;
        let client = client(&server);
        let stocks = client
            .get_bars(&it("equity:AAPL"), Timeframe::OneMinute, OPEN, OPEN + 60)
            .await;
        assert!(
            matches!(stocks, Err(BrokerageError::RateLimited { .. })),
            "{stocks:?}"
        );
        for _ in 0..10 {
            client
                .get_bars(
                    &it("option:SPY240119C00470000"),
                    Timeframe::OneMinute,
                    OPEN,
                    OPEN + 60,
                )
                .await
                .expect("options are not stocks");
        }
        let options = client.limits.budget(ratelimit::Class::Options).spend();
        assert_eq!((options.quota, options.held_until), (None, None));
        let stocks = client.limits.budget(ratelimit::Class::Stocks).spend();
        assert_eq!(stocks.quota, Some(5));
        assert!(stocks.held_until.is_some());
    }

    /// From its 429 on, a class takes five GETs a minute, the 429's own
    /// counted; the sixth is refused here and never sent.
    #[tokio::test]
    async fn a_class_after_its_429_admits_five_a_minute_and_refuses_the_sixth_unsent() {
        let server = MockServer::start().await;
        Mock::given(path("/v3/trades/AAPL"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(path("/v3/trades/AAPL"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"results": []})))
            .with_priority(2)
            .mount(&server)
            .await;
        let client = client(&server);
        let url = format!("{}/v3/trades/AAPL?limit=1", server.uri());
        assert!(matches!(
            client.get(&url).await,
            Err(BrokerageError::RateLimited { retry_after_ms: 0 })
        ));
        for _ in 0..4 {
            client.get(&url).await.expect("inside the five");
        }
        let sixth = client.get(&url).await;
        assert!(
            matches!(sixth, Err(BrokerageError::RateLimited { retry_after_ms }) if retry_after_ms > 55_000),
            "{sixth:?}"
        );
        assert_eq!(server.received_requests().await.expect("recorded").len(), 5);
    }

    /// The seated client, the boot check and a rebuilt one on one login count
    /// against one set of classes.
    #[tokio::test]
    async fn two_clients_on_one_key_share_its_classes() {
        let server = MockServer::start().await;
        Mock::given(path_regex("^/v2/aggs/ticker/AAPL/"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "30"))
            .expect(1)
            .mount(&server)
            .await;
        let (table, login) = fixed("massive", &["key"], &[("key", KEY)]);
        let on = |login: Login| MassiveClient::new(login, &server.uri());
        let (one, two) = (on(login.clone()), on(login));
        assert!(Arc::ptr_eq(&one.limits, &two.limits));
        let other = on(table.admit(Grant {
            plugin: "massive",
            record: "other",
            identity: &["key"],
            fields: vec![("key", zeroize::Zeroizing::new("mk-FAKE-0001".into()))],
            hosts: &["127.0.0.1"],
            reveal: &[],
        }));
        assert!(
            !Arc::ptr_eq(&one.limits, &other.limits),
            "another key, another set"
        );
        let _ = one
            .get_bars(&it("equity:AAPL"), Timeframe::OneMinute, OPEN, OPEN + 60)
            .await;
        assert!(matches!(
            two.get_bars(&it("equity:AAPL"), Timeframe::OneMinute, OPEN, OPEN + 60)
                .await,
            Err(BrokerageError::RateLimited { .. })
        ));
    }

    /// A `next_url` is followed on this client's host with any `apiKey`
    /// dropped, and a `next_url` naming the page just read ends the read.
    #[tokio::test]
    async fn next_url_is_followed_without_its_api_key_and_never_in_a_loop() {
        let server = MockServer::start().await;
        let next = format!(
            "{}/v3/trades/AAPL?cursor=abc&APIKEY=leak&apiKey=leak",
            server.uri()
        );
        Mock::given(path("/v3/trades/AAPL"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "results": [{"price": 1.0}], "next_url": next
            })))
            .mount(&server)
            .await;
        let url = format!("{}/v3/trades/AAPL?limit=1", server.uri());
        let mut raw = raw_of("test");
        tokio::time::timeout(
            Duration::from_secs(60),
            client(&server).pages_into(&mut raw, &url),
        )
        .await
        .expect("the read ends")
        .expect("rows");
        assert_eq!(raw.pages.len(), 2, "the first page, then the cursor's once");
        for req in server.received_requests().await.expect("recorded") {
            let query = req.url.query().unwrap_or_default().to_ascii_lowercase();
            assert!(!query.contains("apikey"), "{query}");
        }
    }

    /// Each interval is its own path word and window; past 64 windows the
    /// read is refused before any GET.
    #[tokio::test]
    async fn bars_cut_the_span_into_windows_per_interval() {
        let server = MockServer::start().await;
        let day = 86_400;
        Mock::given(path_regex("^/v2/aggs/ticker/AAPL/range/1/day/"))
            .and(query_param("adjusted", "true"))
            .and(query_param("sort", "asc"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "results": [{"t": (OPEN - 34_200 - 18_000) * 1000, "o": 1.0, "h": 1.0, "l": 1.0, "c": 1.0, "v": 1.0}]
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/futures/v1/aggs/MNQZ6"))
            .and(query_param("resolution", "1session"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"results": [{
                "window_start": (OPEN - 77_400) * 1_000_000_000, "session_end_date": "2024-01-02",
                "open": 1.0, "high": 1.0, "low": 1.0, "close": 1.0, "volume": 1
            }]})))
            .mount(&server)
            .await;
        let client = client(&server);
        let midnight = OPEN - OPEN.rem_euclid(day);
        let daily = client
            .get_bars_adjusted(
                &it("equity:AAPL"),
                Timeframe::Daily,
                midnight,
                midnight + day,
                Adjustment::Split,
            )
            .await
            .expect("a day");
        assert_eq!(daily.len(), 1);
        let session = client
            .get_bars(
                &it("future:MNQZ26"),
                Timeframe::Daily,
                midnight,
                midnight + day,
            )
            .await
            .expect("a session");
        assert_eq!(
            session[0].time, midnight,
            "kept under the date it settles on"
        );
        let years = 22 * 366 * day;
        assert!(matches!(
            client
                .get_bars(&it("equity:SPY"), Timeframe::OneMinute, OPEN - years, OPEN)
                .await,
            Err(BrokerageError::Unsupported(_))
        ));
        assert!(
            server
                .received_requests()
                .await
                .unwrap_or_default()
                .iter()
                .all(|r| !r.url.path().contains("/SPY/")),
            "no GET for a refused span"
        );
    }

    /// Only the status counts: 200 with no rows is entitled, a 403 is not, a
    /// 429 or a timeout is unknown, and each class stands alone. The future's
    /// probe alone is short: its answer never comes.
    #[tokio::test]
    async fn each_class_is_probed_on_its_own_status() {
        let server = MockServer::start().await;
        Mock::given(path_regex("^/v2/aggs/ticker/AAPL/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "OK", "resultsCount": 0, "results": []
            })))
            .mount(&server)
            .await;
        Mock::given(path_regex("^/v2/aggs/ticker/O:SPY"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "status": "NOT_AUTHORIZED", "message": "You are not entitled to this data."
            })))
            .mount(&server)
            .await;
        Mock::given(path_regex("^/v2/aggs/ticker/I:SPX/"))
            .respond_with(ResponseTemplate::new(429))
            .mount(&server)
            .await;
        Mock::given(path_regex("^/futures/v1/aggs/ES[HMUZ][0-9]$"))
            .respond_with(ResponseTemplate::new(200).set_delay(2 * HANG))
            .mount(&server)
            .await;
        Mock::given(path_regex("^/v2/aggs/ticker/X:BTCUSD/"))
            .and(header("authorization", format!("Bearer {KEY}").as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "OK"})))
            .mount(&server)
            .await;
        Mock::given(path_regex("^/v2/aggs/ticker/C:EURUSD/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "OK"})))
            .mount(&server)
            .await;
        let mut answers = BTreeMap::new();
        for class in CLASSES {
            let timeout = match class {
                InstrumentClass::Future => Duration::from_millis(300),
                _ => HANG,
            };
            let client = client(&server).with_probe_timeout(timeout);
            answers.insert(class, client.probe_class(class).await);
        }
        let access = |class| answers[&class].0;
        assert_eq!(access(InstrumentClass::Equity), Some(Access::History));
        assert_eq!(access(InstrumentClass::Option), Some(Access::Refused));
        assert_eq!(
            answers[&InstrumentClass::Option].1.as_deref(),
            Some("403: You are not entitled to this data.")
        );
        assert_eq!(access(InstrumentClass::Index), None);
        assert_eq!(access(InstrumentClass::Future), None);
        assert_eq!(access(InstrumentClass::Crypto), Some(Access::History));
        assert_eq!(access(InstrumentClass::Forex), Some(Access::History));
    }

    #[tokio::test]
    async fn a_ticker_is_listed_unlisted_or_unknown_by_the_vendors_own_answer() {
        let server = MockServer::start().await;
        let not_found = || {
            ResponseTemplate::new(404).set_body_json(json!({
                "status": "NOT_FOUND", "request_id": "r", "message": "Ticker not found."
            }))
        };
        Mock::given(path("/v3/reference/tickers/AAPL"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"status": "OK", "results": {"ticker": "AAPL", "active": true}}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/v3/reference/tickers/ZZZZZ"))
            .respond_with(not_found())
            .mount(&server)
            .await;
        Mock::given(path("/v3/reference/tickers/I:SPX"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "status": "NOT_AUTHORIZED", "message": "You are not entitled to this data."
            })))
            .mount(&server)
            .await;
        Mock::given(path("/v3/reference/tickers/X:BTCUSD"))
            .respond_with(ResponseTemplate::new(404).set_body_string("404 page not found"))
            .mount(&server)
            .await;
        Mock::given(path("/v3/reference/tickers/MSFT"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        Mock::given(path("/v3/reference/tickers/TSLA"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "OK"})))
            .mount(&server)
            .await;
        let client = client(&server);
        let ask = |item: &'static str| {
            let client = client.clone();
            async move { client.listed(&it(item)).await }
        };
        assert_eq!(ask("equity:AAPL").await, Some(true));
        assert_eq!(ask("equity:ZZZZZ").await, Some(false));
        assert_eq!(
            ask("index:SPX").await,
            None,
            "a refusal says nothing of the ticker"
        );
        assert_eq!(
            ask("crypto:BTC/USD").await,
            None,
            "a 404 that is not the vendor's"
        );
        assert_eq!(ask("equity:MSFT").await, None, "a failed lookup");
        assert_eq!(ask("equity:TSLA").await, None, "a 200 naming no ticker");
        assert_eq!(ask("continuous:@ES").await, None, "no ticker to ask for");
    }

    #[tokio::test]
    async fn a_contract_is_listed_as_of_its_expiry() {
        let server = MockServer::start().await;
        Mock::given(path("/v3/reference/options/contracts/O:SPY201218C00300000"))
            .and(query_param("as_of", "2020-12-18"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"status": "OK", "results": {"ticker": "O:SPY201218C00300000"}}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/v3/reference/options/contracts/O:SPY201218C00999000"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "status": "NOT_FOUND", "message": "Contract not found."
            })))
            .mount(&server)
            .await;
        Mock::given(path("/futures/v1/contracts"))
            .and(query_param("ticker", "MNQZ6"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"status": "OK", "results": [{"ticker": "MNQZ6"}]})),
            )
            .mount(&server)
            .await;
        Mock::given(path("/futures/v1/contracts"))
            .and(query_param("ticker", "MNQZ9"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"status": "OK", "results": []})),
            )
            .mount(&server)
            .await;
        Mock::given(path("/futures/v1/contracts"))
            .and(query_param("ticker", "ESZ6"))
            .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "bad"})))
            .mount(&server)
            .await;
        let client = client(&server);
        let listed = |item: &str| client.listed(&it(item));
        assert_eq!(listed("option:SPY201218C00300000").await, Some(true));
        assert_eq!(listed("option:SPY201218C00999000").await, Some(false));
        assert_eq!(listed("future:MNQZ26").await, Some(true));
        assert_eq!(listed("future:MNQZ29").await, Some(false));
        assert_eq!(listed("future:ESZ26").await, None);
    }

    /// The raw answer is every page as sent but for the key, a request entry per page with no
    /// key, and `parse_bars` of it is what the live read answers.
    #[tokio::test]
    async fn the_raw_answer_is_the_pages_as_sent_and_parses_to_the_bars() {
        let server = MockServer::start().await;
        let first = format!(
            r#"{{"status":"OK","results":[{{"t":{},"o":1.0,"h":2.0,"l":0.5,"c":1.5,"v":100.0}}],"next_url":"https://api.massive.com/v2/aggs/ticker/AAPL/range/1/minute/cursor?cursor=abc&apiKey=SECRET"}}"#,
            OPEN * 1000
        );
        let last = format!(
            r#"{{"status":"OK","results":[{{"t":{},"o":1.5,"h":2.5,"l":1.0,"c":2.0,"v":50.0}}]}}"#,
            (OPEN + 60) * 1000
        );
        Mock::given(path("/v2/aggs/ticker/AAPL/range/1/minute/cursor"))
            .respond_with(ResponseTemplate::new(200).set_body_string(last.clone()))
            .mount(&server)
            .await;
        Mock::given(path_regex(r"/range/1/minute/\d+/\d+$"))
            .respond_with(ResponseTemplate::new(200).set_body_string(first.clone()))
            .mount(&server)
            .await;
        let item = it("equity:AAPL");
        let raw = client(&server)
            .get_bars_session_raw(
                &item,
                Timeframe::OneMinute,
                OPEN,
                OPEN + 120,
                Adjustment::Raw,
                EquitySession::Regular,
            )
            .expect("offered")
            .await
            .expect("raw");
        assert_eq!(raw.format, BARS_FORMAT);
        assert_eq!(raw.pages[1], Bytes::from(last));
        let kept: Value = serde_json::from_slice(&raw.pages[0]).unwrap();
        assert_eq!(
            kept["next_url"],
            "https://api.massive.com/v2/aggs/ticker/AAPL/range/1/minute/cursor?cursor=abc"
        );
        assert_eq!(
            raw.pages[0],
            Bytes::from(first.replace("&apiKey=SECRET", "")),
            "only the key is dropped"
        );
        let body = raw
            .pages
            .iter()
            .map(|p| p.to_vec())
            .collect::<Vec<_>>()
            .concat();
        assert!(!String::from_utf8(body).unwrap().contains("SECRET"));
        assert_eq!(raw.request.len(), 2);
        assert_eq!(raw.request[0]["method"], "GET");
        assert_eq!(raw.request[0]["params"]["adjusted"], "false");
        assert_eq!(raw.request[1]["params"]["cursor"], "abc");
        let request = raw.request.iter().map(Value::to_string).collect::<String>();
        assert!(
            !request.contains(KEY) && !request.contains("SECRET"),
            "{request}"
        );
        let bars = parse_bars(raw.format, &raw.pages, &item, Timeframe::OneMinute).unwrap();
        assert_eq!(
            bars.iter().map(|b| b.time).collect::<Vec<_>>(),
            [OPEN, OPEN + 60]
        );
        assert!(parse_bars("alpaca.bars.v1", &raw.pages, &item, Timeframe::OneMinute).is_err());
    }

    /// A future's session candle is kept under its `session_end_date`, an
    /// intraday one under its `window_start`: the timeframe tells them apart.
    #[test]
    fn a_future_row_is_dated_by_the_timeframe_it_was_asked_at() {
        let page = Bytes::from(format!(
            r#"{{"results":[{{"window_start":{},"session_end_date":"2024-01-02","open":1,"high":2,"low":0.5,"close":1.5,"volume":7}}]}}"#,
            OPEN * 1_000_000_000
        ));
        let item = it("future:MNQZ26");
        let time = |timeframe| {
            parse_bars(BARS_FORMAT, std::slice::from_ref(&page), &item, timeframe).unwrap()[0].time
        };
        assert_eq!(time(Timeframe::OneMinute), OPEN);
        assert_eq!(time(Timeframe::Daily), OPEN - 14 * 3_600 - 1_800);
    }
}
