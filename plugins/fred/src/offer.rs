use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::offer::{Classless, DataOffered, Offer};

/// What the source offers, for `data/coverage`: no class, its live path not
/// measured.
pub static OFFER: Offer = Offer {
    data,
    reach: &[],
    fresh: None,
    unclassed: &[],
    classless: CLASSLESS,
};

fn data(_: InstrumentClass) -> Option<DataOffered> {
    None
}

/// `releases/dates` and ALFRED's `series/observations` at chosen vintages,
/// history alone (FRED streams nothing), valuing the headline releases on the
/// calendar source's rows.
const CLASSLESS: &[Classless] = &[Classless {
    product: DataProduct::Economic,
    source: "https://fred.stlouisfed.org/docs/api/fred/",
    as_of: "2026-10-27",
    note: "the headline releases' dates and each series' observations at each ALFRED vintage, on the calendar source's rows; never stored (FRED's terms)",
}];
