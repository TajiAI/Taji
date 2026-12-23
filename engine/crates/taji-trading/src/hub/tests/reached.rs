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
    let now = taji_types::clock::now();
    let net = hub.priced_legs(&legs, now).await.expect("priced");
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

/// Quotes the contracts it lists, [`Night::rows`] their mid in cents and quote's time, a nickel
/// either side, with a vendor's IV and delta off the last close; an unlisted one it leaves a listing,
/// or refuses the call for as IBKR does. Every underlying's last is that close, 7349.16.
struct Night {
    rows: BTreeMap<String, (i64, Option<jiff::Timestamp>)>,
    refuses: bool,
    asked: Mutex<Vec<Vec<String>>>,
}

static NIGHT: Facts = Facts {
    id: "night",
    reads: &[
        (
            InstrumentClass::Option,
            DataProduct::Quotes,
            products::Span::Now,
        ),
        (
            InstrumentClass::Index,
            DataProduct::Quotes,
            products::Span::Now,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::Quotes,
            products::Span::Now,
        ),
    ],
    permits: 2,
    ..Facts::NONE
};

#[async_trait::async_trait]
impl Source for Night {
    fn facts(&self) -> &'static Facts {
        &NIGHT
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

    async fn quote(
        &self,
        _: &Cx,
        item: &Subject,
        _: &Words,
        now: i64,
    ) -> Result<Pair, VendorError> {
        let class = item.class().expect("one instrument");
        let p = ProviderId::from_wire(NIGHT.id).expect("registered");
        let last = (Decimal::new(734_916, 2), None);
        let of = (item.key(), class, p);
        let of = (of.0.as_str(), of.1, of.2);
        Ok((
            None,
            taji_plugin::vendor::ticks::trade_tick(of, last, (Some(now), now), None),
        ))
    }

    async fn quote_legs(
        &self,
        _: &Cx,
        rows: &mut [taji_brokerage::chain::ChainRow],
    ) -> Result<Option<&'static str>, VendorError> {
        lock(&self.asked).push(rows.iter().map(|row| row.contract.clone()).collect());
        for row in rows {
            let Some((mid, ts)) = self.rows.get(&row.contract) else {
                if self.refuses {
                    return Err(VendorError::Vendor(format!("no {}", row.contract)));
                }
                continue;
            };
            let side = |cents| Some(Decimal::new(cents, 2));
            (row.bid, row.ask, row.ts) = (side(mid - 5), side(mid + 5), *ts);
            (row.iv, row.delta) = (Some(Decimal::new(63, 3)), Some(Decimal::new(795, 3)));
        }
        Ok(None)
    }

    async fn read(&self, _: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(ask.product.wire().into()))
    }

    async fn raw_read(&self, _: &Cx, _: &Unit) -> Option<Result<Raw, VendorError>> {
        None
    }

    fn open_ticks(
        &self,
        _: &Cx,
        _: &stream::TickAsk,
        _: TickTx,
    ) -> Result<tokio::task::AbortHandle, VendorError> {
        Err(VendorError::NoSource("night streams nothing".into()))
    }
}

/// `legs` priced at `now` off a [`Night`] quoting `mids`, each `(contract, cents, time)`, and the
/// contracts of each call it took.
async fn priced_at(
    now: &str,
    legs: &str,
    mids: &[(&str, i64, Option<&str>)],
    refuses: bool,
) -> (taji_brokerage::spread::Net, Vec<Vec<String>>) {
    let night = Arc::new(Night {
        rows: (mids.iter())
            .map(|(contract, mid, ts)| {
                let ts = ts.map(|ts| ts.parse().expect("a time"));
                (contract.to_string(), (*mid, ts))
            })
            .collect(),
        refuses,
        asked: Mutex::default(),
    });
    let hub = Hub::sourced(
        vec![],
        vec![night.clone()],
        tokio::runtime::Handle::current(),
        Store::temp(),
    );
    hub.reseat(ProviderId::from_wire(NIGHT.id).expect("registered"));
    let Subject::Spread(legs) = it(legs) else {
        panic!("a spread");
    };
    let now = now.parse().expect("a time");
    let net = hub.priced_legs(&legs, now).await.expect("priced");
    let asked = lock(&night.asked).clone();
    (net, asked)
}

fn near(got: Option<Decimal>, want: f64, tol: f64) {
    use rust_decimal::prelude::ToPrimitive;
    let got = got.and_then(|v| v.to_f64()).expect("a figure");
    assert!((got - want).abs() < tol, "{got} vs {want}");
}

const CALL: &str = "SPXW261222C07335000";
const PUT: &str = "SPXW261222P07335000";
/// 03:11 ET, SPX shut at 7349.16 the evening before.
const OVERNIGHT: &str = "2026-12-22T08:11:00Z";

/// The mids are Black-Scholes at 7332.75, σ 0.174, 4.34% and 12h49m, as in
/// `an_index_chain_quoted_while_the_index_is_shut_is_priced_at_the_parity_spot`: the call's put is
/// quoted beside it in the one call, and only the call answered.
#[tokio::test(flavor = "multi_thread")]
async fn an_index_leg_priced_while_the_index_is_shut_is_at_the_parity_spot() {
    let (net, asked) = priced_at(
        OVERNIGHT,
        "spread:buy:1:SPXW261222C07335000",
        &[(CALL, 1859, None), (PUT, 2037, None)],
        false,
    )
    .await;
    near(net.spot, 7332.75, 0.02);
    assert_eq!(asked, [[CALL, PUT]]);
    let [leg] = net.legs.as_slice() else {
        panic!("{:?}", net.legs);
    };
    assert_eq!(leg.row.contract, CALL);
    near(leg.row.iv, 0.174, 0.0005);
    near(leg.row.delta, 0.4867, 0.001);
}

/// A call and a put at one strike are each other's counterpart: no contract is asked twice.
#[tokio::test(flavor = "multi_thread")]
async fn a_straddle_priced_overnight_asks_its_own_legs_alone() {
    let (net, asked) = priced_at(
        OVERNIGHT,
        "spread:buy:1:SPXW261222C07335000,buy:1:SPXW261222P07335000",
        &[(CALL, 1859, None), (PUT, 2037, None)],
        false,
    )
    .await;
    near(net.spot, 7332.75, 0.02);
    assert_eq!(asked, [[CALL, PUT]]);
    near(net.legs[0].row.delta, 0.4867, 0.001);
    near(net.legs[1].row.delta, -0.5133, 0.001);
}

/// With no put quoted at its strike the call keeps its quote, with no figure and no `spot`: neither
/// the vendor's nor the last close's, whether the vendor leaves the put a listing or refuses the call.
#[tokio::test(flavor = "multi_thread")]
async fn an_overnight_leg_whose_counterpart_is_unquoted_has_no_figures() {
    for refuses in [false, true] {
        let (net, asked) = priced_at(
            OVERNIGHT,
            "spread:buy:1:SPXW261222C07335000",
            &[(CALL, 1859, None)],
            refuses,
        )
        .await;
        assert_eq!(net.spot, None);
        let row = &net.legs[0].row;
        assert_eq!(row.mid, Some(Decimal::new(1859, 2)));
        assert_eq!((row.iv, row.delta, row.theo), (None, None, None));
        assert_eq!((row.std_dev, &row.probability), (None, &None));
        let calls: &[&[&str]] = if refuses {
            &[&[CALL, PUT], &[CALL]]
        } else {
            &[&[CALL, PUT]]
        };
        assert_eq!(asked, calls);
    }
}

/// An index option in its session, a stock's at any hour, and an index's monthly past its last trade
/// (settled at the coming open) ask their own contracts alone, at the vendor's figures and the
/// underlying's last.
#[tokio::test(flavor = "multi_thread")]
async fn a_leg_its_underlying_prices_asks_itself_alone() {
    for (now, contract) in [
        ("2026-12-22T15:00:00Z", CALL),
        (OVERNIGHT, "SPY261222C00735000"),
        ("2026-12-18T08:11:00Z", "SPX261218C07335000"),
    ] {
        let legs = format!("spread:buy:1:{contract}");
        let (net, asked) = priced_at(now, &legs, &[(contract, 1859, None)], true).await;
        assert_eq!(asked, [[contract]]);
        assert_eq!(net.spot, Some(Decimal::new(734_916, 2)), "{contract}");
        let row = &net.legs[0].row;
        let vendors = (Some(Decimal::new(63, 3)), Some(Decimal::new(795, 3)));
        assert_eq!((row.iv, row.delta), vendors, "{contract}");
        assert!(row.theo.is_some(), "{contract}");
    }
}

/// A call last quoted a minute before SPX's 16:10 ET close stands at that close, as in a chain read,
/// though its put is quoted since.
#[tokio::test(flavor = "multi_thread")]
async fn a_leg_quoted_by_the_indexs_close_is_priced_at_the_close() {
    let (net, _) = priced_at(
        OVERNIGHT,
        "spread:buy:1:SPXW261222C07335000",
        &[
            (CALL, 1859, Some("2026-12-21T21:09:00Z")),
            (PUT, 2037, Some("2026-12-22T08:10:00Z")),
        ],
        false,
    )
    .await;
    assert_eq!(net.spot, Some(Decimal::new(734_916, 2)));
    assert_eq!(net.legs[0].row.iv, Some(Decimal::new(63, 3)));
}
