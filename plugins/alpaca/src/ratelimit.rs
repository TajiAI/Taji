//! One login's REST budgets: the trading host's 200/min, its clock's 1000/min,
//! and the data host's 200/min (measured per key, `X-RateLimit-*` on every
//! counted reply). Every request is admitted here, sent once through the
//! login, and its reply folded back in; a 429 holds its scope and is never resent.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::Duration;

use reqwest::header::HeaderMap;
use taji_plugin::vendor::brokerage::egress::{Login, LoginId, SendError};
use taji_plugin::vendor::brokerage::queue::{self, Admitted, Budget, Charge, Held, Kind, Spend};

use crate::live::LiveCore;
use crate::{KEY, SECRET};

const WINDOW: Duration = Duration::from_secs(60);

/// A 429 naming neither `X-RateLimit-Reset` nor `Retry-After` holds this
/// long: the venue refills about 0.35 a second, so one request frees.
const UNNAMED_HOLD: Duration = Duration::from_secs(2);

/// A Basic key's socket holds 30 symbols across its channels; the 31st is 405
/// (measured 2026-10-02, `plugins/alpaca/README.md`).
const BASIC_SYMBOLS: u32 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Trading,
    Clock,
    Data,
}

/// The budgets one key's requests draw.
pub struct RateLimits {
    trading: Arc<Budget>,
    clock: Arc<Budget>,
    data: Arc<Budget>,
    /// A bulk backfill's own ceiling, charged by every request; its client
    /// waits out a refusal instead of answering it.
    bulk: Option<Arc<Budget>>,
    /// Every live socket a client on the key opened, while it lives.
    streams: Mutex<Vec<Weak<LiveCore>>>,
}

impl fmt::Debug for RateLimits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RateLimits").finish_non_exhaustive()
    }
}

impl Default for RateLimits {
    fn default() -> Self {
        Self::new()
    }
}

impl RateLimits {
    #[must_use]
    pub fn new() -> Self {
        Self {
            trading: Budget::new("alpaca-trading", 200, WINDOW),
            clock: Budget::new("alpaca-clock", 1000, WINDOW),
            data: Budget::new("alpaca-data", 200, WINDOW),
            bulk: None,
            streams: Mutex::default(),
        }
    }

    /// A bulk backfill's set: every request also charges at most `rpm` a
    /// minute, and its client waits for a refusal's release. Never for a
    /// kernel caller.
    #[must_use]
    pub fn bulk(rpm: u32) -> Self {
        Self {
            bulk: Some(Budget::new("bulk", rpm.max(1), WINDOW)),
            ..Self::new()
        }
    }

    /// Whether a client on this set waits out a refusal.
    #[must_use]
    pub fn waits(&self) -> bool {
        self.bulk.is_some()
    }

    #[must_use]
    pub fn budget(&self, scope: Scope) -> &Arc<Budget> {
        match scope {
            Scope::Trading => &self.trading,
            Scope::Clock => &self.clock,
            Scope::Data => &self.data,
        }
    }

    /// Charge one request on `scope`, never waiting: see [`queue::admit`].
    pub fn admit(&self, kind: Kind, scope: Scope) -> Result<Admitted, Held> {
        let mut charges = vec![Charge::one(self.budget(scope))];
        if let Some(bulk) = &self.bulk {
            charges.push(Charge::one(bulk));
        }
        queue::admit(kind, charges)
    }

    /// Fold one reply's `X-RateLimit-*` in, and on a 429 hold `scope` until
    /// `X-RateLimit-Reset`, else `Retry-After` (1–60 s), else
    /// [`UNNAMED_HOLD`]; answers that hold.
    pub fn reply(&self, scope: Scope, status: u16, headers: &HeaderMap) -> Option<Held> {
        let budget = self.budget(scope);
        let num = |k: &str| {
            headers
                .get(k)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        let reset_in = num("x-ratelimit-reset").map(|reset| {
            let now = taji_plugin::clock::system_now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            Duration::from_secs(reset.saturating_sub(now))
        });
        if let Some(limit) = num("x-ratelimit-limit") {
            budget.set_quota(u32::try_from(limit).unwrap_or(u32::MAX), WINDOW);
        }
        if let (Some(remaining), Some(reset_in)) = (num("x-ratelimit-remaining"), reset_in) {
            budget.observe(u32::try_from(remaining).unwrap_or(u32::MAX), reset_in);
        }
        if status != 429 {
            return None;
        }
        let hold = reset_in.unwrap_or_else(|| {
            num("retry-after").map_or(UNNAMED_HOLD, |s| Duration::from_secs(s.clamp(1, 60)))
        });
        let until = tokio::time::Instant::now() + hold;
        budget.hold(until);
        log::warn!("alpaca 429 on {}: held {hold:?}", budget.name());
        Some(Held {
            budget: budget.name().to_string(),
            until,
        })
    }

    /// Count `core`'s symbols in the key's `stream` row while it lives.
    pub(crate) fn carry(&self, core: &Arc<LiveCore>) {
        let mut streams = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
        streams.retain(|held| held.strong_count() > 0);
        streams.push(Arc::downgrade(core));
    }

    /// The distinct symbols the key's sockets carry now, a Basic key's 30 the
    /// quota only while one socket carries them all: each socket has its own.
    /// `None` while no client on the key holds a socket.
    fn stream(&self) -> Option<Spend> {
        let cores: Vec<Arc<LiveCore>> = (self.streams.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        if cores.is_empty() {
            return None;
        }
        let held: Vec<BTreeSet<String>> = cores.iter().map(|core| core.carried()).collect();
        let symbols: BTreeSet<&String> = held.iter().flatten().collect();
        let one_socket = held.iter().filter(|set| !set.is_empty()).count() <= 1;
        let basic = cores.iter().any(|core| core.basic());
        let quota = (basic && one_socket).then_some(BASIC_SYMBOLS);
        Some(
            Spend::symbols(symbols.len(), quota)
                .as_scope("stream", &["bars", "quotes", "trades", "depth"]),
        )
    }

    /// Every scope's state and what it serves, the bulk ceiling included.
    #[must_use]
    pub fn spend(&self) -> Vec<Spend> {
        let mut all = vec![
            self.trading
                .spend()
                .as_scope("trading", &["orders", "account"]),
            self.clock.spend().as_scope("clock", &["clock"]),
            self.data
                .spend()
                .as_scope("data", &["bars", "quotes", "trades", "chains", "news"]),
        ];
        all.extend(
            self.bulk
                .iter()
                .map(|b| b.spend().as_scope("bulk", &["bars"])),
        );
        all.extend(self.stream());
        all
    }
}

/// `/clock` → Clock; a url under `data_url` → Data; else Trading.
#[must_use]
pub fn scope(url: &str, data_url: &str) -> Scope {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = rest.find('/').map_or("", |i| &rest[i..]);
    let path = path.split(['?', '#']).next().unwrap_or("");
    if path == "/v2/clock" || path == "/v3/clock" {
        Scope::Clock
    } else if !data_url.is_empty() && url.starts_with(data_url) {
        Scope::Data
    } else {
        Scope::Trading
    }
}

type Limits = BTreeMap<LoginId, (String, Arc<RateLimits>)>;

/// Each login's set, kept for the process with its label.
static LIMITS: LazyLock<Mutex<Limits>> = LazyLock::new(Mutex::default);

/// The set every client of `login` shares, the arm's and the data half's alike.
pub fn limits(login: &Login) -> Arc<RateLimits> {
    let mut all = LIMITS.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, set) = all
        .entry(login.id().clone())
        .or_insert_with(|| (login.label().to_string(), Arc::new(RateLimits::new())));
    set.clone()
}

/// Every login's set, by its label (the key's last four), with its scopes' state.
#[must_use]
pub fn rate_limits() -> Vec<(String, Vec<Spend>)> {
    let all = LIMITS.lock().unwrap_or_else(PoisonError::into_inner);
    (all.values())
        .map(|(label, set)| (label.clone(), set.spend()))
        .collect()
}

/// Why [`send`] answered no response.
#[derive(Debug)]
pub enum Sent {
    /// Refused before the send.
    Held(Held),
    /// Sent; no reply came back.
    Transport(reqwest::Error),
    /// Sent; the venue answered 429.
    Limited(Held),
    /// The login refused it (a host it is not granted): nothing left.
    Refused(String),
    /// The login failed it some other way: perhaps sent, never read as unsent.
    Lost(String),
}

/// A login's send error as [`Sent`]: only its named refusal is unsent.
fn unanswered(e: SendError) -> Sent {
    match e {
        e @ SendError::Refused(_) => Sent::Refused(e.to_string()),
        SendError::Wire(e) => Sent::Transport(e),
        other => Sent::Lost(other.to_string()),
    }
}

/// The chokepoint: admit (a bulk set sleeps until the release; any other
/// refusal is [`Sent::Held`]), send once through `login` with its pair's
/// markers as the auth headers, settle, fold the reply in. Never loops on a
/// reply, never resends.
pub(crate) async fn send(
    limits: &RateLimits,
    login: &Login,
    kind: Kind,
    scope: Scope,
    req: reqwest::RequestBuilder,
) -> Result<reqwest::Response, Sent> {
    let admitted = loop {
        match limits.admit(kind, scope) {
            Ok(admitted) => break admitted,
            Err(held) if limits.waits() => tokio::time::sleep_until(held.until).await,
            Err(held) => return Err(Sent::Held(held)),
        }
    };
    let req = req
        .header("APCA-API-KEY-ID", login.secret(KEY).to_string())
        .header("APCA-API-SECRET-KEY", login.secret(SECRET).to_string());
    let resp = match login.send(req).await {
        Ok(resp) => resp,
        Err(e) => {
            let sent = unanswered(e);
            admitted.settle(!matches!(sent, Sent::Refused(_)));
            return Err(sent);
        }
    };
    let status = resp.status().as_u16();
    admitted.settle(!(200..300).contains(&status));
    match limits.reply(scope, status, resp.headers()) {
        Some(held) => Err(Sent::Limited(held)),
        None => Ok(resp),
    }
}

/// One warm GET of `url` through [`send`], its body read so the connection
/// goes back to the pool; a failure is logged at debug and changes nothing else.
pub(crate) async fn warm(
    limits: &RateLimits,
    login: &Login,
    scope: Scope,
    req: reqwest::RequestBuilder,
    url: &str,
) {
    let failed = match send(limits, login, Kind::Read, scope, req).await {
        Ok(resp) if resp.status().is_success() => resp.bytes().await.err().map(|e| e.to_string()),
        Ok(resp) => Some(resp.status().to_string()),
        Err(e) => Some(format!("{e:?}")),
    };
    if let Some(why) = failed {
        log::debug!("alpaca: warm {url}: {why}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use taji_plugin::vendor::brokerage::egress::Grant;
    use taji_plugin::vendor::brokerage::egress::harness::fixed;

    fn login() -> Login {
        fixed("alpaca", &["key"], &[("key", "k"), ("secret", "s")]).1
    }

    fn now_unix() -> u64 {
        taji_plugin::clock::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    fn headers(limit: u64, remaining: u64, reset_in: u64) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert("X-RateLimit-Limit", HeaderValue::from(limit));
        h.insert("X-RateLimit-Remaining", HeaderValue::from(remaining));
        h.insert(
            "X-RateLimit-Reset",
            HeaderValue::from(now_unix() + reset_in),
        );
        h
    }

    /// A loopback vendor answering `status` to every request, counting them.
    async fn counting(status: u16) -> (String, Arc<AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(AtomicUsize::new(0));
        let count = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"
                );
                let _ = stream.write_all(reply.as_bytes()).await;
            }
        });
        (base, seen)
    }

    /// A URL draws its own scope's budget: the clock's, the data host's, and trading's for the
    /// rest. Every scope answers with its quota and its draws.
    #[test]
    fn a_url_draws_its_scopes_budget_and_every_scope_states_its_draws() {
        let data = "https://data.alpaca.markets";
        let trading = "https://paper-api.alpaca.markets";
        assert_eq!(
            scope(&format!("{trading}/v3/clock?markets=NYSE"), data),
            Scope::Clock
        );
        assert_eq!(scope(&format!("{trading}/v2/clock"), ""), Scope::Clock);
        assert_eq!(
            scope(&format!("{data}/v2/stocks/bars?symbols=AAPL"), data),
            Scope::Data
        );
        assert_eq!(
            scope(&format!("{data}{}/bars", crate::CRYPTO_PATH), data),
            Scope::Data
        );
        assert_eq!(scope(&format!("{trading}/v2/orders"), data), Scope::Trading);
        assert_eq!(scope(&format!("{trading}/v2/account"), ""), Scope::Trading);

        let all = RateLimits::new().spend();
        let names: Vec<_> = all.iter().map(|s| (s.name.as_str(), s.quota)).collect();
        assert_eq!(
            names,
            [
                ("trading", Some(200)),
                ("clock", Some(1000)),
                ("data", Some(200))
            ]
        );
        assert!(all.iter().all(|s| !s.draws.is_empty()), "{all:?}");
        assert_eq!(RateLimits::bulk(10).spend().len(), 4);
    }

    #[tokio::test]
    async fn a_reply_syncs_quota_and_remaining_from_the_headers() {
        let limits = RateLimits::new();
        assert!(
            limits
                .reply(Scope::Data, 200, &headers(10_000, 1, 30))
                .is_none()
        );
        let spend = limits.budget(Scope::Data).spend();
        assert_eq!(spend.quota, Some(10_000));
        limits.admit(Kind::Read, Scope::Data).expect("one remains");
        let held = limits
            .admit(Kind::Read, Scope::Data)
            .err()
            .expect("the venue's remaining outranks the quota");
        assert_eq!(held.budget, "alpaca-data");
        limits
            .admit(Kind::Read, Scope::Trading)
            .expect("another scope is untouched");
    }

    #[tokio::test]
    async fn a_429_holds_its_scope_until_the_reset_header() {
        let limits = RateLimits::new();
        let began = tokio::time::Instant::now();
        let held = limits
            .reply(Scope::Trading, 429, &headers(200, 0, 30))
            .expect("a 429 is a hold");
        assert_eq!(held.budget, "alpaca-trading");
        // The header is a whole second, up to one short of 30 s from `began`.
        assert!(
            held.until >= began + std::time::Duration::from_secs(29),
            "{held:?}"
        );
        assert!(
            limits.admit(Kind::Write, Scope::Trading).is_err(),
            "a hold refuses writes"
        );
        limits
            .admit(Kind::Read, Scope::Data)
            .expect("data is not held");
        limits
            .admit(Kind::Read, Scope::Clock)
            .expect("clock is not held");
    }

    #[tokio::test(start_paused = true)]
    async fn a_429_without_headers_holds_two_seconds() {
        let limits = RateLimits::new();
        let held = limits.reply(Scope::Data, 429, &HeaderMap::new()).unwrap();
        assert_eq!(
            held.until,
            tokio::time::Instant::now() + Duration::from_secs(2)
        );
        assert!(limits.admit(Kind::Read, Scope::Data).is_err());
        tokio::time::sleep(Duration::from_secs(2)).await;
        limits
            .admit(Kind::Read, Scope::Data)
            .expect("the hold ended");
    }

    #[tokio::test(start_paused = true)]
    async fn a_bulk_set_waits_for_the_release() {
        let limits = RateLimits::bulk(1);
        limits.admit(Kind::Read, Scope::Data).unwrap();
        let start = tokio::time::Instant::now();
        let req = reqwest::Client::new().get("http://127.0.0.1:1/v2/stocks/bars");
        let sent = send(&limits, &login(), Kind::Read, Scope::Data, req).await;
        assert!(matches!(sent, Err(Sent::Transport(_))), "{sent:?}");
        assert!(
            tokio::time::Instant::now() - start >= WINDOW,
            "the second request waited out the minute"
        );
    }

    /// What reads as unsent never left: a budget's hold, which stops the request before the
    /// vendor sees it, and the login's named refusal. An error the login raises another way may
    /// follow bytes that left, so it is `Lost`.
    #[tokio::test]
    async fn only_a_hold_or_a_refusal_reads_as_unsent() {
        let (base, seen) = counting(200).await;
        let limits = RateLimits::new();
        limits
            .budget(Scope::Trading)
            .hold(tokio::time::Instant::now() + WINDOW);
        let req = reqwest::Client::new().get(format!("{base}/v2/account"));
        let sent = send(&limits, &login(), Kind::Read, Scope::Trading, req).await;
        assert!(matches!(sent, Err(Sent::Held(_))), "{sent:?}");
        assert_eq!(seen.load(Ordering::SeqCst), 0);

        let refused = SendError::Refused("alpaca: not granted".into());
        assert!(matches!(unanswered(refused), Sent::Refused(_)));
        let socket = SendError::Socket(tokio_tungstenite::tungstenite::Error::ConnectionClosed);
        assert!(matches!(unanswered(socket), Sent::Lost(_)));
    }

    /// A login's clients share one set however often they ask, and an equal
    /// identity admitted again is that login; another login gets its own.
    #[test]
    fn one_login_shares_one_set_and_another_login_gets_another() {
        let (table, one) = fixed(
            "alpaca",
            &["key"],
            &[("key", "PK-shared-0000"), ("secret", "s")],
        );
        let admit = |record, key: &str| {
            table.admit(Grant {
                plugin: "alpaca",
                record,
                identity: &["key"],
                fields: vec![
                    ("key", zeroize::Zeroizing::new(key.into())),
                    ("secret", zeroize::Zeroizing::new("s".into())),
                ],
                hosts: &["127.0.0.1"],
                reveal: &[],
            })
        };
        let (again, other) = (
            admit("again", "PK-shared-0000"),
            admit("other", "PK-shared-1111"),
        );
        let held = limits(&one);
        assert!(Arc::ptr_eq(&held, &limits(&one.clone())));
        assert!(Arc::ptr_eq(&held, &limits(&again)));
        assert!(!Arc::ptr_eq(&held, &limits(&other)));
        let labels: Vec<String> = rate_limits().into_iter().map(|(label, _)| label).collect();
        assert!(labels.contains(&"0000".to_string()), "{labels:?}");
        assert!(labels.contains(&"1111".to_string()), "{labels:?}");
    }
}
