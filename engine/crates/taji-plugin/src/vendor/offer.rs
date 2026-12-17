//! What a vendor's own docs and specs offer, declared beside the source and
//! served by the kernel's `data/coverage` read: a data source's [`Offer`], a
//! venue's [`VenueOffer`]. Taji reads none of it to route; it says what is on
//! offer, as against what Taji sends.

use taji_brokerage::{DataProduct, InstrumentClass, OrderCoverage};

/// What the vendor's own spec offers for one venue × class, beside what
/// Taji's adapters send.
pub struct Offered {
    /// The order cells the vendor's spec offers.
    pub orders: OrderCoverage,
    /// The spec the cells come from.
    pub source: &'static str,
    /// When the spec was read.
    pub as_of: &'static str,
}

/// What the vendor's own spec offers for one provider × class: `history` is
/// asked, `live` streams, `realtime` is answered live on request but not
/// streamed. `measured`, `quotes` and `live_1m` are the row's
/// measured cells, each `None` where no vendor-doc line measures it.
pub struct DataOffered {
    /// The products asked over a range.
    pub history: Vec<DataProduct>,
    /// The products that stream.
    pub live: Vec<DataProduct>,
    /// The products answered live on request but not streamed.
    pub realtime: Vec<DataProduct>,
    /// History asks beyond the product rows, as the word that would ask them.
    pub more: &'static [&'static str],
    /// The spec the cells come from.
    pub source: &'static str,
    /// When the spec was read.
    pub as_of: &'static str,
    /// The measured cell, where a vendor-doc line measures it.
    pub measured: Option<&'static str>,
    /// Whether its quotes are measured, where a vendor-doc line measures them.
    pub quotes: Option<bool>,
    /// Whether the provider's stream closed a 1m bar for this class, as its
    /// vendor doc's dated line measured it: `Some(false)` a stream that dialed
    /// and closed none, `None` unmeasured.
    pub live_1m: Option<bool>,
    /// Why the vendor's other data is not offered, in words.
    pub note: Option<&'static str>,
}

/// A history read's reach, per provider module: `(class, product, from,
/// history)`. `from` is the vendor's first day, `None` where no vendor line
/// states it; `history` is how a past answer is asked: `range` any span,
/// `today` the vendor's now alone, `sessions` one past session per buy. A read
/// absent here reaches `None`, a range if its shape is one, else `today`.
pub type Reach = (
    InstrumentClass,
    DataProduct,
    Option<&'static str>,
    &'static str,
);

/// How a provider's live reads arrive: pushed, or asked every `every_s`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[allow(
    missing_docs,
    reason = "a variant doc turns the wire schema's `enum` into a `oneOf`; the enum's own doc says each"
)]
pub enum Arrival {
    Stream,
    Poll,
}

/// How a provider's live reads arrive (`data/freshness`).
pub struct Fresh {
    /// How they arrive.
    pub how: Arrival,
    /// How often a poll asks, in seconds.
    pub every_s: Option<f64>,
    /// Symbols one upstream holds, per product; a product absent holds any.
    pub at_once: &'static [(DataProduct, usize)],
    /// Each class's hours where a vendor line states them.
    pub hours: &'static [(InstrumentClass, &'static str)],
    /// Whether it streams on a plan key alone (`link`'s tier word `plan`).
    pub plan_only: bool,
    /// Why a lag above 0 is the plan's, worded for the row.
    pub delayed_why: Option<&'static str>,
}

/// A class `InstrumentClass` has no word for, per venue or provider: whether
/// the vendor trades or serves it, what it offers short of trading, the spec
/// that says so, and when it was read.
pub type Unclassed = (
    &'static str,
    &'static str,
    bool,
    Option<&'static str>,
    &'static str,
    &'static str,
);

/// A vendor the build audits and has no adapter for: its word, its data cells,
/// its order and multi-leg cells if it is a venue, the classes with no word.
pub struct NoAdapter {
    /// The vendor's wire word.
    pub word: &'static str,
    /// Its data cells for a class.
    pub data: fn(InstrumentClass) -> Option<DataOffered>,
    /// Its order cells for a class, if it is a venue.
    pub orders: Option<fn(InstrumentClass) -> Option<Offered>>,
    /// Whether it takes multi-leg orders in a class, if it is a venue.
    pub multi_leg: Option<fn(InstrumentClass) -> Option<bool>>,
    /// The classes with no word.
    pub unclassed: &'static [Unclassed],
}

/// What a data source offers ([`Facts::offer`](super::Facts::offer)).
pub struct Offer {
    /// Its data cells for a class; `None` is a pair no audit reads.
    pub data: fn(InstrumentClass) -> Option<DataOffered>,
    /// Each history read's reach.
    pub reach: &'static [Reach],
    /// `None` for a source whose live path is not measured yet.
    pub fresh: Option<&'static Fresh>,
    /// The classes with no word.
    pub unclassed: &'static [Unclassed],
    /// The reads that have no class.
    pub classless: &'static [Classless],
}

/// A read with no class the vendor's own spec offers, asked for its history
/// alone: its product, the spec, when it was read, and what it holds in words.
pub struct Classless {
    /// The product.
    pub product: DataProduct,
    /// The spec that says so.
    pub source: &'static str,
    /// When the spec was read.
    pub as_of: &'static str,
    /// What it holds, in words.
    pub note: &'static str,
}

/// What a venue offers ([`VenueFacts::offer`](super::VenueFacts::offer)); each
/// cell is `None` where no audit reads the class.
pub struct VenueOffer {
    /// Whether the venue itself trades the class, per its doc's `## Trades`.
    pub trades: fn(InstrumentClass) -> Option<bool>,
    /// Whether the venue itself takes multi-leg options.
    pub multi_leg: fn(InstrumentClass) -> Option<bool>,
    /// The order words, TIFs, sessions and sizing its own spec offers.
    pub orders: fn(InstrumentClass) -> Option<Offered>,
    /// The vendor doc whose dated line measures its orders for the class.
    pub measured: fn(InstrumentClass) -> Option<&'static str>,
}
