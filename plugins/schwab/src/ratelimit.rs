//! One sign-in's REST budgets (`plugins/schwab/README.md` "Transport and
//! limits"): `market` and `account` count but never refuse until a 429 holds
//! them; each account's order writes draw `schwab-orders <hash>`, 120 a
//! minute, the registration ceiling. A preview's 429 holds the account's
//! previews and orders, never its cancels.

use std::sync::Arc;
use std::time::Duration;

use reqwest::Method;
use taji_plugin::vendor::brokerage::queue::{Budget, Charge, Family, Spend};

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
    /// Held by a preview's 429: what a cancel, which draws `orders` alone, passes.
    previews: Family<String>,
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
            previews: Family::new(
                "schwab-previews",
                ORDERS_PER_MINUTE,
                Duration::from_secs(60),
            ),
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
        match hash_of(path) {
            Some(hash) if write => self.orders.budget(hash.to_string()),
            _ => self.account.clone(),
        }
    }

    /// What `method` on `path` is admitted on, and the budget its 429 holds.
    #[must_use]
    pub fn draw(&self, method: &Method, path: &str) -> (Vec<Charge>, Arc<Budget>) {
        let write = *method != Method::GET;
        let own = self.budget(write, path);
        let mut charges = vec![Charge::one(&own)];
        match hash_of(path) {
            Some(hash) if write && *method != Method::DELETE => {
                let previews = self.previews.budget(hash.to_string());
                charges.push(Charge::one(&previews));
                let held = if path.ends_with("/previewOrder") {
                    previews
                } else {
                    own
                };
                (charges, held)
            }
            _ => (charges, own),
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
        all.extend(self.orders.spend().into_iter().map(|mut spend| {
            let hash = spend.name.rsplit(' ').next().unwrap_or_default();
            // An order waits out a preview's hold too.
            let previews = self.previews.budget(hash.to_string()).spend();
            spend.held_until = spend.held_until.max(previews.held_until);
            spend.frees = spend.frees.max(previews.frees);
            let tail = &hash[hash.len().saturating_sub(4)..];
            let name = format!("orders_{tail}");
            spend.as_scope(name, &["orders"])
        }));
        all
    }
}

/// The account hash a trader path names.
fn hash_of(path: &str) -> Option<&str> {
    path.strip_prefix("/trader/v1/accounts/")
        .and_then(|rest| rest.split('/').next())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Market data draws one budget, the trader API another, and an account's order writes its
    /// own, which reads as a scope under the last four of the hash.
    #[test]
    fn each_path_draws_its_budget_and_each_budget_answers_as_a_scope() {
        let limits = RateLimits::default();
        let name = |write, path| limits.budget(write, path).name().to_string();
        assert_eq!(name(false, "/marketdata/v1/pricehistory"), "schwab-market");
        assert_eq!(
            name(false, "/trader/v1/accounts/ABCD00001234/orders"),
            "schwab-account"
        );
        assert_eq!(name(false, "/trader/v1/userPreference"), "schwab-account");
        assert_eq!(
            name(true, "/trader/v1/accounts/ABCD00001234/orders/7"),
            "schwab-orders ABCD00001234"
        );
        assert_eq!(
            name(true, "/trader/v1/accounts/ABCD00001234/previewOrder"),
            "schwab-orders ABCD00001234"
        );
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
