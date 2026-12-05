//! FRED over plain HTTP, the kernel's only code that calls `api.stlouisfed.org`: a
//! span's release dates and a series' observations at chosen ALFRED vintages.
//! Every request is admitted against one budget per key, FRED's 120 requests a
//! minute, never waiting: a short budget refuses unsent and a 429 holds it for
//! FRED's window. Values are never stored (FRED
//! terms items (p) and (l)): a caller holds them only as long as it shows
//! them. The key is the user's own: the client holds its `Login` and puts a
//! marker in the query, which `Login::send` swaps for the key toward a
//! granted host, so no log, error or `Debug` here can show it
//! (`plugins/fred/README.md`). They are served as the hub's `fred` provider by
//! [`source::Fred`], the source this plugin registers.

#![forbid(unsafe_code)]

mod offer;
pub mod source;

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::Duration;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::egress::{Login, LoginId};
use taji_plugin::vendor::brokerage::queue::{self, Budget, Charge, Kind, Spend};
use taji_plugin::vendor::releases::{ReleaseDate, Vintages};
use tokio::time::Instant;

/// The plugin a binary composes: `taji::Kernel::new().add(taji_fred::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(source::Fred::default);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

pub const ID: &str = "fred";

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

pub const BASE_URL: &str = "https://api.stlouisfed.org/fred";

/// The field the key is admitted under.
const KEY: &str = "key";

/// One GET's bound.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Under the 420–600 s the API host closes an idle connection after
/// (`plugins/fred/README.md`).
pub const WARM_EVERY: Duration = Duration::from_secs(300);

/// `releases/dates`' page size: the documented maximum.
const LIMIT: u64 = 1000;

/// The most vintages one `series/observations` call takes. The docs cap JSON
/// at 2,000 (`docs/api/fred/series_observations.html`, `vintage_dates`), but
/// the edge refuses a URL past about 8 KB: measured 2026-12-02, 600 vintages
/// answered 200 and 700 a 400 (`plugins/fred/README.md`).
const VINTAGES: usize = 500;

/// FRED's documented limit (`docs/api/fred/errors.html`).
const PER_MINUTE: u32 = 120;

/// What a 429 holds the key's budget for: FRED's window.
const RETRY_AFTER_S: u64 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FredError {
    /// HTTP 400 (any other 4xx too), with FRED's `error_message`.
    Refused(String),
    /// HTTP 429, or refused unsent while the key's budget is short or held;
    /// this crate never retries.
    RateLimited {
        retry_after_s: u64,
    },
    /// No answer, a timeout, or a 5xx.
    Unreachable(String),
    Decode(String),
}

impl std::fmt::Display for FredError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) => write!(f, "FRED refused: {why}"),
            Self::RateLimited { retry_after_s } => {
                write!(f, "FRED rate limit, retry after {retry_after_s} s")
            }
            Self::Unreachable(why) => write!(f, "FRED unreachable: {why}"),
            Self::Decode(why) => write!(f, "FRED answer unreadable: {why}"),
        }
    }
}

impl std::error::Error for FredError {}

type Budgets = HashMap<LoginId, (String, Weak<Budget>)>;

/// Every live client in the process on one login shares its budget: FRED
/// counts per key, and one key is one login. Each beside its login's label,
/// the key's last four; named only `fred`, so no refusal shows it.
static BUDGETS: LazyLock<Mutex<Budgets>> = LazyLock::new(Mutex::default);

fn budget(login: &Login) -> Arc<Budget> {
    let mut budgets = BUDGETS.lock().unwrap_or_else(PoisonError::into_inner);
    budgets.retain(|_, (_, held)| held.strong_count() > 0);
    if let Some(held) = (budgets.get(login.id())).and_then(|(_, held)| held.upgrade()) {
        return held;
    }
    let fresh = Budget::new("fred", PER_MINUTE, Duration::from_secs(60));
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
            let spend = held.upgrade()?.spend().as_scope("requests", &["economic"]);
            Some((label.clone(), vec![spend]))
        })
        .collect()
}

#[derive(Clone)]
pub struct Client {
    login: Login,
    base: String,
    http: reqwest::Client,
    budget: Arc<Budget>,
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
        }
    }

    /// Every release dated in `from..=to`, a release with no data included.
    ///
    /// # Errors
    /// [`FredError`].
    pub async fn release_dates(
        &self,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<ReleaseDate>, FredError> {
        let mut out = Vec::new();
        let mut offset = 0;
        loop {
            let page = self
                .get(
                    "releases/dates",
                    &[
                        ("realtime_start", from.to_string()),
                        ("realtime_end", to.to_string()),
                        ("include_release_dates_with_no_data", "true".into()),
                        ("order_by", "release_date".into()),
                        ("sort_order", "asc".into()),
                        ("limit", LIMIT.to_string()),
                        ("offset", offset.to_string()),
                    ],
                )
                .await?;
            let rows = page["release_dates"]
                .as_array()
                .map_or(&[][..], Vec::as_slice);
            for row in rows {
                out.push(release_date(row)?);
            }
            let count = page["count"]
                .as_u64()
                .ok_or_else(|| FredError::Decode("no count".into()))?;
            if offset + LIMIT >= count || rows.is_empty() {
                return Ok(out);
            }
            offset += LIMIT;
        }
    }

    /// `series` from `start`, each observation at each of `vintages`.
    ///
    /// # Errors
    /// [`FredError`].
    pub async fn vintages(
        &self,
        series: &str,
        vintages: &[NaiveDate],
        start: NaiveDate,
    ) -> Result<Vintages, FredError> {
        let mut out = Vintages::new();
        for chunk in vintages.chunks(VINTAGES) {
            let list: Vec<String> = chunk.iter().map(ToString::to_string).collect();
            let answer = self
                .get(
                    "series/observations",
                    &[
                        ("series_id", series.to_string()),
                        ("output_type", "2".into()),
                        ("vintage_dates", list.join(",")),
                        ("observation_start", start.to_string()),
                    ],
                )
                .await?;
            let rows = answer["observations"]
                .as_array()
                .ok_or_else(|| FredError::Decode("no observations".into()))?;
            for row in rows {
                observation(series, row, &mut out)?;
            }
        }
        Ok(out)
    }

    /// Whether the key is accepted.
    ///
    /// # Errors
    /// [`FredError`]; a key FRED does not know is `Refused`.
    pub async fn check(&self) -> Result<(), FredError> {
        self.get("series", &[("series_id", "GNPCA".into())])
            .await
            .map(|_| ())
    }

    /// Open or hold the connection to the API host: [`Self::check`]'s one
    /// series' metadata, on the key's budget. A failure is logged at debug.
    pub async fn warm(&self) {
        if let Err(e) = self.check().await {
            log::debug!("fred: warm: {e}");
        }
    }

    async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value, FredError> {
        queue::admit(Kind::Read, vec![Charge::one(&self.budget)]).map_err(|held| {
            FredError::RateLimited {
                retry_after_s: held.retry_after_ms().div_ceil(1000),
            }
        })?;
        log::debug!("fred GET {path}");
        let request = self
            .http
            .get(format!("{}/{path}", self.base))
            .query(&[
                ("api_key", self.login.secret(KEY).to_string()),
                ("file_type", "json".into()),
            ])
            .query(query);
        // `send`'s errors carry no URL; the response's URL holds the key, so
        // nothing reads it.
        let response =
            (self.login.send(request).await).map_err(|e| FredError::Unreachable(e.to_string()))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| FredError::Unreachable(e.without_url().to_string()))?;
        if status.as_u16() == 429 {
            self.budget
                .hold(Instant::now() + Duration::from_secs(RETRY_AFTER_S));
            return Err(FredError::RateLimited {
                retry_after_s: RETRY_AFTER_S,
            });
        }
        if status.is_server_error() {
            return Err(FredError::Unreachable(format!("HTTP {status}")));
        }
        if !status.is_success() {
            let message = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| v["error_message"].as_str().map(str::to_string))
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(FredError::Refused(scrub(&message)));
        }
        serde_json::from_str(&body).map_err(|e| FredError::Decode(e.to_string()))
    }
}

/// `text` with each run of exactly 32 lowercase letters and digits, a FRED
/// key's form, as `<key>`: the client holds no value to match an echo of
/// its key against.
fn scrub(text: &str) -> String {
    let in_key = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(in_key) {
        out.push_str(&rest[..at]);
        let run = &rest[at..];
        let len = run.find(|c: char| !in_key(c)).unwrap_or(run.len());
        out.push_str(if len == 32 { "<key>" } else { &run[..len] });
        rest = &run[len..];
    }
    out.push_str(rest);
    out
}

fn release_date(row: &Value) -> Result<ReleaseDate, FredError> {
    let bad = || FredError::Decode(format!("release date row {row}"));
    Ok(ReleaseDate {
        release_id: row["release_id"]
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
            .ok_or_else(bad)?,
        release_name: row["release_name"].as_str().ok_or_else(bad)?.to_string(),
        date: row["date"]
            .as_str()
            .and_then(|d| d.parse().ok())
            .ok_or_else(bad)?,
    })
}

/// One `output_type=2` row: `date` and a `<SERIES>_<YYYYMMDD>` column per
/// vintage that holds it.
fn observation(series: &str, row: &Value, out: &mut Vintages) -> Result<(), FredError> {
    let date: NaiveDate = row["date"]
        .as_str()
        .and_then(|d| d.parse().ok())
        .ok_or_else(|| FredError::Decode(format!("observation row {row}")))?;
    let prefix = format!("{series}_");
    for (column, cell) in row.as_object().into_iter().flatten() {
        let Some(vintage) = column
            .strip_prefix(&prefix)
            .and_then(|v| NaiveDate::parse_from_str(v, "%Y%m%d").ok())
        else {
            continue;
        };
        let text = cell
            .as_str()
            .ok_or_else(|| FredError::Decode(format!("{column} is not text")))?;
        let value = if text == "." {
            None
        } else {
            Some(
                text.parse::<Decimal>()
                    .map_err(|e| FredError::Decode(format!("{column}: {e}")))?,
            )
        };
        out.entry(date).or_default().insert(vintage, value);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use taji_plugin::vendor::brokerage::egress::{Egress, Grant};
    use zeroize::Zeroizing;

    use super::*;

    const KEY: &str = "abcdefghijklmnopqrstuvwxyzabcdef";

    /// `key` admitted into `egress` toward loopback: every test's login.
    fn admitted(egress: &Egress, key: &str) -> Login {
        egress.admit(Grant {
            plugin: "fred",
            record: "fred",
            identity: &["key"],
            fields: vec![("key", Zeroizing::new(key.to_owned()))],
            hosts: &["127.0.0.1"],
            reveal: &[],
        })
    }

    fn login(key: &str) -> Login {
        admitted(&Egress::new(), key)
    }

    /// On a budget of its own: every test sends [`KEY`].
    fn client(server: &MockServer) -> Client {
        Client {
            budget: Budget::new("fred", PER_MINUTE, Duration::from_secs(60)),
            ..Client::new(login(KEY), &server.uri())
        }
    }

    #[test]
    fn every_scope_answers_with_its_draws() {
        let _held = budget(&login("every-scope-key-QRST"));
        let all = rate_limits();
        let (_, scopes) = all
            .iter()
            .find(|(login, _)| login == "QRST")
            .expect("the key");
        assert_eq!(
            (scopes[0].name.as_str(), scopes[0].quota),
            ("requests", Some(PER_MINUTE))
        );
        assert_eq!(scopes[0].draws, ["economic"]);
    }

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[tokio::test]
    async fn warm_sends_only_one_series_metadata_get() {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(&server)
            .await;
        client(&server).warm().await;
        let sent: Vec<_> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| format!("{} {}", r.method, r.url.path()))
            .collect();
        assert_eq!(sent, ["GET /series"]);
    }

    fn rows(from: u32, n: u32) -> Vec<Value> {
        (from..from + n)
            .map(
                |i| json!({"release_id": i, "release_name": format!("r{i}"), "date": "2026-10-29"}),
            )
            .collect()
    }

    #[tokio::test]
    async fn release_dates_page_by_offset_while_count_remains() {
        let server = MockServer::start().await;
        for (offset, n) in [(0, 1000), (1000, 1000), (2000, 5)] {
            Mock::given(method("GET"))
                .and(path("/releases/dates"))
                .and(query_param("api_key", KEY))
                .and(query_param("file_type", "json"))
                .and(query_param("limit", "1000"))
                .and(query_param("offset", offset.to_string()))
                .and(query_param("realtime_start", "2026-10-26"))
                .and(query_param("realtime_end", "2026-11-01"))
                .respond_with(ResponseTemplate::new(200).set_body_json(
                    json!({"count": 2005, "offset": offset, "limit": 1000, "release_dates": rows(offset, n)}),
                ))
                .expect(1)
                .mount(&server)
                .await;
        }
        let got = client(&server)
            .release_dates(day("2026-10-26"), day("2026-11-01"))
            .await
            .unwrap();
        assert_eq!(got.len(), 2005);
        assert_eq!(got[2004].release_id, 2004);
        assert_eq!(got[0].date, day("2026-10-29"));
    }

    #[tokio::test]
    async fn an_exact_page_asks_for_no_more_and_an_empty_span_is_empty() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/releases/dates"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"count": 1000, "offset": 0, "limit": 1000, "release_dates": rows(0, 1000)}),
            ))
            .expect(1)
            .mount(&server)
            .await;
        let got = client(&server)
            .release_dates(day("2026-01-01"), day("2026-01-02"))
            .await
            .unwrap();
        assert_eq!(got.len(), 1000);

        let empty = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"count": 0, "offset": 0, "limit": 1000, "release_dates": []}),
            ))
            .mount(&empty)
            .await;
        let got = client(&empty)
            .release_dates(day("2026-01-01"), day("2026-01-02"))
            .await;
        assert_eq!(got, Ok(vec![]));
    }

    #[tokio::test]
    async fn vintage_columns_parse_dots_and_absent_columns() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/series/observations"))
            .and(query_param("series_id", "CPIAUCSL"))
            .and(query_param("output_type", "2"))
            .and(query_param("vintage_dates", "2026-10-13,2026-10-14"))
            .and(query_param("observation_start", "2026-06-01"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"observations": [
                {"date": "2026-08-01", "CPIAUCSL_20261013": "300.100", "CPIAUCSL_20261014": "300.100"},
                {"date": "2026-09-01", "CPIAUCSL_20261014": "300.200"},
                {"date": "2026-10-01", "CPIAUCSL_20261013": ".", "CPIAUCSL_20261014": "."},
            ]})))
            .expect(1)
            .mount(&server)
            .await;
        let (v13, v14) = (day("2026-10-13"), day("2026-10-14"));
        let got = client(&server)
            .vintages("CPIAUCSL", &[v13, v14], day("2026-06-01"))
            .await
            .unwrap();
        let aug = &got[&day("2026-08-01")];
        assert_eq!(aug[&v13], Some("300.100".parse().unwrap()));
        assert_eq!(aug[&v14], Some("300.100".parse().unwrap()));
        let sep = &got[&day("2026-09-01")];
        assert_eq!(sep.get(&v13), None);
        assert_eq!(sep[&v14], Some("300.200".parse().unwrap()));
        let oct = &got[&day("2026-10-01")];
        assert_eq!((oct[&v13], oct[&v14]), (None, None));
    }

    #[tokio::test]
    async fn more_than_five_hundred_vintages_are_split_and_merged() {
        let server = MockServer::start().await;
        let first = day("2000-01-01");
        let vintages: Vec<NaiveDate> = (0..=500).map(|i| first + chrono::Days::new(i)).collect();
        let head: Vec<String> = vintages[..500].iter().map(ToString::to_string).collect();
        let last = vintages[500].to_string();
        Mock::given(method("GET"))
            .and(query_param("vintage_dates", head.join(",")))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"observations": [{"date": "1999-12-01", "X_20000101": "1"}]}),
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(query_param("vintage_dates", last.as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"observations": [{"date": "1999-12-01", "X_20010515": "2"}]}),
            ))
            .expect(1)
            .mount(&server)
            .await;
        let got = client(&server)
            .vintages("X", &vintages, day("1999-12-01"))
            .await
            .unwrap();
        assert_eq!(got[&day("1999-12-01")].len(), 2);
    }

    #[tokio::test]
    async fn statuses_map_to_errors_and_the_key_never_shows() {
        let server = MockServer::start().await;
        let message = format!("Bad Request. api_key {KEY} is not registered.");
        for (p, response) in [
            (
                "a",
                ResponseTemplate::new(400)
                    .set_body_json(json!({"error_code": 400, "error_message": message})),
            ),
            ("b", ResponseTemplate::new(429)),
            ("c", ResponseTemplate::new(503)),
            ("d", ResponseTemplate::new(200).set_body_string("not json")),
        ] {
            Mock::given(method("GET"))
                .and(path(format!("/{p}")))
                .respond_with(response)
                .mount(&server)
                .await;
        }
        let c = client(&server);
        let refused = c.get("a", &[]).await.unwrap_err();
        assert!(matches!(&refused, FredError::Refused(m) if m.contains("not registered")));
        assert!(!format!("{refused} {refused:?} {c:?}").contains(KEY));
        assert!(matches!(
            c.get("c", &[]).await.unwrap_err(),
            FredError::Unreachable(_)
        ));
        assert!(matches!(
            c.get("d", &[]).await.unwrap_err(),
            FredError::Decode(_)
        ));
        // Last: a 429 holds the budget.
        assert_eq!(
            c.get("b", &[]).await.unwrap_err(),
            FredError::RateLimited { retry_after_s: 60 }
        );
    }

    #[tokio::test]
    async fn a_transport_failure_does_not_carry_the_key() {
        let c = Client::new(login(KEY), "http://127.0.0.1:1");
        let e = c.check().await.unwrap_err();
        assert!(
            matches!(&e, FredError::Unreachable(m) if !m.contains(KEY)),
            "{e}"
        );
    }

    #[tokio::test]
    async fn a_429_holds_the_budget_and_the_next_request_is_refused_unsent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&server)
            .await;
        let c = client(&server);
        assert_eq!(
            c.check().await,
            Err(FredError::RateLimited { retry_after_s: 60 })
        );
        assert!(c.budget.spend().held_until.is_some(), "the 429 holds it");
        assert!(matches!(
            c.check().await,
            Err(FredError::RateLimited { retry_after_s }) if retry_after_s > 0
        ));
        // `expect(1)` holds on drop: the second never reached FRED.
    }

    #[tokio::test]
    async fn a_short_budget_refuses_unsent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(&server)
            .await;
        let c = Client {
            budget: Budget::new("fred", 1, Duration::from_secs(60)),
            ..client(&server)
        };
        c.check().await.unwrap();
        assert_eq!(
            c.check().await,
            Err(FredError::RateLimited { retry_after_s: 60 })
        );
    }

    #[test]
    fn clients_on_one_key_share_its_budget_and_its_name_holds_no_key() {
        let egress = Egress::new();
        let a = Client::new(admitted(&egress, KEY), BASE_URL);
        let b = Client::new(admitted(&egress, KEY), BASE_URL);
        assert!(Arc::ptr_eq(&a.budget, &b.budget));
        let other = Client::new(admitted(&egress, &"x".repeat(32)), BASE_URL);
        assert!(!Arc::ptr_eq(&a.budget, &other.budget));
        assert_eq!(a.budget.name(), "fred");
    }
}
