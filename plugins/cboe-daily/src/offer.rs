use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::offer::{DataOffered, Offer};

/// What the source offers, for `data/coverage`: daily index history, its live
/// path not measured.
pub static OFFER: Offer = Offer {
    data,
    reach: &[],
    fresh: None,
    unclassed: &[],
    classless: &[],
};

/// Cboe's CSVs: one file per index, its whole history, read as
/// `plugins/cboe-daily/README.md` measures them.
fn data(class: InstrumentClass) -> Option<DataOffered> {
    (class == InstrumentClass::Index).then(|| DataOffered {
        history: vec![DataProduct::IndexDaily, DataProduct::Statistics],
        live: Vec::new(),
        realtime: Vec::new(),
        more: &[],
        source: "https://cdn-api.cboe.com/api/global/us_indices/daily_prices/<SYM>_History.csv",
        as_of: "2026-11-11",
        measured: None,
        quotes: None,
        live_1m: None,
        note: Some("each index's daily close, and the open, high and low of VIX and VIX1D, and `$SPX`'s implied volatility (the VIX close), and nothing else: no bars, quotes or ticks"),
    })
}
