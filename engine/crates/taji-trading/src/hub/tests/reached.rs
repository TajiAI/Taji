//! A source no vendor is, registered through the plugin door: each of the
//! hub's delegating calls reaches it.

use taji_brokerage::traits::Raw;
use taji_plugin::vendor::Pair;

use super::super::plugin::{Cx, Facts, Seated, Source, Words};
use super::*;

/// Declares option quotes now alone: an admitted read moves routing for every
/// hub in the binary.
pub(crate) static REACHED: Facts = Facts {
    id: "reached",
    reads: &[(
        InstrumentClass::Option,
        DataProduct::Quotes,
        products::Span::Now,
    )],
    permits: 2,
    ..Facts::NONE
};

/// Answers each delegated call with a mark only it gives.
pub(crate) struct Reached;

#[async_trait::async_trait]
impl Source for Reached {
    fn facts(&self) -> &'static Facts {
        &REACHED
    }

    fn seat(&self, _: &Cx) -> Option<Seated> {
        Some(Seated {
            history: None,
            live: None,
            kept: true,
        })
    }

    async fn probe(&self, _: &Cx) -> Option<plugin::Plan> {
        None
    }

    async fn quote(&self, _: &Cx, _: &Subject, _: &Words, _: i64) -> Result<Pair, VendorError> {
        Ok((None, None))
    }

    async fn quote_legs(
        &self,
        _: &Cx,
        rows: &mut [taji_brokerage::chain::ChainRow],
    ) -> Result<Option<&'static str>, VendorError> {
        for row in rows {
            row.bid = Some(Decimal::new(100, 2));
            row.ask = Some(Decimal::new(110, 2));
            row.ts = Some(taji_types::clock::now());
        }
        Ok(Some(REACHED.id))
    }

    async fn read(&self, _: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        Ok(serde_json::json!({ "reached": ask.product.wire() }))
    }

    async fn raw_read(&self, _: &Cx, _: &Unit) -> Option<Result<Raw, VendorError>> {
        Some(Ok(Raw {
            format: "reached.v1",
            request: Vec::new(),
            pages: Vec::new(),
        }))
    }

    fn open_ticks(
        &self,
        _: &Cx,
        _: &stream::TickAsk,
        tx: TickTx,
    ) -> Result<tokio::task::AbortHandle, VendorError> {
        let _ = tx.send(TickEvent::Lapsed(REACHED.id.into()));
        Ok(tokio::spawn(async {}).abort_handle())
    }
}

/// A hub linked to [`Reached`], its source made by the plugin door; inside a
/// runtime.
pub(crate) fn reached_hub() -> (Arc<Hub>, ProviderId) {
    let mut vendors = Vendors::default();
    vendors
        .add(
            vec![Arc::new(|| Arc::new(Reached) as _)],
            Vec::new(),
            Vec::new(),
        )
        .expect("registered");
    let p = ProviderId::from_wire(REACHED.id).expect("registered");
    let hub = Hub::sourced(
        vec![(p, FakeStream::new() as _)],
        vendors.seat().0,
        tokio::runtime::Handle::current(),
        Store::temp(),
    );
    hub.reseat(p);
    (hub, p)
}

/// A news ask of no item.
pub(crate) fn news() -> Unit {
    Unit {
        product: DataProduct::News,
        class: InstrumentClass::Equity,
        asked: None,
        from: None,
        to: None,
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn quote_on_reaches_a_registered_source() {
    let (hub, p) = reached_hub();
    let quoted = hub.quote_on(p, &it("equity:AAPL"), &BTreeMap::new()).await;
    assert!(matches!(quoted, Ok((None, None))), "{quoted:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn priced_legs_reach_a_registered_source() {
    let (hub, p) = reached_hub();
    let Subject::Spread(legs) = it("spread:buy:1:AAPL270115C00190000,sell:1:AAPL270115C00195000")
    else {
        panic!("a spread");
    };
    let net = hub.priced_legs(&legs).await.expect("priced");
    assert_eq!(net.provider, p);
    assert_eq!(net.feed.as_deref(), Some(REACHED.id));
}

#[tokio::test(flavor = "multi_thread")]
async fn raw_read_reaches_a_registered_source() {
    let (hub, p) = reached_hub();
    let raw = super::super::raw::read(&hub, p, &news()).await;
    assert!(
        matches!(
            raw,
            Some(Ok(Raw {
                format: "reached.v1",
                ..
            }))
        ),
        "{raw:?}"
    );
}
