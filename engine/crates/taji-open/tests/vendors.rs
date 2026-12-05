//! Every provider a read may name has a source in the kernel, and a hub
//! over them a gate for each: a vendor moved out of the kernel's crate and
//! left out of [`taji_open::kernel`] would leave its reads silently
//! unanswered. A moved vendor links where it linked in the kernel's crate.

mod composed;

use std::sync::Arc;
use std::time::Duration;

use taji_brokerage::ProviderId;
use taji_brokerage::egress::Egress;
use taji_plugin::vendor::Plan;
use taji_secrets::{SecretBytes, VaultHandle};
use taji_trading::TradingConfig;
use taji_trading::hub::{Hub, capped, fake};

/// Every provider with a bars row once the kernel is composed, in
/// `capped`'s order.
const CAPPED: [&str; 14] = [
    "alpaca",
    "tradestation",
    "databento",
    "robinhood-agentic",
    "robinhood-web",
    "massive",
    "ibkr",
    "schwab",
    "tradovate",
    "edgar",
    "fred",
    "yahoo",
    "cboe-daily",
    "ssga",
];

#[test]
fn every_provider_has_a_source_in_opens_kernel() {
    let (sources, _) = composed::vendors().seat();
    let mut held: Vec<&str> = sources.iter().map(|source| source.facts().id).collect();
    held.sort_unstable();
    let mut want = CAPPED.to_vec();
    want.sort_unstable();
    assert_eq!(held, want, "the composed sources");
    let capped: Vec<&str> = capped().into_iter().map(|(p, _)| p.wire()).collect();
    assert_eq!(capped, CAPPED, "the bars rows");
}

/// Every provider has a source, so a booted hub reads each through its gate.
#[tokio::test]
async fn every_provider_has_a_gate() {
    let (sources, _) = composed::vendors().seat();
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

/// cboe-daily and ssga, seated by their plugins' sources on a keyless boot,
/// link in the keyless tail, after EDGAR: a key linked after them links
/// before them all.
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
        carry: None,
    };
    let hub = Hub::boot(&config, rt.handle().clone(), &composed::vendors());
    // EDGAR seats only where the embedded Python is (`make setup`).
    let edgar: Vec<ProviderId> = (fake::linked(&hub).contains(&taji_edgar::provider()))
        .then_some(taji_edgar::provider())
        .into_iter()
        .collect();
    let tail = [
        edgar.as_slice(),
        &[cboe_daily::provider(), ssga::provider()],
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
