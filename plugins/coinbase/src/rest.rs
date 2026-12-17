//! Coinbase Exchange's keyless REST prints, `GET /products/<id>/trades`
//! (`plugins/coinbase/README.md` § Trade history reach): newest first, 1,000 a page,
//! `after=<trade_id>` the ones below it. Trade ids run consecutively, so a span is
//! located as two ids, [`Rest::locate`], and its pages are asked at once under one
//! limiter of [`RATE`] a process. The ids located and each page's ends are kept, so the
//! next piece of a walk back, ending where this one starts, locates its end with no
//! request.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::{VendorError, ticks};
use tokio::time::Instant;

use crate::feed::print;

/// The public REST host.
pub const URL: &str = "https://api.exchange.coinbase.com";

/// The most rows one vendor page answers.
const PAGE: u64 = 1_000;

/// The most rows one read answers; past it the read is `clamped` and the hub pages on.
pub const CAP: u64 = 10_000;

/// One request's start per this: 6 a second drew no 429, 8 did (README).
const RATE: Duration = Duration::from_nanos(1_000_000_000 / 6);

/// A 429 or a 5xx is asked again after this, at most [`RETRIES`] times.
const RETRY: Duration = Duration::from_secs(1);
const RETRIES: u32 = 3;

/// The REST answer is cached 5 s (`cache-control: max-age=5`), so a span is whole on
/// REST this long after its end.
const CACHED_S: i64 = 6;

/// The longest a read waits for [`CACHED_S`].
const SETTLE_MAX: Duration = Duration::from_secs(7);

/// The REST prints of one process: its pages' pace, and each pair's trade ids known by
/// instant.
pub struct Rest {
    http: reqwest::Client,
    base: String,
    next: tokio::sync::Mutex<Instant>,
    known: Mutex<HashMap<String, BTreeMap<u64, i64>>>,
}

impl Rest {
    /// The REST host at `base`: [`URL`], or a test's local server.
    #[must_use]
    pub fn new(base: impl Into<String>) -> Self {
        // The host answers 400 to a request with no `User-Agent`.
        let http = taji_plugin::vendor::brokerage::http::pooled(reqwest::Client::builder())
            .user_agent(concat!("taji/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .build()
            .expect("invariant: reqwest client builder accepts a timeout");
        Self {
            http,
            base: base.into(),
            next: tokio::sync::Mutex::new(Instant::now()),
            known: Mutex::new(HashMap::new()),
        }
    }

    /// `symbol`'s (`BTC/USD`) prints in `[from, to)` (UTC seconds), ascending, as trades
    /// rows; `true` where more than [`CAP`] fell in the span, answering its first [`CAP`].
    ///
    /// # Errors
    /// The vendor's refusal, or [`VendorError::RateLimited`] past the retries.
    pub async fn trades(
        &self,
        symbol: &str,
        from: i64,
        to: i64,
    ) -> Result<(Vec<Value>, bool), VendorError> {
        settle(to).await;
        let product = crate::product_id(symbol);
        let (from_ns, to_ns) = (from * 1_000_000_000, to * 1_000_000_000);
        let mut seen = Seen::new();
        seen.ns = (self.known.lock().unwrap_or_else(PoisonError::into_inner))
            .get(&product)
            .cloned()
            .unwrap_or_default();
        if seen.ns.last_key_value().is_none_or(|(_, ns)| *ns < to_ns) {
            self.take(&product, None, &mut seen).await?;
        }
        let end = self.locate(&product, to_ns, &mut seen).await?;
        let start = self.locate(&product, from_ns, &mut seen).await?;
        self.know(
            &product,
            [start.saturating_sub(1), start, end - 1, end]
                .iter()
                .filter_map(|id| Some((*id, *seen.ns.get(id)?))),
        );
        let clamped = end.saturating_sub(start) > CAP;
        let end = end.min(start + CAP);
        let pages = (start..end)
            .step_by(usize::try_from(PAGE).unwrap_or(usize::MAX))
            .map(|first| (first + PAGE).min(end))
            .filter(|after| {
                !(after.saturating_sub(PAGE).max(start)..*after)
                    .all(|id| seen.rows.contains_key(&id))
            })
            .map(|after| self.page(&product, Some(after)));
        for page in futures_util::future::try_join_all(pages).await? {
            seen.add(page);
        }
        let rows = (seen.rows.range(start..end).map(|(_, row)| row)).filter(|row| {
            (ticks::rfc3339_ns(&row["time"])).is_some_and(|ns| (from_ns..to_ns).contains(&ns))
        });
        Ok((prints(symbol, rows), clamped))
    }

    /// The first trade id at or after `at` (ns), or one past the newest where none is:
    /// the secant between the nearest ids seen on either side of `at`, a page centred
    /// on the guess, until the two are adjacent.
    async fn locate(&self, product: &str, at: i64, seen: &mut Seen) -> Result<u64, VendorError> {
        loop {
            let below = seen
                .ns
                .iter()
                .rev()
                .find(|(_, ns)| **ns < at)
                .map(|(id, ns)| (*id, *ns));
            let above = (seen.ns.range(below.map_or(0, |(id, _)| id + 1)..))
                .find(|(_, ns)| **ns >= at)
                .map(|(id, ns)| (*id, *ns));
            let (hi, hi_ns) = match (below, above) {
                (Some((lo, _)), None) => return Ok(lo + 1),
                (Some((lo, _)), Some((hi, _))) if hi == lo + 1 => return Ok(hi),
                (None, Some((hi, _))) if hi <= 1 => return Ok(hi),
                (_, Some(above)) => above,
                (None, None) => {
                    return Err(VendorError::Vendor(format!(
                        "coinbase {product}: no trades"
                    )));
                }
            };
            let guess = match below {
                Some((lo, lo_ns)) => lo + rate_steps(hi - lo, at - lo_ns, hi_ns - lo_ns),
                None => {
                    // Below every id seen: extrapolate off the rate from it to the newest seen.
                    let (&top, &top_ns) = seen
                        .ns
                        .iter()
                        .next_back()
                        .expect("invariant: `above` is an id seen");
                    hi.saturating_sub(rate_steps(top - hi, hi_ns - at, top_ns - hi_ns))
                }
            };
            let lo = below.map_or(0, |(lo, _)| lo);
            let inside = seen.ns.range(lo + 1..hi).count();
            let after = (guess + PAGE / 2).clamp(lo + 2, hi);
            self.take(product, Some(after), seen).await?;
            // No id between the two: they are adjacent, a gap in the ids between them.
            if seen.ns.range(lo + 1..hi).count() == inside {
                return Ok(hi);
            }
        }
    }

    /// The page below `after` (newest where `None`) into `seen`.
    async fn take(
        &self,
        product: &str,
        after: Option<u64>,
        seen: &mut Seen,
    ) -> Result<(), VendorError> {
        let page = self.page(product, after).await?;
        if page.is_empty() {
            return Err(VendorError::Vendor(format!(
                "coinbase {product}: an empty page below {after:?}"
            )));
        }
        seen.add(page);
        Ok(())
    }

    /// One page, newest first, paced and retried.
    async fn page(&self, product: &str, after: Option<u64>) -> Result<Vec<Value>, VendorError> {
        let url = format!("{}/products/{product}/trades", self.base);
        let mut tries = 0;
        loop {
            self.pace().await;
            let mut ask = self.http.get(&url).query(&[("limit", PAGE)]);
            if let Some(after) = after {
                ask = ask.query(&[("after", after)]);
            }
            let answer = ask
                .send()
                .await
                .map_err(|e| VendorError::Vendor(format!("coinbase {product} trades: {e}")))?;
            let status = answer.status();
            if status.is_success() {
                let rows: Vec<Value> = answer
                    .json()
                    .await
                    .map_err(|e| VendorError::Vendor(format!("coinbase {product} trades: {e}")))?;
                self.keep(product, &rows);
                return Ok(rows);
            }
            let again = status.as_u16() == 429 || status.is_server_error();
            if !again {
                let body = answer.text().await.unwrap_or_default();
                return Err(VendorError::Vendor(format!(
                    "coinbase {product} trades: {status} {body}"
                )));
            }
            if tries == RETRIES {
                return Err(if status.as_u16() == 429 {
                    VendorError::RateLimited {
                        retry_after_ms: u64::try_from(RETRY.as_millis()).unwrap_or(u64::MAX),
                    }
                } else {
                    VendorError::Vendor(format!("coinbase {product} trades: {status}"))
                });
            }
            tries += 1;
            tokio::time::sleep(RETRY).await;
        }
    }

    /// Waits for this request's slot, [`RATE`] after the last one's.
    async fn pace(&self) {
        let slot = {
            let mut next = self.next.lock().await;
            let slot = (*next).max(Instant::now());
            *next = slot + RATE;
            slot
        };
        tokio::time::sleep_until(slot).await;
    }

    /// `rows`' first and last ids as known.
    fn keep(&self, product: &str, rows: &[Value]) {
        let ends = [rows.first(), rows.last()];
        self.know(product, ends.into_iter().flatten().filter_map(id_ns));
    }

    fn know(&self, product: &str, points: impl Iterator<Item = (u64, i64)>) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.entry(product.to_string()).or_default().extend(points);
    }
}

/// Waits until a read ending at `to` (UTC s) is whole on REST, [`CACHED_S`] past it, at
/// most [`SETTLE_MAX`].
pub async fn settle(to: i64) {
    let wait = (to + CACHED_S).saturating_mul(1_000_000_000) - ticks::now_ns();
    if let Ok(wait) = u64::try_from(wait) {
        tokio::time::sleep(Duration::from_nanos(wait).min(SETTLE_MAX)).await;
    }
}

/// The ids, and their instants, one read has seen.
struct Seen {
    rows: BTreeMap<u64, Value>,
    ns: BTreeMap<u64, i64>,
}

impl Seen {
    fn new() -> Self {
        Self {
            rows: BTreeMap::new(),
            ns: BTreeMap::new(),
        }
    }

    fn add(&mut self, page: Vec<Value>) {
        for row in page {
            if let Some((id, ns)) = id_ns(&row) {
                self.ns.insert(id, ns);
                self.rows.insert(id, row);
            }
        }
    }
}

fn id_ns(row: &Value) -> Option<(u64, i64)> {
    Some((row["trade_id"].as_u64()?, ticks::rfc3339_ns(&row["time"])?))
}

/// `ids * part / whole`, the ids `part` of `whole` ns spans at their mean rate.
fn rate_steps(ids: u64, part: i64, whole: i64) -> u64 {
    let (Ok(part), Ok(whole)) = (u128::try_from(part), u128::try_from(whole)) else {
        return 0;
    };
    if whole == 0 {
        return 0;
    }
    u64::try_from(u128::from(ids) * part / whole).unwrap_or(u64::MAX)
}

/// REST rows as `symbol`'s trades rows, each decoded as the socket's prints are and
/// taken at its own instant, as a history row is.
fn prints<'a>(symbol: &str, rows: impl Iterator<Item = &'a Value>) -> Vec<Value> {
    let ticks = rows.map(|row| {
        let at = ticks::rfc3339_ns(&row["time"])?;
        print(row, symbol, (at, at))
    });
    let of = (symbol, InstrumentClass::Crypto, crate::provider());
    ticks::span_rows(of, DataProduct::Trades, ticks)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{Value, json};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    use super::{CAP, Rest, settle};

    /// 2026-01-01T00:00:00Z, the made-up series' first instant.
    const T0: i64 = 1_767_225_600;

    /// A made-up BTC-USD tape: ids `1..=last`, id `n` at `T0 + n × 100 ms`, served as the
    /// endpoint pages it, newest first below `after`.
    struct Tape {
        last: u64,
    }

    impl Respond for Tape {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let query = |key: &str| {
                (request.url.query_pairs())
                    .find(|(k, _)| k == key)
                    .and_then(|(_, v)| v.parse::<u64>().ok())
            };
            let top = query("after").map_or(self.last, |after| (after - 1).min(self.last));
            let limit = query("limit").unwrap_or(100);
            let rows: Vec<Value> = (top.saturating_sub(limit - 1).max(1)..=top)
                .rev()
                .map(|id| {
                    let ns = i128::from(T0) * 1_000_000_000 + i128::from(id) * 100_000_000;
                    json!({"trade_id": id, "side": if id % 2 == 0 { "buy" } else { "sell" },
                        "size": "0.5", "price": format!("{}.25", 100 + id % 7),
                        "time": jiff::Timestamp::from_nanosecond(ns).unwrap().to_string()})
                })
                .collect();
            ResponseTemplate::new(200).set_body_json(rows)
        }
    }

    async fn tape(last: u64) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/products/BTC-USD/trades"))
            .respond_with(Tape { last })
            .mount(&server)
            .await;
        server
    }

    fn ns_of(row: &Value) -> i64 {
        row["ts_event"].as_str().unwrap().parse().unwrap()
    }

    /// Every print of `[from, to)`, ascending, each a trades row at its own instant.
    #[tokio::test]
    async fn a_span_is_answered_ascending_and_whole() {
        let server = tape(30_000).await;
        let rest = Rest::new(server.uri());
        let (from, to) = (T0 + 600, T0 + 900);
        let (rows, clamped) = rest.trades("BTC/USD", from, to).await.unwrap();
        assert!(!clamped);
        // Ids 6,000 to 8,999 fall in the span.
        assert_eq!(rows.len(), 3_000);
        assert_eq!(ns_of(&rows[0]), from * 1_000_000_000);
        assert_eq!(
            ns_of(&rows[2_999]),
            to * 1_000_000_000 - 100_000_000,
            "the last print before `to`"
        );
        assert!(rows.windows(2).all(|w| ns_of(&w[0]) < ns_of(&w[1])));
        let first = &rows[0];
        assert_eq!(first["ts_init"], first["ts_event"]);
        assert_eq!(
            (first["symbol"].as_str(), first["aggressor"].as_str()),
            (Some("BTC/USD"), Some("sell"))
        );
        // Id 6,000 is the span's first.
        assert_eq!(first["price"], "101.25");
        let asked = server.received_requests().await.unwrap().len();
        assert_eq!(
            asked, 6,
            "the newest page, one probe at each edge, three pages"
        );
        // The next piece of a walk back ends where this one starts.
        let before = rest.trades("BTC/USD", T0 + 300, from).await.unwrap().0;
        assert_eq!(
            (before.len(), ns_of(&before[2_999])),
            (3_000, ns_of(&rows[0]) - 100_000_000)
        );
        let asked = server.received_requests().await.unwrap().len() - asked;
        assert_eq!(
            asked, 4,
            "no request for the end it knows: one probe, three pages"
        );
    }

    /// Past [`CAP`] rows the read answers the first of them and says so.
    #[tokio::test]
    async fn a_span_past_the_cap_is_answered_clamped() {
        let server = tape(30_000).await;
        let rest = Rest::new(server.uri());
        let (rows, clamped) = rest.trades("BTC/USD", T0 + 100, T0 + 2_100).await.unwrap();
        assert!(clamped);
        assert_eq!(rows.len(), usize::try_from(CAP).unwrap());
        assert_eq!(ns_of(&rows[0]), (T0 + 100) * 1_000_000_000);
    }

    /// A span ending inside REST's cache waits until it is whole; an older one does not.
    #[tokio::test(start_paused = true)]
    async fn a_span_ending_within_six_seconds_waits_for_the_cache() {
        let now = taji_plugin::vendor::ticks::now_ns() / 1_000_000_000;
        let start = tokio::time::Instant::now();
        settle(now - 2).await;
        let waited = start.elapsed();
        assert!(
            (Duration::from_secs(3)..=Duration::from_secs(5)).contains(&waited),
            "{waited:?}"
        );
        let start = tokio::time::Instant::now();
        settle(now + 60).await;
        assert_eq!(start.elapsed(), Duration::from_secs(7), "at most 7 s");
        let start = tokio::time::Instant::now();
        settle(now - 60).await;
        assert_eq!(start.elapsed(), Duration::ZERO);
    }

    /// A 429 is waited out and asked again.
    #[tokio::test]
    async fn a_429_is_retried() {
        let server = tape(30_000).await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(429))
            .up_to_n_times(1)
            .expect(1)
            .with_priority(1)
            .mount(&server)
            .await;
        let rest = Rest::new(server.uri());
        let (rows, _) = rest.trades("BTC/USD", T0 + 600, T0 + 610).await.unwrap();
        assert_eq!(rows.len(), 100);
    }
}
