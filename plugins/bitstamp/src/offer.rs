use taji_plugin::vendor::brokerage::DataProduct::{Depth, Trades};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::offer::{Arrival, DataOffered, Fresh, Offer};

/// What the public socket and order book offer, for `data/coverage`.
pub static OFFER: Offer = Offer {
    data,
    reach: &[],
    fresh: Some(&FRESH),
    unclassed: &[],
    classless: &[],
};

const SOURCE: &str = "bitstamp.net/websocket/v2, bitstamp.net/api #tag/Order-book";

const AUDITED: &str = "2026-12-10";

/// The public channels, none needing a key, carry crypto pairs alone.
fn data(class: InstrumentClass) -> Option<DataOffered> {
    let crypto = class == InstrumentClass::Crypto;
    Some(DataOffered {
        history: Vec::new(),
        live: if crypto {
            vec![Depth, Trades]
        } else {
            Vec::new()
        },
        realtime: Vec::new(),
        more: &[],
        source: SOURCE,
        as_of: AUDITED,
        measured: crypto.then_some("plugins/bitstamp/README.md"),
        quotes: None,
        live_1m: None,
        note: crypto.then_some(
            "Taji reads `live_orders`, `live_trades` and the `group=2` order book; `order_book`, \
             `detail_order_book`, `diff_order_book` and `order_data` are offered, not read",
        ),
    })
}

/// One socket per stream; the docs state no connection ceiling, 1024 channels a connection.
const FRESH: Fresh = Fresh {
    how: Arrival::Stream,
    every_s: None,
    at_once: &[],
    hours: &[],
    plan_only: false,
    delayed_why: None,
};
