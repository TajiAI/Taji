//! One login's GET budgets, one per asset class: a Basic key gets 5 GETs a
//! minute per class its plan does not pay for, and a paid class has no limit.
//! No answer names the plan, so a class is unlimited until its socket refuses
//! the key (every paid plan streams) or its first 429, and 5 a minute from
//! then on, for as long as a client on the login lives.
//! Every client on one login and host shares one set, process-wide.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::Duration;

use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::brokerage::egress::{Login, LoginId};
use taji_plugin::vendor::brokerage::queue::{Budget, Spend};

/// A Basic class's ceiling, measured (`plugins/massive/README.md`).
const BASIC: u32 = 5;
const MINUTE: Duration = Duration::from_secs(60);

/// The subscriptions a GET counts against. Crypto and forex are one
/// (`Currencies`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Stocks,
    Options,
    Indices,
    Currencies,
    Futures,
    Reference,
}

const CLASSES: [Class; 6] = [
    Class::Stocks,
    Class::Options,
    Class::Indices,
    Class::Currencies,
    Class::Futures,
    Class::Reference,
];

impl Class {
    /// The subscription a read of `class` counts against.
    pub(crate) fn of(class: InstrumentClass) -> Self {
        match class {
            InstrumentClass::Option => Self::Options,
            InstrumentClass::Index => Self::Indices,
            InstrumentClass::Crypto | InstrumentClass::Forex => Self::Currencies,
            InstrumentClass::Future | InstrumentClass::FutureOption => Self::Futures,
            InstrumentClass::Equity => Self::Stocks,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Stocks => "stocks",
            Self::Options => "options",
            Self::Indices => "indices",
            Self::Currencies => "currencies",
            Self::Futures => "futures",
            Self::Reference => "reference",
        }
    }

    fn classes(self) -> &'static [InstrumentClass] {
        match self {
            Self::Stocks => &[InstrumentClass::Equity],
            Self::Options => &[InstrumentClass::Option],
            Self::Indices => &[InstrumentClass::Index],
            Self::Currencies => &[InstrumentClass::Crypto, InstrumentClass::Forex],
            Self::Futures => &[InstrumentClass::Future, InstrumentClass::FutureOption],
            Self::Reference => &[],
        }
    }

    fn draws(self) -> &'static [&'static str] {
        match self {
            Self::Options => &["bars", "quotes", "trades", "chains"],
            Self::Reference => &["reference"],
            _ => &["bars", "quotes", "trades"],
        }
    }
}

/// The class a GET on `path` counts against.
pub(crate) fn class_of(path: &str) -> Class {
    let by_ticker = |rest: &str| {
        let ticker = rest.split('/').next().unwrap_or_default();
        match ticker.split_once(':').map(|(prefix, _)| prefix) {
            Some("O") => Class::Options,
            Some("I") => Class::Indices,
            Some("X" | "C") => Class::Currencies,
            _ => Class::Stocks,
        }
    };
    for prefix in [
        "/v2/aggs/ticker/",
        "/v3/trades/",
        "/v3/quotes/",
        "/v2/last/nbbo/",
    ] {
        if let Some(rest) = path.strip_prefix(prefix) {
            return by_ticker(rest);
        }
    }
    if path.starts_with("/v3/snapshot/options") {
        return Class::Options;
    }
    if path.starts_with("/v3/snapshot/indices") {
        return Class::Indices;
    }
    if let Some(rest) = path.strip_prefix("/v2/snapshot/locale/") {
        return match rest.split('/').nth(2) {
            Some("crypto" | "fx" | "forex") => Class::Currencies,
            Some("options") => Class::Options,
            Some("indices") => Class::Indices,
            _ => Class::Stocks,
        };
    }
    if path.starts_with("/futures/") {
        return Class::Futures;
    }
    if path.starts_with("/stocks/") || path.starts_with("/benzinga/") {
        return Class::Stocks;
    }
    Class::Reference
}

/// One login's budgets, one per [`Class`], and the login's label.
pub(crate) struct MassiveLimits {
    label: String,
    classes: [Arc<Budget>; 6],
}

impl MassiveLimits {
    fn new(label: String) -> Self {
        Self {
            label,
            classes: CLASSES.map(|class| Budget::unlimited(format!("massive {}", class.word()))),
        }
    }

    pub(crate) fn budget(&self, class: Class) -> &Arc<Budget> {
        &self.classes[class as usize]
    }

    /// `class`'s budget names a quota above Basic's; unlimited is unknown,
    /// not paid.
    pub(crate) fn paid(&self, class: Class) -> bool {
        self.budget(class)
            .spend()
            .quota
            .is_some_and(|quota| quota > BASIC)
    }

    /// The bar requests one reach of a `class` item sends at once: one while
    /// its class is held at Basic's 5 a minute, else 16, the hub gate's socket
    /// bound.
    pub(crate) fn reach_share(&self, class: Option<InstrumentClass>) -> usize {
        let class = class.map_or(Class::Stocks, Class::of);
        if self.budget(class).spend().quota == Some(BASIC) {
            1
        } else {
            16
        }
    }

    /// Every class's state, named by its class.
    fn spend(&self) -> Vec<Spend> {
        CLASSES
            .iter()
            .map(|class| Spend {
                classes: class.classes(),
                ..self
                    .budget(*class)
                    .spend()
                    .as_scope(class.word(), class.draws())
            })
            .collect()
    }

    /// `class` is a Basic one from now on.
    pub(crate) fn basic(&self, class: Class) {
        self.budget(class).set_quota(BASIC, MINUTE);
    }

    /// A 429: `class` is a Basic one from now on, and held for `retry_after`.
    pub(crate) fn throttled(&self, class: Class, retry_after: Duration) {
        self.basic(class);
        self.budget(class)
            .hold(tokio::time::Instant::now() + retry_after);
    }
}

/// Keyed by host and login, in memory only; a login whose last client
/// dropped leaves a dead entry the next lookup clears.
static LIMITS: LazyLock<Mutex<HashMap<Slot, Weak<MassiveLimits>>>> = LazyLock::new(Mutex::default);

/// `(base_url, login)`.
type Slot = (String, LoginId);

/// The set every client of `login` on `base_url` shares.
pub(crate) fn limits_for(base_url: &str, login: &Login) -> Arc<MassiveLimits> {
    let mut limits = LIMITS.lock().unwrap_or_else(PoisonError::into_inner);
    limits.retain(|_, held| held.strong_count() > 0);
    let slot = (base_url.to_string(), login.id().clone());
    if let Some(held) = limits.get(&slot).and_then(Weak::upgrade) {
        return held;
    }
    let fresh = Arc::new(MassiveLimits::new(login.label().to_string()));
    limits.insert(slot, Arc::downgrade(&fresh));
    fresh
}

/// Every login a live client holds, by its label (the key's last four), with
/// its classes' state.
#[must_use]
pub fn rate_limits() -> Vec<(String, Vec<Spend>)> {
    let limits = LIMITS.lock().unwrap_or_else(PoisonError::into_inner);
    (limits.values())
        .filter_map(|held| {
            let held = held.upgrade()?;
            Some((held.label.clone(), held.spend()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_plugin::vendor::brokerage::egress::Grant;
    use taji_plugin::vendor::brokerage::egress::harness::fixed;

    fn login(key: &str) -> Login {
        fixed("massive", &["key"], &[("key", key)]).1
    }

    #[test]
    fn every_scope_answers_with_its_draws() {
        let held = limits_for("http://every-scope", &login("KEY-every-scope-WXYZ"));
        held.throttled(Class::Options, Duration::from_secs(1));
        let all = rate_limits();
        let (_, scopes) = all
            .iter()
            .find(|(login, _)| login == "WXYZ")
            .expect("the key");
        let names: Vec<_> = scopes.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "stocks",
                "options",
                "indices",
                "currencies",
                "futures",
                "reference"
            ]
        );
        let options = &scopes[1];
        assert_eq!(
            (options.quota, options.basis.word()),
            (Some(BASIC), "learned")
        );
        assert!(scopes.iter().all(|s| !s.draws.is_empty()));
    }

    /// A login's clients share one set however often they are built, and an
    /// equal identity admitted again is that login; another login on the same
    /// host gets its own, and so does the same login on another host.
    #[test]
    fn one_login_shares_one_set_and_another_login_gets_another() {
        let (table, one) = fixed("massive", &["key"], &[("key", "KEY-shared-0000")]);
        let admit = |record, key: &str| {
            table.admit(Grant {
                plugin: "massive",
                record,
                identity: &["key"],
                fields: vec![("key", zeroize::Zeroizing::new(key.into()))],
                hosts: &["127.0.0.1"],
                reveal: &[],
            })
        };
        let (again, other) = (
            admit("again", "KEY-shared-0000"),
            admit("other", "KEY-shared-1111"),
        );
        let held = limits_for("http://shared", &one);
        assert!(Arc::ptr_eq(
            &held,
            &limits_for("http://shared", &one.clone())
        ));
        assert!(Arc::ptr_eq(&held, &limits_for("http://shared", &again)));
        assert!(!Arc::ptr_eq(&held, &limits_for("http://shared", &other)));
        assert!(!Arc::ptr_eq(&held, &limits_for("http://elsewhere", &one)));
    }

    #[test]
    fn class_of_names_every_adapter_path() {
        for (path, class) in [
            // lib.rs: the probe and bars.
            (
                "/v2/aggs/ticker/AAPL/range/1/minute/2026-09-25/2026-09-25",
                Class::Stocks,
            ),
            (
                "/v2/aggs/ticker/O:SPY260925C00500000/range/1/minute/a/b",
                Class::Options,
            ),
            ("/v2/aggs/ticker/I:SPX/range/1/minute/a/b", Class::Indices),
            (
                "/v2/aggs/ticker/X:BTCUSD/range/1/day/a/b",
                Class::Currencies,
            ),
            (
                "/v2/aggs/ticker/C:EURUSD/range/1/day/a/b",
                Class::Currencies,
            ),
            ("/futures/v1/aggs/ESZ6", Class::Futures),
            // products.rs.
            ("/v3/trades/AAPL", Class::Stocks),
            ("/v3/trades/O:SPY251219C00650000", Class::Options),
            ("/v3/trades/X:BTCUSD", Class::Currencies),
            ("/futures/v1/trades/MNQZ6", Class::Futures),
            ("/v3/quotes/AAPL", Class::Stocks),
            ("/v3/quotes/O:SPY251219C00650000", Class::Options),
            ("/futures/v1/quotes/MNQZ6", Class::Futures),
            ("/v2/last/nbbo/AAPL", Class::Stocks),
            (
                "/v3/snapshot/options/SPY/O:SPY251219C00650000",
                Class::Options,
            ),
            ("/v3/snapshot/options/SPY", Class::Options),
            ("/futures/v1/snapshot", Class::Futures),
            ("/v3/snapshot", Class::Reference),
            ("/v3/snapshot/indices", Class::Indices),
            ("/futures/v1/schedules", Class::Futures),
            ("/v1/marketstatus/upcoming", Class::Reference),
            ("/v3/reference/options/contracts", Class::Reference),
            (
                "/v3/reference/options/contracts/O:SPY201218C00300000",
                Class::Reference,
            ),
            ("/futures/v1/contracts", Class::Futures),
            ("/futures/v1/products", Class::Futures),
            ("/v3/reference/tickers", Class::Reference),
            ("/v3/reference/tickers/AAPL", Class::Reference),
            ("/futures/v1/market-status", Class::Futures),
            // reference.rs.
            ("/stocks/v1/dividends", Class::Stocks),
            ("/stocks/v1/splits", Class::Stocks),
            ("/vX/reference/ipos", Class::Reference),
            ("/vX/reference/tickers/AAPL/events", Class::Reference),
            ("/v2/reference/news", Class::Reference),
            ("/stocks/financials/v1/income-statements", Class::Stocks),
            ("/stocks/financials/v1/balance-sheets", Class::Stocks),
            ("/stocks/financials/v1/cash-flow-statements", Class::Stocks),
            ("/stocks/financials/v1/ratios", Class::Stocks),
            ("/stocks/v1/short-interest", Class::Stocks),
            ("/stocks/v1/short-volume", Class::Stocks),
            ("/stocks/vX/float", Class::Stocks),
            ("/benzinga/v1/earnings", Class::Stocks),
            (
                "/v2/snapshot/locale/us/markets/stocks/gainers",
                Class::Stocks,
            ),
            (
                "/v2/snapshot/locale/us/markets/stocks/tickers",
                Class::Stocks,
            ),
            (
                "/v2/snapshot/locale/us/markets/stocks/tickers/AAPL",
                Class::Stocks,
            ),
            (
                "/v2/snapshot/locale/global/markets/crypto/losers",
                Class::Currencies,
            ),
        ] {
            assert_eq!(class_of(path), class, "{path}");
        }
    }
}
