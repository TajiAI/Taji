use taji_plugin::vendor::brokerage::DataProduct::{
    Bars, Chains, CorporateActions, Depth, Details, Earnings, FilingSections, Filings,
    Fundamentals, Holdings, Imbalance, InsiderTrades, Instrument, News, OptionFlow, Quotes,
    Screener, Search, Statistics, Status, Trades,
};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::offer::{DataOffered, Offer};

/// What the source offers, for `data/coverage`; its live path is not measured.
pub static OFFER: Offer = Offer {
    data: offered,
    reach: &[],
    fresh: None,
    unclassed: &[],
    classless: &[],
};

/// The data cells of the provider, audited against the vendor.
const DATA_AUDITED: &str = "2026-10-31";

const SOURCE: &str = "api.massive.com/openapi; client-python massive/websocket/models/common.py; \
     https://massive.com/blog/insider-and-institutional-ownership-data-via-massives-apis-forms-3-4-and-13f";
const DOC: &str = "plugins/massive/README.md";

/// Massive's `/v1/indicators` are technical indicators, not `statistics`. 1m
/// bars history is measured on a keyed walk (2026-09-28) for every class but
/// the index, which that key was not entitled to, and for forex (2026-10-31).
fn offered(class: InstrumentClass) -> Option<DataOffered> {
    let (history, live, realtime) = match class {
        // `/v2/aggs`, `/v3/trades`, `/v3/quotes`, `/stocks/v1/{dividends,splits}`,
        // ticker events, `/vX/reference/ipos`, `/v1/marketstatus`, `/v2/reference/news`,
        // snapshots, `/stocks/financials`, short interest and volume, float, Benzinga
        // earnings, `/v3/reference/tickers`; WS `AM`, `T`, `Q`, `NOI`, `LULD`.
        // The SEC paths, read off the spec 2026-10-28 and served by EDGAR, not
        // Massive: `/stocks/filings/vX/index` (and the legacy
        // `/v1/reference/sec/filings`) `Filings`; `/stocks/filings/10-K/vX/sections`,
        // `/stocks/filings/8-K/vX/{text,disclosures}`, `/stocks/filings/vX/risk-factors`
        // `FilingSections`; `/stocks/filings/vX/form-{3,4,5}` and
        // `/stocks/insiders/vX/{activity,holdings}` `InsiderTrades`;
        // `/stocks/filings/vX/13-F` `Holdings`. No 13D/13G or proxy path.
        InstrumentClass::Equity => (
            vec![
                Bars,
                Trades,
                Quotes,
                CorporateActions,
                News,
                Screener,
                Fundamentals,
                Earnings,
                Statistics,
                Filings,
                FilingSections,
                InsiderTrades,
                Holdings,
                Search,
                Instrument,
            ],
            vec![Bars, Trades, Quotes, Imbalance, Status],
            vec![],
        ),
        // `O:` aggs, `/v3/trades`, `/v3/quotes`, `/v3/snapshot/options/{underlying}`
        // (and its `open_interest`), `/v3/reference/options/contracts` (also the
        // instrument; with `/v3/trades` and `/v3/quotes` per contract, `option_flow`); WS `AM`, `T`, `Q`.
        InstrumentClass::Option => (
            vec![
                Bars, Trades, Quotes, OptionFlow, Chains, Statistics, Search, Instrument,
            ],
            vec![Bars, Trades, Quotes],
            vec![],
        ),
        // `I:` aggs, `/v3/snapshot/indices`; WS `AM` and the `V` value.
        InstrumentClass::Index => (
            vec![Bars, Screener, Search, Instrument],
            vec![Bars, Quotes],
            vec![],
        ),
        // `/futures/v1/{aggs,trades,quotes,schedules,market-status,snapshot,products,contracts}`,
        // `settlement_price` on `1session` aggs and the snapshot; WS `AM`, `T`, `Q`.
        InstrumentClass::Future => (
            vec![
                Bars, Trades, Quotes, Screener, Statistics, Search, Instrument,
            ],
            vec![Bars, Trades, Quotes],
            vec![],
        ),
        // `X:` aggs, `/v3/trades`; WS `XA`, `XT`, `XQ`, `XL2`. The REST `/book`
        // snapshot answers 404 "page not found" (measured 2026-10-31).
        InstrumentClass::Crypto => (
            vec![Bars, Trades, Screener, Search, Instrument],
            vec![Bars, Trades, Quotes, Depth],
            vec![],
        ),
        // `C:` aggs; WS `CA`, `C` (py `common.py` `ForexAgg`, `ForexQuote`).
        // `/v3/quotes/{fxTicker}`, `/v1/last_quote/currencies` and the forex
        // snapshots (screener) are spec paths a key without that entitlement gets NOT_AUTHORIZED on;
        // `/v3/reference/tickers?market=fx` and `/v3/reference/tickers/C:EURUSD`
        // answer (search, instrument, details), measured 2026-10-31.
        InstrumentClass::Forex => (
            vec![Bars, Quotes, Screener, Search, Instrument, Details],
            vec![Bars, Quotes],
            vec![Quotes],
        ),
        // Massive lists no futures-options product (`plugins/massive/README.md`, 2026-10-31).
        InstrumentClass::FutureOption => (vec![], vec![], vec![]),
    };
    Some(DataOffered {
        note: None,
        history,
        live,
        realtime,
        // Stock minute aggregates span the pre-market and after-hours; a
        // fundamentals statement or series; the movers or every snapshot.
        more: match class {
            InstrumentClass::Equity => &[
                "bars session=extended",
                "fundamentals kind",
                "screener scan",
            ],
            InstrumentClass::Index | InstrumentClass::Future | InstrumentClass::Crypto => {
                &["screener scan"]
            }
            _ => &[],
        },
        source: SOURCE,
        as_of: DATA_AUDITED,
        measured: matches!(
            class,
            InstrumentClass::Equity
                | InstrumentClass::Option
                | InstrumentClass::Future
                | InstrumentClass::Crypto
                | InstrumentClass::Forex
        )
        .then_some(DOC),
        quotes: None,
        live_1m: None,
    })
}
