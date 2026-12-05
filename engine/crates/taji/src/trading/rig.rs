//! A `TradingState` over a channel wake, and the sim row alone, for the trading tests.

use std::sync::Arc;
use std::time::Duration;

use super::{Ground, TradingState, Wake};

/// A state whose wake is a channel, as the kernel's is its event loop.
pub(super) fn waking() -> (TradingState, std::sync::mpsc::Receiver<Wake>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let vendors = crate::wire::fixture::composed().vendors().clone();
    alpaca_offline(&vendors);
    let app = TradingState {
        #[cfg(test)]
        vendors,
        wake: Some(Arc::new(move |wake| {
            let _ = tx.send(wake);
        })),
        ..TradingState::inert()
    };
    (app, rx)
}

/// `vendors` with Alpaca's source on the discard port: a pair still seats a
/// client, and nothing it sends reaches Alpaca.
pub(super) fn alpaca_offline(vendors: &taji_trading::hub::Vendors) {
    const DISCARD: &str = "http://127.0.0.1:9";
    let make: taji_plugin::vendor::Make =
        Arc::new(|| Arc::new(taji_alpaca::source::Alpaca::on_hosts(|_| DISCARD, DISCARD)));
    vendors
        .swap(&[taji_alpaca::source::FACTS.id], vec![make])
        .expect("Alpaca's source swaps");
}

/// The sim row alone, no vault.
pub(super) fn sim_only(dir: &std::path::Path) -> impl Fn() -> Ground + use<> {
    let sim = taji_trading::accounts::ensure_sim(dir).expect("the sim row");
    let dir = dir.to_path_buf();
    move || Ground {
        rows: vec![sim.clone()],
        state_dir: dir.clone(),
        vault: None,
        read: Duration::ZERO,
    }
}
