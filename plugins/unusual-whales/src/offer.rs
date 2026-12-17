use taji_plugin::vendor::brokerage::DataProduct::{
    Bars, Chains, Earnings, Holdings, InsiderTrades, News, OptionFlow, Quotes, Screener,
    Statistics, Trades,
};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::offer::{DataOffered, Offer};

/// What the source offers, for `data/coverage`; it streams nothing, so no
/// live path is measured.
pub static OFFER: Offer = Offer {
    data: offered,
    reach: &[],
    fresh: None,
    unclassed: &[],
    classless: &[],
};

const SOURCE: &str = "https://api.unusualwhales.com/docs";

const AS_OF: &str = "2026-12-11";

/// The REST routes on API Basic and Advanced, and the WebSocket channels on
/// Advanced: Taji reads `option_flow`, `chains` and equity `statistics` of
/// them (`plugins/unusual-whales/ARCHITECTURE.md` § Offered, not read).
fn offered(class: InstrumentClass) -> Option<DataOffered> {
    let (history, live, note) = match class {
        // `/api/stock/<T>/ohlc`, `/quote`, `/api/lit-flow/<T>`, `/api/news/headlines`,
        // `/api/earnings/<T>`, `/iv-rank` and the volatility routes, `/api/screener/stocks`,
        // `/api/insider/transactions`, `/api/institution/<name>/holdings`; WS `price`,
        // `quotes`, `lit_trades`.
        InstrumentClass::Equity => (
            vec![
                Bars,
                Quotes,
                Trades,
                News,
                Earnings,
                Statistics,
                Screener,
                InsiderTrades,
                Holdings,
            ],
            vec![Quotes, Trades],
            None,
        ),
        // `/api/option-trades` (the latest trading day), `/api/stock/<T>/option-contracts`,
        // `/api/option-contract/<id>/{historic,intraday}`; WS `option_trades`, `greeks`.
        InstrumentClass::Option => (
            vec![Bars, OptionFlow, Chains, Statistics],
            vec![OptionFlow],
            None,
        ),
        // Greek and exposure routes take SPX, NDX, VIX and RUT; their quote and
        // OHLC answer 422, and their prices need Cboe approval.
        InstrumentClass::Index => (
            vec![Statistics],
            vec![],
            Some("an index's quote and bars answer 422; its prices need Cboe approval"),
        ),
        // CME futures on Basic and above (pricing page); not read.
        InstrumentClass::Future => (vec![Trades], vec![Trades], None),
        InstrumentClass::Forex | InstrumentClass::Crypto | InstrumentClass::FutureOption => {
            return None;
        }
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
