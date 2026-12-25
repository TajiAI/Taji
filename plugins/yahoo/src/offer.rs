use taji_plugin::vendor::brokerage::DataProduct::{
    Bars, Chains, CorporateActions, Details, Earnings, Estimates, Fundamentals, Instrument, Quotes,
    Ratings, Screener, Search, Statistics, Trades,
};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::offer::{Arrival, DataOffered, Fresh, Offer};

/// What the source offers, for `data/coverage`.
pub static OFFER: Offer = Offer {
    data,
    reach: &[],
    fresh: Some(&FRESH),
    unclassed: &[],
    classless: &[],
};

/// Prints off the streamer (`plugins/yahoo/README.md` § Stream), a future's as late as
/// `FACTS.live_access` declares.
const FRESH: Fresh = Fresh {
    how: Arrival::Stream,
    every_s: None,
    at_once: &[],
    hours: &[],
    plan_only: false,
    delayed_why: Some("CME's quotes and prints reach Yahoo 10 min late"),
};

/// The data cells of the provider, audited against the vendor.
const DATA_AUDITED: &str = "2026-10-31";

const SOURCE: &str = "https://github.com/ranaroussi/yfinance";

/// yfinance 1.9.0's `Ticker` and `Search`: Yahoo's chart, quote summary,
/// options, calendar and timeseries pages as they stand now, the quote one
/// snapshot on request; `yf.screen`'s predefined equity queries; prints off the streamer (`plugins/yahoo/README.md`
/// § Stream); its `Calendars` economic calendar is the class-less
/// `economic`. No key, no plan; Yahoo's terms do not
/// permit automated access (`plugins/yahoo/README.md`).
fn data(class: InstrumentClass) -> Option<DataOffered> {
    let (history, realtime) = match class {
        InstrumentClass::Equity => (
            vec![
                Bars,
                CorporateActions,
                Earnings,
                Estimates,
                Ratings,
                Fundamentals,
                Search,
                Details,
                Instrument,
                Screener,
            ],
            vec![Quotes],
        ),
        InstrumentClass::Index | InstrumentClass::Crypto => {
            (vec![Bars, Search, Instrument, Details], vec![Quotes])
        }
        InstrumentClass::Future => (
            vec![Bars, Search, Instrument, Details, Statistics],
            vec![Quotes],
        ),
        // An option's quote is `option_chain`'s row, a now read.
        InstrumentClass::Option => (vec![Chains, Bars, Statistics], vec![Quotes]),
        // `EURUSD=X` bars (probed 2026-10-31); `yf.Search` and a pair's quote
        // are offered, unbuilt.
        InstrumentClass::Forex => (vec![Bars, Search], vec![Quotes]),
        // Yahoo lists no futures options (`plugins/yahoo/README.md`, 2026-10-31).
        InstrumentClass::FutureOption => (Vec::new(), Vec::new()),
    };
    Some(DataOffered {
        history,
        live: if matches!(
            class,
            InstrumentClass::Option | InstrumentClass::Forex | InstrumentClass::FutureOption
        ) {
            Vec::new()
        } else {
            vec![Quotes, Trades]
        },
        realtime,
        more: if class == InstrumentClass::Equity {
            &["bars session=extended", "fundamentals kind"]
        } else {
            &[]
        },
        source: SOURCE,
        as_of: DATA_AUDITED,
        measured: None,
        quotes: None,
        live_1m: None,
        note: Some(
            "the stream is prints only, no bars or book, a continuous future its front \
             contract; bars on the split basis alone, 1m within 30 days; quotes, prints and \
             fundamentals ranked after every linked vendor",
        ),
    })
}
