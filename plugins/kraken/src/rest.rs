//! Kraken's keyless REST prints (`GET /0/public/Trades`): a pair's trades in
//! `[from, to)` ascending, paged by `since` (inclusive, so each page repeats the
//! last row of the one before: dropped by trade id), at most [`CAP`] a read. One
//! [`Rest`] a process ([`shared`]) asks at most once a second.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::LazyLock;
use std::time::Duration;

use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::value::RawValue;
use taji_plugin::vendor::VendorError;
use taji_plugin::vendor::brokerage::{Aggressor, TradeTick};
use tokio::sync::Mutex;
use tokio::time::Instant;

pub const BASE: &str = "https://api.kraken.com";
/// The most prints one read answers; past it the read is `clamped`.
pub const CAP: usize = 10_000;
/// The rows a page holds at most (`count`'s ceiling).
const PAGE: usize = 1000;
/// Measured 2026-12-15: about 60 fast asks are refused, one a second never is.
const GAP: Duration = Duration::from_secs(1);
const BUSY: &str = "EGeneral:Too many requests";
const RETRY: Duration = Duration::from_secs(2);
const RETRIES: u32 = 3;
const NS: i64 = 1_000_000_000;

/// The process's client, against [`BASE`].
pub fn shared() -> &'static Rest {
    static REST: LazyLock<Rest> = LazyLock::new(|| Rest::new(BASE));
    &REST
}

pub struct Rest {
    http: reqwest::Client,
    base: String,
    /// The earliest instant the next ask may leave.
    next: Mutex<Option<Instant>>,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    error: Vec<String>,
    result: Option<HashMap<String, Box<RawValue>>>,
}

/// `[price, volume, time, "b"|"s", "m"|"l", misc, trade_id]`.
type Row = (String, String, Box<RawValue>, String, String, String, u64);

struct Print {
    id: u64,
    ns: i64,
    tick: TradeTick,
}

/// One page: its prints oldest first and `last`, the next `since` (ns).
struct Page {
    prints: Vec<Print>,
    full: bool,
    last: i64,
}

impl Rest {
    pub fn new(base: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: base.into(),
            next: Mutex::new(None),
        }
    }

    /// `pair`'s prints in `[from, to)` (UTC seconds) ascending, each stamped at
    /// its trade, and whether the span held more than [`CAP`].
    ///
    /// # Errors
    /// The vendor's refusal; `RateLimited` after [`RETRIES`] busy answers.
    pub async fn trades(
        &self,
        pair: &str,
        from: i64,
        to: i64,
    ) -> Result<(Vec<TradeTick>, bool), VendorError> {
        let (from, to) = (from.saturating_mul(NS), to.saturating_mul(NS));
        let (mut since, mut seen, mut out) = (from, None::<u64>, Vec::new());
        while since < to {
            let page = self.page(pair, since).await?;
            for print in page.prints {
                if seen.is_some_and(|id| print.id <= id) {
                    continue;
                }
                seen = Some(print.id);
                if print.ns >= to {
                    return Ok((out, false));
                }
                if print.ns < from {
                    continue;
                }
                if out.len() == CAP {
                    return Ok((out, true));
                }
                out.push(print.tick);
            }
            if !page.full {
                break;
            }
            if page.last <= since {
                return Err(VendorError::Vendor(format!(
                    "kraken's {pair} trades did not page past {since}"
                )));
            }
            since = page.last;
        }
        Ok((out, false))
    }

    async fn page(&self, pair: &str, since: i64) -> Result<Page, VendorError> {
        let mut tries = 0;
        loop {
            self.pace().await;
            let answer = (self.http.get(format!("{}/0/public/Trades", self.base)))
                .query(&[
                    ("pair", pair),
                    ("since", &since.to_string()),
                    ("count", "1000"),
                ])
                .send()
                .await
                .map_err(|e| VendorError::Vendor(format!("kraken: {e}")))?;
            let status = answer.status();
            let body = (answer.bytes().await).map_err(|e| VendorError::Vendor(e.to_string()))?;
            let parsed = serde_json::from_slice::<Answer>(&body);
            let busy = status.as_u16() == 429
                || (parsed.as_ref()).is_ok_and(|a| a.error.iter().any(|e| e == BUSY));
            if busy {
                if tries == RETRIES {
                    return Err(VendorError::RateLimited {
                        retry_after_ms: RETRY.as_millis().try_into().unwrap_or(u64::MAX),
                    });
                }
                tries += 1;
                tokio::time::sleep(RETRY).await;
                continue;
            }
            let answer =
                parsed.map_err(|e| VendorError::Vendor(format!("kraken {status}: {e}")))?;
            if answer
                .error
                .iter()
                .any(|e| e == "EQuery:Unknown asset pair")
            {
                return Err(VendorError::NotListed {
                    provider: crate::provider(),
                    symbol: pair.to_string(),
                });
            }
            if !answer.error.is_empty() {
                return Err(VendorError::Vendor(answer.error.join("; ")));
            }
            return page_of(pair, answer.result.unwrap_or_default());
        }
    }

    /// Waits out [`GAP`] since the ask before.
    async fn pace(&self) {
        let mut next = self.next.lock().await;
        if let Some(at) = *next {
            tokio::time::sleep_until(at).await;
        }
        *next = Some(Instant::now() + GAP);
    }
}

fn page_of(pair: &str, result: HashMap<String, Box<RawValue>>) -> Result<Page, VendorError> {
    let bad = |what: &str| VendorError::Vendor(format!("kraken's {pair} trades: {what}"));
    let last = (result.get("last"))
        .and_then(|l| serde_json::from_str::<String>(l.get()).ok())
        .and_then(|l| l.parse().ok())
        .ok_or_else(|| bad("no last"))?;
    let rows = (result.iter().find(|(key, _)| *key != "last"))
        .map(|(_, rows)| serde_json::from_str::<Vec<Row>>(rows.get()))
        .ok_or_else(|| bad("no rows"))?
        .map_err(|e| bad(&e.to_string()))?;
    let full = rows.len() >= PAGE;
    let prints = rows
        .into_iter()
        .filter_map(|row| print(pair, row))
        .collect();
    Ok(Page { prints, full, last })
}

fn print(pair: &str, (price, qty, time, side, _, _, id): Row) -> Option<Print> {
    let ns = (Decimal::from_str(time.get()).ok()? * Decimal::from(NS)).trunc();
    let ns = i64::try_from(ns).ok()?;
    let aggressor = match side.as_str() {
        "b" => Some(Aggressor::Buy),
        "s" => Some(Aggressor::Sell),
        _ => None,
    };
    let size = Decimal::from_str(&qty).ok();
    let tick = crate::decode::print(
        pair,
        (Decimal::from_str(&price).ok()?, size),
        aggressor,
        (Some(ns), ns),
    )?;
    Some(Print { id, ns, tick })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// `n` prints from `start` (s), one each `step` ms, ids from 1.
    fn tape(start: i64, n: u64, step: i64) -> Vec<(u64, i64)> {
        (0..n)
            .map(|i| {
                (
                    i + 1,
                    start * NS + i64::try_from(i).unwrap() * step * 1_000_000,
                )
            })
            .collect()
    }

    /// A loopback Kraken over `tape`: each ask answers the first 1,000 prints at
    /// or after `since` (ns), the first `busy` asks refused as too many; the asks counted.
    async fn fake(tape: Vec<(u64, i64)>, busy: usize) -> (Rest, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asks = Arc::new(AtomicUsize::new(0));
        let count = asks.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = vec![0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let since: i64 = (head.split(['?', '&', ' ']))
                    .find_map(|kv| kv.strip_prefix("since="))
                    .and_then(|s| s.parse().ok())
                    .unwrap();
                let body = if count.fetch_add(1, Ordering::SeqCst) < busy {
                    format!(r#"{{"error":["{BUSY}"]}}"#)
                } else {
                    let rows: Vec<_> = (tape.iter().filter(|(_, ns)| *ns >= since))
                        .take(PAGE)
                        .collect();
                    let last = rows.last().map_or(since, |(_, ns)| *ns);
                    let rows: Vec<String> = (rows.iter())
                        .map(|(id, ns)| {
                            let side = if id % 2 == 0 { "b" } else { "s" };
                            let t = format!("{}.{:09}", ns / NS, ns % NS);
                            format!(r#"["100.5","0.25000000",{t},"{side}","l","",{id}]"#)
                        })
                        .collect();
                    format!(
                        r#"{{"error":[],"result":{{"BTC/USD":[{}],"last":"{last}"}}}}"#,
                        rows.join(",")
                    )
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes()).await;
            }
        });
        (Rest::new(base), asks)
    }

    #[tokio::test(start_paused = true)]
    async fn a_span_is_answered_ascending_and_whole() {
        // 2,500 prints 100 ms apart from 1,000 s: [1,050, 1,200) holds ids 501 to 2,000.
        let (rest, asks) = fake(tape(1000, 2500, 100), 0).await;
        let start = Instant::now();
        let (prints, clamped) = rest.trades("BTC/USD", 1050, 1200).await.unwrap();
        assert!(!clamped);
        let ns: Vec<i64> = prints.iter().map(|p| p.ts_event.unwrap()).collect();
        let want: Vec<i64> = (500..2000).map(|i| 1000 * NS + i * 100_000_000).collect();
        assert_eq!(ns, want);
        assert!(prints.iter().all(|p| p.ts_init == p.ts_event.unwrap()));
        assert_eq!(prints[0].aggressor, Some(Aggressor::Sell));
        assert_eq!(prints[1].aggressor, Some(Aggressor::Buy));
        assert_eq!(prints[0].size, Some(Decimal::new(25, 2)));
        // Pages from id 501 and 1,500 (which holds 2,001, past `to`), a second apart.
        assert_eq!(asks.load(Ordering::SeqCst), 2);
        assert!(start.elapsed() >= GAP);
    }

    #[tokio::test(start_paused = true)]
    async fn past_ten_thousand_prints_a_read_is_clamped() {
        let (rest, _) = fake(tape(1000, 12_000, 10), 0).await;
        let (prints, clamped) = rest.trades("BTC/USD", 1000, 1200).await.unwrap();
        assert!(clamped);
        assert_eq!(prints.len(), CAP);
        assert_eq!(
            prints.last().unwrap().ts_event,
            Some(1000 * NS + 9_999 * 10_000_000)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn too_many_requests_is_retried_after_two_seconds() {
        let (rest, asks) = fake(tape(1000, 10, 100), 2).await;
        let start = Instant::now();
        let (prints, _) = rest.trades("BTC/USD", 1000, 1001).await.unwrap();
        assert_eq!(prints.len(), 10);
        assert_eq!(asks.load(Ordering::SeqCst), 3);
        assert!(start.elapsed() >= RETRY * 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_fourth_busy_answer_is_rate_limited() {
        let (rest, asks) = fake(tape(1000, 10, 100), 4).await;
        let refused = rest.trades("BTC/USD", 1000, 1001).await;
        assert!(matches!(refused, Err(VendorError::RateLimited { .. })));
        assert_eq!(asks.load(Ordering::SeqCst), 4);
    }
}
