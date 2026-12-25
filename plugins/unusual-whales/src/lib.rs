//! Unusual Whales over plain HTTP, the kernel's only code that calls
//! `api.unusualwhales.com`: the day's option tape (`/api/option-trades`), an
//! underlying's contracts with their quote, greeks and open interest
//! (`/api/stock/<T>/option-contracts`) and its daily implied volatility
//! (`/api/stock/<T>/iv-rank`) and its daily option volume and open interest
//! (`/api/stock/<T>/options-volume`). UW caps requests in flight per account
//! (3 on Basic and Advanced), not per minute: the source's gate holds that
//! many, and every request is counted on one budget per token, unbounded
//! until a response names a capped plan's limit and day's count, which a 429
//! holds, never resent. Nothing is stored: UW's terms bar keeping any
//! data once a subscription ends, which Taji cannot see. The token is the
//! user's own: the client holds its `Login` and puts a marker in the bearer
//! header, which `Login::send` swaps for the token toward a granted host, so
//! no log, error or `Debug` here can show it. They are served as the hub's
//! `unusual-whales` provider by [`source::UnusualWhales`].

#![forbid(unsafe_code)]

pub mod live;
mod offer;
pub mod source;

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::egress::{Login, LoginId, SendError};
use taji_plugin::vendor::brokerage::queue::{self, Budget, Charge, Kind, Spend};
use taji_plugin::vendor::types::px;
use tokio::time::Instant;

/// The plugin a binary composes:
/// `taji::Kernel::new().add(taji_unusual_whales::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(source::UnusualWhales::default);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

pub const ID: &str = "unusual-whales";

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

pub const BASE_URL: &str = "https://api.unusualwhales.com";

/// The field the token is admitted under.
const KEY: &str = "key";

/// One GET's bound.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// The most rows a page of `option-trades` and `option-contracts` holds.
pub const PAGE: usize = 500;

/// The most `option-trades` pages read of one root: 20,000 prints.
pub const FLOW_PAGES: usize = 40;

/// Requests UW holds in flight per account on Basic and Advanced
/// (`docs/conventions.md`).
pub const IN_FLIGHT: usize = 3;

/// What a 429 other than a spent daily cap holds the budget for: UW states no
/// `Retry-After` on a 429.
const HOLD_S: u64 = 1;

/// A capped plan's token's request cap, and what it has used today.
const LIMIT_HEADER: &str = "x-uw-token-req-limit";
const COUNT_HEADER: &str = "x-uw-daily-req-count";

/// The window a capped token is paced over: UW resets daily counts at 20:00
/// New York.
const DAY: Duration = Duration::from_secs(86_400);

/// Resends of a 5xx, a timeout or a failed connect.
const RETRIES: u32 = 5;

const RETRY_WAIT: Duration = Duration::from_secs(2);

/// The 403 codes that are the plan's refusal (`docs/errors.md`).
const PLAN_CODES: [&str; 5] = [
    "api_feature_access_required",
    "advanced_tier_required",
    "historic_data_access_missing",
    "missing_access",
    "route_not_permitted",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UwError {
    /// HTTP 401, or a 4xx no other arm names, in UW's words.
    Refused(String),
    /// HTTP 403 for what the plan lacks, in UW's words.
    PlanRefused(String),
    /// A read UW holds nothing of: a 422 (an index's quote or bars, an
    /// unknown ticker) or a 400 `historical_data_not_supported` (a tape cursor
    /// before the latest trading day).
    NoSource(String),
    /// HTTP 429, or refused unsent while the token's budget is held; never
    /// resent.
    RateLimited {
        retry_after_s: u64,
    },
    /// No answer, a timeout, or a 5xx, after its retries.
    Unreachable(String),
    Decode(String),
}

impl std::fmt::Display for UwError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) => write!(f, "Unusual Whales refused: {why}"),
            Self::PlanRefused(why) => write!(f, "Unusual Whales plan refused: {why}"),
            Self::NoSource(why) => write!(f, "Unusual Whales holds none: {why}"),
            Self::RateLimited { retry_after_s } => {
                write!(
                    f,
                    "Unusual Whales rate limit, retry after {retry_after_s} s"
                )
            }
            Self::Unreachable(why) => write!(f, "Unusual Whales unreachable: {why}"),
            Self::Decode(why) => write!(f, "Unusual Whales answer unreadable: {why}"),
        }
    }
}

impl std::error::Error for UwError {}

type Budgets = HashMap<LoginId, (String, Weak<Budget>)>;

/// Every live client on one login shares its budget: UW counts per account,
/// and one token is one login. Each beside its login's label, the token's last
/// four; named only `unusual-whales`, so no refusal shows it.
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
            let spend = (held.upgrade()?.spend())
                .as_scope("requests", &["option_flow", "chains", "statistics"]);
            Some((label.clone(), vec![spend]))
        })
        .collect()
}

/// One root's tape read back from a cursor: its prints newest first, deduped
/// by `id`, and whether [`FLOW_PAGES`] cut it short.
#[derive(Debug, Default, PartialEq)]
pub struct Tape {
    pub rows: Vec<Value>,
    pub clamped: bool,
}

#[derive(Clone)]
pub struct Client {
    login: Login,
    base: String,
    http: reqwest::Client,
    budget: Arc<Budget>,
    retry_wait: Duration,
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
        }
    }

    /// `root`'s prints from `older_than` (Unix ms) back to `from_ms`, newest
    /// first: each page's oldest `executed_at` the next cursor, until a print
    /// older than `from_ms`, a short page, a page with nothing new or
    /// [`FLOW_PAGES`].
    ///
    /// # Errors
    /// [`UwError`].
    pub async fn tape(&self, root: &str, from_ms: i64, older_than: i64) -> Result<Tape, UwError> {
        let mut out = Tape::default();
        let mut seen = BTreeSet::new();
        let mut cursor = older_than;
        for _ in 0..FLOW_PAGES {
            let page = self
                .data(
                    "/api/option-trades",
                    &[
                        ("ticker_symbol", root.to_string()),
                        ("limit", PAGE.to_string()),
                        ("older_than", cursor.to_string()),
                    ],
                )
                .await?;
            let full = page.len() >= PAGE;
            let mut fresh = false;
            let mut past = false;
            for row in page {
                let Some(at) = executed_ms(&row) else {
                    continue;
                };
                if at < from_ms {
                    past = true;
                    continue;
                }
                cursor = cursor.min(at);
                if seen.insert(row["id"].as_str().unwrap_or_default().to_string()) {
                    fresh = true;
                    out.rows.push(row);
                }
            }
            if past || !full || !fresh {
                return Ok(out);
            }
        }
        out.clamped = true;
        Ok(out)
    }

    /// `ticker`'s contracts, every page: on `date` (a past day's end of day)
    /// and of `expiry` where named.
    ///
    /// # Errors
    /// [`UwError`].
    pub async fn contracts(
        &self,
        ticker: &str,
        date: Option<&str>,
        expiry: Option<&str>,
    ) -> Result<Vec<Value>, UwError> {
        let mut out = Vec::new();
        for page in 0.. {
            let mut query = vec![("limit", PAGE.to_string()), ("page", page.to_string())];
            query.extend(date.map(|d| ("date", d.to_string())));
            query.extend(expiry.map(|e| ("expiry", e.to_string())));
            let rows = self
                .data(&format!("/api/stock/{ticker}/option-contracts"), &query)
                .await?;
            let full = rows.len() >= PAGE;
            out.extend(rows);
            if !full {
                break;
            }
        }
        Ok(out)
    }

    /// `ticker`'s daily IV over the year to `date` (the latest day where
    /// `None`), oldest first.
    ///
    /// # Errors
    /// [`UwError`].
    pub async fn iv_rank(&self, ticker: &str, date: Option<&str>) -> Result<Vec<Value>, UwError> {
        let mut query = vec![("timespan", "1y".to_string())];
        query.extend(date.map(|d| ("date", d.to_string())));
        self.data(&format!("/api/stock/{ticker}/iv-rank"), &query)
            .await
    }

    /// `ticker`'s daily call and put volume and open interest, up to
    /// [`PAGE`] days in an order UW does not state.
    ///
    /// # Errors
    /// [`UwError`].
    pub async fn options_volume(&self, ticker: &str) -> Result<Vec<Value>, UwError> {
        self.data(
            &format!("/api/stock/{ticker}/options-volume"),
            &[("limit", PAGE.to_string())],
        )
        .await
    }

    /// `ticker`'s spot: the latest session state's `close`, else on a past
    /// `date` that day's regular-session daily close. `None` where UW holds
    /// none: a 422 or a null close (an index without Cboe approval).
    ///
    /// # Errors
    /// [`UwError`] but its `NoSource`.
    pub async fn spot(&self, ticker: &str, date: Option<&str>) -> Result<Option<Decimal>, UwError> {
        let close = match date {
            None => self
                .get(&format!("/api/stock/{ticker}/stock-state"), &[])
                .await
                .map(|mut body| body["data"]["close"].take()),
            Some(day) => self
                .data(
                    &format!("/api/stock/{ticker}/ohlc/1d"),
                    &[("end_date", day.to_string()), ("limit", "5".to_string())],
                )
                .await
                .map(|rows| {
                    (rows.into_iter())
                        .find(|r| r["date"] == day && r["market_time"] == "r")
                        .map_or(Value::Null, |mut r| r["close"].take())
                }),
        };
        match close {
            Ok(close) => Ok(px::from_json(&close)),
            Err(UwError::NoSource(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Whether the token is accepted: one contract of SPY's, a read every
    /// plan serves.
    ///
    /// # Errors
    /// [`UwError`]; a token UW does not know is `Refused`.
    pub async fn check(&self) -> Result<(), UwError> {
        self.get(
            "/api/stock/SPY/option-contracts",
            &[("limit", "1".to_string())],
        )
        .await
        .map(|_| ())
    }

    /// `path`'s `data` rows; an absent or null `data` is none.
    async fn data(&self, path: &str, query: &[(&str, String)]) -> Result<Vec<Value>, UwError> {
        match self
            .get(path, query)
            .await?
            .get_mut("data")
            .map(Value::take)
        {
            Some(Value::Array(rows)) => Ok(rows),
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(other) => Err(UwError::Decode(format!("{path}: data is {other}"))),
        }
    }

    /// One GET, each attempt admitted on the token's budget: a 5xx, a timeout
    /// or a failed connect resent up to [`RETRIES`] times, a 503 naming
    /// `Retry-After` and a 429 never.
    async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value, UwError> {
        let mut retries = 0;
        loop {
            match self.once(path, query).await {
                Err(Attempt::Again(why)) if retries < RETRIES => {
                    retries += 1;
                    log::debug!("unusual-whales GET {path}: {why}, retry {retries}/{RETRIES}");
                    tokio::time::sleep(self.retry_wait).await;
                }
                Err(Attempt::Again(why)) => return Err(UwError::Unreachable(why)),
                Err(Attempt::Final(e)) => return Err(e),
                Ok(body) => return Ok(body),
            }
        }
    }

    /// A capped plan's token names its cap and its day's count: the budget
    /// takes both, paced as daily to the next reset. Uncapped tokens send
    /// neither, and the budget stays unbounded.
    fn fold(&self, headers: &reqwest::header::HeaderMap) {
        let num = |k: &str| {
            (headers.get(k))
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        let (Some(limit), Some(used)) = (num(LIMIT_HEADER), num(COUNT_HEADER)) else {
            return;
        };
        let cap = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
        self.budget.set_quota(cap(limit), DAY);
        self.budget.observe(
            cap(limit.saturating_sub(used)),
            Duration::from_secs(until_reset(taji_plugin::clock::now())),
        );
    }

    async fn once(&self, path: &str, query: &[(&str, String)]) -> Result<Value, Attempt> {
        queue::admit(Kind::Read, vec![Charge::one(&self.budget)]).map_err(|held| {
            Attempt::Final(UwError::RateLimited {
                retry_after_s: held.retry_after_ms().div_ceil(1000),
            })
        })?;
        log::debug!("unusual-whales GET {path}");
        let request = self
            .http
            .get(format!("{}{path}", self.base))
            .query(query)
            .bearer_auth(self.login.secret(KEY));
        let response = match self.login.send(request).await {
            Ok(response) => response,
            Err(SendError::Wire(e)) if e.is_timeout() || e.is_connect() => {
                return Err(Attempt::Again(e.without_url().to_string()));
            }
            Err(e) => return Err(Attempt::Final(UwError::Unreachable(scrub(&e.to_string())))),
        };
        let status = response.status().as_u16();
        self.fold(response.headers());
        let retry_after = response
            .headers()
            .contains_key(reqwest::header::RETRY_AFTER);
        let body = response
            .text()
            .await
            .map_err(|e| Attempt::Again(e.without_url().to_string()))?;
        let json = serde_json::from_str::<Value>(&body).ok();
        let code = json.as_ref().and_then(|v| {
            (v["code"].as_str())
                .or_else(|| v["error"]["code"].as_str())
                .map(str::to_string)
        });
        let words = || words(json.as_ref(), &body, status);
        let refused = match status {
            200..=299 => {
                return json.ok_or_else(|| {
                    Attempt::Final(UwError::Decode(format!("{path}: no JSON body")))
                });
            }
            429 => {
                let hold = match code.as_deref() {
                    Some("daily_request_limit_hit") => until_reset(taji_plugin::clock::now()),
                    _ => HOLD_S,
                };
                self.budget.hold(Instant::now() + Duration::from_secs(hold));
                UwError::RateLimited {
                    retry_after_s: hold,
                }
            }
            503 if retry_after => UwError::Unreachable(format!("HTTP {status}")),
            500..=599 => return Err(Attempt::Again(format!("HTTP {status}"))),
            401 => UwError::Refused(words()),
            403 if code
                .as_deref()
                .is_some_and(|c| PLAN_CODES.contains(&c) || c.ends_with("_scope_required")) =>
            {
                UwError::PlanRefused(words())
            }
            400 if code.as_deref() == Some("historical_data_not_supported") => {
                UwError::NoSource(words())
            }
            422 => UwError::NoSource(words()),
            _ => UwError::Refused(words()),
        };
        Err(Attempt::Final(refused))
    }
}

/// One send's outcome short of a body.
enum Attempt {
    /// Resent while retries remain.
    Again(String),
    Final(UwError),
}

/// UW's own sentence out of an error body (`message`, a 400's
/// `error.message`, a 422's `msg`), else the body, [`scrub`]bed whole and then
/// cut short, else the status.
fn words(json: Option<&Value>, body: &str, status: u16) -> String {
    json.and_then(|v| {
        (v["message"].as_str())
            .or_else(|| v["error"]["message"].as_str())
            .or_else(|| v["msg"].as_str())
            .map(scrub)
    })
    .or_else(|| {
        let cut: String = scrub(body.trim()).chars().take(200).collect();
        (!cut.is_empty()).then_some(cut)
    })
    .unwrap_or_else(|| format!("HTTP {status}"))
}

/// Seconds from `now` to the next 20:00 America/New_York, when UW resets
/// daily request counts (`docs/conventions.md`).
fn until_reset(now: jiff::Timestamp) -> u64 {
    let Ok(ny) = now.in_tz("America/New_York") else {
        return 86_400;
    };
    let reset = |date: jiff::civil::Date| {
        date.at(20, 0, 0, 0)
            .in_tz("America/New_York")
            .ok()
            .map(|z| z.timestamp())
    };
    let today = reset(ny.date()).filter(|at| *at > now);
    let next = today.or_else(|| reset(ny.date().tomorrow().ok()?));
    next.map_or(86_400, |at| {
        u64::try_from(at.as_second() - now.as_second()).unwrap_or(0)
    })
}

/// A print's `executed_at` in Unix ms.
fn executed_ms(row: &Value) -> Option<i64> {
    let ns = timestamp_ns(&row["executed_at"])?;
    Some(ns.div_euclid(1_000_000))
}

/// A UW timestamp, `YYYY-MM-DD HH:MM:SS UTC` or ISO 8601, in ns.
#[must_use]
pub fn timestamp_ns(v: &Value) -> Option<i64> {
    let text = v.as_str()?.trim();
    let iso = match text.strip_suffix(" UTC") {
        Some(bare) => format!("{}Z", bare.replacen(' ', "T", 1)),
        None => text.to_string(),
    };
    let ts: jiff::Timestamp = iso.parse().ok()?;
    i64::try_from(ts.as_nanosecond()).ok()
}

/// `text` with each UUID-shaped run (8-4-4-4-12 hex), a UW token's form, as
/// `<key>`: the client holds no value to match an echo of its token against.
fn scrub(text: &str) -> String {
    let in_run = |c: char| c.is_ascii_hexdigit() || c == '-';
    let uuid = |run: &str| {
        let parts: Vec<&str> = run.split('-').collect();
        parts.len() == 5 && parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12])
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(in_run) {
        out.push_str(&rest[..at]);
        let run = &rest[at..];
        let len = run.find(|c: char| !in_run(c)).unwrap_or(run.len());
        out.push_str(if uuid(&run[..len]) {
            "<key>"
        } else {
            &run[..len]
        });
        rest = &run[len..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use taji_plugin::vendor::brokerage::egress::{Egress, Grant};
    use zeroize::Zeroizing;

    use super::*;

    const KEY: &str = "00000000-1111-2222-3333-444444444444";

    fn admitted(egress: &Egress, key: &str) -> Login {
        egress.admit(Grant {
            plugin: "unusual-whales",
            record: "unusual-whales",
            identity: &["key"],
            fields: vec![("key", Zeroizing::new(key.to_owned()))],
            hosts: &["127.0.0.1"],
            reveal: &[],
        })
    }

    fn login(key: &str) -> Login {
        admitted(&Egress::new(), key)
    }

    /// On a budget of its own, resending at once: every test sends [`KEY`].
    pub(crate) fn client(server: &MockServer) -> Client {
        Client {
            budget: Budget::unlimited(ID),
            retry_wait: Duration::ZERO,
            ..Client::new(login(KEY), &server.uri())
        }
    }

    async fn sent(server: &MockServer) -> usize {
        server.received_requests().await.unwrap().len()
    }

    #[test]
    fn every_scope_answers_with_its_draws() {
        let _held = budget(&login("every-scope-token-WXYZ"));
        let all = rate_limits();
        let (_, scopes) = all
            .iter()
            .find(|(login, _)| login == "WXYZ")
            .expect("the token");
        assert_eq!(
            (scopes[0].name.as_str(), scopes[0].quota),
            ("requests", None)
        );
        assert_eq!(scopes[0].basis.word(), "unbounded");
        assert_eq!(scopes[0].draws, ["option_flow", "chains", "statistics"]);
    }

    #[tokio::test]
    async fn the_token_rides_the_bearer_header_alone() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/stock/SPY/option-contracts"))
            .and(query_param("limit", "1"))
            .and(header("authorization", format!("Bearer {KEY}").as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
            .expect(1)
            .mount(&server)
            .await;
        client(&server).check().await.unwrap();
        let got = &server.received_requests().await.unwrap()[0];
        assert!(!got.url.as_str().contains(KEY));
        assert!(got.headers.get("uw-client-api-id").is_none());
    }

    fn print(id: &str, at: &str) -> Value {
        json!({"id": id, "option_chain_id": "SPY261218C00100000", "executed_at": at,
               "price": "1.00", "size": 1, "canceled": false})
    }

    /// `n` prints a second apart back from `start` (Unix s), ids `{tag}{i}`.
    fn page(tag: &str, start: i64, n: usize) -> Vec<Value> {
        (0..n)
            .map(|i| {
                let at = jiff::Timestamp::from_second(start - i as i64).unwrap();
                print(&format!("{tag}{i}"), &at.to_string())
            })
            .collect()
    }

    const T0: i64 = 1_797_000_000;

    #[tokio::test]
    async fn the_tape_follows_its_oldest_print_to_a_short_page_a_print_before_from_or_its_cap() {
        let first = page("a", T0, PAGE);
        let oldest = (T0 - PAGE as i64 + 1) * 1000;
        // The cursor's own print again, then three more.
        let mut second = vec![first[PAGE - 1].clone()];
        second.extend(page("b", T0 - PAGE as i64, 3));
        let past_the_cap = (0..=FLOW_PAGES as i64)
            .map(|n| {
                let start = T0 - n * PAGE as i64;
                let cursor = if n == 0 {
                    T0 * 1000
                } else {
                    (start + 1) * 1000
                };
                (cursor, page(&format!("p{n}-"), start, PAGE))
            })
            .collect::<Vec<_>>();
        for (case, pages, from_ms, rows, clamped, asked) in [
            (
                "a short page, the repeat deduped by id",
                vec![(T0 * 1000 + 5, first), (oldest, second)],
                0,
                PAGE + 3,
                false,
                2,
            ),
            (
                "a print older than from",
                vec![(T0 * 1000, page("a", T0, PAGE))],
                (T0 - 9) * 1000,
                10,
                false,
                1,
            ),
            (
                "the page cap",
                past_the_cap,
                0,
                FLOW_PAGES * PAGE,
                true,
                FLOW_PAGES,
            ),
        ] {
            let server = MockServer::start().await;
            let older_than = pages[0].0;
            for (cursor, prints) in pages {
                Mock::given(path("/api/option-trades"))
                    .and(query_param("ticker_symbol", "SPY"))
                    .and(query_param("limit", "500"))
                    .and(query_param("older_than", cursor.to_string()))
                    .respond_with(
                        ResponseTemplate::new(200).set_body_json(json!({ "data": prints })),
                    )
                    .mount(&server)
                    .await;
            }
            let tape = (client(&server).tape("SPY", from_ms, older_than).await)
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            assert_eq!(tape.rows.len(), rows, "{case}");
            assert_eq!(tape.clamped, clamped, "{case}");
            assert_eq!(sent(&server).await, asked, "{case}");
        }
    }

    #[tokio::test]
    async fn contracts_page_from_zero_while_a_page_is_full() {
        let server = MockServer::start().await;
        let row = json!({"option_symbol": "SPY261218C00100000"});
        for (n, rows) in [(0, PAGE), (1, PAGE), (2, 7)] {
            Mock::given(path("/api/stock/SPY/option-contracts"))
                .and(query_param("limit", "500"))
                .and(query_param("page", n.to_string()))
                .and(query_param("date", "2026-12-04"))
                .and(query_param("expiry", "2026-12-18"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"data": vec![row.clone(); rows]})),
                )
                .expect(1)
                .mount(&server)
                .await;
        }
        let got = client(&server)
            .contracts("SPY", Some("2026-12-04"), Some("2026-12-18"))
            .await
            .unwrap();
        assert_eq!(got.len(), 2 * PAGE + 7);
    }

    async fn answering(status: u16, body: Value) -> (MockServer, Client) {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
        let c = client(&server);
        (server, c)
    }

    #[tokio::test]
    async fn refusals_map_by_status_and_code_and_the_token_never_shows() {
        let echo = format!("token {KEY} is not valid");
        let (_s, c) = answering(
            401,
            json!({"code": "authentication_required", "reason": "malformed_token", "message": echo}),
        )
        .await;
        let e = c.check().await.unwrap_err();
        assert!(
            matches!(&e, UwError::Refused(m) if m.contains("<key>")),
            "{e:?}"
        );
        assert!(!format!("{e} {e:?} {c:?}").contains(KEY));

        for code in [
            "api_feature_access_required",
            "advanced_tier_required",
            "historic_data_access_missing",
            "missing_access",
            "route_not_permitted",
            "periscope_scope_required",
        ] {
            let (_s, c) =
                answering(403, json!({"code": code, "message": "not on your plan"})).await;
            assert_eq!(
                c.check().await,
                Err(UwError::PlanRefused("not on your plan".into())),
                "{code}"
            );
        }
        let (_s, c) = answering(403, json!({"code": "other", "message": "no"})).await;
        assert_eq!(c.check().await, Err(UwError::Refused("no".into())));

        let (_s, c) = answering(
            400,
            json!({"error": {"code": "historical_data_not_supported", "message": "latest day only"}}),
        )
        .await;
        assert_eq!(
            c.check().await,
            Err(UwError::NoSource("latest day only".into()))
        );

        let (_s, c) = answering(422, json!({"msg": "index not supported", "path": "/x"})).await;
        assert_eq!(
            c.check().await,
            Err(UwError::NoSource("index not supported".into()))
        );
    }

    #[tokio::test]
    async fn a_429_holds_a_second_or_a_spent_daily_cap_to_the_reset_and_the_next_is_unsent() {
        // Held, so a second's hold never ends before the next call.
        tokio::time::pause();
        let (_hold, clock) = std::sync::mpsc::channel::<()>();
        tokio::task::spawn_blocking(move || clock.recv_timeout(Duration::from_secs(60)));
        for (case, daily, body) in [
            (
                "a concurrency limit",
                false,
                json!({"code": "concurrent_limit_exceeded", "current_limit": 3}),
            ),
            (
                "a spent daily cap",
                true,
                json!({"code": "daily_request_limit_hit"}),
            ),
            ("any other", false, json!({"code": "something_else"})),
        ] {
            let (server, c) = answering(429, body).await;
            let want = || {
                if daily {
                    until_reset(taji_plugin::clock::now())
                } else {
                    1
                }
            };
            // The reset nears as the call runs, so the answer's is between these two.
            let before = want();
            let Err(UwError::RateLimited { retry_after_s }) = c.check().await else {
                panic!("{case}: not a rate limit");
            };
            let wanted = want()..=before;
            assert!(
                wanted.contains(&retry_after_s),
                "{case}: {retry_after_s} vs {wanted:?}"
            );
            let held =
                (c.budget.spend().held_until).unwrap_or_else(|| panic!("{case}: the 429 holds it"));
            assert!(
                wanted.contains(&(held - Instant::now()).as_secs()),
                "{case}"
            );
            let Err(UwError::RateLimited { retry_after_s }) = c.check().await else {
                panic!("{case}: the next is not refused");
            };
            assert!(
                wanted.contains(&retry_after_s),
                "{case}, the next: {retry_after_s} vs {wanted:?}"
            );
            assert_eq!(
                sent(&server).await,
                1,
                "{case}: never resent, the next unsent"
            );
        }
    }

    /// Every GET answered with no rows and `headers`.
    async fn headed(headers: &[(&str, &str)]) -> (MockServer, Client) {
        let server = MockServer::start().await;
        let answer = headers.iter().fold(
            ResponseTemplate::new(200).set_body_json(json!({"data": []})),
            |answer, (name, value)| answer.insert_header(*name, *value),
        );
        Mock::given(method("GET"))
            .respond_with(answer)
            .mount(&server)
            .await;
        let c = client(&server);
        (server, c)
    }

    /// A capped token's two headers are its quota: a day's count at the limit
    /// refuses the next request unsent until the reset, one short of it does
    /// not. One header alone, or neither, leaves the token unbounded.
    #[tokio::test]
    async fn a_tokens_two_headers_set_its_quota_and_a_spent_one_holds_it_to_the_reset() {
        let headers = [
            ("x-uw-token-req-limit", "1000"),
            ("x-uw-daily-req-count", "999"),
        ];
        let spent = [
            ("x-uw-token-req-limit", "1000"),
            ("x-uw-daily-req-count", "1000"),
        ];
        for (case, headers, quota, basis, held) in [
            ("one left", &headers[..], Some((1000, DAY)), "venue", false),
            ("spent", &spent[..], Some((1000, DAY)), "venue", true),
            ("neither", &headers[..0], None, "unbounded", false),
            ("the limit alone", &headers[..1], None, "unbounded", false),
            ("the count alone", &headers[1..], None, "unbounded", false),
        ] {
            let (server, c) = headed(headers).await;
            c.check().await.unwrap();
            let spend = c.budget.spend();
            assert_eq!(spend.quota.map(|q| (q, spend.window)), quota, "{case}");
            assert_eq!(spend.basis.word(), basis, "{case}");
            assert!(spend.held_until.is_none(), "{case}");
            assert_eq!(
                spend.used, 1,
                "{case}: Spend counts this process's requests"
            );
            assert_eq!(spend.debt, 0, "{case}");

            let next = c.check().await;
            if !held {
                assert_eq!(next, Ok(()), "{case}");
                assert_eq!(sent(&server).await, 2, "{case}");
                continue;
            }
            assert_eq!(sent(&server).await, 1, "{case}: refused unsent");
            let Err(UwError::RateLimited { retry_after_s }) = next else {
                panic!("{case}: not refused");
            };
            let want = until_reset(taji_plugin::clock::now());
            assert!(
                retry_after_s.abs_diff(want) <= 2,
                "{case}: {retry_after_s} vs {want}"
            );
        }
    }

    #[test]
    fn the_daily_reset_is_the_next_eight_pm_in_new_york() {
        let at = |s: &str| s.parse::<jiff::Timestamp>().unwrap();
        // 19:00 EST on 2026-12-11 is 00:00Z on the 12th.
        assert_eq!(until_reset(at("2026-12-12T00:00:00Z")), 3600);
        // 20:00 EST itself: the next day's.
        assert_eq!(until_reset(at("2026-12-12T01:00:00Z")), 86_400);
        // 20:00 EDT.
        assert_eq!(until_reset(at("2026-07-01T23:00:00Z")), 3600);
    }

    #[tokio::test]
    async fn a_5xx_is_resent_up_to_five_times_and_a_503_with_retry_after_never() {
        let unreachable = |why: &str| Err(UwError::Unreachable(why.to_string()));
        for (case, refusal, times, asked, want) in [
            (
                "always a 502",
                ResponseTemplate::new(502).set_body_json(json!({})),
                u64::MAX,
                1 + RETRIES as usize,
                unreachable("HTTP 502"),
            ),
            (
                "two 500s, then an answer",
                ResponseTemplate::new(500),
                2,
                3,
                Ok(()),
            ),
            (
                "a 503 with retry-after",
                ResponseTemplate::new(503).insert_header("retry-after", "5"),
                u64::MAX,
                1,
                unreachable("HTTP 503"),
            ),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(refusal)
                .up_to_n_times(times)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
                .mount(&server)
                .await;
            assert_eq!(client(&server).check().await, want, "{case}");
            assert_eq!(sent(&server).await, asked, "{case}");
        }
    }

    #[tokio::test]
    async fn a_failed_connect_is_retried_and_carries_no_token() {
        let c = Client {
            retry_wait: Duration::ZERO,
            ..Client::new(login(KEY), "http://127.0.0.1:1")
        };
        let e = c.check().await.unwrap_err();
        assert!(
            matches!(&e, UwError::Unreachable(m) if !m.contains(KEY)),
            "{e}"
        );
    }

    #[test]
    fn scrub_hides_uuid_runs_alone_and_a_key_across_the_cut() {
        assert_eq!(scrub(&format!("a {KEY} b")), "a <key> b");
        assert_eq!(
            scrub("SPY261218C00100000 2026-12-18"),
            "SPY261218C00100000 2026-12-18"
        );
        assert_eq!(scrub("deadbeef-0000"), "deadbeef-0000");

        // Cut short before the scrub, the key's first characters would stay.
        let said = words(None, &format!("{}{KEY}", "- ".repeat(90)), 500);
        assert!(!said.contains(&KEY[..8]), "{said}");
    }

    #[test]
    fn both_timestamp_forms_parse() {
        let want = Some(1_767_387_600_000_000_000);
        assert_eq!(timestamp_ns(&json!("2026-01-02 21:00:00 UTC")), want);
        assert_eq!(timestamp_ns(&json!("2026-01-02T21:00:00Z")), want);
        assert_eq!(timestamp_ns(&json!("2026-01-02T21:00:00.000000Z")), want);
        assert_eq!(timestamp_ns(&Value::Null), None);
    }

    #[test]
    fn clients_on_one_token_share_its_budget_and_its_name_holds_no_token() {
        let egress = Egress::new();
        let a = Client::new(admitted(&egress, KEY), BASE_URL);
        let b = Client::new(admitted(&egress, KEY), BASE_URL);
        assert!(Arc::ptr_eq(&a.budget, &b.budget));
        let other = Client::new(
            admitted(&egress, "99999999-1111-2222-3333-444444444444"),
            BASE_URL,
        );
        assert!(!Arc::ptr_eq(&a.budget, &other.budget));
        assert_eq!(a.budget.name(), "unusual-whales");
    }
}
