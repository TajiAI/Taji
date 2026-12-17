//! The boot the paper drills share. `TradingRoot::boot` seats the hub's own
//! vendors, which outside the trading crate's tests are none, so the drill
//! registers Alpaca on a hub it carries in, as the kernel does.

use std::path::Path;
use std::sync::Arc;

use taji_plugin::vendor::{Auth, Make, Source, VenueArm};
use taji_secrets::UnlockedVault;
use taji_trading::config::Carry;
use taji_trading::hub::{Hub, Vendors};
use taji_trading::{Brokerage, TradingConfig, TradingError, TradingRoot};

fn alpaca_vendors() -> Vendors {
    let source: Make =
        Arc::new(|| Arc::new(taji_alpaca::source::Alpaca::default()) as Arc<dyn Source>);
    let mut vendors = Vendors::default();
    vendors
        .add(
            vec![source],
            vec![Arc::new(taji_alpaca::venue::Arm) as Arc<dyn VenueArm>],
            vec![Arc::new(taji_alpaca::link::Auth) as Arc<dyn Auth>],
        )
        .expect("alpaca registers");
    vendors
}

/// A vault made in `state_dir` and the hash of Alpaca paper account `number`
/// under it: the root matches the venue's listing under the vault's key, and a
/// vault that holds no paper record still reads the key off `.env`.
pub fn keyed(state_dir: &Path, number: &str) -> (Arc<UnlockedVault>, String) {
    let vault = taji_secrets::VaultHandle::open(state_dir)
        .and_then(|h| h.unlock(&taji_secrets::mint_passphrase()?))
        .expect("a vault");
    let venue = taji_alpaca::venue();
    let row = taji_trading::accounts::mint(
        state_dir,
        Some(&vault),
        Brokerage::of(venue),
        false,
        number,
        "",
        venue.wire(),
    )
    .expect("the row");
    (Arc::new(vault), row.hash)
}

/// `TradingRoot::boot` over a hub that holds Alpaca, with the process's TLS
/// provider installed first.
pub async fn boot(cfg: &TradingConfig) -> Result<Arc<TradingRoot>, TradingError> {
    taji::tls::install_provider();
    let hub = Hub::boot(cfg, tokio::runtime::Handle::current(), &alpaca_vendors());
    TradingRoot::boot(&TradingConfig {
        carry: Some(Carry::hub(hub)),
        ..cfg.clone()
    })
    .await
}
