use taji_plugin::vendor::brokerage::DataProduct::{
    Bars, Chains, Depth, Instrument, Quotes, Search, Trades,
};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::brokerage::OrderWord::{TrailingStop, TrailingStopLimit};
use taji_plugin::vendor::offer::{DataOffered, Offer, Offered, VenueOffer};

/// What the data half offers, for `data/coverage`; its live path is not measured.
pub static OFFER: Offer = Offer {
    data,
    reach: &[],
    fresh: None,
    unclassed: &[],
    classless: &[],
};

/// What the venue half offers; it declares no multi-leg or measured orders.
pub static VENUE_OFFER: VenueOffer = VenueOffer {
    trades,
    multi_leg: |_| None,
    orders,
    measured: |_| None,
};

/// The OpenAPI spec embedded in the docs page's bundle.
const SOURCE: &str = "api.tradovate.com embedded OpenAPI (assets/index-<hash>.js)";
const AUDITED: &str = "2026-10-20";

/// `plugins/tradovate/README.md`: a futures FCM.
fn trades(class: InstrumentClass) -> Option<bool> {
    (class == InstrumentClass::Future).then_some(true)
}

/// What the adapter sends (its declaration, [`crate::tradovate_capabilities`]) and what `PlaceOrder`'s
/// `orderType` offers beyond it: `TrailingStop`, whose trigger is unmeasured;
/// `TrailingStopLimit`, whose limit offset no field documents; `QTS`,
/// `LimitIfTouched`, `MarketLimit` and the two `*WithProtection` types have
/// no word.
fn orders(class: InstrumentClass) -> Option<Offered> {
    if class != InstrumentClass::Future {
        return None;
    }
    let mut orders = crate::tradovate_capabilities().future.orders;
    orders.kinds.extend([TrailingStop, TrailingStopLimit]);
    Some(Offered {
        orders,
        source: SOURCE,
        as_of: AUDITED,
    })
}

/// Reference data off the REST spec, on the bound session: `contract/suggest`
/// and the contract, maturity, product, session, margin and fee reads. Bars,
/// quotes, depth and trades are the md socket's, offered and not taken.
fn data(class: InstrumentClass) -> Option<DataOffered> {
    if class == InstrumentClass::FutureOption {
        // `contract/getoptionschain` on ESZ6, demo host alone, 2026-10-26: the
        // listed strikes, no quote or greek.
        return Some(DataOffered {
            history: vec![Chains],
            live: Vec::new(),
            realtime: Vec::new(),
            more: &[],
            source: SOURCE,
            as_of: "2026-10-26",
            measured: None,
            quotes: None,
            live_1m: None,
            note: Some("the chain is structure only: strikes and ticks, measured on the demo host"),
        });
    }
    (class == InstrumentClass::Future).then(|| DataOffered {
        history: vec![Bars, Trades, Quotes, Depth, Search, Instrument],
        live: vec![Bars, Trades, Quotes, Depth],
        realtime: Vec::new(),
        more: &[],
        source: SOURCE,
        as_of: AUDITED,
        measured: None,
        quotes: None,
        live_1m: None,
        note: Some(
            "bars, quotes, depth and trades ride the md socket, which needs a CME \
             sub-vendor agreement Taji has not signed",
        ),
    })
}
