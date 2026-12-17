use taji_plugin::vendor::brokerage::DataProduct::{
    Bars, Chains, Depth, Imbalance, Instrument, OptionFlow, Quotes, Statistics, Status, Trades,
};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::offer::{Arrival, DataOffered, Fresh, Offer, Reach};

/// What the source offers, for `data/coverage`.
pub static OFFER: Offer = Offer {
    data: offered,
    reach: REACH,
    fresh: Some(&FRESH),
    unclassed: &[],
    classless: &[],
};

/// The data cells of the provider, audited against the vendor.
const DATA_AUDITED: &str = "2026-10-31";

const SOURCE: &str = "github.com/databento/dbn rust/dbn/src/enums.rs, databento-python";
/// `DBIX.CORE` holds the index levels; none of the 30 datasets listed holds a
/// spot crypto pair.
const LISTED: &str = "metadata.list_datasets, 2026-10-31";
const DOC: &str = "plugins/databento/README.md";
/// CME options on futures ride `GLBX.MDP3` beside the futures, one schema list
/// for both (`list_schemas`, `plugins/databento/README.md`); the chain is its `definition`.
const FUTURE_OPTIONS: &str =
    "databento.com/docs/examples/options/options-on-futures-introduction, 2026-09-28";

fn offered(class: InstrumentClass) -> Option<DataOffered> {
    // EQUS, OPRA.PILLAR, GLBX.MDP3: ohlcv, trades, mbp-1/cmbp-1, mbp-10, and
    // the live gateway serves the same schemas. History is measured off
    // `EQUS.MINI`, `XNAS.ITCH`, `GLBX.MDP3` and `OPRA.PILLAR`; an index's
    // (`DBIX.CORE`) and a future option's bars by their `symbology.resolve`,
    // `get_record_count` and `get_cost`, none bought.
    // `statistics` and `status` on every venue dataset (`status` measured by
    // `metadata.list_schemas` on each), `imbalance` on `XNAS.ITCH` alone.
    let (history, live, source) = match class {
        InstrumentClass::Equity => (
            vec![Bars, Trades, Quotes, Depth, Statistics, Imbalance, Status],
            vec![Bars, Trades, Quotes, Depth, Status],
            SOURCE,
        ),
        InstrumentClass::Future => (
            vec![Bars, Trades, Quotes, Depth, Statistics, Status, Instrument],
            vec![Bars, Trades, Quotes, Depth, Status],
            SOURCE,
        ),
        InstrumentClass::FutureOption => (
            vec![Bars, Trades, Quotes, Depth, Chains, Statistics, Status],
            vec![Bars, Trades, Quotes, Depth, Status],
            FUTURE_OPTIONS,
        ),
        InstrumentClass::Option => (
            vec![Bars, Trades, Quotes, Chains, OptionFlow, Statistics, Status],
            vec![Bars, Trades, Quotes, Status],
            SOURCE,
        ),
        // `metadata.list_schemas` on `DBIX.CORE`: mbp-1, trades, bbo-1s,
        // bbo-1m, ohlcv-1s/1m/1h/1d, definition, statistics, status (measured
        // 2026-10-31); the live gateway serves the dataset's schemas.
        InstrumentClass::Index => (
            vec![Bars, Trades, Quotes, Statistics, Status],
            vec![Bars, Quotes, Status],
            LISTED,
        ),
        InstrumentClass::Crypto => (vec![], vec![], LISTED),
        // `symbology.resolve` of `EUR/USD`, `EURUSD` and `6E.SPOT` on
        // `GLBX.MDP3` is not_found (2026-10-31): no spot pair is measured.
        InstrumentClass::Forex => return None,
    };
    let measured = (!history.is_empty()).then_some(DOC);
    Some(DataOffered {
        note: match class {
            InstrumentClass::Equity => Some(
                "intraday bars use EQUS.MINI (proprietary ATS and RegNMS feeds, not consolidated tape volume); daily bars use EQUS.SUMMARY",
            ),
            _ => None,
        },
        history,
        live,
        realtime: Vec::new(),
        // `EQUS.MINI`'s minutes carry pre and post trades; no overnight tape.
        // The live gateway's `start` replays its last 24 hours;
        // `symbology.resolve` spans a continuous future's contracts, and a
        // record product reads one (`continuous:ES.c.0`) or a parent
        // (`parent:ES.FUT`) by its symbology.
        more: match class {
            InstrumentClass::Equity => &[
                "bars session=extended",
                "trades live from",
                "quotes live from",
                "depth live from",
                "status live from",
            ],
            InstrumentClass::Future => &[
                "trades live from",
                "quotes live from",
                "depth live from",
                "status live from",
                "instrument from",
                "instrument to",
                "bars continuous:",
                "trades continuous:",
                "quotes continuous:",
                "depth continuous:",
                "statistics continuous:",
                "statistics parent:",
            ],
            InstrumentClass::FutureOption => &[
                "trades live from",
                "quotes live from",
                "depth live from",
                "status live from",
            ],
            InstrumentClass::Option => {
                &["trades live from", "quotes live from", "status live from"]
            }
            _ => &[],
        },
        source,
        as_of: DATA_AUDITED,
        measured,
        quotes: None,
        live_1m: None,
    })
}

/// Each dataset's first day off `get_dataset_range` (`plugins/databento/README.md` § Entitlement),
/// per the dataset `src/source.rs` `schema` reads the product from. An
/// option chain is one session's `definition` per buy (`plugins/databento/README.md` § Futures and options).
const REACH: &[Reach] = &[
    (InstrumentClass::Equity, Trades, Some("2023-03-28"), "range"),
    (InstrumentClass::Equity, Quotes, Some("2023-03-28"), "range"),
    (InstrumentClass::Equity, Depth, Some("2018-05-01"), "range"),
    (
        InstrumentClass::Equity,
        Statistics,
        Some("2018-05-01"),
        "range",
    ),
    (
        InstrumentClass::Equity,
        Imbalance,
        Some("2018-05-01"),
        "range",
    ),
    (InstrumentClass::Future, Trades, Some("2010-06-06"), "range"),
    (InstrumentClass::Future, Quotes, Some("2010-06-06"), "range"),
    (InstrumentClass::Future, Depth, Some("2010-06-06"), "range"),
    (
        InstrumentClass::Future,
        Statistics,
        Some("2010-06-06"),
        "range",
    ),
    (InstrumentClass::Option, Trades, Some("2013-04-01"), "range"),
    (InstrumentClass::Option, Quotes, Some("2013-04-01"), "range"),
    (
        InstrumentClass::Option,
        Statistics,
        Some("2013-04-01"),
        "range",
    ),
    (
        InstrumentClass::Option,
        Chains,
        Some("2013-04-01"),
        "sessions",
    ),
];

/// Live is plan-only and no session is measured (`plugins/databento/README.md` § What Taji uses).
const FRESH: Fresh = Fresh {
    how: Arrival::Stream,
    every_s: None,
    at_once: &[],
    hours: &[],
    plan_only: true,
    delayed_why: None,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equity_offer_notes_equs_mini_non_consolidated_volume() {
        let equity = (OFFER.data)(InstrumentClass::Equity).expect("equity offer");
        let note = equity
            .note
            .expect("equity offer must state EQUS.MINI volume caveat");
        assert!(
            note.contains("EQUS.MINI"),
            "note should name EQUS.MINI: {note}"
        );
        assert!(
            note.contains("not consolidated"),
            "note should state volume is not consolidated: {note}"
        );
    }
}
