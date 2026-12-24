//! The hub's device ceiling ([`taji_trading::hub::budget`]), and what a link
//! owes it.

use std::path::Path;

use serde_json::json;
use taji_brokerage::{CostClass, ProviderId};
pub use taji_trading::hub::budget::{DEVICE_JSON, ceiling, device_at, gate, set_device_at};

use crate::wire::Reply;

/// `link/data/link`: `link` (the vendor's look at the key) runs only once the
/// device ceiling is set, for a provider the table prices as metered. Unset,
/// it is 409 `budget_unset` and no vendor call is made.
///
/// # Errors
/// The 409.
pub fn link_gate<T>(
    state: &Path,
    provider: ProviderId,
    link: impl FnOnce() -> T,
) -> Result<T, Reply> {
    let metered =
        taji_trading::hub::bars_cap(provider).is_some_and(|cap| cap.cost == CostClass::Metered);
    if metered && device_at(state).is_none() {
        return Err(Reply::refusal_with(
            crate::wire::Code::BudgetUnset,
            "set a data budget first (link/data/budget)",
            json!({ "needs": "link/data/budget" }),
        ));
    }
    Ok(link())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use serde_json::Value;
    use taji_brokerage::ReadError;
    use taji_trading::hub::store::{Fetch, PullAsk, Store};

    #[test]
    fn an_unset_ceiling_reads_zero() {
        let state = tempfile::tempdir().expect("a temp state dir");
        assert_eq!(ceiling(state.path()), Decimal::ZERO, "never set is $0");
        set_device_at(state.path(), Decimal::new(50, 1)).expect("written");
        assert_eq!(device_at(state.path()), Some(Decimal::new(50, 1)));
        assert_eq!(ceiling(state.path()), Decimal::new(50, 1));
    }

    /// The vendor is never asked while a metered provider has no device
    /// ceiling; a free one never sees the gate; a ceiling of $0 is set.
    #[test]
    fn a_metered_link_waits_on_the_device_ceiling() {
        let _vendors = crate::wire::fixture::composed();
        let state = tempfile::tempdir().expect("a temp state dir");
        let mut asked = 0;
        let refused = link_gate(state.path(), taji_databento::provider(), || asked += 1)
            .expect_err("no device ceiling");
        assert_eq!(refused.status, 409);
        assert_eq!(
            serde_json::from_slice::<Value>(&refused.body).expect("json"),
            json!({
                "error": "budget_unset",
                "reason": "set a data budget first (link/data/budget)",
                "needs": "link/data/budget",
            })
        );
        assert_eq!(asked, 0, "the vendor was asked");
        link_gate(state.path(), taji_massive::provider(), || asked += 1).expect("free links");
        assert_eq!(asked, 1);
        set_device_at(state.path(), Decimal::ZERO).expect("written");
        link_gate(state.path(), taji_databento::provider(), || asked += 1).expect("set links");
        assert_eq!(asked, 2);
    }

    fn charged(store: &Store, costs: &[Decimal]) {
        for cost_usd in costs {
            let fetch = Fetch {
                at_utc: 1,
                from: 0,
                to: 60,
                rows: 1,
                cost_usd: *cost_usd,
            };
            store.seed_pull("trades:AAPL", &fetch).expect("charged");
        }
    }

    /// Spending exactly the ceiling is not over it: `0.1 + 0.2` as doubles would be.
    #[test]
    fn the_gate_holds_every_buy_to_the_ceiling_over_the_whole_spend() {
        let tenths = |n: i64| Decimal::new(n, 1);
        let tmp = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(tmp.path().to_path_buf());
        charged(&store, &[Decimal::from(3), Decimal::ONE]);
        let over =
            gate(&store, Decimal::TEN, tenths(70), false, None, None).expect_err("the ceiling");
        let over = serde_json::to_value(over).expect("the 402 body");
        assert_eq!(over["error"], "budget");
        assert_eq!(over["spent_usd"], "4");
        assert_eq!(over["budget_usd"], "10");
        assert_eq!(over["quote_usd"], "7");
        assert!(over["reason"].as_str().unwrap().contains("ui_open"));
        assert!(over.get("scope").is_none());
        assert_eq!(
            gate(&store, Decimal::TEN, tenths(60), true, None, None)
                .map(|(spent, _)| spent)
                .ok(),
            Some(Decimal::from(4)),
            "a quote landing on the ceiling"
        );

        let tmp = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(tmp.path().to_path_buf());
        charged(&store, &[tenths(1), tenths(2)]);
        let ceiling = tenths(3);
        assert!(
            gate(&store, ceiling, Decimal::ZERO, false, None, None).is_ok(),
            "a spend already on the ceiling"
        );
        let over = gate(&store, ceiling, Decimal::new(1, 3), false, None, None);
        assert!(
            matches!(over, Err(ReadError::Budget { spent_usd, .. }) if spent_usd == tenths(3)),
            "a thousandth over"
        );
    }

    /// Five $1 buys gated at once on the ceiling's last dollar: one passes,
    /// and what it holds keeps the rest off until its pull carries the cost,
    /// never counted twice. A quote holds nothing.
    #[test]
    fn concurrent_gates_at_the_ceiling_stay_within_it() {
        let tmp = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(tmp.path().to_path_buf());
        charged(&store, &[Decimal::from(9)]);
        let barrier = std::sync::Barrier::new(5);
        let gates: Vec<_> = std::thread::scope(|s| {
            let gating: Vec<_> = (0..5)
                .map(|_| {
                    s.spawn(|| {
                        barrier.wait();
                        gate(&store, Decimal::TEN, Decimal::ONE, false, None, None)
                    })
                })
                .collect();
            gating
                .into_iter()
                .map(|g| g.join().expect("a gate"))
                .collect()
        });
        assert_eq!(gates.iter().filter(|g| g.is_ok()).count(), 1, "{gates:?}");

        let spent = || {
            gate(&store, Decimal::from(20), Decimal::ZERO, true, None, None)
                .expect("within")
                .0
        };
        let held = gates
            .into_iter()
            .find_map(|g| g.ok()?.1)
            .expect("one reserved");
        assert_eq!(spent(), Decimal::TEN);
        let pull = PullAsk {
            at_utc: 1,
            provider: "databento",
            product: "bars",
            dataset: "bars:AAPL",
            ask: json!({}),
            cost_usd: Decimal::ONE,
        };
        let pull = store.pull_held(&pull, Some(&held)).expect("begun");
        assert_eq!(spent(), Decimal::TEN);
        drop(held);
        drop(pull);
        assert_eq!(spent(), Decimal::TEN);
        for _ in 0..2 {
            gate(&store, Decimal::from(11), Decimal::ONE, true, None, None)
                .expect("a quote holds nothing");
        }
    }
}
