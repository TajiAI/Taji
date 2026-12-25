//! Financial Modeling Prep (FMP), the kernel's only code that calls
//! `financialmodelingprep.com`: live quotes and trades over its sockets
//! ([`live`]), and over plain HTTP the last price and day of a stock, an index,
//! a coin or a currency pair (`/stable/quote`, a list on
//! `/stable/batch-quote`), its daily bars, a stock's on three price bases
//! (`/stable/historical-price-eod/…`), a stock's and an index's regular minutes
//! (`/stable/historical-chart/…`), and what each module here reads of a stock
//! or of the market beside them. No plan is named here: FMP refuses what a plan
//! lacks request by request, a 402 read by its shape. A route off the plan is
//! remembered and never asked again by that client; a `limit` past the plan's is
//! learned and the ask resent once under it; a symbol or period off it passes
//! that one ask on. Every request is counted on one budget per key, unbounded
//! until a 429 holds it, never resent. The key is the user's own: the client holds its
//! `Login` and puts a marker in the `apikey` header, which `Login::send` swaps
//! for the key toward a granted host, so no log, error or `Debug` here can show
//! it.
//! The hub's `fmp` provider is [`source::Fmp`].

#![forbid(unsafe_code)]

mod analysts;
mod bars;
mod calendar;
mod disclosures;
mod economic;
pub mod live;
mod lookup;
mod market;
mod offer;
pub mod source;
mod statements;

pub use bars::{BARS_FORMAT, parse_bars};

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::Duration;

use serde_json::Value;
use taji_plugin::vendor::brokerage::egress::{Login, LoginId, SendError};
use taji_plugin::vendor::brokerage::queue::{self, Budget, Charge, Kind, Spend};
use taji_plugin::vendor::brokerage::{BrokerageError, Instrument, Subject};
use taji_plugin::vendor::read::INDICES;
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
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

pub const ID: &str = "fmp";

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

pub const BASE_URL: &str = "https://financialmodelingprep.com";

/// The field the key is admitted under.
const KEY: &str = "key";

/// The header it travels in.
const KEY_HEADER: &str = "apikey";

/// One GET's bound.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// What a 429 naming no `Retry-After` holds the budget for: the paid plans'
/// window.
const HOLD_S: u64 = 60;

/// The longest a `Retry-After` is taken at its word.
const HOLD_MAX_S: u64 = 86_400;

/// Resends of a 5xx, a timeout, a failed connect or a broken body.
const RETRIES: u32 = 5;

const RETRY_WAIT: Duration = Duration::from_secs(2);

/// The most pages one paged ask reads.
const PAGES: u32 = 5;

/// How a 402 for a route the plan lacks begins; any other 402 is about the
/// ask's own values.
const RESTRICTED: &str = "Restricted Endpoint";

/// What a 402 for a `limit` past the plan's says before the most it allows.
const LIMITED: &str = "'limit' must be between 0 and ";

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

/// What a request is spent on: every product the source reads.
static DRAWS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let read: BTreeSet<_> = (source::READS.iter().map(|(_, product, _)| product))
        .chain(source::UNCLASSED.iter().map(|(product, _)| product))
        .map(|product| product.wire())
        .collect();
    read.into_iter().collect()
});

/// Every live login's budget, by its label.
#[must_use]
pub fn rate_limits() -> Vec<(String, Vec<Spend>)> {
    let budgets = BUDGETS.lock().unwrap_or_else(PoisonError::into_inner);
    (budgets.values())
        .filter_map(|(label, held)| {
            let spend = (held.upgrade()?.spend()).as_scope("requests", &DRAWS);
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

    /// The `limit` `route` is asked at for `want` rows: the plan's most, once
    /// learned.
    pub(crate) fn limit(&self, route: &str, want: u32) -> u32 {
        let ceilings = (self.ceilings.lock()).unwrap_or_else(PoisonError::into_inner);
        ceilings.get(route).map_or(want, |most| want.min(*most))
    }

    /// Whether `found` fills the `limit` `route` is asked at for `want` rows, so
    /// that FMP may hold older ones.
    pub(crate) fn full(&self, route: &str, want: u32, found: &[Value]) -> bool {
        found.len() >= self.limit(route, want) as usize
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
        let limit = self.limit(route, want);
        let refused = match ask(limit).await {
            Err(FmpError::NoSource(words)) => words,
            answer => return answer,
        };
        // A most this ask was already within would only be refused again.
        let Some(most) = most(&refused).filter(|most| *most < limit) else {
            return Err(FmpError::NoSource(refused));
        };
        (self.ceilings.lock().unwrap_or_else(PoisonError::into_inner)).insert(route, most);
        ask(most).await
    }

    /// `route`'s rows page by page, newest first, each page [`Self::limited`] to
    /// `want`: through one that holds fewer or that `reaches` says is far enough,
    /// [`PAGES`] at most; and whether FMP may hold older. A later page the plan
    /// refuses ends them there.
    pub(crate) async fn paged(
        &self,
        route: &'static str,
        query: &[(&str, String)],
        want: u32,
        reaches: impl Fn(&[Value]) -> bool,
    ) -> Result<(Vec<Value>, bool), FmpError> {
        let mut found = Vec::new();
        for page in 0..PAGES {
            let query = [query, &[("page", page.to_string())]].concat();
            let rows = match self.limited(route, &query, want).await {
                Err(FmpError::NoSource(_) | FmpError::PlanRefused(_)) if page > 0 => break,
                answer => answer?,
            };
            let (full, far) = (self.full(route, want, &rows), reaches(&rows));
            found.extend(rows);
            if !full {
                return Ok((found, false));
            }
            if far {
                break;
            }
        }
        Ok((found, true))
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
}

/// One send's outcome short of an answer.
enum Attempt {
    /// Resent while retries remain.
    Again(String),
    Final(FmpError),
}

/// The indices FMP lists under a ticker [`INDICES`] lacks or gives another of.
const OWN_INDICES: [(&str, &str); 4] = [
    ("$VIX1D", "^VIX1D"),
    ("$VIX9D", "^VIX9D"),
    ("$VIX6M", "^VIX6M"),
    ("$DXY", "DX-Y.NYB"),
];

/// The ticker FMP lists the index `key` under; FMP answers empty for one it does
/// not list.
fn index(key: &str) -> Option<&'static str> {
    let own = OWN_INDICES.iter().find(|(taji, _)| *taji == key);
    own.map(|(_, fmp)| *fmp).or_else(|| {
        (INDICES.lines().skip(1)).find_map(|line| {
            let mut columns = line.split(',');
            let fmp = (columns.next()? == key).then(|| columns.next())??;
            (!fmp.is_empty()).then_some(fmp)
        })
    })
}

/// `item` as FMP spells it: an equity bare, its class after a dash (`BRK.B`
/// is `BRK-B`), a coin's or a currency pair run together (`BTC/USD` is
/// `BTCUSD`), an index by its ticker (`$SPX` is `^GSPC`). `None` for any other
/// class and an index with no ticker.
#[must_use]
pub fn spell(item: &Subject) -> Option<String> {
    match item {
        Subject::Instrument(Instrument::Equity { symbol }) => Some(symbol.replace('.', "-")),
        Subject::Instrument(Instrument::Crypto { pair } | Instrument::Forex { pair }) => {
            Some(pair.replace('/', ""))
        }
        Subject::Instrument(Instrument::Index { .. }) => index(&item.key()).map(str::to_string),
        _ => None,
    }
}

/// FMP's stock `symbol` in Taji's spelling, [`spell`] read back; `None` for
/// another market's, which has a `.` suffix (`ZZZ.L`).
fn stock(symbol: &Value) -> Option<String> {
    (symbol.as_str())
        .filter(|symbol| !symbol.is_empty() && !symbol.contains('.'))
        .map(|symbol| symbol.replace('-', "."))
}

/// FMP's `text` [`scrub`]bed whole, then cut short, so no part of a key stays.
fn cut(text: &str) -> String {
    scrub(text).trim().chars().take(200).collect()
}

/// FMP's own sentence out of a refusal (`Error Message`), else the body, else
/// the status, each [`cut`].
fn words(json: Option<&Value>, body: &str, status: u16) -> String {
    let said = json.and_then(|v| v["Error Message"].as_str());
    let cut = cut(said.unwrap_or(body));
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
