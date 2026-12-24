//! `GET /read/link/rate_limits` and `/ws/live`'s `rate_limits` frame: every
//! login's rate scopes ([`taji_trading::rate_limits`]), each `Instant`
//! read as a UTC epoch second; and the rows a bars `status` names in `draws`.

use std::collections::BTreeMap;
use std::time::{Duration, UNIX_EPOCH};

use schemars::JsonSchema;
use serde::Serialize;
use taji_brokerage::queue::{LimitKind, Spend};
use taji_brokerage::{InstrumentClass, ProviderId};
use taji_trading::LoginLimits;
use taji_trading::hub::Hub;
use tokio::time::Instant;

use super::Reply;

/// Every login's rate scopes.
#[derive(Serialize, JsonSchema)]
pub struct RateLimits {
    /// One row per login holding a rate scope this run, by provider then login; a key unlinked this run stays listed until a restart.
    pub logins: Vec<LoginRateLimits>,
}

/// `/ws/live`'s `rate_limits`, compared once a second: the first lists every login, each later one only the logins whose rows changed and a login gone as its row with `limits: []`.
#[derive(Serialize, JsonSchema)]
pub struct RateLimitsChanged {
    /// `rate_limits`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "rate_limits"))]
    pub kind: &'static str,
    /// Every login on the socket's first, then those whose rows changed or went.
    pub logins: Vec<LoginRateLimits>,
}

/// One login's rate scopes.
#[derive(Clone, PartialEq, Serialize, JsonSchema)]
pub struct LoginRateLimits {
    /// The provider's wire word.
    pub provider: &'static str,
    /// A key's or app's last four, a gateway session's `host:port/client_id`, a futures venue user's name, or `process` for a scope every login shares.
    pub login: String,
    /// Empty for a keyless source.
    pub limits: Vec<RateLimit>,
}

/// A rate limit: a login's requests per window, or its open streams.
#[derive(Clone, PartialEq, Serialize, JsonSchema)]
pub struct RateLimit {
    /// The scope's own name, the vendor's word for the budget or cap (`quotes`, `orders`).
    pub name: String,
    /// `rate` (a sliding window of `window_s` seconds), `cap` (streams or symbols open at once) or `symbols` (one multiplexed stream's distinct symbols now).
    pub kind: &'static str,
    /// What the scope serves: `bars`, `quotes`, `depth`, `chains`, `orders`, `account`, ...
    pub draws: Vec<&'static str>,
    /// Requests spent in the window for a `rate`; streams or symbols open now for a `cap` or `symbols`.
    pub used: u32,
    /// `null` where nothing bounds it now.
    pub quota: Option<u32>,
    /// Seconds in a `rate` window, `null` for a `cap` or `symbols`.
    pub window_s: Option<u64>,
    /// Where the quota comes from: `venue` (a reply's counters seat it), `published` (the seeded quota), `learned` (a quota set at runtime on a scope seeded with none), `unbounded` or `failed_only` (only failed requests count).
    pub basis: &'static str,
    /// The Unix second one more request is admitted, `null` when now.
    pub frees_utc: Option<u64>,
    /// The Unix second `used` reaches 0, `null` at 0 and for a `cap` or `symbols`.
    pub clears_utc: Option<u64>,
    /// The Unix second the venue's hold (a 429) ends, else `null`.
    pub held_until_utc: Option<u64>,
    /// Writes charged past the quota, so `used` may exceed `quota`.
    pub debt: u32,
}

/// One row per login.
pub(super) fn rows(hub: Option<&Hub>) -> Vec<LoginRateLimits> {
    let wall = taji_types::clock::system_now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let now = Instant::now();
    (taji_trading::rate_limits(hub).iter())
        .map(|login| row(login, now, wall))
        .collect()
}

/// The scopes a read of `product` on an item of `class` (`None`: any) off
/// each of `providers` spends, as the route names them:
/// `{provider, login, limit}`.
/// A rate scope a bars series spends, as `GET /read/link/rate_limits` names it.
#[derive(Clone, Serialize, JsonSchema)]
pub struct Draw {
    /// The provider that answered the series.
    pub provider: &'static str,
    /// The login whose scope it spends, as the scope's row names it.
    pub login: String,
    /// The scope's name.
    pub limit: String,
}

pub(super) fn draws(
    hub: Option<&Hub>,
    providers: &[ProviderId],
    product: &str,
    class: Option<InstrumentClass>,
) -> Vec<Draw> {
    drawn(&taji_trading::rate_limits(hub), providers, product, class)
}

pub(super) fn drawn(
    logins: &[LoginLimits],
    providers: &[ProviderId],
    product: &str,
    class: Option<InstrumentClass>,
) -> Vec<Draw> {
    (providers.iter())
        .flat_map(|provider| {
            logins
                .iter()
                .filter(move |login| login.provider == *provider)
        })
        .flat_map(|login| {
            (login.limits.iter())
                .filter(|scope| scope.draws.contains(&product))
                .filter(move |scope| {
                    scope.classes.is_empty() || class.is_none_or(|c| scope.classes.contains(&c))
                })
                .map(|scope| Draw {
                    provider: login.provider.wire(),
                    login: login.login.clone(),
                    limit: scope.name.clone(),
                })
        })
        .collect()
}

pub(super) fn read(hub: Option<&Hub>) -> Reply {
    Reply::of(200, &RateLimits { logins: rows(hub) })
}

fn row(login: &LoginLimits, now: Instant, wall: Duration) -> LoginRateLimits {
    LoginRateLimits {
        provider: login.provider.wire(),
        login: login.login.clone(),
        limits: login.limits.iter().map(|s| scope(s, now, wall)).collect(),
    }
}

fn scope(s: &Spend, now: Instant, wall: Duration) -> RateLimit {
    // Rounded up: a client waiting until the second named is never early.
    let utc = |at: Option<Instant>| {
        at.map(|at| {
            let since = if at >= now {
                wall + (at - now)
            } else {
                wall.saturating_sub(now - at)
            };
            since.as_secs() + u64::from(since.subsec_nanos() > 0)
        })
    };
    RateLimit {
        name: s.name.clone(),
        kind: s.kind.word(),
        draws: s.draws.to_vec(),
        used: s.used,
        quota: s.quota,
        window_s: (s.kind == LimitKind::Rate).then_some(s.window.as_secs()),
        basis: s.basis.word(),
        frees_utc: utc(s.frees),
        clears_utc: utc(s.clears),
        held_until_utc: utc(s.held_until),
        debt: s.debt,
    }
}

/// The rows a socket last sent, by provider and login.
#[derive(Default)]
pub(super) struct Sent(BTreeMap<(&'static str, String), LoginRateLimits>);

impl Sent {
    /// The rows of `now` that differ from the last sent, and a login gone
    /// since as its row with `limits: []`; each taken as sent.
    pub(super) fn fresh(&mut self, now: Vec<LoginRateLimits>) -> Vec<LoginRateLimits> {
        let mut current: BTreeMap<_, _> = (now.into_iter())
            .map(|row| ((row.provider, row.login.clone()), row))
            .collect();
        let mut out: Vec<LoginRateLimits> = (current.iter())
            .filter(|(k, row)| self.0.get(*k) != Some(*row))
            .map(|(_, row)| row.clone())
            .collect();
        for (provider, login) in self.0.keys().filter(|k| !current.contains_key(*k)) {
            out.push(LoginRateLimits {
                provider,
                login: login.clone(),
                limits: Vec::new(),
            });
        }
        std::mem::swap(&mut self.0, &mut current);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::to_wire;
    use super::*;
    use serde_json::{Value, json};
    use taji_brokerage::queue::{Basis, Budget, Charge, Kind, admit};

    #[tokio::test(start_paused = true)]
    async fn a_row_names_every_field_in_utc_seconds() {
        let budget = Budget::new("alpaca-data", 1, Duration::from_secs(60));
        admit(Kind::Read, vec![Charge::one(&budget)]).unwrap();
        let login = LoginLimits {
            provider: taji_alpaca::provider(),
            login: "0000A".into(),
            limits: vec![
                budget.spend().as_scope("data", &["bars"]),
                Spend::cap("bar_streams", 3, 10),
            ],
        };
        let wall = Duration::from_secs(1_800_000_000);
        let got = to_wire(row(&login, Instant::now(), wall));
        assert_eq!(
            got,
            json!({
                "provider": "alpaca",
                "login": "0000A",
                "limits": [
                    {
                        "name": "data", "kind": "rate", "draws": ["bars"], "used": 1,
                        "quota": 1, "window_s": 60, "basis": "published",
                        "frees_utc": 1_800_000_060, "clears_utc": 1_800_000_060,
                        "held_until_utc": null, "debt": 0
                    },
                    {
                        "name": "bar_streams", "kind": "cap", "draws": [], "used": 3,
                        "quota": 10, "window_s": null, "basis": Basis::Published.word(),
                        "frees_utc": null, "clears_utc": null, "held_until_utc": null,
                        "debt": 0
                    }
                ]
            })
        );
    }

    /// A series' draws are each of its providers' scopes serving bars, on
    /// every login of that provider, in the providers' order.
    #[test]
    fn draws_name_each_providers_bars_scopes_as_the_route_does() {
        let budget = |name| Budget::new(name, 1, Duration::from_secs(60)).spend();
        let login = |provider, login: &str, limits| LoginLimits {
            provider,
            login: login.into(),
            limits,
        };
        let logins = [
            login(
                taji_alpaca::provider(),
                "0000A",
                vec![
                    budget("a").as_scope("data", &["bars", "quotes"]),
                    budget("b").as_scope("trading", &["orders"]),
                ],
            ),
            login(
                taji_databento::provider(),
                "process",
                vec![budget("c").as_scope("data", &["bars"])],
            ),
            login(
                taji_massive::provider(),
                "0000C",
                vec![
                    Spend {
                        classes: &[InstrumentClass::Equity],
                        ..budget("d").as_scope("stocks", &["bars"])
                    },
                    Spend {
                        classes: &[InstrumentClass::Option],
                        ..budget("e").as_scope("options", &["bars"])
                    },
                ],
            ),
        ];
        let providers = [taji_databento::provider(), taji_alpaca::provider()];
        let drawn = |providers: &[ProviderId], class| {
            serde_json::to_value(drawn(&logins, providers, "bars", class)).unwrap()
        };
        assert_eq!(
            drawn(&providers, None),
            json!([
                { "provider": "databento", "login": "process", "limit": "data" },
                { "provider": "alpaca", "login": "0000A", "limit": "data" },
            ])
        );
        let massive = |class| drawn(&[taji_massive::provider()], class);
        let limit = |name| json!({ "provider": "massive", "login": "0000C", "limit": name });
        assert_eq!(
            massive(Some(InstrumentClass::Equity)),
            json!([limit("stocks")])
        );
        assert_eq!(
            massive(Some(InstrumentClass::Option)),
            json!([limit("options")])
        );
        assert_eq!(massive(Some(InstrumentClass::Future)), json!([]));
        assert_eq!(massive(None), json!([limit("stocks"), limit("options")]));
    }

    #[test]
    fn a_socket_hears_only_what_changed_and_what_left() {
        let login = |provider, login: &str, limits| LoginRateLimits {
            provider,
            login: login.into(),
            limits,
        };
        let one = |used: u32| {
            let budget = Budget::new("data", 10, Duration::from_secs(60)).spend();
            let mut limit = scope(
                &budget.as_scope("data", &["bars"]),
                Instant::now(),
                Duration::ZERO,
            );
            limit.used = used;
            login("alpaca", "A", vec![limit])
        };
        let other = login("massive", "B", Vec::new());
        let mut sent = Sent::default();
        assert_eq!(sent.fresh(vec![one(1), other.clone()]).len(), 2);
        assert!(sent.fresh(vec![one(1), other.clone()]).is_empty());
        assert!(sent.fresh(vec![one(2), other.clone()]) == [one(2)]);
        assert!(sent.fresh(vec![one(2)]) == [other]);
        assert!(sent.fresh(vec![one(2)]).is_empty());
    }

    #[test]
    fn the_route_answers_every_login() {
        let cache = tempfile::tempdir().expect("a cache");
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let mut sources = taji_trading::hub::Vendors::builtin().seat().0;
        sources.push(std::sync::Arc::new(
            taji_databento::source::Databento::default(),
        ));
        let stream: std::sync::Arc<dyn taji_brokerage::traits::LiveStream> =
            taji_trading::hub::fake::FakeStream::new();
        let hub = Hub::sourced(
            vec![(taji_databento::provider(), stream)],
            sources,
            runtime.handle().clone(),
            taji_trading::hub::store::Store::new(cache.path().to_path_buf()),
        );
        let reply = read(Some(&hub));
        assert_eq!(reply.status, 200);
        let body: Value = serde_json::from_slice(&reply.body).unwrap();
        let logins: Vec<_> = (body["logins"].as_array().expect("logins").iter())
            .map(|login| {
                (
                    login["provider"].as_str().expect("a provider"),
                    login["login"].as_str().expect("a login"),
                    login["limits"].as_array().expect("limits").len(),
                )
            })
            .collect();
        assert_eq!(logins, [("databento", "process", 6)]);
    }
}
