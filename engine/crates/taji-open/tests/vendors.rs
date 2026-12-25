//! Every provider a read may name has a source in the kernel, and a hub
//! over them a gate for each: a vendor moved out of the kernel's crate and
//! left out of [`taji_open::kernel`] would leave its reads silently
//! unanswered. A moved vendor links where it linked in the kernel's crate.

mod composed;

use std::sync::Arc;
use std::time::Duration;

use taji_brokerage::ProviderId;
use taji_brokerage::data_request::CostClass;
use taji_brokerage::egress::Egress;
use taji_plugin::vendor::Plan;
use taji_secrets::{SecretBytes, VaultHandle};
use taji_trading::TradingConfig;
use taji_trading::hub::{Hub, capped, fake};

/// Every provider with a bars row once the kernel is composed, in
/// `capped`'s order.
const CAPPED: [&str; 18] = [
    "alpaca",
    "tradestation",
    "databento",
    "robinhood-agentic",
    "massive",
    "unusual-whales",
    "fmp",
    "ibkr",
    "schwab",
    "tradovate",
    "edgar",
    "fred",
    "yahoo",
    "cboe-daily",
    "ssga",
    "coinbase",
    "kraken",
    "bitstamp",
];

#[test]
fn every_provider_has_a_source_in_opens_kernel() {
    let state = tempfile::tempdir().expect("a state dir");
    let (sources, _) = composed::vendors(state.path()).seat();
    let mut held: Vec<&str> = sources.iter().map(|source| source.facts().id).collect();
    held.sort_unstable();
    // The kernel's own `taji` source serves a product computed off bars, no bars row.
    let mut want = [CAPPED.as_slice(), &["taji"]].concat();
    want.sort_unstable();
    assert_eq!(held, want, "the composed sources");
    let capped: Vec<&str> = capped().into_iter().map(|(p, _)| p.wire()).collect();
    assert_eq!(capped, CAPPED, "the bars rows");
}

/// A vendor whose card asks money states it in its bars row, by the class it bills in; every other row is free. A
/// card's `Funded account` and `Free tier or plan` are no charge for data.
#[test]
fn a_vendor_that_charges_says_so_in_its_bars_row() {
    let state = tempfile::tempdir().expect("a state dir");
    let _vendors = composed::vendors(state.path());
    let cards: std::collections::HashMap<String, Option<String>> = taji_open::kernel()
        .plugins()
        .iter()
        .map(|plugin| plugin.manifest())
        .map(|m| (m.id, m.card.and_then(|card| card.cost)))
        .collect();
    let charged: Vec<_> = (capped().into_iter())
        .filter(|(_, cap)| cap.cost != CostClass::Free)
        .map(|(p, cap)| (p.wire(), cards[p.wire()].as_deref(), cap.cost))
        .collect();
    assert_eq!(
        charged,
        [
            (
                "databento",
                Some("$125 credit, then per use"),
                CostClass::Metered
            ),
            ("unusual-whales", Some("Paid API plan"), CostClass::Plan),
            ("tradovate", Some("API add-on"), CostClass::Plan),
        ]
    );
}

/// Every provider has a source, so a booted hub reads each through its gate.
#[tokio::test]
async fn every_provider_has_a_gate() {
    let state = tempfile::tempdir().expect("a state dir");
    let (sources, _) = composed::vendors(state.path()).seat();
    let (_tmp, store) = fake::store();
    let hub = Hub::sourced(
        Vec::new(),
        sources,
        tokio::runtime::Handle::current(),
        store,
    );
    for (p, _) in capped() {
        assert!(fake::gate(&hub, p).is_ok(), "{p:?}");
    }
}

/// cboe-daily, ssga, coinbase, kraken and bitstamp, seated by their plugins' sources on a keyless boot,
/// link in the keyless tail, after EDGAR and before the kernel's own `taji`:
/// a key linked after them links before them all.
#[test]
fn cboe_daily_links_in_the_keyless_tail() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let config = TradingConfig {
        state_dir: dir.path().to_path_buf(),
        vault: None,
        egress: Egress::new(),
        accounts: Vec::new(),
        reconcile_cadence: Duration::from_secs(1),
        seat_gates: Vec::new(),
        signed_holds: Vec::new(),
        carry: None,
    };
    let vendors = composed::vendors(dir.path());
    // As the kernel boots it: an opt-in source is off on a fresh state.
    let off = taji::wire::settings::data_off(dir.path());
    let hub = Hub::boot_off(&config, rt.handle().clone(), &vendors, off);
    // EDGAR seats only where the embedded Python is (`make setup`).
    let edgar: Vec<ProviderId> = (fake::linked(&hub).contains(&taji_edgar::provider()))
        .then_some(taji_edgar::provider())
        .into_iter()
        .collect();
    let tail = [
        edgar.as_slice(),
        &[
            cboe_daily::provider(),
            ssga::provider(),
            taji_coinbase::provider(),
            taji_kraken::provider(),
            taji_bitstamp::provider(),
            taji::sessions::provider(),
        ],
    ]
    .concat();
    assert_eq!(fake::linked(&hub), tail);

    let vault = Arc::new(
        VaultHandle::open(dir.path())
            .and_then(|handle| handle.unlock(&SecretBytes::from_slice(b"a vault password")))
            .expect("the vault opens"),
    );
    let fred = taji_secrets::ProviderId::new(taji_fred::provider().wire()).expect("an id");
    (vault.store(&fred, &SecretBytes::from_slice(b"fred-FAKE-0000"))).expect("the key sealed");
    hub.link(taji_fred::provider(), Some(&vault), Plan::new());
    assert_eq!(
        fake::linked(&hub),
        [&[taji_fred::provider()], tail.as_slice()].concat()
    );
}

/// A compiled-in source's `permits` is 2 to 64, as a process source's: the
/// gate's bulk lanes hold half, so SSGA's one left them none.
#[test]
fn ssga_registers_with_permits_its_bulk_lane_shares() {
    let ssga = || Arc::new(ssga::source::Ssga::default()) as _;
    let mut vendors = taji_trading::hub::Vendors::default();
    assert_eq!(
        vendors.add(vec![Arc::new(ssga)], Vec::new(), Vec::new()),
        Ok(())
    );
}
