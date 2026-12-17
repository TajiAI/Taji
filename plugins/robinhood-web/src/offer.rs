use taji_plugin::vendor::brokerage::DataProduct::{
    Bars, Chains, Depth, Details, Earnings, Fundamentals, Instrument, News, Quotes, Screener,
    Search, Statistics, Trades,
};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::offer::{Arrival, DataOffered, Fresh, Offer};

/// What the source offers, for `data/coverage`.
pub static OFFER: Offer = Offer {
    data: offered,
    reach: &[],
    fresh: Some(&FRESH),
    unclassed: &[],
    classless: &[],
};

/// Robinhood publishes no spec for these paths or the md socket: what is on
/// offer is what the web app asks.
const SOURCE: &str = "the web app's network requests, HARs of 2026-11-04 and 2026-11-05";
const AUDITED: &str = "2026-11-06";
const DOC: &str = "plugins/robinhood-web/README.md";

/// Live is the md socket's `Quote`, `Trade`, `Candle` and `Order` events, and
/// a chain's `Greeks` and `Summary` beside its contracts' quotes and prints, a
/// live `statistics` stream its `Summary`, an underlying's `Underlying` and
/// `Series` too; a
/// book is an `Order` source the web app names per class (`NTV`, `AGGREGATE`,
/// `GLBX`), and none for an option or an index. History is the socket's
/// `Candle` snapshots and REST reference reads, an underlying's statistics its
/// `optstat` `Configuration` row and daily `Candle` IV (the 2026-12-03 HAR);
/// realtime the REST point quote.
/// No line reads a future option or a currency pair.
fn offered(class: InstrumentClass) -> Option<DataOffered> {
    let (history, live, realtime) = match class {
        // `beacon/scans` answered its rows, measured 2026-11-06.
        InstrumentClass::Equity => (
            vec![
                Bars,
                Fundamentals,
                Earnings,
                News,
                Screener,
                Search,
                Instrument,
                Details,
                Statistics,
            ],
            vec![Bars, Trades, Quotes, Depth, Statistics],
            vec![Quotes],
        ),
        // `options/instruments/` paged by `next`, measured 2026-11-06.
        InstrumentClass::Option => (
            vec![Bars, Chains, Instrument],
            vec![Bars, Trades, Quotes, Chains, Statistics],
            vec![Quotes],
        ),
        InstrumentClass::Index => (
            vec![Bars, Search, Statistics],
            vec![Bars, Trades, Quotes, Statistics],
            vec![Quotes],
        ),
        InstrumentClass::Crypto => (
            vec![Bars, Search, Instrument, Details],
            vec![Bars, Trades, Quotes, Depth],
            vec![Quotes],
        ),
        InstrumentClass::Future => (
            vec![Bars, Search, Instrument],
            vec![Bars, Trades, Quotes, Depth, Statistics],
            Vec::new(),
        ),
        InstrumentClass::FutureOption | InstrumentClass::Forex => return None,
    };
    Some(DataOffered {
        note: None,
        history,
        live,
        realtime,
        // `tho=false` candles keep every session, and an equity's `TradeETH`
        // printed at 01:20 ET (measured 2026-11-06); `float` alone is a
        // fundamentals kind.
        more: match class {
            InstrumentClass::Equity => &[
                "bars session=extended",
                "bars session=24h",
                "trades session=24h",
                "fundamentals kind",
            ],
            _ => &[],
        },
        source: SOURCE,
        as_of: AUDITED,
        // The `CELL` lines: `Quote`, `Trade` and `Candle` rows for each class
        // (measured 2026-11-06).
        measured: Some(DOC),
        quotes: Some(true),
        live_1m: None,
    })
}

/// One socket per sign-in; it held 1,000 symbols with no refusal, so no
/// `at_once`. An equity streams over the 24 Hour Market.
const FRESH: Fresh = Fresh {
    how: Arrival::Stream,
    every_s: None,
    at_once: &[],
    hours: &[(InstrumentClass::Equity, "Sun 20:00–Fri 20:00 ET")],
    plan_only: false,
    delayed_why: None,
};

#[cfg(test)]
mod tests {
    use taji_plugin::vendor::Span;

    /// Every read the source declares is on offer.
    #[test]
    fn every_read_is_offered() {
        for (class, product, span) in crate::source::FACTS.reads {
            let offered = super::offered(*class).expect("an offered class");
            let side = match span {
                Span::History => &offered.history,
                Span::Live => &offered.live,
                Span::Now => &offered.realtime,
            };
            assert!(side.contains(product), "{class:?} {product:?} {span:?}");
        }
    }
}
