use taji_plugin::vendor::brokerage::DataProduct::{Depth, Trades};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::offer::{Arrival, DataOffered, Fresh, Offer};

/// What the public socket offers, for `data/coverage`.
pub static OFFER: Offer = Offer {
    data,
    reach: &[],
    fresh: Some(&FRESH),
    unclassed: &[],
    classless: &[],
};

const SOURCE: &str = "docs.cdp.coinbase.com/coinbase-app/advanced-trade-apis/websocket/websocket-overview, \
     /websocket-endpoints, /api-reference/advanced-trade-api/websocket/level2, /market-trades";

const AUDITED: &str = "2026-12-10";

/// The public host's channels, none needing a key, carry crypto pairs alone.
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
        measured: crypto.then_some("plugins/coinbase/README.md"),
        quotes: None,
        live_1m: None,
        note: crypto.then_some(
            "Taji reads `level2` and `market_trades`; `ticker`, `ticker_batch`, `candles` and `status` \
             are offered, not read",
        ),
    })
}

/// One socket per stream; "WebSocket connections and unauthenticated messages are each limited
/// to 8 per second per IP" (websocket-rate-limits, fetched 2026-12-10).
const FRESH: Fresh = Fresh {
    how: Arrival::Stream,
    every_s: None,
    at_once: &[],
    hours: &[],
    plan_only: false,
    delayed_why: None,
};
