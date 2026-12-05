//! One sign-in's REST budgets (`plugins/schwab/README.md` "Transport and
//! limits"): `market` and `account` count but never refuse until a 429 holds
//! them; each account's order writes draw `schwab-orders <hash>`, 120 a
//! minute, the registration ceiling.

use std::sync::Arc;
use std::time::Duration;

use taji_plugin::vendor::brokerage::queue::{Budget, Family, Spend};

/// How long a 429 holds its budget: Schwab names no wait (no `Retry-After`).
pub const HOLD: Duration = Duration::from_secs(4);

const ORDERS_PER_MINUTE: u32 = 120;

/// The bar requests one reach sends at once. `market` refuses nothing until a
/// 429, so this is the hub gate's socket bound, 16.
pub const REACH_SHARE: usize = 16;

pub struct RateLimits {
    market: Arc<Budget>,
    account: Arc<Budget>,
    orders: Family<String>,
}

impl std::fmt::Debug for RateLimits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RateLimits").finish_non_exhaustive()
    }
}

impl Default for RateLimits {
    fn default() -> Self {
        Self {
            market: Budget::unlimited("schwab-market"),
            account: Budget::unlimited("schwab-account"),
            orders: Family::new("schwab-orders", ORDERS_PER_MINUTE, Duration::from_secs(60)),
        }
    }
}

impl RateLimits {
    /// The budget a request on `path` draws: `/marketdata/` is market, a
    /// write under `/accounts/<hash>/` that account's orders, else account.
    #[must_use]
    pub fn budget(&self, write: bool, path: &str) -> Arc<Budget> {
        if path.starts_with("/marketdata/") {
            return self.market.clone();
        }
        let hash = path
            .strip_prefix("/trader/v1/accounts/")
            .and_then(|rest| rest.split('/').next());
        match hash {
            Some(hash) if write => self.orders.budget(hash.to_string()),
            _ => self.account.clone(),
        }
    }

    /// Every scope's state and what it serves; an account's orders by the
    /// last four of its hash.
    #[must_use]
    pub fn spend(&self) -> Vec<Spend> {
        let mut all = vec![
            (self.market.spend()).as_scope("market", &["bars", "quotes", "chains", "depth"]),
            self.account.spend().as_scope("account", &["account"]),
        ];
        all.extend(self.orders.spend().into_iter().map(|spend| {
            let hash = spend.name.rsplit(' ').next().unwrap_or_default();
            let tail = &hash[hash.len().saturating_sub(4)..];
            let name = format!("orders_{tail}");
            spend.as_scope(name, &["orders"])
        }));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scope_answers_with_its_draws() {
        let limits = RateLimits::default();
        let _ = limits.budget(true, "/trader/v1/accounts/ABCD00001234/orders");
        let all = limits.spend();
        let names: Vec<_> = all.iter().map(|s| (s.name.as_str(), s.quota)).collect();
        assert_eq!(
            names,
            [
                ("market", None),
                ("account", None),
                ("orders_1234", Some(120))
            ]
        );
        assert!(all.iter().all(|s| !s.draws.is_empty()), "{all:?}");
    }
}
