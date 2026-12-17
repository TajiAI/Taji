//! The rate budgets of one TradeStation sign-in (API key × user): one
//! [`RateLimits`] per sign-in, shared by every client off it.
//!
//! Each request names its op ([`op`], read off its URL). The server names the
//! resource an op counts against in `x-ratelimit-resource`, with that
//! resource's limit, period, remaining and seconds to reset; until a reply has,
//! the op charges a provisional budget seeded from the published table
//! ([`seed`]). Both are per host: SIM's replies name `sim-` resources, so
//! neither host charges the other's. Every vendor window is rolling with
//! continuous refill, and so is every budget here. Minute bars also draw on the per-user bar credits, and
//! the depth, option and brokerage streams on concurrency caps.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::http::Env;
use crate::quotes::MAX_CONCURRENT_SPREAD_STREAMS;
use taji_plugin::vendor::brokerage::queue::{
    self, Admitted, Budget, Cap, Charge, Held, Kind, Spend,
};

/// One server-reported rate-limit state, as of a response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub resource: String,
    pub limit: Option<u64>,
    pub remaining: Option<u64>,
    pub period_secs: Option<u64>,
    /// Seconds until the window is whole again.
    pub reset_secs: Option<u64>,
}

impl Observation {
    /// Extract from response headers. Absent headers are `None` rather than
    /// zero: "the server did not say" and "the server said none left" are
    /// opposite facts.
    #[must_use]
    pub fn from_headers(h: &reqwest::header::HeaderMap) -> Option<Self> {
        let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let num = |k: &str| get(k).and_then(|v| v.parse::<u64>().ok());
        let resource = get("x-ratelimit-resource")?;
        Some(Self {
            resource,
            limit: num("x-ratelimit-limit"),
            remaining: num("x-ratelimit-remaining"),
            period_secs: num("x-ratelimit-period"),
            reset_secs: num("x-ratelimit-reset"),
        })
    }

    /// Fraction of the window consumed, when both ends are known.
    #[must_use]
    pub fn used_fraction(&self) -> Option<f64> {
        match (self.limit, self.remaining) {
            (Some(l), Some(r)) if l > 0 => Some((l.saturating_sub(r)) as f64 / l as f64),
            _ => None,
        }
    }
}

/// The op a request is, by its path: the key a budget is found by until the
/// server names the resource.
#[must_use]
pub fn op(write: bool, url: &str) -> &'static str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = rest.split_once('/').map_or("", |(_, path)| path);
    let path = path.split(['?', '#']).next().unwrap_or("");
    let s: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    match s.as_slice() {
        ["v3", "orderexecution", "routes"] if !write => "routes",
        ["v3", "orderexecution", ..] => "orderexecution",
        ["v3", "brokerage", "accounts"] => "accounts",
        ["v3", "brokerage", "accounts", _, "balances"] => "balances",
        ["v3", "brokerage", "accounts", _, "positions"] => "positions",
        ["v3", "brokerage", "accounts", _, "orders"] => "orders",
        ["v3", "brokerage", "accounts", _, "orders", _] => "orders-by-id",
        ["v3", "brokerage", "accounts", _, "historicalorders", ..] => "historicalorders",
        ["v3", "brokerage", "stream", "accounts", _, "orders"] => "stream-orders",
        ["v3", "brokerage", "stream", "accounts", _, "orders", _] => "stream-orders-by-id",
        ["v3", "brokerage", "stream", "accounts", _, "positions"] => "stream-positions",
        ["v3", "brokerage", "stream", "accounts", _, "positiongroups"] => "stream-positiongroups",
        ["v3", "brokerage", "positiongroups", "groups", ..] => "positiongroups-ops",
        ["v3", "marketdata", "quotes", ..] => "quotes",
        ["v3", "marketdata", "barcharts", ..] => "barcharts",
        ["v3", "marketdata", "stream", "barcharts", ..] => "stream-barcharts",
        ["v3", "marketdata", "stream", "quotes", ..] => "stream-quotes",
        ["v3", "marketdata", "stream", "options", "quotes", ..] => "stream-option-quotes",
        ["v3", "marketdata", "stream", "options", "chains", ..] => "stream-option-chains",
        ["v3", "marketdata", "stream", "marketdepth", ..] => "stream-marketdepth",
        ["v3", "marketdata", "options", "expirations", ..] => "options-expirations",
        ["v3", "marketdata", "options", "strikes", ..] => "options-strikes",
        ["v3", "marketdata", "options", "spreadtypes", ..] => "options-spreadtypes",
        ["v3", "marketdata", "options", "riskreward", ..] => "options-riskreward",
        ["v3", "marketdata", "symbols", ..] => "symbols",
        ["v3", "marketdata", "symbollists", "cryptopairs", ..] => "cryptopairs",
        _ => crate::v2::op(url).unwrap_or("other"),
    }
}

/// The published quota an op charges before its first reply names it
/// (`api.tradestation.com/docs/fundamentals/rate-limiting`); `None` is
/// unpublished, so unlimited until then.
#[must_use]
pub fn seed(op: &str) -> Option<(u32, Duration)> {
    match op {
        "accounts" | "balances" | "positions" | "orders" | "orders-by-id" | "historicalorders" => {
            Some((320, Duration::from_secs(300)))
        }
        "stream-positiongroups" | "positiongroups-ops" => Some((320, Duration::from_secs(300))),
        "quotes" | "barcharts" | "stream-barcharts" | "stream-quotes" | "stream-tickbars" => {
            Some((500, Duration::from_secs(300)))
        }
        "stream-marketdepth" => Some((30, Duration::from_secs(60))),
        o if o.starts_with("options-") => Some((90, Duration::from_secs(60))),
        _ => None,
    }
}

/// The concurrency cap a stream open takes, and its published size.
fn cap_of(op: &str) -> Option<(&'static str, u32)> {
    match op {
        "stream-marketdepth" => Some(("marketdepth", 10)),
        "stream-option-quotes" => Some(("option-quotes", MAX_CONCURRENT_SPREAD_STREAMS as u32)),
        "stream-option-chains" => Some(("option-chains", MAX_CONCURRENT_SPREAD_STREAMS as u32)),
        "stream-orders" => Some(("orders", 40)),
        "stream-orders-by-id" => Some(("orders-by-id", 40)),
        "stream-positions" => Some(("positions", 40)),
        "stream-positiongroups" => Some(("positiongroups", 40)),
        _ => None,
    }
}

/// 200 bar credits a minute for each user, held in hundredths of a credit.
const CREDITS: u32 = 20_000;

/// The bar requests one reach sends at once: a tenth of the minute's
/// credits, 20.
pub const REACH_SHARE: usize = (CREDITS / 100 / 10) as usize;

/// A 429 that names no reset holds its resource this long.
const UNNAMED_RESET: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Learned {
    /// A host's op → the resource its replies named.
    named: HashMap<(Env, &'static str), String>,
    /// By the resource a reply named.
    budgets: HashMap<String, Arc<Budget>>,
    /// A host's op no reply has named yet.
    provisional: HashMap<(Env, &'static str), Arc<Budget>>,
}

/// One sign-in's budgets, caps and bar credits.
pub struct RateLimits {
    learned: Mutex<Learned>,
    credits: Arc<Budget>,
    caps: HashMap<&'static str, Arc<Cap>>,
    /// A bulk backfill's own ceiling, charged by every request; its client
    /// waits out a refusal instead of answering it.
    bulk: Option<Arc<Budget>>,
}

impl Default for RateLimits {
    fn default() -> Self {
        Self::new()
    }
}

impl RateLimits {
    #[must_use]
    pub fn new() -> Self {
        let caps = [
            "stream-marketdepth",
            "stream-option-quotes",
            "stream-option-chains",
            "stream-orders",
            "stream-orders-by-id",
            "stream-positions",
            "stream-positiongroups",
        ]
        .into_iter()
        .filter_map(|op| cap_of(op).map(|(name, n)| (op, Cap::new(name, n))))
        .collect();
        Self {
            learned: Mutex::new(Learned::default()),
            credits: Budget::new("bar-credits", CREDITS, Duration::from_secs(60)),
            caps,
            bulk: None,
        }
    }

    /// A bulk backfill's set: every request also charges at most `quota` per
    /// rolling `window` (zero raised to one, so a ceiling never reads as none),
    /// and its client waits for a refusal's release. Never for a kernel caller.
    #[must_use]
    pub fn bulk(quota: u32, window: Duration) -> Self {
        Self {
            bulk: Some(Budget::new(
                "bulk",
                quota.max(1),
                window.max(Duration::from_millis(1)),
            )),
            ..Self::new()
        }
    }

    /// The bulk ceiling, `(quota, window)`, when this set is a backfill's.
    #[must_use]
    pub fn bulk_ceiling(&self) -> Option<(u32, Duration)> {
        let spend = self.bulk.as_ref()?.spend();
        Some((spend.quota?, spend.window))
    }

    fn learned(&self) -> std::sync::MutexGuard<'_, Learned> {
        self.learned.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The budget `op` charges on `env`'s host: its named resource's once a
    /// reply has said, else a provisional one, named as the op (`sim-` on
    /// SIM, as the vendor spells its resources).
    #[must_use]
    pub fn budget_for(&self, env: Env, op: &'static str) -> Arc<Budget> {
        let mut learned = self.learned();
        if let Some(resource) = learned.named.get(&(env, op)) {
            return learned.budgets[resource].clone();
        }
        learned
            .provisional
            .entry((env, op))
            .or_insert_with(|| {
                let name = match env {
                    Env::Live => op.to_string(),
                    Env::Sim => format!("sim-{op}"),
                };
                match seed(op) {
                    Some((quota, window)) => Budget::new(name, quota, window),
                    None => Budget::unlimited(name),
                }
            })
            .clone()
    }

    /// The cap a stream open of `op` takes, if any.
    #[must_use]
    pub fn cap_for(&self, op: &str) -> Option<&Arc<Cap>> {
        self.caps.get(op)
    }

    /// Charge one request of `op` costing `credits` hundredths of a bar
    /// credit, never waiting: see [`queue::admit`].
    pub fn admit(
        &self,
        kind: Kind,
        env: Env,
        op: &'static str,
        credits: u32,
    ) -> Result<Admitted, Held> {
        let mut charges = vec![Charge::one(&self.budget_for(env, op))];
        if credits > 0 {
            charges.push(Charge {
                budget: self.credits.clone(),
                cost: credits,
            });
        }
        if let Some(bulk) = &self.bulk {
            charges.push(Charge::one(bulk));
        }
        queue::admit(kind, charges)
    }

    /// Whether a client on this set waits out a refusal.
    #[must_use]
    pub fn waits(&self) -> bool {
        self.bulk.is_some()
    }

    /// Fold one reply's headers in: learn the op's resource, take its quota
    /// and counter, and on a 429 hold it until the server's reset. Answers the
    /// refusal a 429 naming its resource is; a bare 429 (no `x-ratelimit-*`)
    /// holds the op's budget but answers nothing, since a proxy's 429 could
    /// follow a landed order and the caller must read its outcome as unknown.
    pub fn reply(
        &self,
        env: Env,
        op: &'static str,
        status: u16,
        headers: &reqwest::header::HeaderMap,
    ) -> Option<Held> {
        if let (Some(cap), Some(limit)) = (
            self.caps.get(op),
            headers
                .get("x-concurrency-limit")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u32>().ok()),
        ) {
            cap.set_cap(limit);
        }
        let obs = Observation::from_headers(headers);
        let budget = match &obs {
            Some(obs) => self.learn(env, op, obs),
            None => self.budget_for(env, op),
        };
        let reset = obs
            .as_ref()
            .and_then(|o| o.reset_secs)
            .map(Duration::from_secs);
        if let (Some(remaining), Some(reset)) = (obs.as_ref().and_then(|o| o.remaining), reset) {
            budget.observe(u32::try_from(remaining).unwrap_or(u32::MAX), reset);
        }
        if status != 429 {
            return None;
        }
        let until = tokio::time::Instant::now() + reset.unwrap_or(UNNAMED_RESET);
        budget.hold(until);
        obs.is_some().then(|| {
            log::warn!(
                "tradestation 429 on {}: held until its reset",
                budget.name()
            );
            Held {
                budget: budget.name().to_string(),
                until,
            }
        })
    }

    fn learn(&self, env: Env, op: &'static str, obs: &Observation) -> Arc<Budget> {
        let quota = obs
            .limit
            .zip(obs.period_secs)
            .map(|(l, p)| (u32::try_from(l).unwrap_or(u32::MAX), Duration::from_secs(p)));
        let mut learned = self.learned();
        learned.named.insert((env, op), obs.resource.clone());
        // The provisional budget's charges were requests against this resource.
        let provisional = learned.provisional.remove(&(env, op));
        let budget = learned
            .budgets
            .entry(obs.resource.clone())
            .or_insert_with(|| {
                match quota {
                    Some((limit, period)) => log::info!(
                        "tradestation resource {} ({op}): {limit} per {}s",
                        obs.resource,
                        period.as_secs()
                    ),
                    None => log::info!("tradestation resource {} ({op})", obs.resource),
                }
                Budget::unlimited(obs.resource.clone())
            })
            .clone();
        if let Some(provisional) = provisional {
            budget.absorb(&provisional);
        }
        if let Some((limit, period)) = quota {
            budget.set_quota(limit, period);
        }
        budget
    }

    /// Every scope's state and what it serves: each resource (a host's op
    /// until a reply names it, [`Self::budget_for`]), the bar credits, the stream caps and the bulk
    /// ceiling.
    #[must_use]
    pub fn spend(&self) -> Vec<Spend> {
        let learned = self.learned();
        let mut all: Vec<Spend> = (learned.budgets.iter())
            .map(|(resource, b)| {
                let op = (learned.named.iter())
                    .find(|(_, named)| *named == resource)
                    .map_or(resource.as_str(), |((_, op), _)| op);
                b.spend().as_scope(resource.clone(), draws(op))
            })
            .chain(
                (learned.provisional.iter())
                    .map(|((_, op), b)| b.spend().as_scope(b.name().to_string(), draws(op))),
            )
            .collect();
        drop(learned);
        all.push(self.credits.spend().as_scope("bar_credits", &["bars"]));
        all.extend((self.caps.iter()).map(|(op, cap)| {
            let spend = cap.spend();
            let name = format!("{}_streams", spend.name);
            spend.as_scope(name, draws(op))
        }));
        all.extend(
            self.bulk
                .iter()
                .map(|b| b.spend().as_scope("bulk", &["bars"])),
        );
        all
    }
}

/// What a request of `op` serves.
fn draws(op: &str) -> &'static [&'static str] {
    match op {
        "orderexecution" | "routes" | "stream-orders" | "stream-orders-by-id" => &["orders"],
        "accounts"
        | "balances"
        | "positions"
        | "orders"
        | "orders-by-id"
        | "historicalorders"
        | "stream-positions"
        | "stream-positiongroups"
        | "positiongroups-ops" => &["account"],
        "quotes" | "stream-quotes" => &["quotes"],
        "barcharts" | "stream-barcharts" | "stream-tickbars" => &["bars"],
        "stream-marketdepth" => &["depth"],
        o if o.starts_with("options-") || o.starts_with("stream-option") => &["chains"],
        _ => &["reference"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::{HeaderMap, HeaderValue};

    fn headers(resource: &str, limit: &str, remaining: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(
            "x-ratelimit-resource",
            HeaderValue::from_str(resource).unwrap(),
        );
        h.insert("x-ratelimit-limit", HeaderValue::from_str(limit).unwrap());
        h.insert(
            "x-ratelimit-remaining",
            HeaderValue::from_str(remaining).unwrap(),
        );
        h.insert("x-ratelimit-period", HeaderValue::from_static("300"));
        h.insert("x-ratelimit-reset", HeaderValue::from_static("30"));
        h
    }

    fn read(limits: &RateLimits, op: &'static str) -> Result<Admitted, Held> {
        limits.admit(Kind::Read, Env::Live, op, 0)
    }

    #[test]
    fn every_scope_answers_with_its_draws() {
        let limits = RateLimits::new();
        read(&limits, "barcharts").unwrap();
        limits.reply(
            Env::Live,
            "orderexecution",
            200,
            &headers("orders-resource", "100", "99"),
        );
        let all = limits.spend();
        let find = |name: &str| all.iter().find(|s| s.name == name).cloned();
        assert_eq!(find("barcharts").map(|s| s.draws), Some(&["bars"][..]));
        assert_eq!(
            find("orders-resource").map(|s| s.draws),
            Some(&["orders"][..])
        );
        assert_eq!(find("bar_credits").map(|s| s.quota), Some(Some(CREDITS)));
        let depth = find("marketdepth_streams").expect("each cap is a scope");
        assert_eq!(
            (depth.kind, depth.quota, depth.draws),
            (queue::LimitKind::Cap, Some(10), &["depth"][..])
        );
    }

    #[test]
    fn the_observed_barcharts_headers_parse() {
        let o = Observation::from_headers(&headers("barcharts", "500", "499")).unwrap();
        assert_eq!(o.resource, "barcharts");
        assert_eq!(o.limit, Some(500));
        assert_eq!(o.remaining, Some(499));
        assert_eq!(o.period_secs, Some(300));
        assert_eq!(o.reset_secs, Some(30));
        assert!((o.used_fraction().unwrap() - 0.002).abs() < 1e-9);
    }

    #[test]
    fn a_response_without_rate_headers_yields_nothing_rather_than_zeros() {
        assert!(Observation::from_headers(&HeaderMap::new()).is_none());
    }

    #[test]
    fn absent_and_exhausted_are_distinguishable() {
        let mut h = HeaderMap::new();
        h.insert(
            "x-ratelimit-resource",
            HeaderValue::from_static("barcharts"),
        );
        let o = Observation::from_headers(&h).unwrap();
        assert_eq!(o.remaining, None, "silence must not read as exhaustion");
        assert!(o.used_fraction().is_none());
    }

    #[test]
    fn every_send_site_url_names_its_op() {
        let b = "https://sim-api.tradestation.com";
        for (write, url, want) in [
            (false, "/v3/brokerage/accounts", "accounts"),
            (false, "/v3/brokerage/accounts/1,2/balances", "balances"),
            (false, "/v3/brokerage/accounts/1/orders", "orders"),
            (
                false,
                "/v3/brokerage/accounts/1/orders/9,10",
                "orders-by-id",
            ),
            (
                false,
                "/v3/brokerage/accounts/1/historicalorders?since=2026-01-01",
                "historicalorders",
            ),
            (
                false,
                "/v3/brokerage/stream/accounts/1/positions",
                "stream-positions",
            ),
            (
                false,
                "/v3/brokerage/stream/accounts/1/positiongroups?grouptype=custom",
                "stream-positiongroups",
            ),
            (
                true,
                "/v3/brokerage/positiongroups/groups/split",
                "positiongroups-ops",
            ),
            (
                false,
                "/v3/marketdata/barcharts/NQU26?interval=1",
                "barcharts",
            ),
            (
                false,
                "/v3/marketdata/stream/barcharts/NQU26?x=1",
                "stream-barcharts",
            ),
            (
                false,
                "/v3/marketdata/stream/options/quotes?legs[0]",
                "stream-option-quotes",
            ),
            (
                false,
                "/v3/marketdata/stream/marketdepth/aggregates/AAPL",
                "stream-marketdepth",
            ),
            (
                true,
                "/v3/marketdata/options/riskreward",
                "options-riskreward",
            ),
            (false, "/v3/orderexecution/routes", "routes"),
            (true, "/v3/orderexecution/orders/1", "orderexecution"),
            (
                false,
                "/v3/marketdata/symbollists/cryptopairs/symbolnames",
                "cryptopairs",
            ),
        ] {
            assert_eq!(op(write, &format!("{b}{url}")), want, "{url}");
        }
        assert_eq!(
            op(false, &crate::v2::tickbars_url(b, "AAPL")),
            "stream-tickbars"
        );
    }

    #[test]
    fn an_op_charges_its_seed_until_the_server_names_it() {
        let limits = RateLimits::new();
        for _ in 0..320 {
            read(&limits, "positions").unwrap();
        }
        assert_eq!(
            read(&limits, "positions").err().map(|h| h.budget),
            Some("positions".into()),
            "the seed is 320 per 5 min"
        );
        limits.reply(
            Env::Live,
            "positions",
            200,
            &headers("brokerage-positions", "400", "50"),
        );
        let named = limits.budget_for(Env::Live, "positions");
        assert_eq!(named.spend().name, "brokerage-positions");
        assert_eq!(named.spend().quota, Some(400));
        read(&limits, "positions").expect("the server's counter says 50 left");
    }

    /// The vendor publishes only a concurrency cap for the option-quote
    /// stream, so its opens are charged no per-interval budget.
    #[test]
    fn the_option_quote_stream_opens_are_bounded_by_its_cap_alone() {
        let limits = RateLimits::new();
        for _ in 0..600 {
            read(&limits, "stream-option-quotes").expect("no published open budget");
        }
    }

    #[test]
    fn two_ops_under_one_resource_share_a_budget() {
        let limits = RateLimits::new();
        limits.reply(
            Env::Live,
            "orders",
            200,
            &headers("order-details", "2", "2"),
        );
        limits.reply(
            Env::Live,
            "orders-by-id",
            200,
            &headers("order-details", "2", "2"),
        );
        assert!(Arc::ptr_eq(
            &limits.budget_for(Env::Live, "orders"),
            &limits.budget_for(Env::Live, "orders-by-id")
        ));
        read(&limits, "orders").unwrap();
        read(&limits, "orders-by-id").unwrap();
        assert_eq!(
            read(&limits, "orders").err().map(|h| h.budget),
            Some("order-details".into())
        );
    }

    /// One sign-in serves both hosts, whose replies name different resources
    /// for one op: a shared budget would let a SIM row's spending refuse a live read.
    #[test]
    fn sim_and_live_never_charge_each_other() {
        let limits = RateLimits::new();
        limits.reply(
            Env::Sim,
            "accounts",
            200,
            &headers("sim-get-accounts", "320", "0"),
        );
        assert_eq!(
            limits
                .admit(Kind::Read, Env::Sim, "accounts", 0)
                .err()
                .map(|h| h.budget),
            Some("sim-get-accounts".into())
        );
        limits
            .admit(Kind::Read, Env::Live, "accounts", 0)
            .expect("live charges its own budget");
        limits.reply(
            Env::Live,
            "accounts",
            200,
            &headers("get-accounts", "320", "300"),
        );
        assert!(
            limits.admit(Kind::Read, Env::Sim, "accounts", 0).is_err(),
            "a live reply does not re-point SIM's op"
        );
    }

    #[test]
    fn an_unpublished_budget_is_unlimited_until_its_first_reply() {
        let limits = RateLimits::new();
        for _ in 0..10_000 {
            read(&limits, "symbols").unwrap();
        }
        limits.reply(Env::Live, "symbols", 200, &headers("symbols", "100", "0"));
        assert_eq!(
            read(&limits, "symbols").err().map(|h| h.budget),
            Some("symbols".into())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_429_holds_the_named_resource_only() {
        let limits = RateLimits::new();
        let held = limits
            .reply(Env::Live, "quotes", 429, &headers("quotes", "500", "0"))
            .expect("a 429 is a refusal");
        assert_eq!(held.budget, "quotes");
        assert_eq!(
            held.until,
            tokio::time::Instant::now() + Duration::from_secs(30)
        );
        assert!(read(&limits, "quotes").is_err());
        assert!(
            limits.admit(Kind::Write, Env::Live, "quotes", 0).is_err(),
            "a hold refuses writes too"
        );
        read(&limits, "barcharts").expect("another resource is not held");
        tokio::time::sleep(Duration::from_secs(30)).await;
        read(&limits, "quotes").expect("the reset passed");
    }

    #[tokio::test(start_paused = true)]
    async fn a_bare_429_holds_the_op_but_is_no_refusal() {
        let limits = RateLimits::new();
        assert!(
            limits
                .reply(Env::Live, "orderexecution", 429, &HeaderMap::new())
                .is_none(),
            "a 429 of unknown origin is the caller's to classify"
        );
        assert!(
            limits
                .admit(Kind::Write, Env::Live, "orderexecution", 0)
                .is_err()
        );
        tokio::time::sleep(UNNAMED_RESET).await;
        limits
            .admit(Kind::Write, Env::Live, "orderexecution", 0)
            .expect("the unnamed reset passed");
    }

    #[test]
    fn a_named_budget_keeps_the_provisional_charges() {
        let limits = RateLimits::new();
        for _ in 0..5 {
            read(&limits, "positions").unwrap();
        }
        let mut h = HeaderMap::new();
        h.insert(
            "x-ratelimit-resource",
            HeaderValue::from_static("brokerage-positions"),
        );
        h.insert("x-ratelimit-limit", HeaderValue::from_static("400"));
        h.insert("x-ratelimit-period", HeaderValue::from_static("300"));
        limits.reply(Env::Live, "positions", 200, &h);
        assert_eq!(limits.budget_for(Env::Live, "positions").spend().used, 5);
        assert!(
            limits.spend().iter().all(|s| s.name != "positions"),
            "the provisional budget is listed once, as the named one"
        );
    }

    #[test]
    fn a_4xx_reply_is_charged() {
        let limits = RateLimits::new();
        let admitted = read(&limits, "barcharts").unwrap();
        assert!(
            limits
                .reply(Env::Live, "barcharts", 400, &HeaderMap::new())
                .is_none()
        );
        admitted.settle(true);
        assert_eq!(limits.budget_for(Env::Live, "barcharts").spend().used, 1);
    }

    #[test]
    fn the_cap_refuses_the_eleventh_marketdepth_stream() {
        let limits = RateLimits::new();
        let cap = limits.cap_for("stream-marketdepth").unwrap();
        let open: Vec<_> = (0..10).map(|_| cap.open().unwrap()).collect();
        let full = cap.open().err().expect("the eleventh");
        assert_eq!((full.cap.as_str(), full.limit), ("marketdepth", 10));
        drop(open);
        let mut h = HeaderMap::new();
        h.insert("x-concurrency-limit", HeaderValue::from_static("1"));
        limits.reply(Env::Live, "stream-marketdepth", 200, &h);
        let _one = cap.open().unwrap();
        assert!(cap.open().is_err(), "x-concurrency-limit sets the cap");
    }

    #[test]
    fn the_position_group_stream_is_320_per_5_minutes_and_40_at_once() {
        let limits = RateLimits::new();
        assert_eq!(
            seed("stream-positiongroups"),
            Some((320, Duration::from_secs(300)))
        );
        let cap = limits.cap_for("stream-positiongroups").unwrap();
        let open: Vec<_> = (0..40).map(|_| cap.open().unwrap()).collect();
        let full = cap.open().err().expect("the forty-first");
        assert_eq!((full.cap.as_str(), full.limit), ("positiongroups", 40));
        drop(open);
    }

    #[test]
    fn the_position_group_operations_are_320_per_5_minutes() {
        assert_eq!(
            seed("positiongroups-ops"),
            Some((320, Duration::from_secs(300)))
        );
        for tail in ["", "/split", "/merge"] {
            let url = format!(
                "https://sim-api.tradestation.com/v3/brokerage/positiongroups/groups{tail}"
            );
            assert_eq!(op(true, &url), "positiongroups-ops", "{tail}");
        }
    }

    /// Option quote and chain streams are capped at the one constant, per
    /// sign-in: the stream past it is refused and the open ones are unaffected.
    #[test]
    fn the_cap_refuses_the_option_stream_past_the_constant() {
        let limits = RateLimits::new();
        for op in ["stream-option-quotes", "stream-option-chains"] {
            let cap = limits.cap_for(op).unwrap();
            let open: Vec<_> = (0..MAX_CONCURRENT_SPREAD_STREAMS)
                .map(|_| cap.open().unwrap())
                .collect();
            let full = cap.full().expect("every place is taken");
            assert_eq!(full.limit as usize, MAX_CONCURRENT_SPREAD_STREAMS);
            assert!(cap.open().is_err());
            drop(open);
            assert!(cap.full().is_none());
        }
        assert!(
            RateLimits::new()
                .cap_for("stream-option-chains")
                .unwrap()
                .full()
                .is_none()
        );
    }

    #[test]
    fn a_bulk_set_charges_its_ceiling_on_every_op() {
        let limits = RateLimits::bulk(2, Duration::from_secs(300));
        assert!(limits.waits());
        read(&limits, "barcharts").unwrap();
        read(&limits, "symbols").unwrap();
        assert_eq!(
            read(&limits, "quotes").err().map(|h| h.budget),
            Some("bulk".into())
        );
        assert_eq!(
            RateLimits::bulk(0, Duration::ZERO).bulk_ceiling(),
            Some((1, Duration::from_millis(1))),
            "zero is raised, never read as no ceiling"
        );
    }
}
