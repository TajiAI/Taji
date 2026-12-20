//! What the root is told about the accounts this device has linked.
//!
//! The rows are `taji_trading::accounts`' own, read off
//! `<state_dir>/accounts/`; nothing here picks an arm.

use std::path::PathBuf;
use std::sync::Arc;

use taji_secrets::UnlockedVault;
use taji_trading::{Account, AccountConfig, TradingConfig};

/// The risk-budget presets the ticket offers (mock `trade.ticket.controls`).
/// Defaults the typed field may pass, never bounds.
pub const RISK_BUDGETS: [i64; 3] = [200, 450, 900];

/// How often the reconcile driver runs a pass per account, on top of the boot
/// pass.
const RECONCILE_CADENCE: std::time::Duration = std::time::Duration::from_secs(5);

/// Every account row this device holds, as `<state_dir>/accounts/` has them.
/// A read, never a mint: the sim row is written by the boot
/// ([`crate::trading::TradingState::boot`]) and by nothing else.
#[must_use]
pub fn accounts() -> Vec<Account> {
    taji_trading::accounts::read_all(&taji_persist::state_dir())
}

/// One root over `rows`.
///
/// `state_dir` is the app's own state root, never a subdirectory of it: each
/// venue arm reads its credential from `<state_dir>/secrets/vault.taji`, which
/// is where the link ceremonies write it.
#[must_use]
pub fn for_accounts(
    rows: &[Account],
    state_dir: PathBuf,
    vault: Option<Arc<UnlockedVault>>,
) -> TradingConfig {
    TradingConfig {
        state_dir,
        vault,
        egress: crate::entitlements::vault::egress(),
        accounts: rows
            .iter()
            .map(|row| AccountConfig {
                account: row.key(),
                arm: row.arm(),
                hash: row.hash.clone(),
                tail: row.tail.clone(),
            })
            .collect(),
        reconcile_cadence: RECONCILE_CADENCE,
        // The caller seats a carried one; a plain boot opens its own.
        carry: None,
        seat_gates: Vec::new(),
        signed_holds: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use taji_trading::{Arm, Brokerage, Env};

    /// Every row is an account of the one root, named by its id and armed on
    /// the arm the row itself states.
    #[test]
    fn every_row_becomes_an_account_of_the_one_root() {
        let dir = tempfile::tempdir().unwrap();
        let sim = taji_trading::accounts::ensure_sim(dir.path()).unwrap();
        let vault = taji_secrets::VaultHandle::open(dir.path())
            .and_then(|h| h.unlock(&taji_secrets::SecretBytes::new(b"a-test-vault".to_vec())))
            .unwrap();
        let paper = taji_trading::accounts::mint(
            dir.path(),
            Some(&vault),
            Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1EXAMPLE01",
            "",
            "alpaca",
        )
        .unwrap();
        let live = taji_trading::accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_alpaca::venue()),
            true,
            "9876",
            "",
            "alpaca-live",
        )
        .unwrap();

        let config = for_accounts(
            &[sim.clone(), paper.clone(), live.clone()],
            dir.path().to_path_buf(),
            None,
        );
        let arms: Vec<(String, Arm)> = config
            .accounts
            .iter()
            .map(|a| (a.account.clone(), a.arm))
            .collect();
        assert_eq!(
            arms,
            vec![
                (sim.key(), Arm::Sim),
                (
                    paper.key(),
                    Arm::Venue {
                        venue: taji_alpaca::venue(),
                        env: Env::Paper
                    }
                ),
                (
                    live.key(),
                    Arm::Venue {
                        venue: taji_alpaca::venue(),
                        env: Env::Live
                    }
                ),
            ]
        );
        assert_eq!(config.accounts[1].tail, "LE01");
        assert!(!paper.hash.is_empty());
        assert_eq!(config.accounts[1].hash, paper.hash);
    }

    /// The boot's own `taji_sim` row admits an option limit and a crypto limit
    /// past the gate: they rest, never `NotAllowlisted`.
    #[tokio::test]
    async fn the_sim_row_admits_an_option_and_a_crypto_limit() {
        let _vendors = crate::wire::fixture::composed();
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{
            Exec, Instrument, OptionRight, OrderIntent, OrderKind, OrderSource,
            PositionIntentEffect, Side, Tif,
        };
        let dir = tempfile::tempdir().unwrap();
        let sim = taji_trading::accounts::ensure_sim(dir.path()).unwrap();
        let mut config = for_accounts(std::slice::from_ref(&sim), dir.path().to_path_buf(), None);
        config.carry = Some(taji_trading::config::Carry::hub(
            taji_trading::hub::Hub::quiet(tokio::runtime::Handle::current()),
        ));
        let root = taji_trading::TradingRoot::boot(&config)
            .await
            .expect("the sim row boots");
        let intent = |ref_price: Decimal, kind: OrderKind| OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: sim.key(),
            source: OrderSource::Human,
            ref_price,
            ref_price_asof: taji_types::clock::now(),
            kind,
        };
        let order = |instrument, ref_price: Decimal, limit, qty, effect| {
            intent(
                ref_price,
                OrderKind::Order {
                    instrument,
                    side: Side::Buy,
                    qty,
                    entry: Some(Exec::Limit(limit)),
                    exits: Vec::new(),
                    tif: Tif::Gtc,
                    session: EquitySession::Regular,
                    notional: None,
                    effect,
                    constraints: None,
                    chase: None,
                },
            )
        };
        // The sim arm refuses an expired option on the wall clock, so the expiry is a month ahead of it.
        let expiry = taji_types::clock::now()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date()
            .saturating_add(jiff::Span::new().days(30));
        let option = order(
            Instrument::Option {
                root: "SPY".into(),
                expiry,
                strike: Decimal::new(500, 0),
                right: OptionRight::Call,
            },
            Decimal::new(250, 2),
            Decimal::new(250, 2),
            Decimal::ONE,
            Some(PositionIntentEffect::Open),
        );
        let crypto = order(
            Instrument::Crypto {
                pair: "BTC/USD".into(),
            },
            Decimal::new(60_000, 0),
            Decimal::new(50_000, 0),
            Decimal::new(1, 2),
            None,
        );
        let handle = root.handle(&sim.key()).expect("the sim row's actor");
        for order in [option, crypto] {
            let outcome = handle
                .submit_working(order.clone())
                .await
                .expect("the actor answered");
            // `taji` declares no `stadium`, so the outcome is read by its name.
            assert!(
                format!("{outcome:?}").starts_with("Accepted"),
                "{:?}: {outcome:?}",
                order.kind
            );
        }
    }
}
