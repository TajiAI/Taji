use taji_plugin::vendor::brokerage::DataProduct::{
    Bars, Constituents, CorporateActions, Earnings, Economic, Estimates, ExecutiveComp, Filings,
    Fundamentals, Holdings, InsiderTrades, Ipos, News, PoliticalTrades, Quotes, Ratings, Screener,
    Trades, Transcripts,
};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::offer::{Classless, DataOffered, Offer};

/// What FMP's docs offer, for `data/coverage`; what Taji reads of it is
/// `source::READS` (`plugins/fmp/ARCHITECTURE.md` § Offered, not read).
pub static OFFER: Offer = Offer {
    data: offered,
    reach: &[],
    fresh: None,
    unclassed: &[],
    classless: CLASSLESS,
};

const CLASSLESS: &[Classless] = &[Classless {
    product: Economic,
    source: SOURCE,
    as_of: AS_OF,
    note: "each country's releases, their estimates and units, from the Starter plan",
}];

const SOURCE: &str = "https://site.financialmodelingprep.com/developer/docs/stable";

const AS_OF: &str = "2026-12-22";

fn offered(class: InstrumentClass) -> Option<DataOffered> {
    let (history, live, note) = match class {
        InstrumentClass::Equity => (
            vec![
                Bars,
                Quotes,
                News,
                Earnings,
                Fundamentals,
                CorporateActions,
                Ipos,
                Screener,
                Filings,
                InsiderTrades,
                Holdings,
                PoliticalTrades,
                ExecutiveComp,
                Estimates,
                Ratings,
                Transcripts,
                Constituents,
            ],
            vec![Quotes, Trades],
            None,
        ),
        InstrumentClass::Index => (vec![Bars, Quotes, Constituents], vec![], None),
        InstrumentClass::Crypto | InstrumentClass::Forex => {
            (vec![Bars, Quotes], vec![Quotes, Trades], None)
        }
        InstrumentClass::Future => (
            vec![],
            vec![],
            Some("FMP lists continuous commodity symbols only, no dated contract"),
        ),
        InstrumentClass::Option | InstrumentClass::FutureOption => return None,
    };
    Some(DataOffered {
        history,
        live,
        realtime: vec![],
        more: &[],
        source: SOURCE,
        as_of: AS_OF,
        measured: None,
        quotes: None,
        live_1m: None,
        note,
    })
}
