use taji_plugin::vendor::brokerage::DataProduct::{Depth, Trades};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::offer::{Arrival, DataOffered, Fresh, Offer};

/// What Kraken's public socket offers, for `data/coverage`.
pub static OFFER: Offer = Offer {
    data,
    reach: &[],
    fresh: Some(&FRESH),
    unclassed: &[],
    classless: &[],
};

static FRESH: Fresh = Fresh {
    how: Arrival::Stream,
    every_s: None,
    at_once: &[],
    hours: &[],
    plan_only: false,
    delayed_why: None,
};

/// The channel pages of Kraken's WebSocket v2 reference, read 2026-12-10, and the REST trades, measured 2026-12-15.
const SOURCE: &str =
    "https://docs.kraken.com/api/docs/websocket-v2/book and /trade; GET /0/public/Trades";

fn data(class: InstrumentClass) -> Option<DataOffered> {
    (class == InstrumentClass::Crypto).then(|| DataOffered {
        history: vec![Trades],
        live: vec![Depth, Trades],
        realtime: Vec::new(),
        more: &[],
        source: SOURCE,
        as_of: "2026-12-10",
        measured: None,
        quotes: None,
        live_1m: None,
        note: Some(
            "the book to 1,000 levels a side with a CRC32 of the top ten, and each trade with \
             its taker's side, and past trades off GET /0/public/Trades; the ticker, candles \
             (OHLC) and instrument channels are offered, unbuilt",
        ),
    })
}
