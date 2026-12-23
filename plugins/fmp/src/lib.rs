//! Financial Modeling Prep (FMP) over plain HTTP, the kernel's only code that
//! calls `financialmodelingprep.com`: a stock's last price and day
//! (`/stable/quote`, a list on `/stable/batch-quote`), its daily bars on
//! three price bases (`/stable/historical-price-eod/…`), its statements
//! (`/stable/income-statement`, `/stable/balance-sheet-statement`,
//! `/stable/cash-flow-statement`) and its float (`/stable/shares-float`). No
//! plan is named here: FMP refuses what a plan lacks request by request, a 402
//! read by its shape. A route off the plan is remembered and never asked again
//! by that client; a `limit` past the plan's is learned and the ask resent
//! once under it; a symbol or period off it passes that one ask on. Every
//! request is counted on one budget per key, unbounded until a 429 holds it,
//! never resent. The key is the user's own: the client holds its `Login` and
//! puts a marker in the `apikey` header, which `Login::send` swaps for the
//! key toward a granted host, so no log, error or `Debug` here can show it.
//! The hub's `fmp` provider is [`source::Fmp`].

#![forbid(unsafe_code)]

mod offer;
pub mod source;
mod statements;

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::Duration;

use bytes::Bytes;
use serde_json::Value;
use taji_plugin::vendor::brokerage::egress::{Login, LoginId, SendError};
use taji_plugin::vendor::brokerage::queue::{self, Budget, Charge, Kind, Spend};
use taji_plugin::vendor::brokerage::traits::{HistoricalData, Raw, RawBars};
use taji_plugin::vendor::brokerage::{
    BrokerageError, EquitySession, Instrument, Subject, unserved_session,
};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, px};
use tokio::time::Instant;

/// The plugin a binary composes:
/// `taji::Kernel::new().add(taji_fmp::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(source::Fmp::default);
    }
}

pub const ID: &str = "fmp";

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

pub const BASE_URL: &str = "https://financialmodelingprep.com";

/// [`Raw::format`] of a bars answer: one daily answer per page, the latest
/// first.
pub const BARS_FORMAT: &str = "fmp.bars.v1";

/// The field the key is admitted under.
const KEY: &str = "key";

/// The header it travels in.
const KEY_HEADER: &str = "apikey";

/// One GET's bound.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// The most rows a daily answer holds; FMP cuts it there with no marker.
const PAGE: usize = 5_000;

/// What a 429 naming no `Retry-After` holds the budget for: the paid plans'
/// window.
const HOLD_S: u64 = 60;

/// The longest a `Retry-After` is taken at its word.
const HOLD_MAX_S: u64 = 86_400;

/// Resends of a 5xx, a timeout, a failed connect or a broken body.
const RETRIES: u32 = 5;

const RETRY_WAIT: Duration = Duration::from_secs(2);

/// How a 402 for a route the plan lacks begins; any other 402 is about the
/// ask's own values.
const RESTRICTED: &str = "Restricted Endpoint";

/// What a 402 for a `limit` past the plan's says before the most it allows.
const LIMITED: &str = "'limit' must be between 0 and ";

const DAY: i64 = 86_400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FmpError {
    /// HTTP 401, or a 4xx no other arm names, in FMP's words.
    Refused(String),
    /// HTTP 402 for a route the plan lacks, in FMP's words.
    PlanRefused(String),
    /// HTTP 402 for a symbol, period or limit the plan lacks, in FMP's words.
    NoSource(String),
    /// HTTP 429, or refused unsent while the key's budget is held; never
    /// resent.
    RateLimited {
        retry_after_s: u64,
    },
    /// No answer, a timeout, or a 5xx, after its retries.
    Unreachable(String),
    Decode(String),
}

impl std::fmt::Display for FmpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) => write!(f, "Financial Modeling Prep refused: {why}"),
            Self::PlanRefused(why) => write!(f, "Financial Modeling Prep plan refused: {why}"),
            Self::NoSource(why) => write!(f, "Financial Modeling Prep holds none: {why}"),
            Self::RateLimited { retry_after_s } => write!(
                f,
                "Financial Modeling Prep rate limit, retry after {retry_after_s} s"
            ),
            Self::Unreachable(why) => write!(f, "Financial Modeling Prep unreachable: {why}"),
            Self::Decode(why) => write!(f, "Financial Modeling Prep answer unreadable: {why}"),
        }
    }
}

impl std::error::Error for FmpError {}

/// As the bars trait carries it: [`source::Fmp`]'s `error` reads the plan's
/// refusal back off the 402 and a read FMP holds none of off `Unsupported`.
impl From<FmpError> for BrokerageError {
    fn from(e: FmpError) -> Self {
        match e {
            FmpError::PlanRefused(_) => Self::Refused {
                status: 402,
                body: e.to_string(),
            },
            FmpError::NoSource(_) => Self::Unsupported(e.to_string()),
            FmpError::RateLimited { retry_after_s } => Self::RateLimited {
                retry_after_ms: retry_after_s.saturating_mul(1000),
            },
            FmpError::Unreachable(_) => Self::Network(e.to_string()),
            FmpError::Refused(_) | FmpError::Decode(_) => Self::Provider(e.to_string()),
        }
    }
}

type Budgets = HashMap<LoginId, (String, Weak<Budget>)>;

/// Every live client on one login shares its budget: FMP counts per key. Each
/// beside its login's label, the key's last four; named only `fmp`, so no
/// refusal shows it.
static BUDGETS: LazyLock<Mutex<Budgets>> = LazyLock::new(Mutex::default);

fn budget(login: &Login) -> Arc<Budget> {
    let mut budgets = BUDGETS.lock().unwrap_or_else(PoisonError::into_inner);
    budgets.retain(|_, (_, held)| held.strong_count() > 0);
    if let Some(held) = (budgets.get(login.id())).and_then(|(_, held)| held.upgrade()) {
        return held;
    }
    let fresh = Budget::unlimited(ID);
    let label = login.label().to_string();
    budgets.insert(login.id().clone(), (label, Arc::downgrade(&fresh)));
    fresh
}

/// Every live login's budget, by its label.
#[must_use]
pub fn rate_limits() -> Vec<(String, Vec<Spend>)> {
    let budgets = BUDGETS.lock().unwrap_or_else(PoisonError::into_inner);
    (budgets.values())
        .filter_map(|(label, held)| {
            let spend =
                (held.upgrade()?.spend()).as_scope("requests", &["bars", "quotes", "fundamentals"]);
            Some((label.clone(), vec![spend]))
        })
        .collect()
}

pub struct Client {
    login: Login,
    base: String,
    http: reqwest::Client,
    budget: Arc<Budget>,
    retry_wait: Duration,
    /// Each route a 402 said this key's plan lacks, with FMP's words.
    gated: Mutex<HashMap<&'static str, String>>,
    /// The most `limit` a 402 said this key's plan allows of each route.
    ceilings: Mutex<HashMap<&'static str, u32>>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("base", &self.base).finish()
    }
}

impl Client {
    #[must_use]
    pub fn new(login: Login, base: &str) -> Self {
        Self {
            budget: budget(&login),
            login,
            base: base.trim_end_matches('/').to_string(),
            http: taji_plugin::vendor::brokerage::http::pooled(reqwest::Client::builder())
                .timeout(REQUEST_TIMEOUT)
                .build()
                .expect("invariant: reqwest client builder accepts a timeout"),
            retry_wait: RETRY_WAIT,
            gated: Mutex::default(),
            ceilings: Mutex::default(),
        }
    }

    /// `symbol`'s quote row; `None` where FMP answers none.
    ///
    /// # Errors
    /// [`FmpError`].
    pub async fn quote(&self, symbol: &str) -> Result<Option<Value>, FmpError> {
        let (_, rows) = self
            .get("/stable/quote", &[("symbol", symbol.to_string())])
            .await?;
        Ok(rows.into_iter().next())
    }

    /// The quote rows of `symbols` off one request, a route FMP's free plan
    /// lacks.
    ///
    /// # Errors
    /// [`FmpError`].
    pub async fn quotes(&self, symbols: &[&str]) -> Result<Vec<Value>, FmpError> {
        let (_, rows) = self
            .get("/stable/batch-quote", &[("symbols", symbols.join(","))])
            .await?;
        Ok(rows)
    }

    /// `symbol`'s daily bars dated inside `[from, to)` (Unix seconds) as FMP
    /// sent them, the latest page first: a page of [`PAGE`] rows is followed
    /// by one ending the day before its oldest.
    ///
    /// # Errors
    /// `Unsupported` for a basis FMP does not serve, unsent;
    /// `RateLimitedPart` where a later page is rate limited; else
    /// [`FmpError`]'s.
    pub async fn bars_raw(
        &self,
        symbol: &str,
        from: i64,
        to: i64,
        adjustment: Adjustment,
    ) -> Result<Raw, BrokerageError> {
        let route = match adjustment {
            Adjustment::SplitSpinoff => "/stable/historical-price-eod/full",
            Adjustment::Raw => "/stable/historical-price-eod/non-split-adjusted",
            Adjustment::SplitDividendSpinoff => "/stable/historical-price-eod/dividend-adjusted",
            Adjustment::Split => {
                return Err(BrokerageError::Unsupported(
                    "fmp serves no bars adjusted for splits alone".into(),
                ));
            }
        };
        let mut raw = Raw {
            format: BARS_FORMAT,
            request: Vec::new(),
            pages: Vec::new(),
        };
        let first = -(-from).div_euclid(DAY);
        let mut last = (to - 1).div_euclid(DAY);
        while first <= last {
            let query = [
                ("symbol", symbol.to_string()),
                ("from", date(first)?),
                ("to", date(last)?),
            ];
            let (body, rows) = match self.get(route, &query).await {
                Ok(page) => page,
                Err(FmpError::RateLimited { retry_after_s }) if !raw.pages.is_empty() => {
                    let from = (last + 1) * DAY;
                    return Err(BrokerageError::RateLimitedPart {
                        retry_after_ms: retry_after_s.saturating_mul(1000),
                        bars: parse_bars(raw.format, &raw.pages, (from, to))
                            .map_err(BrokerageError::Provider)?,
                        from,
                    });
                }
                Err(e) => return Err(e.into()),
            };
            let params: serde_json::Map<String, Value> = (query.into_iter())
                .map(|(name, value)| (name.to_string(), value.into()))
                .collect();
            raw.request.push(serde_json::json!({
                "method": "GET", "url": format!("{}{route}", self.base), "params": params,
            }));
            raw.pages.push(Bytes::from(body));
            if rows.len() < PAGE {
                break;
            }
            let oldest = (rows.iter().filter_map(day).min())
                .ok_or_else(|| FmpError::Decode(format!("{route}: no row is dated")))?;
            last = last.min(oldest) - 1;
        }
        Ok(raw)
    }

    /// Whether the key is accepted: AAPL's quote, which every plan serves.
    ///
    /// # Errors
    /// [`FmpError`]; a key FMP does not know is `Refused`.
    pub async fn check(&self) -> Result<(), FmpError> {
        self.quote("AAPL").await.map(|_| ())
    }

    /// `route`'s answer, the body as sent and its rows; a route the plan was
    /// said to lack is refused unsent. Each attempt is admitted on the key's
    /// budget: a 5xx, a timeout, a failed connect or a broken body is resent
    /// up to [`RETRIES`] times, a 429 never.
    pub(crate) async fn get(
        &self,
        route: &'static str,
        query: &[(&str, String)],
    ) -> Result<(String, Vec<Value>), FmpError> {
        let gated = || self.gated.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(words) = gated().get(route) {
            return Err(FmpError::PlanRefused(words.clone()));
        }
        let mut retries = 0;
        loop {
            match self.once(route, query).await {
                Err(Attempt::Again(why)) if retries < RETRIES => {
                    retries += 1;
                    log::debug!("fmp GET {route}: {why}, retry {retries}/{RETRIES}");
                    tokio::time::sleep(self.retry_wait).await;
                }
                Err(Attempt::Again(why)) => return Err(FmpError::Unreachable(why)),
                Err(Attempt::Final(e)) => {
                    if let FmpError::PlanRefused(words) = &e {
                        gated().insert(route, words.clone());
                    }
                    return Err(e);
                }
                Ok(answer) => return Ok(answer),
            }
        }
    }

    /// `route`'s latest rows, `want` of them or the most the plan allows: a
    /// refusal naming that most is resent once at it, and the route's every
    /// later ask goes out at it.
    pub(crate) async fn limited(
        &self,
        route: &'static str,
        query: &[(&str, String)],
        want: u32,
    ) -> Result<Vec<Value>, FmpError> {
        let ask = async |limit: u32| {
            let query = [query, &[("limit", limit.to_string())]].concat();
            self.get(route, &query).await.map(|(_, rows)| rows)
        };
        let ceilings = || (self.ceilings.lock()).unwrap_or_else(PoisonError::into_inner);
        let limit = (ceilings().get(route)).map_or(want, |most| want.min(*most));
        let refused = match ask(limit).await {
            Err(FmpError::NoSource(words)) => words,
            answer => return answer,
        };
        // A most this ask was already within would only be refused again.
        let Some(most) = most(&refused).filter(|most| *most < limit) else {
            return Err(FmpError::NoSource(refused));
        };
        ceilings().insert(route, most);
        ask(most).await
    }

    async fn once(
        &self,
        route: &str,
        query: &[(&str, String)],
    ) -> Result<(String, Vec<Value>), Attempt> {
        queue::admit(Kind::Read, vec![Charge::one(&self.budget)]).map_err(|held| {
            Attempt::Final(FmpError::RateLimited {
                retry_after_s: held.retry_after_ms().div_ceil(1000),
            })
        })?;
        log::debug!("fmp GET {route}");
        let request = self
            .http
            .get(format!("{}{route}", self.base))
            .query(query)
            .header(KEY_HEADER, self.login.secret(KEY).to_string());
        let response = match self.login.send(request).await {
            Ok(response) => response,
            Err(SendError::Wire(e)) if e.is_timeout() || e.is_connect() => {
                return Err(Attempt::Again(e.without_url().to_string()));
            }
            Err(e) => return Err(Attempt::Final(FmpError::Unreachable(scrub(&e.to_string())))),
        };
        let status = response.status().as_u16();
        let retry_after = (response.headers().get(reqwest::header::RETRY_AFTER))
            .and_then(|v| v.to_str().ok()?.trim().parse::<u64>().ok());
        if status == 429 {
            let hold = retry_after.unwrap_or(HOLD_S).min(HOLD_MAX_S);
            self.budget.hold(Instant::now() + Duration::from_secs(hold));
            return Err(Attempt::Final(FmpError::RateLimited {
                retry_after_s: hold,
            }));
        }
        if status >= 500 {
            return Err(Attempt::Again(format!("HTTP {status}")));
        }
        let body = response
            .text()
            .await
            .map_err(|e| Attempt::Again(e.without_url().to_string()))?;
        let json = serde_json::from_str::<Value>(&body).ok();
        let json = match json {
            Some(Value::Array(rows)) if (200..300).contains(&status) => return Ok((body, rows)),
            json => json,
        };
        let words = words(json.as_ref(), &body, status);
        Err(Attempt::Final(match status {
            200..=299 => FmpError::Decode(format!("{route}: {words}")),
            402 if words.starts_with(RESTRICTED) => FmpError::PlanRefused(words),
            402 => FmpError::NoSource(words),
            _ => FmpError::Refused(words),
        }))
    }

    /// [`Self::bars_raw`] of `item`; anything but an equity's regular daily
    /// bars is `Unsupported`, unsent.
    async fn daily_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        (from, to): (i64, i64),
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Result<Raw, BrokerageError> {
        if session != EquitySession::Regular {
            return Err(unserved_session(session));
        }
        if timeframe != Timeframe::Daily {
            return Err(BrokerageError::Unsupported(format!(
                "fmp: {timeframe:?} bars are not read, daily alone"
            )));
        }
        let symbol = spell(item)
            .ok_or_else(|| BrokerageError::Unsupported(format!("fmp has no bars of {item}")))?;
        self.bars_raw(&symbol, from, to, adjustment).await
    }
}

/// One send's outcome short of an answer.
enum Attempt {
    /// Resent while retries remain.
    Again(String),
    Final(FmpError),
}

type BoxFut<'a, T> = std::pin::Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

impl HistoricalData for Client {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        self.get_bars_adjusted(item, timeframe, start, end, Adjustment::SplitSpinoff)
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
        Box::pin(async move {
            let span = (start, end);
            let raw = self
                .daily_raw(&item, timeframe, span, adjustment, EquitySession::Regular)
                .await?;
            parse_bars(raw.format, &raw.pages, span).map_err(BrokerageError::Provider)
        })
    }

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
            self.daily_raw(&item, timeframe, (start, end), adjustment, session)
                .await
        }))
    }
}

/// `item` as FMP spells it: an equity bare, its class after a dash (`BRK.B`
/// is `BRK-B`). `None` for any other class.
#[must_use]
pub fn spell(item: &Subject) -> Option<String> {
    match item {
        Subject::Instrument(Instrument::Equity { symbol }) => Some(symbol.replace('.', "-")),
        _ => None,
    }
}

/// The bars of `pages` of [`BARS_FORMAT`] inside `[from, to)`, ascending, each
/// at its date's UTC midnight: a live read's and a replay's one parse. A body
/// holds its pages back to back, so each entry of `pages` may be several JSON
/// values.
///
/// # Errors
/// A format this does not read, a body that is not daily rows, or a negative
/// volume.
pub fn parse_bars(
    format: &str,
    pages: &[Bytes],
    (from, to): (i64, i64),
) -> Result<Vec<OHLCV>, String> {
    if format != BARS_FORMAT {
        return Err(format!("fmp reads no {format}"));
    }
    let mut bars = Vec::new();
    for body in pages {
        for page in serde_json::Deserializer::from_slice(body).into_iter::<Vec<Value>>() {
            for row in page.map_err(|e| format!("fmp bars: {e}"))? {
                let mut bar = row_bar(&row).ok_or_else(|| format!("fmp bar unread: {row}"))?;
                bar.volume = px::count(ID, bar.volume, false)?;
                bars.push(bar);
            }
        }
    }
    bars.retain(|bar| (from..to).contains(&bar.time));
    bars.sort_by_key(|bar| bar.time);
    bars.dedup_by_key(|bar| bar.time);
    Ok(bars)
}

/// One daily row: `open` on the split and spin-off basis, `adjOpen` on the
/// others, raw included.
fn row_bar(row: &Value) -> Option<OHLCV> {
    let price =
        |plain, adjusted| px::from_json(&row[plain]).or_else(|| px::from_json(&row[adjusted]));
    Some(OHLCV {
        time: day(row)? * DAY,
        open: price("open", "adjOpen")?,
        high: price("high", "adjHigh")?,
        low: price("low", "adjLow")?,
        close: price("close", "adjClose")?,
        volume: px::from_json(&row["volume"])?,
        // FMP's `vwap` is `(open + high + low + close) / 4`, no traded average.
        vwap: None,
        ..OHLCV::default()
    })
}

/// A row's `date`, in days since the Unix epoch.
fn day(row: &Value) -> Option<i64> {
    let date: jiff::civil::Date = row["date"].as_str()?.parse().ok()?;
    let midnight = date.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok()?;
    Some(midnight.timestamp().as_second().div_euclid(DAY))
}

/// `day`, counted from the Unix epoch, as FMP's `YYYY-MM-DD`.
fn date(day: i64) -> Result<String, BrokerageError> {
    jiff::Timestamp::from_second(day.saturating_mul(DAY))
        .map(|at| {
            at.to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .date()
                .to_string()
        })
        .map_err(|e| BrokerageError::Unsupported(format!("fmp: {e}")))
}

/// FMP's own sentence out of a refusal (`Error Message`), else the body, else
/// the status: [`scrub`]bed whole, then cut short, so no part of a key stays.
fn words(json: Option<&Value>, body: &str, status: u16) -> String {
    let said = json.and_then(|v| v["Error Message"].as_str());
    let cut: String = (scrub(said.unwrap_or(body)).trim().chars().take(200)).collect();
    if cut.is_empty() {
        format!("HTTP {status}")
    } else {
        cut
    }
}

/// The most a [`LIMITED`] refusal allows; `None` for any other.
fn most(refused: &str) -> Option<u32> {
    let (_, rest) = refused.split_once(LIMITED)?;
    let end = (rest.find(|c: char| !c.is_ascii_digit())).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// `text` with each run of exactly 32 ASCII alphanumerics, an FMP key's form,
/// as `<key>`: the client holds no value to match an echo of its key against.
fn scrub(text: &str) -> String {
    let in_run = |c: char| c.is_ascii_alphanumeric();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(in_run) {
        out.push_str(&rest[..at]);
        let run = &rest[at..];
        let len = run.find(|c: char| !in_run(c)).unwrap_or(run.len());
        out.push_str(if len == 32 { "<key>" } else { &run[..len] });
        rest = &run[len..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests;
