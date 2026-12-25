//! End-to-end order intent model. The ONLY shape any order source (seat,
//! human, agent, reconciler, supervisor, EOD/emergency flatten) may submit to
//! stadium.
//!
//! Deliberately self-contained, and deliberately EXHAUSTIVE. The legacy
//! equity-only order vocabulary this crate once sat beside was
//! `#[non_exhaustive]` -- a new broker adding a variant would NOT break
//! existing exhaustive matches, the opposite of what stadium's risk gate
//! needs -- and it carried vendor-shaped session/override baggage. It does not
//! exist in this repo. Vendor wire fields are derived adapter-side, at the
//! boundary, and never enter this vocabulary.

use rust_decimal::Decimal;
use uuid::Uuid;

use crate::InstrumentClass;
use crate::capabilities::EquitySession;
use crate::data_request::{dated_future_id, dated_future_parts, is_occ, is_ts_option};

/// An order as any source submits it: who sent it, its reference price and
/// what it trades. `intent_id` is the idempotency key: the same id sent twice
/// is one order at the venue.
// Each brokerage adapter maps `intent_id` onto the venue's own dedupe key
// (`ref_id`, `client_order_id`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct OrderIntent {
    /// UUIDv7 — construct with `taji_types::ids::mint("intent")` at every
    /// construction site (sortable by creation time; NOT `Uuid::new_v4()`).
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub intent_id: Uuid,
    /// Broker account number (opaque).
    pub account: String,
    pub source: OrderSource,
    /// Reference price for the risk gate's notional math. REQUIRED: the
    /// gate never prices from a feed, so a symbol with no feed cannot skip
    /// the cap. An option's, one contract or a spread, is per share; the
    /// gate applies the multiplier.
    pub ref_price: Decimal,
    /// When `ref_price` was read, the quote's or snapshot's own instant. An
    /// order whose reference price is older than the risk gate's maximum age
    /// is refused.
    // Set at every construction site; the staleness rule needs this field.
    #[cfg_attr(feature = "schema", schemars(with = "crate::jiff_schema::Timestamp"))]
    pub ref_price_asof: jiff::Timestamp,
    pub kind: OrderKind,
    /// The underlying's price a hedged option order (a single contract whose
    /// fills the venue hedges on the underlying) is gated at, the hedge bounded
    /// at delta 1. Required on a hedged order,
    /// absent on every other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hedge_ref: Option<HedgeRef>,
}

/// A price and the instant it was read, for the risk gate's notional and
/// staleness rules.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct HedgeRef {
    /// The underlying's price.
    pub price: Decimal,
    /// When `price` was read.
    #[cfg_attr(feature = "schema", schemars(with = "crate::jiff_schema::Timestamp"))]
    pub asof: jiff::Timestamp,
}

/// Who sent the order: a strategy seat, the person, their agent, one of
/// Taji's own flattens or reconciles, or an exit Taji worked for one of those.
// Deliberately exhaustive (no `#[non_exhaustive]`): the risk gate matches on
// this; adding a source must break that match at compile time.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum OrderSource {
    Seat(
        /// The seat's id, `<desk_id>/<name>`.
        String,
    ),
    Human,
    Agent(
        /// The agent's name.
        String,
    ),
    EodFlatten,
    EmergencyFlatten,
    Reconciler,
    /// An exit Taji worked on behalf of the owner (`Human`, `Agent`,
    /// `Seat`): a held leg no venue holds, or a protective a fired rule
    /// moved. Risk-reducing on the owner's own position, so the gate passes it
    /// at the source lookup, and attribution resolves through to the owner.
    Exit(Box<OrderSource>),
}

impl OrderSource {
    /// The desk a seat source belongs to, an exit's through its owner, or
    /// `None` for every other source.
    #[must_use]
    pub fn desk_id(&self) -> Option<&str> {
        match self {
            Self::Seat(id) => Some(id.split_once('/')?.0),
            Self::Exit(owner) => owner.desk_id(),
            _ => None,
        }
    }
}

/// [`OrderSource::desk_id`] for a source KEY as `stadium::projection::source_key`
/// spells one (`seat:<desk>/<name>`): what an ownership record carries.
#[must_use]
pub fn desk_of_key(key: &str) -> Option<&str> {
    Some(key.strip_prefix("seat:")?.split_once('/')?.0)
}

/// What the order does, in one of two shapes: one instrument with an
/// optional entry and its exits, or a net-priced spread. The order's word is
/// derived from the shape, never sent. An unknown field is refused.
// Deliberately exhaustive, same rationale as `OrderSource`.
//
// `deny_unknown_fields` here closes a gap `OrderIntent`'s own
// `deny_unknown_fields` does NOT cover: the outer attribute only guards
// `OrderIntent`'s top-level keys, not the fields nested inside whichever
// `OrderKind` variant `kind` deserializes into. `OrderIntent` is persisted to
// the event-sourced journal, so a corrupted or partially-renamed row must
// loud-fail here too, not silently drop a field.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub enum OrderKind {
    /// One instrument with an optional entry and its exits.
    Order {
        instrument: Instrument,
        /// The entry's; with no entry the exits' (the side that closes).
        side: Side,
        /// Shares or contracts; 0 beside `notional`.
        qty: Decimal,
        /// `None`: an exit pair over a held position (an OCO).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry: Option<Exec>,
        /// One tranche is a bracket (or an OTO without a take), several a
        /// multibracket; each exits its own `qty` on the closing side.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        exits: Vec<Tranche>,
        tif: Tif,
        /// Off `regular`, a limit only, on an equity or an option.
        #[serde(default = "regular", skip_serializing_if = "EquitySession::is_regular")]
        session: EquitySession,
        /// Dollars instead of shares, an equity or a pair with no exits.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notional: Option<Decimal>,
        /// Left out on an option, `Close` where the account holds the contract
        /// on the other side, else `Open`, refused while what it holds is
        /// unknown; on any other instrument, the venue's plain buy or sell.
        /// `Open` on a `Sell` is a short, `Close` on a `Buy` a cover.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<PositionIntentEffect>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        constraints: Option<Constraints>,
        /// A reprice walk on a working limit entry.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chase: Option<Chase>,
    },
    /// Legs of one class as one venue order at a net price: options on one
    /// underlying (1..=4), or dated futures on one root (2..=4, both sides).
    Spread {
        legs: Vec<Leg>,
        /// Combos.
        qty: Decimal,
        /// The spread's price as a net credit or debit.
        net: NetPrice,
        tif: Tif,
        /// `extended` is the venue's curb session and `24h` is curb plus the
        /// night; a limit only.
        #[serde(default = "regular", skip_serializing_if = "EquitySession::is_regular")]
        session: EquitySession,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        constraints: Option<Constraints>,
        /// A reprice walk on the net.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chase: Option<Chase>,
        /// Tranches Taji supervises on the net from the entry's first fill
        /// (`fill::Model::SpreadStop`), closing with the reversed spread at
        /// its natural. `take` and `stop.price` are positive amounts in the
        /// entry's word: a credit's stop above it and take below, a debit's
        /// the other way.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        exits: Vec<Tranche>,
    },
}

/// One leg of a spread order.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Leg {
    /// The leg's item, `kind:text` (`option:SPY261016P00500000`).
    #[serde(with = "crate::read::item")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub instrument: Instrument,
    pub side: Side,
    /// >= 1.
    pub ratio: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<PositionIntentEffect>,
}

/// One exit of a single-instrument order: the qty it exits, a take-profit limit
/// and a stop, both on the closing side. Prices are venue prices; the venue
/// mints the leg orders.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Tranche {
    /// What this exit closes, in the order's units.
    pub qty: Decimal,
    /// The take-profit limit price; `None` is a stop alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<Decimal>,
    pub stop: Stop,
    /// What a fill of one exit does to the other.
    #[serde(default, skip_serializing_if = "OcaMode::is_cancel")]
    pub oca: OcaMode,
}

/// A tranche's stop: a stop, or a stop-limit with `limit`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
// `Stop` is the book's stop cover in the wire's schema.
#[cfg_attr(feature = "schema", schemars(rename = "TrancheStop"))]
#[serde(deny_unknown_fields)]
pub struct Stop {
    /// The price the stop triggers at.
    pub price: Decimal,
    /// Makes the stop a stop-limit: once triggered it rests at this limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<Decimal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjust: Option<Adjust>,
}

/// The fill, activation, routing and pricing conditions a venue holds on an
/// order. Each field set is one constraint word; an order carrying one the
/// account's venue does not declare (`read/trading/<acct>/capability`) is
/// refused. A time the order is good until is a `Gtd` time in force, not a
/// constraint.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Constraints {
    /// Fills whole or not at all.
    #[serde(default)]
    pub all_or_none: bool,
    /// The order activates once these rules hold, each joined to the next by
    /// its `join`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activate: Vec<Rule>,
    /// The order activates at this instant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::jiff_schema::Timestamp>")
    )]
    pub activate_at: Option<jiff::Timestamp>,
    /// What prices the order's own stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<Trigger>,
    /// The rules, `activate_at` among them (a cancel-at), cancel the order
    /// instead of activating it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rules_cancel: bool,
    /// The rules are also watched outside regular hours.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rules_outside_rth: bool,
    /// A venue route id off `trading/<acct>/account.routes`; `None` is the
    /// venue's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// What the order's price is pegged to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peg: Option<Peg>,
    /// The peg's offset: an amount, or a percent on a `best` peg on an
    /// alternative trading system route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peg_offset: Option<Offset>,
    /// A `mid` peg's offset when the spread is an odd number of cents wide, on
    /// an alternative trading system route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peg_offset_half: Option<Decimal>,
    /// The least a pegged order trades at once, on an alternative trading
    /// system route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peg_min_qty: Option<u32>,
    /// The least size a `best` peg competes against, on an alternative
    /// trading system route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peg_compete_size: Option<u32>,
    /// Shares shown of the order, a positive whole number; a limit or
    /// stop-limit only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_only: Option<Decimal>,
    /// Shown to no one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub non_display: bool,
    /// Only adds liquidity on the route; needs `book_only`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub add_liquidity: bool,
    /// Never re-routed off the route named.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub book_only: bool,
    /// Shown this far inside the price actually willing to pay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discretionary_price: Option<Decimal>,
    /// A primary-peg order takes its discretion up to its limit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discretionary_to_limit: bool,
    /// No fill smaller than this many shares, 1 up to `qty`; a whole `qty`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_qty: Option<u32>,
    /// Takes every price on the book at once rather than routing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sweep_to_fill: bool,
    /// The venue works it at its own discretion in time and price.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_held: bool,
    /// A good-till-cancelled scale or `ad` algo order works only inside this
    /// window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<Window>,
    /// Placed deactivated: held at the venue, not worked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inactive: bool,
    /// The venue randomizes the order's size; a volatility order alone takes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub randomize_size: bool,
    /// The venue randomizes the order's price; a volatility order alone takes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub randomize_price: bool,
    /// The venue's price-management algorithm prices it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub price_mgmt: bool,
    /// A marketable order routes to the best bid or offer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub marketable_to_bbo: bool,
    /// An auction order that only offsets the imbalance; a Moc, Loc, Moo or Loo.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub imbalance_only: bool,
    /// Seconds parked on the venue's own ATS before it routes out, > 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_to_ats: Option<u32>,
    /// Seconds the order works, > 0, on a Gtd, whose date it replaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u32>,
    /// A ladder of limits below (a buy) or above (a sell) the first; a limit
    /// alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<Scale>,
    /// A venue execution algorithm works the limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub algo: Option<Algo>,
    /// An option order of 50 contracts or more sent as a block; an option alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub block: bool,
    /// The venue delta-hedges each fill with a market order on the
    /// underlying; a single-leg option alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delta_hedge: bool,
    /// Not reduced for an ex-dividend date.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub do_not_reduce: bool,
    /// Which lots a closing order sells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tax_lot: Option<TaxLot>,
    /// The price at which the order activates, > 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activation_price: Option<Decimal>,
    /// What a trailing stop's trail is offset from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_link: Option<LinkBasis>,
    /// What a trailing stop limit's `limit_offset` is offset from, and in
    /// what unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_link: Option<PriceLink>,
    /// A closing order for the whole position, whatever `qty` says.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all_shares: bool,
}

/// Which lots a closing order sells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TaxLot {
    Fifo,
    Lifo,
    HighCost,
    LowCost,
    AverageCost,
    SpecificLot,
    LossHarvester,
}

/// The price a linked price is offset from: a manual one, the order's base,
/// its trigger, the last print, the bid, the ask, the bid or ask on the
/// order's side, the mark, the average.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LinkBasis {
    Manual,
    Base,
    Trigger,
    Last,
    Bid,
    Ask,
    AskBid,
    Mark,
    Average,
}

/// What a linked offset is counted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LinkUnit {
    Value,
    Percent,
    Tick,
}

/// A price set as an offset from `basis`, counted in `unit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PriceLink {
    pub basis: LinkBasis,
    pub unit: LinkUnit,
}

/// An algo working a limit, and its parameters. A member left out is the
/// venue's default. A time is a UTC second, today's where the venue takes a
/// time of day alone; a share of volume a fraction of the market's volume
/// (the venue validates its range); a size the order's
/// units.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "strategy", rename_all = "snake_case", deny_unknown_fields)]
pub enum Algo {
    /// Smart routing at a chosen urgency.
    Adaptive {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        priority: Option<AlgoPriority>,
    },
    /// The volume-weighted average price over the window.
    Vwap {
        /// The most of the market's volume it takes, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_volume_share: Option<Decimal>,
        /// When the algo starts, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_utc: Option<i64>,
        /// When the algo ends, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_utc: Option<i64>,
        /// It keeps working past `end_utc` until filled.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allow_past_end: Option<bool>,
        /// It never takes liquidity.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        no_take_liquidity: Option<bool>,
        /// It speeds up when the market moves its way.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speed_up: Option<bool>,
    },
    /// The time-weighted average price over the window.
    Twap {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pricing: Option<TwapPricing>,
        /// When the algo starts, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_utc: Option<i64>,
        /// When the algo ends, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_utc: Option<i64>,
        /// It keeps working past `end_utc` until filled.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allow_past_end: Option<bool>,
    },
    /// A steady share of the market's volume.
    PercentOfVolume {
        /// The share of the market's volume it works, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        volume_share: Option<Decimal>,
        /// When the algo starts, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_utc: Option<i64>,
        /// When the algo ends, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_utc: Option<i64>,
        /// It never takes liquidity.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        no_take_liquidity: Option<bool>,
    },
    /// The midpoint at the order's arrival.
    ArrivalPrice {
        /// The most of the market's volume it takes, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_volume_share: Option<Decimal>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        risk_aversion: Option<RiskAversion>,
        /// When the algo starts, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_utc: Option<i64>,
        /// When the algo ends, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_utc: Option<i64>,
        /// It tries to fill by the end of the day.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        force_completion: Option<bool>,
        /// It keeps working past `end_utc` until filled.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allow_past_end: Option<bool>,
    },
    /// The closing auction's price.
    ClosePrice {
        /// The most of the market's volume it takes, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_volume_share: Option<Decimal>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        risk_aversion: Option<RiskAversion>,
        /// When the algo starts, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_utc: Option<i64>,
        /// It tries to fill by the end of the day.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        force_completion: Option<bool>,
    },
    /// Hidden, a randomized `display_size` shown.
    DarkIce {
        /// The size shown, randomized by the venue.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_size: Option<Decimal>,
        /// When the algo starts, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_utc: Option<i64>,
        /// When the algo ends, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_utc: Option<i64>,
        /// It keeps working past `end_utc` until filled.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allow_past_end: Option<bool>,
    },
    /// Accumulate/distribute: `component_size` slices `interval_secs` apart.
    Ad {
        /// The size of each slice.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        component_size: Option<Decimal>,
        /// Seconds between slices.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interval_secs: Option<u32>,
        /// The interval varies by up to 20%.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        randomize_time: Option<bool>,
        /// The slice size varies by up to 55%.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        randomize_size: Option<bool>,
        /// The clearing's give-up number.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        give_up: Option<u32>,
        /// It catches up when behind its schedule.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        catch_up: Option<bool>,
        /// Each slice waits for the last to fill.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wait_for_fill: Option<bool>,
        /// When the algo starts, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_utc: Option<i64>,
        /// When the algo ends, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_utc: Option<i64>,
    },
    /// The venue's other accumulate/distribute.
    AccuDistr {
        /// The size of each slice.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        component_size: Option<Decimal>,
        /// Seconds between slices.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interval_secs: Option<u32>,
        /// When the algo starts, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_utc: Option<i64>,
        /// When the algo ends, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_utc: Option<i64>,
        /// The order each slice goes out as.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slice_order: Option<SliceOrder>,
    },
    /// A share of volume that moves with the price: `volume_share`, changed
    /// by `volume_share_change`, held between the bounds.
    PctVolPx {
        /// The share of the market's volume it works, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        volume_share: Option<Decimal>,
        /// How much `volume_share` changes as the price moves.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        volume_share_change: Option<Decimal>,
        /// The least share of volume it works, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_volume_share: Option<Decimal>,
        /// The most of the market's volume it takes, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_volume_share: Option<Decimal>,
        /// When the algo starts, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_utc: Option<i64>,
        /// When the algo ends, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_utc: Option<i64>,
        /// It never takes liquidity.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        no_take_liquidity: Option<bool>,
    },
    /// A share of volume from `start_volume_share` to `end_volume_share` as
    /// the order fills.
    PctVolSz {
        /// The share of volume it starts at, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_volume_share: Option<Decimal>,
        /// The share of volume it ends at, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_volume_share: Option<Decimal>,
        /// When the algo starts, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_utc: Option<i64>,
        /// When the algo ends, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_utc: Option<i64>,
        /// It never takes liquidity.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        no_take_liquidity: Option<bool>,
    },
    /// A share of volume from `start_volume_share` to `end_volume_share`
    /// over the window.
    PctVolTm {
        /// The share of volume it starts at, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_volume_share: Option<Decimal>,
        /// The share of volume it ends at, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_volume_share: Option<Decimal>,
        /// When the algo starts, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_utc: Option<i64>,
        /// When the algo ends, in Unix seconds (UTC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_utc: Option<i64>,
        /// It never takes liquidity.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        no_take_liquidity: Option<bool>,
    },
    /// An option's market impact against its risk of moving.
    BalanceImpactRisk {
        /// The most of the market's volume it takes, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_volume_share: Option<Decimal>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        risk_aversion: Option<RiskAversion>,
        /// It tries to fill by the end of the day.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        force_completion: Option<bool>,
    },
    /// An option at the market's average, at the least impact.
    MinImpact {
        /// The most of the market's volume it takes, a fraction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_volume_share: Option<Decimal>,
    },
}

impl Algo {
    /// One of the gateway venue's option algos, which work an option and nothing else.
    #[must_use]
    pub const fn option(&self) -> bool {
        matches!(
            self,
            Algo::BalanceImpactRisk { .. } | Algo::MinImpact { .. }
        )
    }

    /// The strategy as serde spells it.
    #[must_use]
    pub const fn strategy(&self) -> &'static str {
        match self {
            Algo::Adaptive { .. } => "adaptive",
            Algo::Vwap { .. } => "vwap",
            Algo::Twap { .. } => "twap",
            Algo::PercentOfVolume { .. } => "percent_of_volume",
            Algo::ArrivalPrice { .. } => "arrival_price",
            Algo::ClosePrice { .. } => "close_price",
            Algo::DarkIce { .. } => "dark_ice",
            Algo::Ad { .. } => "ad",
            Algo::AccuDistr { .. } => "accu_distr",
            Algo::PctVolPx { .. } => "pct_vol_px",
            Algo::PctVolSz { .. } => "pct_vol_sz",
            Algo::PctVolTm { .. } => "pct_vol_tm",
            Algo::BalanceImpactRisk { .. } => "balance_impact_risk",
            Algo::MinImpact { .. } => "min_impact",
        }
    }
}

/// An adaptive algo's urgency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AlgoPriority {
    Urgent,
    Normal,
    Patient,
}

/// How far an algo trades price for speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RiskAversion {
    GetDone,
    Aggressive,
    Neutral,
    Passive,
}

/// The price a TWAP's slices take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TwapPricing {
    Marketable,
    MatchingMidpoint,
    MatchingSameSide,
    MatchingLast,
}

/// The order an algo's slice goes out as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SliceOrder {
    Limit,
    Market,
    Relative,
}

/// The unit pegs keep their strings (`"best"`); `bench` is tagged
/// (`{"bench": {…}}`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Peg {
    /// The same side's best, more aggressive by the offset.
    Best,
    /// The midpoint.
    Mid,
    /// The other side's best, less aggressive by the offset.
    Market,
    /// The same side's best, less aggressive by the offset.
    BestPassive,
    /// Starts at `start` and moves `change` for every `reference_change`
    /// `symbol` moves off `reference`, down with it when `decrease`.
    Bench {
        /// The benchmark the peg follows.
        symbol: String,
        /// The peg's starting price.
        start: Decimal,
        /// The benchmark's price the moves are measured from.
        reference: Decimal,
        /// How far the peg moves for each `reference_change`.
        change: Decimal,
        /// The benchmark's move that moves the peg by `change`.
        reference_change: Decimal,
        /// The pegged price decreases by `change` instead of increasing.
        #[serde(default)]
        decrease: bool,
    },
}

impl Peg {
    #[must_use]
    pub const fn wire(&self) -> &'static str {
        match self {
            Peg::Best => "best",
            Peg::Mid => "mid",
            Peg::Market => "market",
            Peg::BestPassive => "best_passive",
            Peg::Bench { .. } => "bench",
        }
    }
}

/// A peg's offset from its reference price.
// Its own type beside `Trail`: a trail and an offset are different facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Offset {
    Amount(
        /// A price amount.
        Decimal,
    ),
    Percent(
        /// A percent of the price, `2` for 2 %.
        Decimal,
    ),
}

/// A scale ladder: `level_size` shares at the limit, then each next level
/// `increment` further off; the other fields are the venue's extended scale.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Scale {
    /// Shares at the first level.
    pub level_size: u32,
    /// Each level after the first; `level_size` when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_level_size: Option<u32>,
    /// How far each level is from the one before it.
    pub increment: Decimal,
    /// The amount the ladder's price adjusts by every `adjust_interval_secs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjust_value: Option<Decimal>,
    /// Seconds between price adjustments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjust_interval_secs: Option<u32>,
    /// A filled level's profit-taking order this far off its price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profit_offset: Option<Decimal>,
    /// The ladder restarts once all of it has filled and been taken off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_reset: bool,
    /// The ladder's initial position, in shares.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init_position: Option<u32>,
    /// The initial quantity to fill, in shares.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init_fill_qty: Option<u32>,
    /// The venue adjusts the position by a random percent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub random_percent: bool,
}

/// What prices a stop or a price rule: the last print or the quote, once or
/// twice in a row, or the midpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    DoubleBidAsk,
    Last,
    DoubleLast,
    BidAsk,
    LastOrBidAsk,
    Midpoint,
}

/// `start` to `end`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Window {
    /// When the window opens.
    #[cfg_attr(feature = "schema", schemars(with = "crate::jiff_schema::Timestamp"))]
    pub start: jiff::Timestamp,
    /// When the window closes.
    #[cfg_attr(feature = "schema", schemars(with = "crate::jiff_schema::Timestamp"))]
    pub end: jiff::Timestamp,
}

impl Constraints {
    /// Any field set: an empty `Constraints` routes and sends as none.
    #[must_use]
    pub fn is_set(&self) -> bool {
        !self.words().is_empty()
    }

    /// The word of each field set, in [`ConstraintWord::ALL`]'s order; a rule
    /// is its kind's word, a price rule's `trigger` is `trigger`.
    #[must_use]
    pub fn words(&self) -> Vec<ConstraintWord> {
        let Self {
            all_or_none,
            activate,
            activate_at,
            trigger,
            rules_cancel,
            rules_outside_rth,
            route,
            peg,
            peg_offset,
            peg_offset_half,
            peg_min_qty,
            peg_compete_size,
            show_only,
            non_display,
            add_liquidity,
            book_only,
            discretionary_price,
            discretionary_to_limit,
            min_qty,
            sweep_to_fill,
            not_held,
            active,
            inactive,
            randomize_size,
            randomize_price,
            price_mgmt,
            marketable_to_bbo,
            imbalance_only,
            post_to_ats,
            duration_secs,
            scale,
            algo,
            block,
            delta_hedge,
            do_not_reduce,
            tax_lot,
            activation_price,
            stop_link,
            limit_link,
            all_shares,
        } = self;
        let ruled = |word| activate.iter().any(|rule| rule.word() == word);
        let triggered = trigger.is_some()
            || activate
                .iter()
                .any(|rule| matches!(rule, Rule::Price(p) if p.trigger.is_some()));
        ConstraintWord::ALL
            .into_iter()
            .filter(|word| match word {
                ConstraintWord::AllOrNone => *all_or_none,
                ConstraintWord::Activate
                | ConstraintWord::ActivateVolume
                | ConstraintWord::ActivateChange
                | ConstraintWord::ActivateMargin
                | ConstraintWord::ActivateFill => ruled(*word),
                ConstraintWord::ActivateAt => activate_at.is_some(),
                ConstraintWord::Trigger => triggered,
                ConstraintWord::RulesCancel => *rules_cancel,
                ConstraintWord::RulesOutsideRth => *rules_outside_rth,
                ConstraintWord::Route => route.is_some(),
                ConstraintWord::Peg => peg.is_some(),
                ConstraintWord::PegOffset => peg_offset.is_some(),
                ConstraintWord::PegOffsetHalf => peg_offset_half.is_some(),
                ConstraintWord::PegMinQty => peg_min_qty.is_some(),
                ConstraintWord::PegCompeteSize => peg_compete_size.is_some(),
                ConstraintWord::ShowOnly => show_only.is_some(),
                ConstraintWord::NonDisplay => *non_display,
                ConstraintWord::AddLiquidity => *add_liquidity,
                ConstraintWord::BookOnly => *book_only,
                ConstraintWord::DiscretionaryPrice => discretionary_price.is_some(),
                ConstraintWord::DiscretionaryToLimit => *discretionary_to_limit,
                ConstraintWord::MinQty => min_qty.is_some(),
                ConstraintWord::SweepToFill => *sweep_to_fill,
                ConstraintWord::NotHeld => *not_held,
                ConstraintWord::Active => active.is_some(),
                ConstraintWord::Inactive => *inactive,
                ConstraintWord::RandomizeSize => *randomize_size,
                ConstraintWord::RandomizePrice => *randomize_price,
                ConstraintWord::PriceMgmt => *price_mgmt,
                ConstraintWord::MarketableToBbo => *marketable_to_bbo,
                ConstraintWord::ImbalanceOnly => *imbalance_only,
                ConstraintWord::PostToAts => post_to_ats.is_some(),
                ConstraintWord::DurationSecs => duration_secs.is_some(),
                ConstraintWord::Scale => scale.is_some(),
                ConstraintWord::Algo => algo.is_some(),
                ConstraintWord::Block => *block,
                ConstraintWord::DeltaHedge => *delta_hedge,
                ConstraintWord::DoNotReduce => *do_not_reduce,
                ConstraintWord::TaxLot => tax_lot.is_some(),
                ConstraintWord::ActivationPrice => activation_price.is_some(),
                ConstraintWord::StopLink => stop_link.is_some(),
                ConstraintWord::LimitLink => limit_link.is_some(),
                ConstraintWord::AllShares => *all_shares,
                // A group's or a spread's, not a field here: `OrderKind::words`.
                ConstraintWord::Adjust | ConstraintWord::Oca | ConstraintWord::CrossExpiry => false,
            })
            .collect()
    }

    /// The first field set that an equity takes and a future does not
    /// (`show_only` both take).
    #[must_use]
    pub fn equity_only(&self) -> Option<&'static str> {
        [
            ("peg", self.peg.is_some()),
            ("non_display", self.non_display),
            ("add_liquidity", self.add_liquidity),
            ("book_only", self.book_only),
            ("discretionary_price", self.discretionary_price.is_some()),
            ("scale", self.scale.is_some()),
        ]
        .into_iter()
        .find_map(|(word, set)| set.then_some(word))
    }

    /// The first field set that takes a limit or stop-limit alone.
    fn limit_only(&self) -> Option<&'static str> {
        [
            ("show_only", self.show_only.is_some()),
            ("add_liquidity", self.add_liquidity),
            ("book_only", self.book_only),
            ("discretionary_price", self.discretionary_price.is_some()),
        ]
        .into_iter()
        .find_map(|(word, set)| set.then_some(word))
    }
}

/// One order constraint field, or one kind of `activate` rule: the word a
/// venue's `OrderCoverage.constraints` declares and a refusal names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ConstraintWord {
    AllOrNone,
    Activate,
    ActivateVolume,
    ActivateChange,
    ActivateMargin,
    ActivateFill,
    ActivateAt,
    Trigger,
    RulesCancel,
    RulesOutsideRth,
    Route,
    Peg,
    PegOffset,
    PegOffsetHalf,
    PegMinQty,
    PegCompeteSize,
    ShowOnly,
    NonDisplay,
    AddLiquidity,
    BookOnly,
    DiscretionaryPrice,
    DiscretionaryToLimit,
    MinQty,
    SweepToFill,
    NotHeld,
    Active,
    Inactive,
    RandomizeSize,
    RandomizePrice,
    PriceMgmt,
    MarketableToBbo,
    ImbalanceOnly,
    PostToAts,
    DurationSecs,
    Scale,
    Algo,
    Block,
    DeltaHedge,
    /// A group's stop leg that moves once a price trades.
    Adjust,
    /// A group's exit pair in a one-cancels-all mode other than the default.
    Oca,
    DoNotReduce,
    TaxLot,
    ActivationPrice,
    StopLink,
    LimitLink,
    AllShares,
    /// A spread whose option legs hold more than one expiry: a calendar or
    /// diagonal.
    CrossExpiry,
}

impl ConstraintWord {
    /// One brokerage's own order fields (`specialInstruction`'s do-not-reduce and
    /// all-shares, `taxLotMethod`, `activationPrice`, the price links), which
    /// no other venue here has.
    #[must_use]
    pub const fn declared_only(self) -> bool {
        matches!(
            self,
            ConstraintWord::DoNotReduce
                | ConstraintWord::TaxLot
                | ConstraintWord::ActivationPrice
                | ConstraintWord::StopLink
                | ConstraintWord::LimitLink
                | ConstraintWord::AllShares
        )
    }

    /// The gateway venue's builder for it names STK (a passive peg's, STK and WAR) and no
    /// option on its `Products:` line.
    #[must_use]
    pub const fn stock_only(self) -> bool {
        matches!(
            self,
            ConstraintWord::PegOffsetHalf
                | ConstraintWord::PegMinQty
                | ConstraintWord::PegCompeteSize
                | ConstraintWord::ShowOnly
                | ConstraintWord::NonDisplay
                | ConstraintWord::AddLiquidity
                | ConstraintWord::BookOnly
                | ConstraintWord::DiscretionaryPrice
                | ConstraintWord::DiscretionaryToLimit
                | ConstraintWord::PriceMgmt
                | ConstraintWord::MarketableToBbo
                | ConstraintWord::ImbalanceOnly
                | ConstraintWord::PostToAts
                | ConstraintWord::DurationSecs
        )
    }

    pub const ALL: [ConstraintWord; 47] = [
        ConstraintWord::AllOrNone,
        ConstraintWord::Activate,
        ConstraintWord::ActivateVolume,
        ConstraintWord::ActivateChange,
        ConstraintWord::ActivateMargin,
        ConstraintWord::ActivateFill,
        ConstraintWord::ActivateAt,
        ConstraintWord::Trigger,
        ConstraintWord::RulesCancel,
        ConstraintWord::RulesOutsideRth,
        ConstraintWord::Route,
        ConstraintWord::Peg,
        ConstraintWord::PegOffset,
        ConstraintWord::PegOffsetHalf,
        ConstraintWord::PegMinQty,
        ConstraintWord::PegCompeteSize,
        ConstraintWord::ShowOnly,
        ConstraintWord::NonDisplay,
        ConstraintWord::AddLiquidity,
        ConstraintWord::BookOnly,
        ConstraintWord::DiscretionaryPrice,
        ConstraintWord::DiscretionaryToLimit,
        ConstraintWord::MinQty,
        ConstraintWord::SweepToFill,
        ConstraintWord::NotHeld,
        ConstraintWord::Active,
        ConstraintWord::Inactive,
        ConstraintWord::RandomizeSize,
        ConstraintWord::RandomizePrice,
        ConstraintWord::PriceMgmt,
        ConstraintWord::MarketableToBbo,
        ConstraintWord::ImbalanceOnly,
        ConstraintWord::PostToAts,
        ConstraintWord::DurationSecs,
        ConstraintWord::Scale,
        ConstraintWord::Algo,
        ConstraintWord::Block,
        ConstraintWord::DeltaHedge,
        ConstraintWord::Adjust,
        ConstraintWord::Oca,
        ConstraintWord::DoNotReduce,
        ConstraintWord::TaxLot,
        ConstraintWord::ActivationPrice,
        ConstraintWord::StopLink,
        ConstraintWord::LimitLink,
        ConstraintWord::AllShares,
        ConstraintWord::CrossExpiry,
    ];

    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            ConstraintWord::AllOrNone => "all_or_none",
            ConstraintWord::Activate => "activate",
            ConstraintWord::ActivateVolume => "activate_volume",
            ConstraintWord::ActivateChange => "activate_change",
            ConstraintWord::ActivateMargin => "activate_margin",
            ConstraintWord::ActivateFill => "activate_fill",
            ConstraintWord::ActivateAt => "activate_at",
            ConstraintWord::Trigger => "trigger",
            ConstraintWord::RulesCancel => "rules_cancel",
            ConstraintWord::RulesOutsideRth => "rules_outside_rth",
            ConstraintWord::Route => "route",
            ConstraintWord::Peg => "peg",
            ConstraintWord::PegOffset => "peg_offset",
            ConstraintWord::PegOffsetHalf => "peg_offset_half",
            ConstraintWord::PegMinQty => "peg_min_qty",
            ConstraintWord::PegCompeteSize => "peg_compete_size",
            ConstraintWord::ShowOnly => "show_only",
            ConstraintWord::NonDisplay => "non_display",
            ConstraintWord::AddLiquidity => "add_liquidity",
            ConstraintWord::BookOnly => "book_only",
            ConstraintWord::DiscretionaryPrice => "discretionary_price",
            ConstraintWord::DiscretionaryToLimit => "discretionary_to_limit",
            ConstraintWord::MinQty => "min_qty",
            ConstraintWord::SweepToFill => "sweep_to_fill",
            ConstraintWord::NotHeld => "not_held",
            ConstraintWord::Active => "active",
            ConstraintWord::Inactive => "inactive",
            ConstraintWord::RandomizeSize => "randomize_size",
            ConstraintWord::RandomizePrice => "randomize_price",
            ConstraintWord::PriceMgmt => "price_mgmt",
            ConstraintWord::MarketableToBbo => "marketable_to_bbo",
            ConstraintWord::ImbalanceOnly => "imbalance_only",
            ConstraintWord::PostToAts => "post_to_ats",
            ConstraintWord::DurationSecs => "duration_secs",
            ConstraintWord::Scale => "scale",
            ConstraintWord::Algo => "algo",
            ConstraintWord::Block => "block",
            ConstraintWord::DeltaHedge => "delta_hedge",
            ConstraintWord::Adjust => "adjust",
            ConstraintWord::Oca => "oca",
            ConstraintWord::DoNotReduce => "do_not_reduce",
            ConstraintWord::TaxLot => "tax_lot",
            ConstraintWord::ActivationPrice => "activation_price",
            ConstraintWord::StopLink => "stop_link",
            ConstraintWord::LimitLink => "limit_link",
            ConstraintWord::AllShares => "all_shares",
            ConstraintWord::CrossExpiry => "cross_expiry",
        }
    }
}

/// One activation rule. Untagged: its keys pick its kind, so a price rule
/// written before the others reads as one; no kind's keys are a subset of
/// another's, so a rule missing a key is an error, never another kind.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum Rule {
    Price(PriceRule),
    Volume(VolumeRule),
    Change(ChangeRule),
    Margin(MarginRule),
    Fill(FillRule),
}

impl Rule {
    #[must_use]
    pub const fn word(&self) -> ConstraintWord {
        match self {
            Rule::Price(_) => ConstraintWord::Activate,
            Rule::Volume(_) => ConstraintWord::ActivateVolume,
            Rule::Change(_) => ConstraintWord::ActivateChange,
            Rule::Margin(_) => ConstraintWord::ActivateMargin,
            Rule::Fill(_) => ConstraintWord::ActivateFill,
        }
    }

    #[must_use]
    pub const fn join(&self) -> Join {
        match self {
            Rule::Price(PriceRule { join, .. })
            | Rule::Volume(VolumeRule { join, .. })
            | Rule::Change(ChangeRule { join, .. })
            | Rule::Margin(MarginRule { join, .. })
            | Rule::Fill(FillRule { join, .. }) => *join,
        }
    }
}

/// The symbol's price against `price`; `trigger` names what prices it (the
/// venue's default when `None`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PriceRule {
    /// The symbol whose price is watched.
    pub symbol: String,
    pub predicate: Predicate,
    /// What the symbol's price is compared with.
    pub price: Decimal,
    #[serde(default)]
    pub join: Join,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<Trigger>,
    /// Taji's judge, as an `on` stop's: set, Taji holds the rule on any venue and never sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<crate::supervisor::Judge>,
}

/// The symbol's volume today against `volume` shares.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct VolumeRule {
    /// The symbol whose volume is watched.
    pub symbol: String,
    pub predicate: Predicate,
    /// What the symbol's volume is compared with, in shares.
    pub volume: u32,
    #[serde(default)]
    pub join: Join,
}

/// The symbol's percent change since the last close against `percent`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ChangeRule {
    /// The symbol whose change is watched.
    pub symbol: String,
    pub predicate: Predicate,
    /// What the symbol's percent change is compared with, `2` for 2 %.
    pub percent: Decimal,
    #[serde(default)]
    pub join: Join,
}

/// The account's margin cushion against `cushion`, 0 to 100 percent. Its own
/// key, so a change rule missing its symbol never reads as one.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct MarginRule {
    pub predicate: Predicate,
    /// What the account's margin cushion is compared with, 0 to 100.
    pub cushion: u32,
    #[serde(default)]
    pub join: Join,
}

/// Holds once any order of the account fills in `symbol` of `class`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct FillRule {
    /// The symbol whose fill holds the rule.
    pub symbol: String,
    pub class: InstrumentClass,
    #[serde(default)]
    pub join: Join,
}

/// How a rule compares the watched value with its threshold: `Lt` below,
/// `Lte` at or below, `Gt` above, `Gte` at or above.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Predicate {
    Lt,
    Lte,
    Gt,
    Gte,
}

/// How a rule joins the next in `activate`: `And` both must hold, `Or` either.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Join {
    #[default]
    And,
    Or,
}

/// Which way an order or one of a spread's legs trades.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Side {
    Buy,
    Sell,
}

/// What an option gives its holder: a `Call` the right to buy the underlying
/// at the strike, a `Put` the right to sell it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum OptionRight {
    Call,
    Put,
}

/// Whether an order opens a position or closes one: `Open` on a sell is a
/// short, `Close` on a buy a cover.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum PositionIntentEffect {
    Open,
    Close,
}

/// What an order trades, identity only: side, effect and ratio stay on the
/// order.
// Adding a class is one variant here and one `InstrumentClass`.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Instrument {
    /// A stock or fund by its symbol.
    Equity {
        /// The ticker.
        symbol: String,
    },
    /// `root` the OCC series (`SPXW`); its underlying (`SPX`) is `Instrument::underlying`.
    Option {
        /// The OCC series, which can differ from the underlying's symbol.
        root: String,
        /// The expiration date.
        #[cfg_attr(feature = "schema", schemars(with = "crate::jiff_schema::Date"))]
        expiry: jiff::civil::Date,
        /// The strike price per share.
        strike: Decimal,
        right: OptionRight,
    },
    /// A dated contract by its fields (`ESZ26`: `ES`, 2026, 12), so every vendor's spelling of
    /// it is one key.
    Future {
        /// The futures root, `ES` of `ESZ26`.
        root: String,
        /// The four-digit year of the contract's month.
        year: u16,
        /// The contract's month, 1 to 12.
        month: u8,
    },
    /// An option on a future.
    FutureOption {
        /// The contract as `NQZ26 C30750`: the future, the right and the strike,
        /// then a trading class where it differs from the root.
        contract: String,
    },
    /// A crypto pair.
    Crypto {
        /// The pair as `BTC/USD`.
        pair: String,
    },
    /// A currency pair of two ISO 4217 codes.
    Forex {
        /// The pair as `EUR/USD`.
        pair: String,
    },
    /// An index, which is not tradable itself.
    Index {
        /// The symbol with its `$`, `$SPX`.
        symbol: String,
    },
}

impl Instrument {
    #[must_use]
    pub const fn class(&self) -> InstrumentClass {
        match self {
            Self::Equity { .. } => InstrumentClass::Equity,
            Self::Option { .. } => InstrumentClass::Option,
            Self::Future { .. } => InstrumentClass::Future,
            Self::FutureOption { .. } => InstrumentClass::FutureOption,
            Self::Crypto { .. } => InstrumentClass::Crypto,
            Self::Forex { .. } => InstrumentClass::Forex,
            Self::Index { .. } => InstrumentClass::Index,
        }
    }

    /// The one label, the join key for every venue string: symbol / pair; a future
    /// `{root}{M}{yy}` ([`dated_future_id`]); an option as OCC
    /// (`{root}{yymmdd}{C|P}{strike*1000:08}`), so `of_symbol(id()) == Some(self)`.
    #[must_use]
    pub fn id(&self) -> String {
        match self {
            Self::Equity { symbol } | Self::Index { symbol } => symbol.clone(),
            Self::Future { root, year, month } => dated_future_id(root, *year, *month),
            Self::FutureOption { contract } => contract.clone(),
            Self::Crypto { pair } | Self::Forex { pair } => pair.clone(),
            Self::Option {
                root,
                expiry,
                strike,
                right,
            } => format!(
                "{root}{:02}{:02}{:02}{}{:08}",
                expiry.year() % 100,
                expiry.month(),
                expiry.day(),
                match right {
                    OptionRight::Call => 'C',
                    OptionRight::Put => 'P',
                },
                strike
                    .checked_mul(Decimal::ONE_THOUSAND)
                    .and_then(|milli| rust_decimal::prelude::ToPrimitive::to_i64(&milli.trunc()))
                    .unwrap_or_default()
            ),
        }
    }

    /// What the contract is on: an option's [`crate::chain::underlying_of`] its root
    /// (`SPXW` → `SPX`), a future's root, else the symbol or pair.
    #[must_use]
    pub fn underlying(&self) -> &str {
        match self {
            Self::Option { root, .. } => crate::chain::underlying_of(root),
            Self::Future { root, .. } => root,
            Self::Equity { symbol } | Self::Index { symbol } => symbol,
            Self::FutureOption { contract } => contract,
            Self::Crypto { pair } | Self::Forex { pair } => pair,
        }
    }

    /// [`InstrumentClass::of_symbol`]'s rule with the parts: `None` for an option spelling
    /// [`option_parts`] refuses and for a continuous future (`@ES`), which no one holds.
    /// `ESZ6` and `ESZ26` are one `Future`.
    #[must_use]
    pub fn of_symbol(spelling: &str) -> Option<Self> {
        let s = spelling.trim();
        Some(match InstrumentClass::of_symbol(s) {
            // An adjusted root (`GM1`) classes as an equity; its OCC tail still spells it.
            InstrumentClass::Equity => match option_parts(s) {
                Some((root, expiry, strike, right)) => Self::Option {
                    root,
                    expiry,
                    strike,
                    right,
                },
                None => Self::Equity { symbol: s.into() },
            },
            InstrumentClass::Future => {
                let (root, year, month) = dated_future_parts(s)?;
                Self::Future {
                    root: root.into(),
                    year,
                    month,
                }
            }
            InstrumentClass::FutureOption => Self::FutureOption { contract: s.into() },
            InstrumentClass::Crypto => Self::Crypto { pair: s.into() },
            InstrumentClass::Forex => Self::Forex { pair: s.into() },
            InstrumentClass::Index => Self::Index { symbol: s.into() },
            InstrumentClass::Option => {
                let (root, expiry, strike, right) = option_parts(s)?;
                Self::Option {
                    root,
                    expiry,
                    strike,
                    right,
                }
            }
        })
    }
}

/// A spread's net price: a credit it receives or a debit it pays, each a
/// positive amount, or even.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum NetPrice {
    Credit(
        /// The amount received, > 0.
        Decimal,
    ),
    Debit(
        /// The amount paid, > 0.
        Decimal,
    ),
    Even,
}

impl NetPrice {
    /// The net as a [`crate::spread::NetQuote`] signs it: a credit negative.
    #[must_use]
    pub fn signed(&self) -> Decimal {
        match self {
            NetPrice::Credit(px) => -*px,
            NetPrice::Debit(px) => *px,
            NetPrice::Even => Decimal::ZERO,
        }
    }

    /// The net a signed price names.
    #[must_use]
    pub fn of_signed(px: Decimal) -> Self {
        match px.cmp(&Decimal::ZERO) {
            std::cmp::Ordering::Less => NetPrice::Credit(-px),
            std::cmp::Ordering::Greater => NetPrice::Debit(px),
            std::cmp::Ordering::Equal => NetPrice::Even,
        }
    }

    /// `credit`, `debit` or `even`.
    #[must_use]
    pub const fn word(&self) -> &'static str {
        match self {
            NetPrice::Credit(_) => "credit",
            NetPrice::Debit(_) => "debit",
            NetPrice::Even => "even",
        }
    }
}

/// A bounded reprice walk the kernel runs on a working limit or spread: every
/// `every_secs` the price moves `step` toward `cap`, both in the order's own
/// words (a buy's or a debit's cap above the start, a sell's or a credit's
/// below; an even spread walks into a debit), then `then`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Chase {
    /// Seconds between reprices.
    pub every_secs: u32,
    /// How far each reprice moves the price toward `cap`.
    pub step: Decimal,
    /// The price the walk stops at: above the start for a buy or a debit,
    /// below for a sell or a credit.
    pub cap: Decimal,
    #[serde(default)]
    pub then: ChaseEnd,
}

impl Chase {
    /// `ChaseStep` where `step` is not a whole number of `tick`s, at least one:
    /// a walk off the grid sends a price the venue refuses.
    ///
    /// # Errors
    /// `ChaseStep`.
    pub fn on_tick(&self, tick: Decimal) -> Result<(), IntentError> {
        let bound = if self.step < tick {
            StepBound::Tick(tick)
        } else if (self.step % tick).is_zero() {
            return Ok(());
        } else {
            StepBound::Multiple(tick)
        };
        Err(IntentError::ChaseStep {
            step: self.step,
            bound,
        })
    }
}

/// What a chase does at its cap: rest there, cancel one interval later, or
/// cross: one interval past the cap, reprice to its legs' natural (a
/// debit pays the asks and takes the bids, a credit the reverse) until it fills.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ChaseEnd {
    #[default]
    Hold,
    Cancel,
    Cross,
}

/// The OCC series root a gate underlying's contracts are spelled with: a
/// standard option's root IS its underlying (1-6 ASCII uppercase letters).
/// `SPX` is the AM-settled monthly and `SPXW` the PM-settled weekly, two
/// series, so an order names the one it means.
///
/// `None` is unspellable: a digit marks an adjusted or mini contract (`GM1`,
/// `AAPL7`), and lowercase or empty is no root at all: such a contract has no
/// multiplier in [`crate::facts::Facts::table`].
#[must_use]
pub fn occ_root(underlying: &str) -> Option<&str> {
    ((1..=6).contains(&underlying.len()) && underlying.bytes().all(|b| b.is_ascii_uppercase()))
        .then_some(underlying)
}

/// The compact OCC symbol of a contract on `underlying` (`SPY260717C00500000`),
/// the root `occ_root` names where it names one. `None` for a strike the eight
/// digits cannot spell.
#[must_use]
pub fn occ_symbol(
    underlying: &str,
    expiry: jiff::civil::Date,
    strike: Decimal,
    right: OptionRight,
) -> Option<String> {
    let root = occ_root(underlying).unwrap_or(underlying);
    let milli = strike * Decimal::from(1000);
    if milli.is_sign_negative() || !milli.fract().is_zero() || milli >= Decimal::from(100_000_000) {
        return None;
    }
    let right = match right {
        OptionRight::Call => 'C',
        OptionRight::Put => 'P',
    };
    Some(format!(
        "{root}{:02}{:02}{:02}{right}{:08}",
        expiry.year() % 100,
        expiry.month(),
        expiry.day(),
        milli.normalize()
    ))
}

/// Once `at` trades, the stop leg becomes `to`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Adjust {
    /// The price that, once it trades, applies `to`.
    pub at: Decimal,
    /// What the stop leg becomes.
    pub to: AdjustTo,
}

/// What an adjusted stop leg becomes once its price trades.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum AdjustTo {
    Stop(
        /// The stop price.
        Decimal,
    ),
    /// A stop-limit.
    StopLimit {
        /// The price that triggers it.
        stop: Decimal,
        /// The limit it rests at once triggered.
        limit: Decimal,
    },
    /// A trailing stop.
    TrailingStop {
        /// The stop price it starts from.
        stop: Decimal,
        trail: Trail,
    },
}

/// What a fill of one member of an exit pair does to the other: cancels it,
/// or cuts it by the filled qty; "block" routes one member at a time, so the
/// pair never fills twice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum OcaMode {
    #[default]
    CancelWithBlock,
    ReduceWithBlock,
    ReduceNonBlock,
}

impl OcaMode {
    #[must_use]
    pub fn is_cancel(&self) -> bool {
        *self == OcaMode::CancelWithBlock
    }

    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            OcaMode::CancelWithBlock => "cancel_with_block",
            OcaMode::ReduceWithBlock => "reduce_with_block",
            OcaMode::ReduceNonBlock => "reduce_non_block",
        }
    }
}

/// How an order executes, one vocabulary for every class; a word the
/// order's class does not take is refused.
// Which words a class takes is `OrderWord::on`, checked by
// `OrderKind::validate`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Exec {
    Market,
    /// Rests at a limit price.
    Limit(
        /// The limit price.
        Decimal,
    ),
    /// Standalone resting stop (order_class simple): triggers at the stop price,
    /// then executes as a market order. The RESTING-ONLY tier's crash floor.
    Stop(
        /// The stop price.
        Decimal,
    ),
    /// Standalone resting stop-limit: triggers at `stop`, rests as a limit at
    /// `limit`.
    StopLimit {
        /// The price that triggers the order.
        stop: Decimal,
        /// The limit it rests at once triggered.
        limit: Decimal,
    },
    Moc,
    Moo,
    /// Trails the market by an amount or a percent, then executes at market.
    TrailingStop(Trail),
    /// Limit-priced opening auction.
    Loo(
        /// The limit price.
        Decimal,
    ),
    /// Limit-priced closing auction.
    Loc(
        /// The limit price.
        Decimal,
    ),
    /// Trails as `TrailingStop` does, then rests as a limit `limit_offset`
    /// from the stop.
    TrailingStopLimit {
        trail: Trail,
        /// How far the limit rests from the stop.
        limit_offset: Decimal,
    },
    /// Market if touched: a market order once the trigger trades.
    Mit(
        /// The price that triggers the market order.
        Decimal,
    ),
    /// Limit if touched: a limit at `limit` once `trigger` trades.
    Lit {
        /// The price that triggers the limit order.
        trigger: Decimal,
        /// The limit it rests at once triggered.
        limit: Decimal,
    },
    /// Market to limit: fills at the market, the rest resting at that price.
    Mtl,
    /// The venue's pre-open auction at a limit; `Tif::Day` alone.
    Auction(
        /// The limit price.
        Decimal,
    ),
    /// The gateway venue's volatility order, an option alone: priced at `volatility`, a
    /// fraction (`0.25` is 25 %) per `per`, the venue computing the limit off
    /// the underlying's `reference` price, re-computed as it moves when
    /// `continuous`, cancelled when the underlying leaves `stock_range`, each
    /// fill delta-hedged on the underlying by `hedge`.
    Vol {
        /// The volatility to price at, a fraction (`0.25` is 25 %) per `per`.
        volatility: Decimal,
        per: VolPer,
        /// The venue re-computes the limit as the underlying moves.
        #[serde(default)]
        continuous: bool,
        #[serde(default)]
        reference: VolReference,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stock_range: Option<StockRange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hedge: Option<VolHedge>,
    },
}

/// How far a trailing stop trails the market: a price amount, a percent or a
/// number of ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Trail {
    Amount(
        /// A price amount.
        Decimal,
    ),
    Percent(
        /// A percent of the price, `2` for 2 %.
        Decimal,
    ),
    /// A whole number of the instrument's ticks (a brokerage's `TICK`).
    Ticks(
        /// The tick count.
        Decimal,
    ),
}

/// What a volatility order's volatility is per.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VolPer {
    Daily,
    Annual,
}

/// The underlying's price a volatility order is computed off: the NBBO's
/// average or its own side's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VolReference {
    #[default]
    NbboAverage,
    Nbbo,
}

/// The underlying's range a volatility order works inside, `0 < lower <
/// upper`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StockRange {
    /// The range's floor, > 0.
    pub lower: Decimal,
    /// The range's ceiling.
    pub upper: Decimal,
}

/// The delta-neutral order a volatility order's fill sends on the underlying.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct VolHedge {
    /// A `Market` or a `Limit`.
    pub exec: Box<Exec>,
}

/// How long an order works in a continuous market. Auction participation is
/// not a time in force: it is the `Moc`, `Moo`, `Loo` or `Loc` exec, and an
/// auction exec with any time in force but `Day` is refused.
// Each venue adapter maps auction execs onto whatever field its venue carries
// them in (one brokerage puts it in `time_in_force=cls|opg`, which is exactly
// the coincidence this rule exists to stop the model from inheriting).
//
// Adding `Tif::Cls`/`Tif::Opg` would create a SECOND spelling of one wire fact
// (`Moc` would equal `Market` + `Tif::Cls`), and one of the two spellings would
// then have to be refused everywhere it appeared. Redundant encodings of a
// single wire fact are how divergence starts. The consequence, enforced by that
// adapter and testable there: an auction exec stamped with a non-`Day` `Tif` is
// REFUSED loudly rather than silently ignored, because a stamped-then-dropped
// field is dead data that reads as meaningful.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Tif {
    Day,
    Gtc,
    Gtd(GoodTill),
    Ioc,
    Fok,
    /// Day till cancelled: a day order the venue deactivates, not cancels, at
    /// the close.
    Dtc,
    /// Good till crossing.
    Gtx,
    /// The gateway venue's crypto limit life: cancelled unfilled after five minutes.
    Minutes,
    /// A brokerage's: good till the week's close.
    EndOfWeek,
    /// A brokerage's: good till the month's close.
    EndOfMonth,
    /// A brokerage's: good till the next month's close.
    NextEndOfMonth,
}

/// Where a `Gtd` order ends: the close of a date, or an instant. On the wire a
/// string: `YYYY-MM-DD`, or a datetime carrying its offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoodTill {
    At(jiff::Timestamp),
    Date(jiff::civil::Date),
}

impl std::fmt::Display for GoodTill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GoodTill::At(at) => write!(f, "{at}"),
            GoodTill::Date(date) => write!(f, "{date}"),
        }
    }
}

impl std::str::FromStr for GoodTill {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // `Date` parses a datetime's date too, so the length is the test.
        if s.len() == 10 {
            return s.parse().map(GoodTill::Date).map_err(|e| e.to_string());
        }
        s.parse()
            .map(GoodTill::At)
            .map_err(|_| format!("{s:?} is neither YYYY-MM-DD nor a datetime with an offset"))
    }
}

impl serde::Serialize for GoodTill {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for GoodTill {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        <std::borrow::Cow<'de, str>>::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for GoodTill {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "GoodTill".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "description": "YYYY-MM-DD (through that date's close) or a datetime with an offset"
        })
    }
}

/// The largest qty, tranche qty or notional an order states.
pub const MAX_SIZE: Decimal = whole(1_000_000_000_000);
/// The largest price an order states. A size times a price is then at most
/// 10^21, which leaves 10^7 under `Decimal::MAX` (about 7.9 × 10^28) for a
/// contract's multiplier, a percent and a sum: no figure read off an order
/// overflows, and an overflow panics.
pub const MAX_PRICE: Decimal = whole(1_000_000_000);

const fn whole(n: u64) -> Decimal {
    Decimal::from_parts(n as u32, (n >> 32) as u32, 0, false, 0)
}

/// `instrument`'s item parsed back to itself, else [`IntentError::Item`]: an
/// order is journaled under its instrument and read back through its item.
fn reads_back(instrument: &Instrument) -> Result<(), IntentError> {
    let item = crate::Subject::Instrument(instrument.clone());
    match item.to_string().parse::<crate::Subject>() {
        Ok(back) if back == item => Ok(()),
        Ok(back) => Err(IntentError::Item(format!(
            "{instrument:?} reads back as {back}"
        ))),
        Err(why) => Err(IntentError::Item(why)),
    }
}

/// `value` within `max` either side of zero, else [`IntentError::TooLarge`] naming `what`.
pub fn capped(what: &'static str, value: Decimal, max: Decimal) -> Result<(), IntentError> {
    if value.abs() > max {
        return Err(IntentError::TooLarge(what, max, value));
    }
    Ok(())
}

/// Validation errors, pre-brokerage. NOT a `BrokerageError` variant — this
/// check runs before any broker is even chosen. Deliberately exhaustive
/// (no `#[non_exhaustive]`), same rationale as the intent-model enums above.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IntentError {
    #[error("ref_price must be > 0, got {0}")]
    NonPositiveRefPrice(Decimal),
    #[error("qty must be > 0, got {0}")]
    NonPositiveQty(Decimal),
    #[error("an option spread must have 1..=4 legs, got {0}")]
    LegCountOutOfRange(usize),
    #[error("leg ratio must be >= 1, got {0}")]
    ZeroRatio(u32),
    #[error("net Credit/Debit amount must be > 0, got {0}")]
    NonPositiveNetAmount(Decimal),
    #[error("qty must be 0 beside notional, got {0}")]
    QtyBesideNotional(Decimal),
    #[error("notional must be > 0, got {0}")]
    NonPositiveNotional(Decimal),
    /// What, the most it may be, and what it was.
    #[error("{0} must be at most {1}, got {2}")]
    TooLarge(&'static str, Decimal, Decimal),
    #[error("an activation rule's price must be > 0, got {0}")]
    NonPositiveRulePrice(Decimal),
    /// The word, and the gateway venue products its order builder names.
    #[error("this option kind takes no {0}: IB takes it on {1}")]
    OptionConstraints(&'static str, &'static str),
    #[error("{0} takes an option")]
    OptionOnly(&'static str),
    #[error("a hedged option order carries hedge_ref, the underlying's price")]
    HedgeUnpriced,
    #[error("hedge_ref prices a hedged option order alone")]
    HedgeRefUnhedged,
    #[error("an order carries one hedge: vol's hedge or delta_hedge")]
    TwoHedges,
    #[error("{0} takes tif day or gtc")]
    NeedsTif(&'static str),
    #[error("stock_range must be above 0 with lower below upper")]
    StockRange,
    #[error("{0} takes a limit or stop-limit")]
    NeedsLimit(&'static str),
    #[error("off the regular session an order is a limit")]
    SessionNeedsLimit,
    #[error("show_only must be a positive whole number, got {0}")]
    ShowOnlyQty(Decimal),
    #[error("add_liquidity needs book_only")]
    AddLiquidityBookOnly,
    #[error("discretionary_price must be > 0, got {0}")]
    NonPositiveDiscretion(Decimal),
    #[error("an option group's leg effect must be {0:?}")]
    GroupLegEffect(PositionIntentEffect),
    #[error("{0} must be > 0, got {1}")]
    NonPositivePrice(&'static str, Decimal),
    #[error("an auction order is tif day")]
    AuctionTif,
    #[error("tif minutes is a crypto order's alone")]
    MinutesCryptoOnly,
    #[error("min_qty must be 1 up to a whole qty {1}, got {0}")]
    MinQty(u32, Decimal),
    #[error("a margin rule's cushion is 0 to 100, got {0}")]
    MarginCushion(u32),
    #[error("{0} must be > 0")]
    Zero(&'static str),
    #[error("active must start before it ends")]
    ActiveWindow,
    #[error("active takes tif gtc")]
    ActiveTif,
    #[error("active takes a scale or the ad algo")]
    ActiveNeeds,
    #[error("duration_secs takes tif gtd")]
    DurationTif,
    #[error("{0} needs an activate rule or activate_at")]
    RulesWithoutRule(&'static str),
    #[error("a price rule's trigger is the venue's and judge is Taji's: name one")]
    TriggerAndJudge,
    #[error("imbalance_only takes a Moc, Loc, Moo or Loo")]
    ImbalanceOnly,
    #[error("{0} needs a peg")]
    NeedsPeg(&'static str),
    #[error("a percent peg_offset takes peg best off route IBKRATS")]
    PegPercent,
    #[error("scale takes an unpegged limit")]
    ScaleLimit,
    #[error("algo takes a limit")]
    AlgoLimit,
    /// The algo, and the class it works.
    #[error("{0} is an algo for {1}")]
    AlgoClass(&'static str, &'static str),
    /// An instrument whose item does not read back as itself, in the parse's words.
    #[error("{0}")]
    Item(String),
    #[error("a future spread has 2..=4 legs, got {0}")]
    SpreadLegCount(usize),
    #[error("a future spread's legs are dated futures on one root, got {0}")]
    SpreadRoot(String),
    #[error("a future spread buys one leg and sells another")]
    SpreadSides,
    #[error("a future spread takes all_or_none and algo alone, got {0}")]
    SpreadConstraint(&'static str),
    #[error("a spread names {0} twice")]
    SpreadLegTwice(String),
    #[error("{} {} takes no {}", article(.class.wire()), .class.wire(), .word.wire())]
    WordClass {
        word: OrderWord,
        class: InstrumentClass,
    },
    #[error("a vol hedge is a market or a limit, got {}", .0.wire())]
    HedgeWord(OrderWord),
    #[error("an order's tranches must sum to its qty {qty}, got {sum}")]
    TrancheSum { qty: Decimal, sum: Decimal },
    /// A rule of the order's shape; the message is the rule.
    #[error("{0}")]
    Shape(&'static str),
    /// `way` says which side of the start the cap lies (`a credit's cap is lower`).
    #[error("cap {cap} is not past the start {start} ({way})")]
    ChaseCap {
        start: Decimal,
        cap: Decimal,
        way: &'static str,
    },
    #[error("step {step} is {bound}")]
    ChaseStep { step: Decimal, bound: StepBound },
    #[error("cap {cap} is off the tick {tick}")]
    ChaseCapTick { cap: Decimal, tick: Decimal },
    #[error("a chase needs a limit or a net price")]
    ChaseUnpriced,
    #[error("{handle} does not replace {} {} order", article(.class.wire()), .class.wire())]
    ChaseUnsupported {
        handle: String,
        class: InstrumentClass,
    },
    /// What the legs quote (`credit`, `debit`), its amount, and the net's word.
    #[error("the legs quote a {quoted} of {amount}; net says {word}")]
    NetSign {
        quoted: &'static str,
        amount: Decimal,
        word: &'static str,
    },
    /// The ratios, `:`-joined.
    #[error("ratios {0} are not in lowest terms")]
    SpreadRatio(String),
    /// A spread exit's `leg` (`take`, `stop`) on the wrong side of the entry's net.
    #[error("{leg} {price} is {} the {word} {net}: a {word}'s {leg} is {}", if *.higher { "under" } else { "over" }, if *.higher { "higher" } else { "lower" })]
    SpreadExitSide {
        leg: &'static str,
        price: Decimal,
        word: &'static str,
        net: Decimal,
        higher: bool,
    },
    /// An order's exit `leg` (`take`, `stop`) on the wrong side of `of` (`stop`, `entry`).
    #[error("{leg} {price} is {} the {of} {at}: a {}'s {leg} is {}", if *.higher { "under" } else { "over" }, if *.long { "long" } else { "short" }, if *.higher { "higher" } else { "lower" })]
    ExitSide {
        leg: &'static str,
        price: Decimal,
        of: &'static str,
        at: Decimal,
        long: bool,
        higher: bool,
    },
}

/// What a chase's step may not pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepBound {
    Tick(Decimal),
    Multiple(Decimal),
    Span {
        span: Decimal,
        start: Decimal,
        cap: Decimal,
    },
}

impl std::fmt::Display for StepBound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StepBound::Tick(tick) => write!(f, "under the tick {tick}"),
            StepBound::Multiple(tick) => write!(f, "not a multiple of the tick {tick}"),
            StepBound::Span { span, start, cap } => {
                write!(f, "over the {span} between {start} and {cap}")
            }
        }
    }
}

impl OrderIntent {
    /// Pre-brokerage validation. Adapters call this before ever touching the
    /// wire.
    pub fn validate(&self) -> Result<(), IntentError> {
        if self.ref_price <= Decimal::ZERO {
            return Err(IntentError::NonPositiveRefPrice(self.ref_price));
        }
        capped("ref_price", self.ref_price, MAX_PRICE)?;
        match (&self.hedge_ref, self.kind.hedged()) {
            (None, true) => return Err(IntentError::HedgeUnpriced),
            (Some(hedge), true) if hedge.price <= Decimal::ZERO => {
                return Err(IntentError::NonPositivePrice("hedge_ref", hedge.price));
            }
            (Some(_), false) => return Err(IntentError::HedgeRefUnhedged),
            _ => {}
        }
        self.kind.validate()
    }
}

impl OrderKind {
    /// The shape's own rules, which need no price: what the wire answers 422
    /// with before a reference price is known; [`unpriced`] last.
    pub fn validate(&self) -> Result<(), IntentError> {
        self.shape()?;
        match priced_at(self) {
            Some((word, price)) => Err(IntentError::NonPositivePrice(word, price)),
            None => Ok(()),
        }
    }

    fn shape(&self) -> Result<(), IntentError> {
        match self {
            OrderKind::Order { instrument, .. } => reads_back(instrument)?,
            OrderKind::Spread { legs, .. } => {
                for leg in legs {
                    reads_back(&leg.instrument)?;
                }
            }
        }
        let class = self.class();
        if matches!(self.tif(), Tif::Minutes) && class != InstrumentClass::Crypto {
            return Err(IntentError::MinutesCryptoOnly);
        }
        self.bounded()?;
        lowest_terms(self.legs())?;
        self.chased()?;
        match self {
            OrderKind::Order {
                side,
                qty,
                entry,
                exits,
                tif,
                session,
                notional,
                effect,
                constraints,
                ..
            } => {
                match (entry, exits.len()) {
                    (None, 0) => return Err(IntentError::Shape("no entry and no exits")),
                    (None, 2..) => return Err(IntentError::Shape("one OCO per order")),
                    (
                        Some(
                            Exec::Market | Exec::Limit(_) | Exec::Stop(_) | Exec::StopLimit { .. },
                        ),
                        _,
                    )
                    | (_, 0)
                    | (None, _) => {}
                    (Some(_), _) => {
                        return Err(IntentError::Shape(
                            "an exit rides a market, limit, stop or stop limit entry",
                        ));
                    }
                }
                if let Some(t) = exits.iter().find(|t| t.qty <= Decimal::ZERO) {
                    return Err(IntentError::NonPositiveQty(t.qty));
                }
                if !exits.is_empty() {
                    let sum: Decimal = exits.iter().map(|t| t.qty).sum();
                    if sum != *qty {
                        return Err(IntentError::TrancheSum { qty: *qty, sum });
                    }
                }
                for adjust in exits.iter().filter_map(|t| t.stop.adjust.as_ref()) {
                    adjusted(adjust)?;
                }
                if notional.is_some()
                    && (!exits.is_empty()
                        || !matches!(class, InstrumentClass::Equity | InstrumentClass::Crypto))
                {
                    return Err(IntentError::Shape(
                        "notional is an equity or crypto order's with no exits",
                    ));
                }
                if !self.session().is_regular()
                    && !matches!(class, InstrumentClass::Equity | InstrumentClass::Option)
                {
                    return Err(IntentError::Shape(
                        "a session off regular is an equity or option order's",
                    ));
                }
                match entry {
                    Some(exec) if !exec.order_word().on(class) => {
                        return Err(IntentError::WordClass {
                            word: exec.order_word(),
                            class,
                        });
                    }
                    None if matches!(class, InstrumentClass::Index | InstrumentClass::Forex) => {
                        return Err(IntentError::WordClass {
                            word: OrderWord::Oco,
                            class,
                        });
                    }
                    _ => {}
                }
                if class == InstrumentClass::Option && !exits.is_empty() {
                    let want = if entry.is_some() {
                        PositionIntentEffect::Open
                    } else {
                        PositionIntentEffect::Close
                    };
                    if effect.is_some_and(|e| e != want) {
                        return Err(IntentError::GroupLegEffect(want));
                    }
                }
                // Without an entry `side` closes what is held.
                let long = (*side == Side::Buy) == entry.is_some();
                let entered = match entry {
                    Some(Exec::Limit(px) | Exec::Stop(px) | Exec::StopLimit { limit: px, .. }) => {
                        Some(*px)
                    }
                    _ => None,
                };
                for t in exits {
                    sided(long, t, entered)?;
                }
                let c = constraints.as_ref();
                match class {
                    InstrumentClass::Equity | InstrumentClass::Crypto => sized(*qty, *notional)?,
                    _ if *qty <= Decimal::ZERO => return Err(IntentError::NonPositiveQty(*qty)),
                    _ => {}
                }
                let Some(exec) = entry else {
                    return Ok(());
                };
                let limit = matches!(exec, Exec::Limit(_));
                match class {
                    InstrumentClass::Equity => {
                        sessioned(*session, exec)?;
                        shaped(exec, *tif)?;
                        optioned(c)?;
                        ruled(c, exec.is_limit(), exec.is_auction(), *qty, *tif)?;
                        if c.is_some_and(|c| c.scale.is_some()) && !limit {
                            return Err(IntentError::ScaleLimit);
                        }
                        algoed(c, limit, Some(false))?;
                    }
                    InstrumentClass::Option => {
                        sessioned(*session, exec)?;
                        shaped(exec, *tif)?;
                        vol_priced(exec, *tif)?;
                        option_ruled(c, false)?;
                        if matches!(exec, Exec::Vol { hedge: Some(_), .. })
                            && c.is_some_and(|c| c.delta_hedge)
                        {
                            return Err(IntentError::TwoHedges);
                        }
                        ruled(c, exec.is_limit(), exec.is_auction(), *qty, *tif)?;
                        if c.is_some_and(|c| c.scale.is_some()) && !limit {
                            return Err(IntentError::ScaleLimit);
                        }
                        algoed(c, limit, Some(true))?;
                    }
                    InstrumentClass::Future | InstrumentClass::FutureOption => {
                        optioned(c)?;
                        shaped(exec, *tif)?;
                        ruled(c, exec.is_limit(), exec.is_auction(), *qty, *tif)?;
                        algoed(c, limit, Some(false))?;
                    }
                    InstrumentClass::Crypto | InstrumentClass::Forex | InstrumentClass::Index => {}
                }
            }
            OrderKind::Spread {
                legs,
                qty,
                net,
                tif,
                constraints,
                exits,
                ..
            } => {
                if legs.is_empty() {
                    return Err(IntentError::LegCountOutOfRange(0));
                }
                spread_exits(net, *qty, exits)?;
                if legs.iter().any(|l| l.instrument.class() != class) {
                    return Err(IntentError::Shape("mixed legs"));
                }
                if *qty <= Decimal::ZERO {
                    return Err(IntentError::NonPositiveQty(*qty));
                }
                if let Some(leg) = legs.iter().find(|l| l.ratio < 1) {
                    return Err(IntentError::ZeroRatio(leg.ratio));
                }
                if let NetPrice::Credit(amt) | NetPrice::Debit(amt) = net
                    && *amt <= Decimal::ZERO
                {
                    return Err(IntentError::NonPositiveNetAmount(*amt));
                }
                if !self.session().is_regular() && class != InstrumentClass::Option {
                    return Err(IntentError::Shape(
                        "a session off regular is an equity or option order's",
                    ));
                }
                let c = constraints.as_ref();
                match class {
                    InstrumentClass::Option => {
                        option_ruled(c, true)?;
                        ruled(c, true, false, *qty, *tif)?;
                        algoed(c, true, Some(true))?;
                        if legs.is_empty() || legs.len() > 4 {
                            return Err(IntentError::LegCountOutOfRange(legs.len()));
                        }
                        let first = legs[0].instrument.underlying();
                        if legs.iter().any(|l| l.instrument.underlying() != first) {
                            return Err(IntentError::Shape("option legs on one underlying"));
                        }
                        named_once(legs)?;
                        // Calendar spreads are legal: legs are NOT required to
                        // share one expiry.
                    }
                    InstrumentClass::Future => {
                        if !(2..=4).contains(&legs.len()) {
                            return Err(IntentError::SpreadLegCount(legs.len()));
                        }
                        // Every leg is a `Future` here, and a future's underlying is its root.
                        let first = legs[0].instrument.underlying();
                        if let Some(leg) = legs.iter().find(|l| l.instrument.underlying() != first)
                        {
                            return Err(IntentError::SpreadRoot(leg.instrument.id()));
                        }
                        if !(legs.iter().any(|l| l.side == Side::Buy)
                            && legs.iter().any(|l| l.side == Side::Sell))
                        {
                            return Err(IntentError::SpreadSides);
                        }
                        named_once(legs)?;
                        // The gateway venue's BAG builders take no condition, peg or scale; a
                        // route would move the BAG off its legs' one exchange.
                        if let Some(word) = c.and_then(|c| {
                            c.words().into_iter().find(|w| {
                                !matches!(w, ConstraintWord::AllOrNone | ConstraintWord::Algo)
                            })
                        }) {
                            return Err(IntentError::SpreadConstraint(word.wire()));
                        }
                        algoed(c, true, Some(false))?;
                    }
                    _ => return Err(IntentError::Shape("a spread's legs are options or futures")),
                }
            }
        }
        Ok(())
    }

    /// Every size within [`MAX_SIZE`] and every price within [`MAX_PRICE`],
    /// read before anything sums or multiplies them.
    fn bounded(&self) -> Result<(), IntentError> {
        let (qty, notional, exits) = match self {
            OrderKind::Order {
                qty,
                notional,
                exits,
                ..
            } => (*qty, *notional, exits),
            OrderKind::Spread { qty, exits, .. } => (*qty, None, exits),
        };
        capped("qty", qty, MAX_SIZE)?;
        if let Some(notional) = notional {
            capped("notional", notional, MAX_SIZE)?;
        }
        for t in exits {
            capped("a tranche's qty", t.qty, MAX_SIZE)?;
        }
        // A spread's exits are priced on its net, which `prices` leaves out.
        let spread_exits = match self {
            OrderKind::Spread { exits, .. } => exits.as_slice(),
            OrderKind::Order { .. } => &[],
        };
        let prices = self
            .prices()
            .into_iter()
            .chain(
                spread_exits
                    .iter()
                    .flat_map(|t| [t.take, Some(t.stop.price)])
                    .flatten(),
            )
            .chain(self.chase().into_iter().flat_map(|c| [c.step, c.cap]));
        for price in prices {
            capped("a price", price, MAX_PRICE)?;
        }
        Ok(())
    }

    /// Every price `self` states: limit, stop, both of a stop-limit, a net and
    /// each leg of a group, a touched order's trigger. A trail and a
    /// trail-limit's offset are distances and a VOL's volatility a rate, not
    /// prices.
    #[must_use]
    pub fn prices(&self) -> Vec<Decimal> {
        let priced = |exec: &Exec| match exec {
            Exec::Limit(px)
            | Exec::Stop(px)
            | Exec::Loo(px)
            | Exec::Loc(px)
            | Exec::Mit(px)
            | Exec::Auction(px) => {
                vec![*px]
            }
            Exec::StopLimit { stop, limit } => vec![*stop, *limit],
            Exec::Lit { trigger, limit } => vec![*trigger, *limit],
            Exec::Market
            | Exec::Moc
            | Exec::Moo
            | Exec::TrailingStop(_)
            | Exec::TrailingStopLimit { .. }
            | Exec::Mtl
            | Exec::Vol { .. } => Vec::new(),
        };
        match self {
            OrderKind::Spread { net, .. } => match net {
                NetPrice::Credit(px) | NetPrice::Debit(px) => vec![*px],
                NetPrice::Even => Vec::new(),
            },
            OrderKind::Order { entry, exits, .. } => entry
                .iter()
                .flat_map(priced)
                .chain(
                    exits
                        .iter()
                        .flat_map(|t| [t.take, Some(t.stop.price), t.stop.limit])
                        .flatten(),
                )
                .collect(),
        }
    }
}

/// An order's session when it names none.
const fn regular() -> EquitySession {
    EquitySession::Regular
}

/// A spread's exits: each a take and a stop price on the net, on its side of
/// the entry's, the tranches summing to the spread's `qty`.
fn spread_exits(net: &NetPrice, qty: Decimal, exits: &[Tranche]) -> Result<(), IntentError> {
    if exits.is_empty() {
        return Ok(());
    }
    let (word, entry, debit) = match net {
        NetPrice::Debit(px) => ("debit", *px, true),
        NetPrice::Credit(px) => ("credit", *px, false),
        NetPrice::Even => return Err(IntentError::Shape("an even spread takes no exits")),
    };
    if let Some(t) = exits.iter().find(|t| t.qty <= Decimal::ZERO) {
        return Err(IntentError::NonPositiveQty(t.qty));
    }
    let sum: Decimal = exits.iter().map(|t| t.qty).sum();
    if sum != qty {
        return Err(IntentError::TrancheSum { qty, sum });
    }
    for t in exits {
        if t.stop.limit.is_some() || t.stop.adjust.is_some() || !t.oca.is_cancel() {
            return Err(IntentError::Shape(
                "a spread's exit is a take and a stop price on the net",
            ));
        }
        // A debit's stop is lower and its take higher; a credit's the reverse.
        for (leg, price, higher) in [
            ("stop", Some(t.stop.price), !debit),
            ("take", t.take, debit),
        ] {
            let Some(price) = price else { continue };
            if price <= Decimal::ZERO {
                return Err(IntentError::NonPositivePrice(leg, price));
            }
            if (higher && price <= entry) || (!higher && price >= entry) {
                return Err(IntentError::SpreadExitSide {
                    leg,
                    price,
                    word,
                    net: entry,
                    higher,
                });
            }
        }
    }
    Ok(())
}

/// An order's exit not past its side: a long's take not under its stop or its
/// entry, its stop not over the entry, a short's the reverse. A stop at the
/// entry is a breakeven stop.
fn sided(long: bool, t: &Tranche, entry: Option<Decimal>) -> Result<(), IntentError> {
    let stop = t.stop.price;
    let checks = [
        t.take.map(|take| ("take", take, "stop", stop, long)),
        entry.map(|at| ("stop", stop, "entry", at, !long)),
        t.take
            .zip(entry)
            .map(|(take, at)| ("take", take, "entry", at, long)),
    ];
    for (leg, price, of, at, higher) in checks.into_iter().flatten() {
        if (higher && price < at) || (!higher && price > at) {
            return Err(IntentError::ExitSide {
                leg,
                price,
                of,
                at,
                long,
                higher,
            });
        }
    }
    Ok(())
}

/// A spread names each leg's instrument once.
fn named_once(legs: &[Leg]) -> Result<(), IntentError> {
    match legs.iter().enumerate().find_map(|(i, leg)| {
        legs[..i]
            .iter()
            .any(|l| l.instrument == leg.instrument)
            .then_some(leg)
    }) {
        Some(leg) => Err(IntentError::SpreadLegTwice(leg.instrument.id())),
        None => Ok(()),
    }
}

/// A spread's ratios share no factor above 1: `2:2` is `1:1` twice over.
fn lowest_terms(legs: &[Leg]) -> Result<(), IntentError> {
    fn gcd(a: u32, b: u32) -> u32 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    if legs.iter().any(|leg| leg.ratio == 0) {
        return Ok(());
    }
    match legs.iter().map(|leg| leg.ratio).reduce(gcd) {
        Some(common) if common > 1 => Err(IntentError::SpreadRatio(
            legs.iter()
                .map(|leg| leg.ratio.to_string())
                .collect::<Vec<_>>()
                .join(":"),
        )),
        _ => Ok(()),
    }
}

/// `a` or `an` before `word`.
fn article(word: &str) -> &'static str {
    if word.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

/// An adjusted stop's prices above zero.
fn adjusted(adjust: &Adjust) -> Result<(), IntentError> {
    let priced: &[(&'static str, Decimal)] = match &adjust.to {
        AdjustTo::Stop(stop) | AdjustTo::TrailingStop { stop, .. } => &[("adjust.to.stop", *stop)],
        AdjustTo::StopLimit { stop, limit } => {
            &[("adjust.to.stop", *stop), ("adjust.to.limit", *limit)]
        }
    };
    [("adjust.at", adjust.at)]
        .iter()
        .chain(priced)
        .find(|(_, px)| *px <= Decimal::ZERO)
        .map_or(Ok(()), |(name, px)| {
            Err(IntentError::NonPositivePrice(name, *px))
        })
}

/// Off the regular session every venue takes a limit alone.
fn sessioned(session: EquitySession, exec: &Exec) -> Result<(), IntentError> {
    if session.is_regular() || matches!(exec, Exec::Limit(_)) {
        Ok(())
    } else {
        Err(IntentError::SessionNeedsLimit)
    }
}

/// A touched, trail-limit or auction shape's prices above zero; an auction on
/// `Tif::Day` alone (the auction rule on [`Tif`]).
fn shaped(exec: &Exec, tif: Tif) -> Result<(), IntentError> {
    let priced: &[(&'static str, Decimal)] = match exec {
        Exec::TrailingStopLimit { limit_offset, .. } => &[("limit_offset", *limit_offset)],
        Exec::Mit(trigger) => &[("trigger", *trigger)],
        Exec::Lit { trigger, limit } => &[("trigger", *trigger), ("limit", *limit)],
        Exec::Auction(px) => &[("auction price", *px)],
        _ => &[],
    };
    if let Some((name, px)) = priced.iter().find(|(_, px)| *px <= Decimal::ZERO) {
        return Err(IntentError::NonPositivePrice(name, *px));
    }
    if matches!(exec, Exec::Auction(_)) && tif != Tif::Day {
        return Err(IntentError::AuctionTif);
    }
    Ok(())
}

/// Every price rule priced above zero and a margin rule 0 to 100; `show_only`
/// a positive whole number and the other limit-only words on a `limited`
/// (limit or stop-limit) exec; `imbalance_only` on an `auction` (Moc, Loc,
/// Moo or Loo) one; `rules_cancel` and `rules_outside_rth` beside a rule or
/// `activate_at`; `min_qty` 1 up to a whole `qty`; `active` on a Gtc,
/// starting before it ends; the seconds above zero.
fn ruled(
    constraints: Option<&Constraints>,
    limited: bool,
    auction: bool,
    qty: Decimal,
    tif: Tif,
) -> Result<(), IntentError> {
    let Some(c) = constraints else {
        return Ok(());
    };
    for rule in &c.activate {
        match rule {
            Rule::Price(rule) if rule.price <= Decimal::ZERO => {
                return Err(IntentError::NonPositiveRulePrice(rule.price));
            }
            Rule::Price(rule) if rule.trigger.is_some() && rule.judge.is_some() => {
                return Err(IntentError::TriggerAndJudge);
            }
            Rule::Margin(rule) if rule.cushion > 100 => {
                return Err(IntentError::MarginCushion(rule.cushion));
            }
            _ => {}
        }
    }
    if let Some(word) = c.limit_only().filter(|_| !limited) {
        return Err(IntentError::NeedsLimit(word));
    }
    if let Some(shown) = c
        .show_only
        .filter(|n| *n <= Decimal::ZERO || !n.fract().is_zero())
    {
        return Err(IntentError::ShowOnlyQty(shown));
    }
    if c.add_liquidity && !c.book_only {
        return Err(IntentError::AddLiquidityBookOnly);
    }
    if let Some(px) = c.activation_price.filter(|px| *px <= Decimal::ZERO) {
        return Err(IntentError::NonPositivePrice("activation_price", px));
    }
    if let Some(px) = c.discretionary_price.filter(|px| *px <= Decimal::ZERO) {
        return Err(IntentError::NonPositiveDiscretion(px));
    }
    let has_rule = !c.activate.is_empty() || c.activate_at.is_some();
    for (word, set) in [
        ("rules_cancel", c.rules_cancel),
        ("rules_outside_rth", c.rules_outside_rth),
    ] {
        if set && !has_rule {
            return Err(IntentError::RulesWithoutRule(word));
        }
    }
    if c.imbalance_only && !auction {
        return Err(IntentError::ImbalanceOnly);
    }
    if let Some(min) = c
        .min_qty
        .filter(|min| *min == 0 || Decimal::from(*min) > qty || !qty.fract().is_zero())
    {
        return Err(IntentError::MinQty(min, qty));
    }
    if let Some(window) = &c.active {
        if tif != Tif::Gtc {
            return Err(IntentError::ActiveTif);
        }
        if window.start >= window.end {
            return Err(IntentError::ActiveWindow);
        }
        // The gateway venue: 201 "Active time order should be a scale or A/D order" (paper,
        // 2026-09-30).
        let ad = matches!(c.algo, Some(Algo::Ad { .. }));
        if c.scale.is_none() && !ad {
            return Err(IntentError::ActiveNeeds);
        }
    }
    for (word, secs) in [
        ("post_to_ats", c.post_to_ats),
        ("duration_secs", c.duration_secs),
    ] {
        if secs == Some(0) {
            return Err(IntentError::Zero(word));
        }
    }
    if c.duration_secs.is_some() && !matches!(tif, Tif::Gtd(_)) {
        return Err(IntentError::DurationTif);
    }
    pegged(c)?;
    if let Some(scale) = &c.scale {
        if scale.level_size == 0 {
            return Err(IntentError::Zero("scale.level_size"));
        }
        if scale.increment <= Decimal::ZERO {
            return Err(IntentError::NonPositivePrice(
                "scale.increment",
                scale.increment,
            ));
        }
    }
    Ok(())
}

/// The peg words beside a peg, each offset above zero; a percent offset on a
/// `best` peg off IBKRATS alone, the one peg IB prices by a percent (`REL`'s
/// `percent_offset`); no scale ladder on a peg.
fn pegged(c: &Constraints) -> Result<(), IntentError> {
    if c.peg.is_none() {
        for (word, set) in [
            ("peg_offset", c.peg_offset.is_some()),
            ("peg_offset_half", c.peg_offset_half.is_some()),
            ("peg_min_qty", c.peg_min_qty.is_some()),
            ("peg_compete_size", c.peg_compete_size.is_some()),
        ] {
            if set {
                return Err(IntentError::NeedsPeg(word));
            }
        }
    }
    let offset = c
        .peg_offset
        .map(|(Offset::Amount(x) | Offset::Percent(x))| x);
    for (word, x) in [
        ("peg_offset", offset),
        ("peg_offset_half", c.peg_offset_half),
    ] {
        if let Some(x) = x.filter(|x| *x <= Decimal::ZERO) {
            return Err(IntentError::NonPositivePrice(word, x));
        }
    }
    if matches!(c.peg_offset, Some(Offset::Percent(_)))
        && (c.peg != Some(Peg::Best) || c.route.as_deref() == Some("IBKRATS"))
    {
        return Err(IntentError::PegPercent);
    }
    if c.peg.is_some() && c.scale.is_some() {
        return Err(IntentError::ScaleLimit);
    }
    Ok(())
}

/// An algo on a limit alone, of the class it works (`option`: `None` on a
/// class no algo works).
fn algoed(
    constraints: Option<&Constraints>,
    limit: bool,
    option: Option<bool>,
) -> Result<(), IntentError> {
    let Some(algo) = constraints.and_then(|c| c.algo.as_ref()) else {
        return Ok(());
    };
    let Some(option) = option.filter(|_| limit) else {
        return Err(IntentError::AlgoLimit);
    };
    if algo.option() != option {
        let class = if option { "equities" } else { "options" };
        return Err(IntentError::AlgoClass(algo.strategy(), class));
    }
    Ok(())
}

/// An option kind's constraints: each word whose ibapi order builder names
/// OPT on its `Products:` line, a peg `best` alone (REL); a combo (a BAG,
/// whose builders take no condition, peg or scale) `route`, `all_or_none`,
/// `block` and `algo` alone, and a brokerage's net-order words `do_not_reduce`,
/// `tax_lot` and `activation_price`. A refusal names the builder's products.
fn option_ruled(constraints: Option<&Constraints>, combo: bool) -> Result<(), IntentError> {
    let Some(c) = constraints else {
        return Ok(());
    };
    let peg = match &c.peg {
        None | Some(Peg::Best) => None,
        Some(Peg::Mid) => Some(("peg mid", "STK")),
        Some(Peg::Market) => Some(("peg market", "STK")),
        Some(Peg::BestPassive) => Some(("peg best_passive", "STK, WAR")),
        Some(Peg::Bench { .. }) => Some(("peg bench", "STK")),
    };
    if let Some((word, products)) = peg {
        return Err(IntentError::OptionConstraints(word, products));
    }
    for word in c.words() {
        let stock = word.stock_only();
        let bag = matches!(
            word,
            ConstraintWord::Route
                | ConstraintWord::AllOrNone
                | ConstraintWord::Block
                | ConstraintWord::Algo
                | ConstraintWord::DoNotReduce
                | ConstraintWord::TaxLot
                | ConstraintWord::ActivationPrice
        );
        if stock {
            return Err(IntentError::OptionConstraints(word.wire(), "STK"));
        }
        if combo && !bag {
            return Err(IntentError::OptionConstraints(word.wire(), "OPT"));
        }
    }
    Ok(())
}

/// An option word off an option kind.
fn optioned(constraints: Option<&Constraints>) -> Result<(), IntentError> {
    match constraints {
        Some(c) if c.block => Err(IntentError::OptionOnly("block")),
        Some(c) if c.delta_hedge => Err(IntentError::OptionOnly("delta_hedge")),
        _ => Ok(()),
    }
}

/// A vol exec priced above zero on a Day or Gtc, its range above zero and
/// ordered, its hedge's limit above zero.
fn vol_priced(exec: &Exec, tif: Tif) -> Result<(), IntentError> {
    let Exec::Vol {
        volatility,
        stock_range,
        hedge,
        ..
    } = exec
    else {
        return Ok(());
    };
    if *volatility <= Decimal::ZERO {
        return Err(IntentError::NonPositivePrice("volatility", *volatility));
    }
    if !matches!(tif, Tif::Day | Tif::Gtc) {
        return Err(IntentError::NeedsTif("vol"));
    }
    if stock_range
        .as_ref()
        .is_some_and(|r| r.lower <= Decimal::ZERO || r.lower >= r.upper)
    {
        return Err(IntentError::StockRange);
    }
    match hedge.as_ref().map(|h| &*h.exec) {
        None | Some(Exec::Market) => Ok(()),
        Some(Exec::Limit(px)) if *px <= Decimal::ZERO => {
            Err(IntentError::NonPositivePrice("hedge limit", *px))
        }
        Some(Exec::Limit(_)) => Ok(()),
        Some(other) => Err(IntentError::HedgeWord(other.order_word())),
    }
}

/// Shares or dollars, never both.
fn sized(qty: Decimal, notional: Option<Decimal>) -> Result<(), IntentError> {
    match notional {
        Some(_) if !qty.is_zero() => Err(IntentError::QtyBesideNotional(qty)),
        Some(dollars) if dollars <= Decimal::ZERO => Err(IntentError::NonPositiveNotional(dollars)),
        Some(_) => Ok(()),
        None if qty <= Decimal::ZERO => Err(IntentError::NonPositiveQty(qty)),
        None => Ok(()),
    }
}

/// `continuous` on an order whose instrument spells a roll, whatever kind
/// it parsed to: no venue holds one. Every path to a venue screens it; a
/// simulated run fills one (research on the continuous series).
#[must_use]
pub fn untradable(kind: &OrderKind) -> Option<&'static str> {
    rolls(&kind.instrument().id()).then_some("continuous")
}

/// [`untradable`]'s word and its sentence, what a refusal to a caller reads.
#[must_use]
pub fn untradable_reason(kind: &OrderKind) -> Option<(&'static str, String)> {
    let word = untradable(kind)?;
    Some((
        word,
        format!(
            "{} is a continuous future, not a contract; name a dated one (ESZ26)",
            kind.instrument().id().trim()
        ),
    ))
}

/// A roll no one can hold: [`crate::is_continuous`] (`@ES`, `ES1!`,
/// `ES.c.0`), a data source's volume and open-interest rolls (`ES.v.0`,
/// `ES.n.0`) and a brokerage's bare root (`/ES`, which classes as a pair; its
/// dated `/ESZ26` does not roll).
fn rolls(symbol: &str) -> bool {
    let s = symbol.trim();
    let lower = s.to_ascii_lowercase();
    crate::is_continuous(s)
        || [".v.", ".n."].iter().any(|tag| {
            lower.rsplit_once(tag).is_some_and(|(root, n)| {
                !root.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
            })
        })
        || s.strip_prefix('/')
            .is_some_and(|root| !root.is_empty() && root.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// The first price of an order no venue can take, `unpriced <field>`: a
/// chase step, trail or trail offset of nothing (≤ 0) or a volatility of
/// none (≤ 0), on any instrument; a fixed price ≤ 0 on an outright equity,
/// option or future option, which never trade there (a future may settle
/// below zero; a spread's net is signed). One screen for the sim and live:
/// [`OrderKind::validate`] runs it.
#[must_use]
pub fn unpriced(kind: &OrderKind) -> Option<&'static str> {
    priced_at(kind).map(|(word, _)| word)
}

/// [`unpriced`]'s word and the value it refuses.
fn priced_at(kind: &OrderKind) -> Option<(&'static str, Decimal)> {
    if let Some(c) = kind.chase().filter(|c| c.step <= Decimal::ZERO) {
        return Some(("unpriced step", c.step));
    }
    let OrderKind::Order {
        instrument,
        entry,
        exits,
        ..
    } = kind
    else {
        return None;
    };
    let trail = |t: &Trail| match t {
        Trail::Amount(d) | Trail::Percent(d) | Trail::Ticks(d) => *d,
    };
    let mut trails: Vec<(&'static str, Decimal)> = Vec::new();
    let mut fixed: Vec<(&'static str, Decimal)> = match entry {
        Some(Exec::Limit(p) | Exec::Loo(p) | Exec::Loc(p) | Exec::Auction(p)) => {
            vec![("unpriced limit", *p)]
        }
        Some(Exec::Stop(p) | Exec::Mit(p)) => vec![("unpriced stop", *p)],
        Some(Exec::StopLimit { stop, limit }) => {
            vec![("unpriced stop", *stop), ("unpriced limit", *limit)]
        }
        Some(Exec::Lit { trigger, limit }) => {
            vec![("unpriced trigger", *trigger), ("unpriced limit", *limit)]
        }
        Some(Exec::TrailingStop(t)) => {
            trails.push(("unpriced trail", trail(t)));
            Vec::new()
        }
        Some(Exec::TrailingStopLimit {
            trail: t,
            limit_offset,
        }) => {
            trails.extend([
                ("unpriced trail", trail(t)),
                ("unpriced trail", *limit_offset),
            ]);
            Vec::new()
        }
        Some(Exec::Vol { volatility, .. }) => {
            trails.push(("unpriced volatility", *volatility));
            Vec::new()
        }
        _ => Vec::new(),
    };
    for t in exits {
        fixed.extend(t.take.map(|p| ("unpriced take", p)));
        fixed.push(("unpriced stop", t.stop.price));
        fixed.extend(t.stop.limit.map(|p| ("unpriced limit", p)));
        if let Some(adjust) = &t.stop.adjust {
            fixed.push(("unpriced trigger", adjust.at));
            match &adjust.to {
                AdjustTo::Stop(stop) => fixed.push(("unpriced stop", *stop)),
                AdjustTo::StopLimit { stop, limit } => {
                    fixed.extend([("unpriced stop", *stop), ("unpriced limit", *limit)]);
                }
                AdjustTo::TrailingStop { stop, trail: t } => {
                    fixed.push(("unpriced stop", *stop));
                    trails.push(("unpriced trail", trail(t)));
                }
            }
        }
    }
    trails
        .into_iter()
        .find(|(_, d)| *d <= Decimal::ZERO)
        .or_else(|| fixed.into_iter().find(|(_, p)| no_price(instrument, *p)))
}

/// Whether `instrument` can never trade at `price`: ≤ 0 on an outright
/// equity, option or future option.
#[must_use]
pub fn no_price(instrument: &Instrument, price: Decimal) -> bool {
    matches!(
        instrument,
        Instrument::Equity { .. } | Instrument::Option { .. } | Instrument::FutureOption { .. }
    ) && price <= Decimal::ZERO
}

/// The one spelling of an order's shape that coverage, routing and refusals
/// share.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum OrderWord {
    Market,
    Limit,
    Stop,
    StopLimit,
    TrailingStop,
    Moc,
    Moo,
    Loo,
    Loc,
    Bracket,
    Oto,
    Oco,
    MultiLeg,
    TrailingStopLimit,
    Mit,
    Lit,
    Mtl,
    Auction,
    Vol,
    /// Several brackets on one entry, as one venue order.
    MultiBracket,
    /// A spread's exit tranche, held by Taji on the net and never sent.
    SpreadStop,
}

impl OrderWord {
    /// Whether a `class` order executes as this word; a composite word is
    /// never an [`Exec`]'s and answers `false`.
    #[must_use]
    pub const fn on(self, class: InstrumentClass) -> bool {
        use InstrumentClass as C;
        match self {
            OrderWord::Market
            | OrderWord::Limit
            | OrderWord::Stop
            | OrderWord::StopLimit
            | OrderWord::TrailingStop => !matches!(class, C::Index | C::Forex),
            OrderWord::TrailingStopLimit | OrderWord::Mit => {
                matches!(class, C::Equity | C::Future | C::FutureOption)
            }
            OrderWord::Moc
            | OrderWord::Moo
            | OrderWord::Loo
            | OrderWord::Loc
            | OrderWord::Lit
            | OrderWord::Mtl
            | OrderWord::Auction => matches!(class, C::Equity),
            OrderWord::Vol => matches!(class, C::Option),
            OrderWord::Bracket
            | OrderWord::Oto
            | OrderWord::Oco
            | OrderWord::MultiLeg
            | OrderWord::MultiBracket
            | OrderWord::SpreadStop => false,
        }
    }

    pub const ALL: [OrderWord; 21] = [
        OrderWord::Market,
        OrderWord::Limit,
        OrderWord::Stop,
        OrderWord::StopLimit,
        OrderWord::TrailingStop,
        OrderWord::Moc,
        OrderWord::Moo,
        OrderWord::Loo,
        OrderWord::Loc,
        OrderWord::Bracket,
        OrderWord::Oto,
        OrderWord::Oco,
        OrderWord::MultiLeg,
        OrderWord::TrailingStopLimit,
        OrderWord::Mit,
        OrderWord::Lit,
        OrderWord::Mtl,
        OrderWord::Auction,
        OrderWord::Vol,
        OrderWord::MultiBracket,
        OrderWord::SpreadStop,
    ];

    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            OrderWord::Market => "market",
            OrderWord::Limit => "limit",
            OrderWord::Stop => "stop",
            OrderWord::StopLimit => "stop_limit",
            OrderWord::TrailingStop => "trailing_stop",
            OrderWord::Moc => "moc",
            OrderWord::Moo => "moo",
            OrderWord::Loo => "loo",
            OrderWord::Loc => "loc",
            OrderWord::Bracket => "bracket",
            OrderWord::Oto => "oto",
            OrderWord::Oco => "oco",
            OrderWord::MultiLeg => "multi_leg",
            OrderWord::TrailingStopLimit => "trailing_stop_limit",
            OrderWord::Mit => "mit",
            OrderWord::Lit => "lit",
            OrderWord::Mtl => "mtl",
            OrderWord::Auction => "auction",
            OrderWord::Vol => "vol",
            OrderWord::MultiBracket => "multi_bracket",
            OrderWord::SpreadStop => "spread_stop",
        }
    }
}

/// A time in force without a `Gtd` order's end time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TifWord {
    Day,
    Gtc,
    Gtd,
    Ioc,
    Fok,
    Dtc,
    Gtx,
    Minutes,
    EndOfWeek,
    EndOfMonth,
    NextEndOfMonth,
}

impl TifWord {
    pub const ALL: [TifWord; 11] = [
        TifWord::Day,
        TifWord::Gtc,
        TifWord::Gtd,
        TifWord::Ioc,
        TifWord::Fok,
        TifWord::Dtc,
        TifWord::Gtx,
        TifWord::Minutes,
        TifWord::EndOfWeek,
        TifWord::EndOfMonth,
        TifWord::NextEndOfMonth,
    ];

    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            TifWord::Day => "day",
            TifWord::Gtc => "gtc",
            TifWord::Gtd => "gtd",
            TifWord::Ioc => "ioc",
            TifWord::Fok => "fok",
            TifWord::Dtc => "dtc",
            TifWord::Gtx => "gtx",
            TifWord::Minutes => "minutes",
            TifWord::EndOfWeek => "end_of_week",
            TifWord::EndOfMonth => "end_of_month",
            TifWord::NextEndOfMonth => "next_end_of_month",
        }
    }
}

impl Tif {
    #[must_use]
    pub const fn tif_word(self) -> TifWord {
        match self {
            Tif::Day => TifWord::Day,
            Tif::Gtc => TifWord::Gtc,
            Tif::Gtd(_) => TifWord::Gtd,
            Tif::Ioc => TifWord::Ioc,
            Tif::Fok => TifWord::Fok,
            Tif::Dtc => TifWord::Dtc,
            Tif::Gtx => TifWord::Gtx,
            Tif::Minutes => TifWord::Minutes,
            Tif::EndOfWeek => TifWord::EndOfWeek,
            Tif::EndOfMonth => TifWord::EndOfMonth,
            Tif::NextEndOfMonth => TifWord::NextEndOfMonth,
        }
    }

    #[must_use]
    pub const fn word(self) -> &'static str {
        self.tif_word().wire()
    }
}

impl Exec {
    #[must_use]
    pub const fn order_word(&self) -> OrderWord {
        match self {
            Exec::Market => OrderWord::Market,
            Exec::Limit(_) => OrderWord::Limit,
            Exec::Stop(_) => OrderWord::Stop,
            Exec::StopLimit { .. } => OrderWord::StopLimit,
            Exec::Moc => OrderWord::Moc,
            Exec::Moo => OrderWord::Moo,
            Exec::TrailingStop(_) => OrderWord::TrailingStop,
            Exec::Loo(_) => OrderWord::Loo,
            Exec::Loc(_) => OrderWord::Loc,
            Exec::TrailingStopLimit { .. } => OrderWord::TrailingStopLimit,
            Exec::Mit(_) => OrderWord::Mit,
            Exec::Lit { .. } => OrderWord::Lit,
            Exec::Mtl => OrderWord::Mtl,
            Exec::Auction(_) => OrderWord::Auction,
            Exec::Vol { .. } => OrderWord::Vol,
        }
    }

    /// Rests as a limit once working.
    #[must_use]
    pub const fn is_limit(&self) -> bool {
        matches!(
            self,
            Exec::Limit(_)
                | Exec::StopLimit { .. }
                | Exec::Lit { .. }
                | Exec::TrailingStopLimit { .. }
        )
    }

    /// Waits at a price against its side, or trails one.
    #[must_use]
    pub const fn is_stop(&self) -> bool {
        matches!(
            self,
            Exec::Stop(_)
                | Exec::StopLimit { .. }
                | Exec::TrailingStop(_)
                | Exec::TrailingStopLimit { .. }
        )
    }

    /// An opening or closing auction.
    #[must_use]
    pub const fn is_auction(&self) -> bool {
        matches!(self, Exec::Moc | Exec::Loc(_) | Exec::Moo | Exec::Loo(_))
    }
}

impl OrderKind {
    /// The shape's word: a spread is `MultiLeg`; an order with no exits its
    /// entry's; one tranche a `Bracket` (an `Oto` without a take), several a
    /// `MultiBracket`; exits with no entry an `Oco`.
    #[must_use]
    pub fn word(&self) -> OrderWord {
        match self {
            OrderKind::Spread { .. } => OrderWord::MultiLeg,
            OrderKind::Order { entry: None, .. } => OrderWord::Oco,
            OrderKind::Order {
                entry: Some(exec),
                exits,
                ..
            } => match exits.as_slice() {
                [] => exec.order_word(),
                [one] if one.take.is_some() => OrderWord::Bracket,
                [_] => OrderWord::Oto,
                _ => OrderWord::MultiBracket,
            },
        }
    }

    #[must_use]
    pub const fn tif(&self) -> Tif {
        match self {
            OrderKind::Order { tif, .. } | OrderKind::Spread { tif, .. } => *tif,
        }
    }

    #[must_use]
    pub const fn qty(&self) -> Decimal {
        match self {
            OrderKind::Order { qty, .. } | OrderKind::Spread { qty, .. } => *qty,
        }
    }

    /// What the order trades; a spread answers its first leg's, and a
    /// leg-less one (which [`Self::validate`] refuses) an empty index, which
    /// routes no order.
    #[must_use]
    pub fn instrument(&self) -> &Instrument {
        static NONE: Instrument = Instrument::Index {
            symbol: String::new(),
        };
        match self {
            OrderKind::Order { instrument, .. } => instrument,
            OrderKind::Spread { legs, .. } => legs.first().map_or(&NONE, |leg| &leg.instrument),
        }
    }

    /// What the order trades as an item: its instrument, or a spread's legs.
    #[must_use]
    pub fn item(&self) -> crate::Subject {
        match self {
            OrderKind::Order { instrument, .. } => crate::Subject::Instrument(instrument.clone()),
            OrderKind::Spread { legs, .. } => crate::Subject::Spread(legs.clone()),
        }
    }

    /// A spread's legs; empty on an order.
    #[must_use]
    pub fn legs(&self) -> &[Leg] {
        match self {
            OrderKind::Spread { legs, .. } => legs,
            OrderKind::Order { .. } => &[],
        }
    }

    /// An order's exits; empty on a spread.
    #[must_use]
    pub fn tranches(&self) -> &[Tranche] {
        match self {
            OrderKind::Order { exits, .. } => exits,
            OrderKind::Spread { .. } => &[],
        }
    }

    #[must_use]
    pub const fn chase(&self) -> Option<&Chase> {
        match self {
            OrderKind::Order { chase, .. } | OrderKind::Spread { chase, .. } => chase.as_ref(),
        }
    }

    /// Where a chase starts, in the order's words, whether its walk goes up,
    /// and the sentence naming which way: a limit entry's price, a spread's
    /// net. `None` for a kind with no price to walk.
    #[must_use]
    pub fn chase_start(&self) -> Option<(Decimal, bool, &'static str)> {
        match self {
            OrderKind::Order {
                side,
                entry: Some(Exec::Limit(px)),
                ..
            } => Some(match side {
                Side::Buy => (*px, true, "a buy's cap is higher"),
                Side::Sell => (*px, false, "a sell's cap is lower"),
            }),
            OrderKind::Order { .. } => None,
            OrderKind::Spread { net, .. } => Some(match net {
                NetPrice::Debit(px) => (*px, true, "a debit's cap is higher"),
                NetPrice::Credit(px) => (*px, false, "a credit's cap is lower"),
                NetPrice::Even => (Decimal::ZERO, true, "an even spread's cap is a debit"),
            }),
        }
    }

    /// The ladder this order's price moves on, off `facts`: a spread's net
    /// ladder ([`crate::facts::Facts::net_ticks_of`]), else its instrument's.
    #[must_use]
    pub fn ticks_on(&self, facts: &crate::facts::Facts) -> Option<crate::facts::Ticks> {
        match self {
            OrderKind::Spread { legs, .. } => facts.net_ticks_of(legs),
            OrderKind::Order { .. } => facts.ticks.clone(),
        }
    }

    /// The ladder a chase walks on Taji's table ([`Self::ticks_on`]); `None`
    /// where Taji knows none.
    #[must_use]
    pub fn chase_ticks(&self) -> Option<crate::facts::Ticks> {
        self.ticks_on(&crate::facts::Facts::table(self.instrument()))
    }

    /// The chase's own rules: a price to walk, the cap past it on its tick,
    /// a step a whole number of the start's ticks and at most the walk.
    pub fn chased(&self) -> Result<(), IntentError> {
        let Some(chase) = self.chase() else {
            return Ok(());
        };
        let (start, up, way) = self.chase_start().ok_or(IntentError::ChaseUnpriced)?;
        if chase.every_secs == 0 {
            return Err(IntentError::Zero("every_secs"));
        }
        if chase.step <= Decimal::ZERO {
            return Err(IntentError::NonPositivePrice("step", chase.step));
        }
        if (up && chase.cap <= start) || (!up && chase.cap >= start) {
            return Err(IntentError::ChaseCap {
                start,
                cap: chase.cap,
                way,
            });
        }
        if let Some(ticks) = self.chase_ticks() {
            chase.on_tick(ticks.at(start).normalize())?;
            let tick = ticks.at(chase.cap).normalize();
            if !(chase.cap % tick).is_zero() {
                return Err(IntentError::ChaseCapTick {
                    cap: chase.cap,
                    tick,
                });
            }
        }
        let span = (chase.cap - start).abs();
        if chase.step > span {
            return Err(IntentError::ChaseStep {
                step: chase.step,
                bound: StepBound::Span {
                    span,
                    start,
                    cap: chase.cap,
                },
            });
        }
        Ok(())
    }

    /// An order's entry; `None` on an OCO and a spread.
    #[must_use]
    pub const fn entry(&self) -> Option<&Exec> {
        match self {
            OrderKind::Order { entry, .. } => entry.as_ref(),
            OrderKind::Spread { .. } => None,
        }
    }

    /// The class an order routes as: the one table behind the wire's per-class
    /// doors (`trading/orders/<class>`). An index routes no order.
    #[must_use]
    pub fn class(&self) -> InstrumentClass {
        self.instrument().class()
    }

    /// Names `Close` on each option this kind trades with no effect of its
    /// own, an entry's or a spread leg's, against the signed net `held` answers
    /// for it: every adapter reads one left out as `Open`, a second position
    /// beside the held one.
    ///
    /// # Errors
    /// `held`'s, the options after it left as they are.
    pub fn name_closes<E>(
        &mut self,
        mut held: impl FnMut(&Instrument) -> Result<Decimal, E>,
    ) -> Result<(), E> {
        let mut name = |on: &Instrument, side: Side, effect: &mut Option<PositionIntentEffect>| {
            if effect.is_none() && on.class() == InstrumentClass::Option {
                let net = held(on)?;
                let closes = match side {
                    Side::Buy => net < Decimal::ZERO,
                    Side::Sell => net > Decimal::ZERO,
                };
                *effect = closes.then_some(PositionIntentEffect::Close);
            }
            Ok(())
        };
        match self {
            OrderKind::Order {
                instrument,
                side,
                entry: Some(_),
                effect,
                ..
            } => name(instrument, *side, effect),
            OrderKind::Order { .. } => Ok(()),
            OrderKind::Spread { legs, .. } => legs
                .iter_mut()
                .try_for_each(|leg| name(&leg.instrument, leg.side, &mut leg.effect)),
        }
    }

    /// An option order's effect: its own, else `Open` with an entry and
    /// `Close` on an OCO.
    #[must_use]
    pub fn option_effect(&self) -> PositionIntentEffect {
        match self {
            OrderKind::Order {
                effect: Some(effect),
                ..
            } => *effect,
            OrderKind::Order { entry: None, .. } => PositionIntentEffect::Close,
            OrderKind::Order { .. } | OrderKind::Spread { .. } => PositionIntentEffect::Open,
        }
    }

    /// The kind's constraints, where any field of them is set.
    #[must_use]
    pub fn constraints(&self) -> Option<&Constraints> {
        match self {
            OrderKind::Order { constraints, .. } | OrderKind::Spread { constraints, .. } => {
                constraints.as_ref().filter(|c| c.is_set())
            }
        }
    }

    /// Every [`ConstraintWord`] the kind sets: its constraints', `adjust`
    /// where a tranche's stop carries one, `oca` where a tranche's mode is
    /// off the default and `cross_expiry` where a spread's option legs hold
    /// more than one expiry.
    #[must_use]
    pub fn words(&self) -> Vec<ConstraintWord> {
        let mut words = self
            .constraints()
            .map(Constraints::words)
            .unwrap_or_default();
        if self.tranches().iter().any(|t| t.stop.adjust.is_some()) {
            words.push(ConstraintWord::Adjust);
        }
        if self.tranches().iter().any(|t| !t.oca.is_cancel()) {
            words.push(ConstraintWord::Oca);
        }
        if let OrderKind::Spread { legs, .. } = self {
            let mut expiries = legs.iter().filter_map(|leg| match &leg.instrument {
                Instrument::Option { expiry, .. } => Some(expiry),
                _ => None,
            });
            if let Some(first) = expiries.next()
                && expiries.any(|e| e != first)
            {
                words.push(ConstraintWord::CrossExpiry);
            }
        }
        words
    }

    /// The session the kind names.
    #[must_use]
    pub const fn session(&self) -> EquitySession {
        match self {
            OrderKind::Order { session, .. } | OrderKind::Spread { session, .. } => *session,
        }
    }

    /// A single contract whose fills the venue hedges on the underlying: a
    /// vol order's `hedge` or `delta_hedge`.
    #[must_use]
    pub fn hedged(&self) -> bool {
        let OrderKind::Order {
            instrument: Instrument::Option { .. },
            entry,
            constraints,
            ..
        } = self
        else {
            return false;
        };
        matches!(entry, Some(Exec::Vol { hedge: Some(_), .. }))
            || constraints.as_ref().is_some_and(|c| c.delta_hedge)
    }

    /// An entry on `symbol`, its class read by [`Instrument::of_symbol`], with
    /// `exits`; `session` reaches an equity or an option.
    ///
    /// # Errors
    /// A symbol that names no instrument, an index or a pair, and exits on a
    /// crypto pair.
    pub fn protected_entry(
        symbol: &str,
        side: Side,
        qty: Decimal,
        entry: Exec,
        tif: Tif,
        session: Option<EquitySession>,
        exits: Vec<Tranche>,
    ) -> Result<Self, Unsupported> {
        let instrument = instrument_of(symbol, !exits.is_empty())?;
        let class = instrument.class();
        let session = match class {
            InstrumentClass::Equity | InstrumentClass::Option => {
                session.unwrap_or(EquitySession::Regular)
            }
            _ => EquitySession::Regular,
        };
        Ok(OrderKind::Order {
            effect: (class == InstrumentClass::Option).then_some(PositionIntentEffect::Open),
            instrument,
            side,
            qty,
            entry: Some(entry),
            exits,
            tif,
            session,
            notional: None,
            constraints: None,
            chase: None,
        })
    }

    /// One plain order closing a held `symbol` at `exec`; an equity's and an
    /// option's carry effect `Close`.
    ///
    /// # Errors
    /// As [`Self::protected_entry`].
    pub fn closing(
        symbol: &str,
        side: Side,
        qty: Decimal,
        exec: Exec,
        tif: Tif,
    ) -> Result<Self, Unsupported> {
        let mut kind = Self::protected_entry(
            symbol,
            side,
            qty,
            exec,
            tif,
            Some(EquitySession::Regular),
            Vec::new(),
        )?;
        if let OrderKind::Order {
            instrument, effect, ..
        } = &mut kind
            && matches!(
                instrument.class(),
                InstrumentClass::Equity | InstrumentClass::Option
            )
        {
            *effect = Some(PositionIntentEffect::Close);
        }
        Ok(kind)
    }

    /// An exit pair over a held `symbol`, on the EXIT side: an OCO.
    ///
    /// # Errors
    /// As [`Self::protected_entry`].
    pub fn protected_exit(
        symbol: &str,
        side: Side,
        tif: Tif,
        exit: Tranche,
    ) -> Result<Self, Unsupported> {
        let instrument = instrument_of(symbol, true)?;
        Ok(OrderKind::Order {
            effect: (instrument.class() == InstrumentClass::Option)
                .then_some(PositionIntentEffect::Close),
            instrument,
            side,
            qty: exit.qty,
            entry: None,
            exits: vec![exit],
            tif,
            session: EquitySession::Regular,
            notional: None,
            constraints: None,
            chase: None,
        })
    }
}

/// A symbol [`OrderKind::protected_entry`] or [`OrderKind::protected_exit`]
/// has no kind for.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Unsupported(pub(crate) String);

/// `symbol` as the instrument an order names; `exits` refuses a pair.
fn instrument_of(symbol: &str, exits: bool) -> Result<Instrument, Unsupported> {
    let instrument = Instrument::of_symbol(symbol)
        .ok_or_else(|| Unsupported(format!("{symbol} names no option contract")))?;
    match instrument.class() {
        InstrumentClass::Crypto if !exits => Ok(instrument),
        class @ (InstrumentClass::Crypto | InstrumentClass::Index | InstrumentClass::Forex) => Err(
            Unsupported(format!("no protective kinds for {}", class.wire())),
        ),
        _ => Ok(instrument),
    }
}

/// An option symbol, OCC or a brokerage's, as (root, expiry, strike, right); `None` for
/// any other spelling.
/// An OCC contract on an adjusted root: a letter, then letters or digits (`GM1`),
/// the 15-character tail as [`is_occ`]'s. Kept out of `is_occ`, which classes data.
fn is_adjusted_occ(symbol: &str) -> bool {
    let compact: Vec<u8> = symbol.bytes().filter(|b| *b != b' ').collect();
    let Some(root_len) = compact.len().checked_sub(15) else {
        return false;
    };
    let (root, rest) = compact.split_at(root_len);
    (1..=6).contains(&root.len())
        && root[0].is_ascii_uppercase()
        && root
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && rest[..6].iter().all(u8::is_ascii_digit)
        && matches!(rest[6], b'C' | b'P')
        && rest[7..].iter().all(u8::is_ascii_digit)
}

pub(crate) fn option_parts(
    symbol: &str,
) -> Option<(String, jiff::civil::Date, Decimal, OptionRight)> {
    // The strike's decimal places: OCC's is thousandths, a brokerage's dollars.
    let (root, contract, scale) = if is_ts_option(symbol) {
        let (root, contract) = symbol.split_once(' ')?;
        (root.to_string(), contract.to_string(), 0)
    } else if is_occ(symbol) || is_adjusted_occ(symbol) {
        let compact: String = symbol.chars().filter(|c| *c != ' ').collect();
        let (root, contract) = compact.split_at(compact.len() - 15);
        (root.to_string(), contract.to_string(), 3)
    } else {
        return None;
    };
    let two = |at: usize| contract.get(at..at + 2).and_then(|d| d.parse::<i8>().ok());
    let expiry = two(0)
        .zip(two(2))
        .zip(two(4))
        .and_then(|((y, m), d)| jiff::civil::Date::new(2000 + i16::from(y), m, d).ok())?;
    let right = if contract.as_bytes()[6] == b'C' {
        OptionRight::Call
    } else {
        OptionRight::Put
    };
    let strike = contract[7..].parse::<Decimal>().ok()? * Decimal::new(1, scale);
    Some((root, expiry, strike.normalize(), right))
}

#[cfg(test)]
mod protected {
    use super::*;

    fn px(n: i64) -> Decimal {
        Decimal::new(n, 2)
    }

    fn tranche(qty: i64, take: Option<i64>) -> Tranche {
        Tranche {
            qty: Decimal::from(qty),
            take: take.map(px),
            stop: Stop {
                price: px(9_000),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        }
    }

    fn order(entry: Option<Exec>, exits: Vec<Tranche>) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::TWO,
            entry,
            exits,
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    fn entry(symbol: &str, exits: Vec<Tranche>) -> OrderKind {
        OrderKind::protected_entry(
            symbol,
            Side::Buy,
            Decimal::TWO,
            Exec::Limit(px(10_000)),
            Tif::Day,
            Some(EquitySession::Extended),
            exits,
        )
        .expect("a class with protective kinds")
    }

    #[test]
    fn the_word_is_the_shape() {
        let limit = || Some(Exec::Limit(px(10_000)));
        assert_eq!(order(limit(), vec![]).word(), OrderWord::Limit);
        assert_eq!(
            order(Some(Exec::Stop(px(1))), vec![]).word(),
            OrderWord::Stop
        );
        assert_eq!(
            order(limit(), vec![tranche(2, Some(11_000))]).word(),
            OrderWord::Bracket
        );
        assert_eq!(
            order(limit(), vec![tranche(2, None)]).word(),
            OrderWord::Oto
        );
        assert_eq!(
            order(limit(), vec![tranche(1, Some(11_000)), tranche(1, None)]).word(),
            OrderWord::MultiBracket
        );
        assert_eq!(
            order(None, vec![tranche(2, Some(11_000))]).word(),
            OrderWord::Oco
        );
        let spread = OrderKind::Spread {
            legs: vec![],
            qty: Decimal::ONE,
            net: NetPrice::Even,
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        assert_eq!(spread.word(), OrderWord::MultiLeg);
    }

    #[test]
    fn each_shape_rule_refuses() {
        let shape = |kind: OrderKind| kind.validate().unwrap_err();
        assert_eq!(
            shape(order(None, vec![])),
            IntentError::Shape("no entry and no exits")
        );
        assert_eq!(
            shape(order(
                None,
                vec![tranche(1, Some(11_000)), tranche(1, Some(11_100))]
            )),
            IntentError::Shape("one OCO per order")
        );
        assert_eq!(
            shape(order(Some(Exec::Moc), vec![tranche(2, Some(11_000))])),
            IntentError::Shape("an exit rides a market, limit, stop or stop limit entry")
        );
        for entry in [
            Exec::Stop(px(11_500)),
            Exec::StopLimit {
                stop: px(11_500),
                limit: px(11_510),
            },
        ] {
            assert_eq!(
                order(Some(entry), vec![tranche(2, Some(12_000))]).validate(),
                Ok(())
            );
        }
        let mut notional = order(Some(Exec::Market), vec![]);
        if let OrderKind::Order {
            qty, notional: n, ..
        } = &mut notional
        {
            *qty = Decimal::ZERO;
            *n = Some(Decimal::TEN);
        }
        assert_eq!(
            shape(notional),
            IntentError::Shape("notional is an equity or crypto order's with no exits")
        );
        let mut session = order(Some(Exec::Limit(px(1))), vec![]);
        if let OrderKind::Order { session: s, .. } = &mut session {
            *s = EquitySession::Extended;
        }
        assert_eq!(
            shape(session),
            IntentError::Shape("a session off regular is an equity or option order's")
        );
        let leg = |instrument: Instrument, side| Leg {
            instrument,
            side,
            ratio: 1,
            effect: None,
        };
        let spread = |legs| OrderKind::Spread {
            legs,
            qty: Decimal::ONE,
            net: NetPrice::Even,
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        let future = |c: &str| Instrument::of_symbol(c).unwrap();
        assert_eq!(
            shape(spread(vec![
                leg(future("NQZ26"), Side::Buy),
                leg(
                    Instrument::of_symbol("AAPL260925C00120000").unwrap(),
                    Side::Sell
                ),
            ])),
            IntentError::Shape("mixed legs")
        );
        assert_eq!(
            shape(spread(vec![
                leg(
                    Instrument::of_symbol("AAPL260925C00120000").unwrap(),
                    Side::Buy
                ),
                leg(
                    Instrument::of_symbol("MSFT260925C00120000").unwrap(),
                    Side::Sell
                ),
            ])),
            IntentError::Shape("option legs on one underlying")
        );
        assert_eq!(
            shape(spread(vec![
                leg(Instrument::Equity { symbol: "A".into() }, Side::Buy),
                leg(Instrument::Equity { symbol: "B".into() }, Side::Sell),
            ])),
            IntentError::Shape("a spread's legs are options or futures")
        );
    }

    #[test]
    fn the_tranches_sum_to_the_qty_on_any_entry() {
        let limit = || Some(Exec::Limit(px(10_000)));
        let kind = order(
            limit(),
            vec![tranche(1, Some(11_000)), tranche(1, Some(11_100))],
        );
        assert_eq!(kind.validate(), Ok(()));
        assert_eq!(kind.word(), OrderWord::MultiBracket);
        assert_eq!(
            order(
                Some(Exec::Market),
                vec![tranche(1, Some(11_000)), tranche(1, None)]
            )
            .validate(),
            Ok(())
        );
        assert_eq!(
            order(limit(), vec![tranche(1, Some(1)), tranche(2, Some(1))]).validate(),
            Err(IntentError::TrancheSum {
                qty: Decimal::TWO,
                sum: Decimal::from(3)
            })
        );
        assert_eq!(
            order(limit(), vec![tranche(2, Some(1)), tranche(0, Some(1))]).validate(),
            Err(IntentError::NonPositiveQty(Decimal::ZERO))
        );
    }

    #[test]
    fn every_shape_round_trips() {
        let limit = || Some(Exec::Limit(px(10_000)));
        let spread = OrderKind::Spread {
            legs: vec![
                Leg {
                    instrument: Instrument::Future {
                        root: "NQ".into(),
                        year: 2026,
                        month: 12,
                    },
                    side: Side::Buy,
                    ratio: 1,
                    effect: None,
                },
                Leg {
                    instrument: Instrument::Future {
                        root: "NQ".into(),
                        year: 2027,
                        month: 3,
                    },
                    side: Side::Sell,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                },
            ],
            qty: Decimal::ONE,
            net: NetPrice::Debit(px(500)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        let three = vec![
            tranche(1, Some(11_000)),
            Tranche {
                oca: OcaMode::ReduceWithBlock,
                ..tranche(1, Some(11_100))
            },
            tranche(1, None),
        ];
        let mut three_kind = order(limit(), three);
        if let OrderKind::Order { qty, .. } = &mut three_kind {
            *qty = Decimal::from(3);
        }
        for kind in [
            order(limit(), vec![]),
            order(limit(), vec![tranche(2, Some(11_000))]),
            three_kind,
            order(None, vec![tranche(2, Some(8_000))]),
            spread,
        ] {
            assert_eq!(kind.validate(), Ok(()), "{kind:?}");
            let value = serde_json::to_value(&kind).unwrap();
            let back: OrderKind = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(back, kind);
            assert_eq!(serde_json::to_value(&back).unwrap(), value);
        }
        assert_eq!(
            serde_json::to_value(order(None, vec![tranche(2, None)])).unwrap(),
            serde_json::json!({"Order": {
                "instrument": {"Future": {"root": "MNQ", "year": 2026, "month": 12}},
                "side": "Buy", "qty": "2", "tif": "Day",
                "exits": [{"qty": "2", "stop": {"price": "90.00"}}]
            }})
        );
    }

    #[test]
    fn an_equity_entry_keeps_its_session() {
        let kind = entry("AAPL", vec![tranche(2, Some(11_000))]);
        assert_eq!(kind.session(), EquitySession::Extended);
        assert_eq!(kind.entry(), Some(&Exec::Limit(px(10_000))));
        assert_eq!(kind.word(), OrderWord::Bracket);
        assert_eq!(entry("AAPL", vec![tranche(2, None)]).word(), OrderWord::Oto);
        assert_eq!(entry("AAPL", vec![]).session(), EquitySession::Extended);
    }

    #[test]
    fn a_future_entry_is_a_future_kind() {
        let kind = entry("MNQZ26", vec![tranche(2, Some(11_000))]);
        assert_eq!(kind.class(), InstrumentClass::Future);
        assert_eq!(kind.instrument().id(), "MNQZ26");
        assert_eq!(kind.session(), EquitySession::Regular);
        let oco =
            OrderKind::protected_exit("MNQZ26", Side::Sell, Tif::Gtc, tranche(1, Some(1))).unwrap();
        assert_eq!(oco.word(), OrderWord::Oco);
        assert_eq!(oco.qty(), Decimal::ONE);
    }

    #[test]
    fn an_option_entry_parses_its_contract() {
        let kind = entry("AAPL260925C00120000", vec![tranche(2, Some(11_000))]);
        assert_eq!(
            kind.instrument(),
            &Instrument::Option {
                root: "AAPL".into(),
                expiry: jiff::civil::date(2026, 9, 25),
                strike: Decimal::from(120),
                right: OptionRight::Call,
            }
        );
        assert_eq!(kind.option_effect(), PositionIntentEffect::Open);
        let oco = OrderKind::protected_exit(
            "SPXW 261218P5000.5",
            Side::Sell,
            Tif::Gtc,
            tranche(1, Some(11_000)),
        )
        .expect("TradeStation's spelling");
        let Instrument::Option { strike, .. } = oco.instrument() else {
            panic!("an option exit is an option");
        };
        assert_eq!(*strike, Decimal::new(50_005, 1));
        assert_eq!(oco.option_effect(), PositionIntentEffect::Close);
        assert_eq!(oco.validate(), Ok(()), "an option OCO closes: {oco:?}");
    }

    #[test]
    fn crypto_has_no_protective_kind() {
        let refused = OrderKind::protected_entry(
            "BTC/USD",
            Side::Buy,
            Decimal::ONE,
            Exec::Market,
            Tif::Gtc,
            None,
            vec![tranche(1, None)],
        )
        .expect_err("crypto has no OTO");
        assert_eq!(refused.to_string(), "no protective kinds for crypto");
        assert_eq!(
            OrderKind::protected_entry(
                "BTC/USD",
                Side::Buy,
                Decimal::ONE,
                Exec::Market,
                Tif::Gtc,
                None,
                vec![]
            )
            .map(|k| k.class()),
            Ok(InstrumentClass::Crypto)
        );
    }

    #[test]
    fn a_market_close_is_the_held_class_plain_market_kind() {
        let exit = |symbol| {
            OrderKind::closing(symbol, Side::Sell, Decimal::ONE, Exec::Market, Tif::Day).unwrap()
        };
        for symbol in ["MNQZ26", "AAPL260925C00120000", "AAPL", "BTC/USD"] {
            let kind = exit(symbol);
            assert_eq!(kind.entry(), Some(&Exec::Market), "{symbol}");
            assert_eq!(kind.tif(), Tif::Day, "{symbol}");
            assert_eq!(kind.session(), EquitySession::Regular, "{symbol}");
        }
        assert_eq!(
            exit("AAPL260925C00120000").option_effect(),
            PositionIntentEffect::Close
        );
        assert_eq!(exit("BTC/USD").class(), InstrumentClass::Crypto);
    }

    /// A close of held shares says it closes, as an option's does, so a venue
    /// that tells a sell from a short never opens one; a future and a pair
    /// carry no effect.
    #[test]
    fn an_equity_close_carries_the_close_effect() {
        let effect = |symbol, side| {
            let kind = OrderKind::closing(symbol, side, Decimal::ONE, Exec::Market, Tif::Day);
            let Ok(OrderKind::Order { effect, .. }) = kind else {
                panic!("{symbol}: an order");
            };
            effect
        };
        let close = Some(PositionIntentEffect::Close);
        for side in [Side::Sell, Side::Buy] {
            assert_eq!(effect("AAPL", side), close, "{side:?}");
            assert_eq!(effect("AAPL260925C00120000", side), close, "{side:?}");
            assert_eq!(effect("MNQZ26", side), None, "{side:?}");
            assert_eq!(effect("BTC/USD", side), None, "{side:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use std::str::FromStr;

    #[test]
    fn a_desk_is_read_off_a_seat_source_and_nothing_else() {
        assert_eq!(OrderSource::Seat("desk/orb".into()).desk_id(), Some("desk"));
        assert_eq!(OrderSource::Seat("orb".into()).desk_id(), None);
        assert_eq!(OrderSource::Human.desk_id(), None);
        assert_eq!(desk_of_key("seat:desk/orb"), Some("desk"));
        assert_eq!(desk_of_key("human"), None);
    }

    fn xsp_leg(strike: i64, right: OptionRight, side: Side) -> Leg {
        Leg {
            instrument: Instrument::Option {
                root: "XSP".into(),
                expiry: date(2026, 7, 6),
                strike: Decimal::new(strike, 0),
                right,
            },
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        }
    }

    fn xsp_condor_intent() -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: "5RH00000".to_string(),
            source: OrderSource::Seat("seat-1".to_string()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![
                    xsp_leg(480, OptionRight::Put, Side::Sell),
                    xsp_leg(479, OptionRight::Put, Side::Buy),
                    xsp_leg(520, OptionRight::Call, Side::Sell),
                    xsp_leg(521, OptionRight::Call, Side::Buy),
                ],
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::from_str("0.95").unwrap()),
                tif: Tif::Day,
                constraints: None,
                session: EquitySession::Regular,
                chase: None,
                exits: vec![],
            },
        }
    }

    // -- validate() --

    #[test]
    fn validate_accepts_a_4leg_xsp_condor() {
        assert!(xsp_condor_intent().validate().is_ok());
    }

    #[test]
    fn validate_rejects_zero_legs() {
        let mut intent = xsp_condor_intent();
        if let OrderKind::Spread { legs, .. } = &mut intent.kind {
            legs.clear();
        }
        assert_eq!(
            intent.validate().unwrap_err(),
            IntentError::LegCountOutOfRange(0)
        );
    }

    #[test]
    fn validate_rejects_five_legs() {
        let mut intent = xsp_condor_intent();
        if let OrderKind::Spread { legs, .. } = &mut intent.kind {
            legs.push(xsp_leg(522, OptionRight::Call, Side::Buy));
        }
        assert_eq!(
            intent.validate().unwrap_err(),
            IntentError::LegCountOutOfRange(5)
        );
    }

    #[test]
    fn validate_rejects_zero_ratio() {
        let mut intent = xsp_condor_intent();
        if let OrderKind::Spread { legs, .. } = &mut intent.kind {
            legs[0].ratio = 0;
        }
        assert_eq!(intent.validate().unwrap_err(), IntentError::ZeroRatio(0));
    }

    #[test]
    fn validate_rejects_zero_ref_price() {
        let mut intent = xsp_condor_intent();
        intent.ref_price = Decimal::ZERO;
        assert_eq!(
            intent.validate().unwrap_err(),
            IntentError::NonPositiveRefPrice(Decimal::ZERO)
        );
    }

    #[test]
    fn validate_rejects_zero_credit() {
        let mut intent = xsp_condor_intent();
        if let OrderKind::Spread { net, .. } = &mut intent.kind {
            *net = NetPrice::Credit(Decimal::ZERO);
        }
        assert_eq!(
            intent.validate().unwrap_err(),
            IntentError::NonPositiveNetAmount(Decimal::ZERO)
        );
    }

    #[test]
    fn validate_rejects_zero_qty() {
        let mut intent = xsp_condor_intent();
        if let OrderKind::Spread { qty, .. } = &mut intent.kind {
            *qty = Decimal::ZERO;
        }
        assert_eq!(
            intent.validate().unwrap_err(),
            IntentError::NonPositiveQty(Decimal::ZERO)
        );
    }

    #[test]
    fn validate_allows_calendar_spreads_with_differing_expiries() {
        let mut intent = xsp_condor_intent();
        if let OrderKind::Spread { legs, .. } = &mut intent.kind
            && let Instrument::Option { expiry, .. } = &mut legs[0].instrument
        {
            *expiry = date(2026, 7, 13);
        }
        assert!(
            intent.validate().is_ok(),
            "legs may carry different expiries"
        );
    }

    // -- serde round trips (every OrderKind variant + deny_unknown_fields) --

    fn round_trip_assert_eq(intent: &OrderIntent) {
        let value = serde_json::to_value(intent).unwrap();
        let back: OrderIntent = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(&back, intent);
        assert_eq!(serde_json::to_value(&back).unwrap(), value);
    }

    #[test]
    fn round_trips_equity_variant() {
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: "5RH00000".to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(50000, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "QQQ".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::TEN,
                entry: Some(Exec::Limit(Decimal::new(50000, 2))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        round_trip_assert_eq(&intent);
    }

    /// A route round-trips; a condor written before `constraints` existed
    /// reads and writes back byte-identical.
    #[test]
    fn a_route_round_trips_and_an_older_row_reads_unchanged() {
        let old = serde_json::to_value(xsp_condor_intent()).unwrap();
        assert!(old["kind"]["Spread"].get("constraints").is_none());
        let back: OrderIntent = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), old);

        let mut routed = xsp_condor_intent();
        if let OrderKind::Spread { constraints, .. } = &mut routed.kind {
            *constraints = Some(Constraints {
                route: Some("CBOE".into()),
                all_or_none: true,
                ..Constraints::default()
            });
        }
        round_trip_assert_eq(&routed);
        assert!(routed.validate().is_ok());
        assert_eq!(
            routed.kind.constraints().and_then(|c| c.route.as_deref()),
            Some("CBOE")
        );
    }

    #[test]
    fn show_only_takes_a_whole_number_on_a_limit() {
        let equity = |exec: Exec, shown: &str| OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Buy,
            qty: Decimal::TEN,
            entry: Some(exec),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(Constraints {
                show_only: Some(shown.parse().unwrap()),
                non_display: true,
                peg: Some(Peg::Mid),
                ..Constraints::default()
            }),
            chase: None,
        };
        let limit = || Exec::Limit(Decimal::new(5, 0));
        assert!(equity(limit(), "2").validate().is_ok());
        assert_eq!(
            equity(Exec::Market, "2").validate(),
            Err(IntentError::NeedsLimit("show_only"))
        );
        assert_eq!(
            equity(limit(), "2.5").validate(),
            Err(IntentError::ShowOnlyQty(Decimal::new(25, 1)))
        );
        let v = serde_json::to_value(equity(limit(), "2")).unwrap();
        assert_eq!(
            v["Order"]["constraints"],
            serde_json::json!({"all_or_none": false, "show_only": "2", "non_display": true, "peg": "mid"})
        );
    }

    #[test]
    fn book_only_add_liquidity_and_discretion_take_a_limit() {
        let equity = |exec: Exec, c: Constraints| OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Buy,
            qty: Decimal::TEN,
            entry: Some(exec),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(c),
            chase: None,
        };
        let all = Constraints {
            add_liquidity: true,
            book_only: true,
            discretionary_price: Some(Decimal::new(5, 2)),
            ..Constraints::default()
        };
        let limit = || Exec::Limit(Decimal::new(5, 0));
        assert!(equity(limit(), all.clone()).validate().is_ok());
        let stop_limit = Exec::StopLimit {
            stop: Decimal::new(6, 0),
            limit: Decimal::new(5, 0),
        };
        assert!(equity(stop_limit, all.clone()).validate().is_ok());
        for (word, c) in [
            (
                "book_only",
                Constraints {
                    book_only: true,
                    ..Constraints::default()
                },
            ),
            (
                "discretionary_price",
                Constraints {
                    discretionary_price: Some(Decimal::ONE),
                    ..Constraints::default()
                },
            ),
        ] {
            assert_eq!(
                equity(Exec::Market, c).validate(),
                Err(IntentError::NeedsLimit(word))
            );
        }
        assert_eq!(
            equity(
                limit(),
                Constraints {
                    add_liquidity: true,
                    ..Constraints::default()
                }
            )
            .validate(),
            Err(IntentError::AddLiquidityBookOnly)
        );
        assert_eq!(
            equity(
                limit(),
                Constraints {
                    discretionary_price: Some(Decimal::ZERO),
                    ..Constraints::default()
                }
            )
            .validate(),
            Err(IntentError::NonPositiveDiscretion(Decimal::ZERO))
        );
        let v = serde_json::to_value(equity(limit(), all)).unwrap();
        assert_eq!(
            v["Order"]["constraints"],
            serde_json::json!({"all_or_none": false, "add_liquidity": true, "book_only": true,
                "discretionary_price": "0.05"})
        );
        let mut option = xsp_condor_intent();
        if let OrderKind::Spread { constraints, .. } = &mut option.kind {
            *constraints = Some(Constraints {
                book_only: true,
                ..Constraints::default()
            });
        }
        assert_eq!(
            option.validate(),
            Err(IntentError::OptionConstraints("book_only", "STK"))
        );
    }

    /// A combo takes no condition or flag: the gateway venue sends them on a single OPT.
    #[test]
    fn a_combo_refuses_activation_constraints() {
        let mut intent = xsp_condor_intent();
        if let OrderKind::Spread { constraints, .. } = &mut intent.kind {
            *constraints = Some(Constraints {
                activate_at: Some("2026-09-23T19:00:00Z".parse().unwrap()),
                ..Constraints::default()
            });
        }
        assert_eq!(
            intent.validate(),
            Err(IntentError::OptionConstraints("activate_at", "OPT"))
        );
        if let OrderKind::Spread { constraints, .. } = &mut intent.kind {
            *constraints = Some(Constraints {
                not_held: true,
                ..Constraints::default()
            });
        }
        assert_eq!(
            intent.validate(),
            Err(IntentError::OptionConstraints("not_held", "OPT"))
        );
    }

    #[test]
    fn round_trips_multi_leg_option_variant() {
        round_trip_assert_eq(&xsp_condor_intent());
    }

    #[test]
    fn round_trips_future_variant() {
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: "5RH00000".to_string(),
            source: OrderSource::Agent("claude".to_string()),
            ref_price: Decimal::new(2100000, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 12,
                },
                side: Side::Sell,
                qty: Decimal::ONE,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Ioc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        round_trip_assert_eq(&intent);
    }

    /// A future option is a future's shape on its own spelling, and its
    /// word is the exec's.
    #[test]
    fn a_future_option_takes_its_spelling_and_a_futures_rules() {
        let kind =
            |contract: &str, qty: Decimal, constraints: Option<Constraints>| OrderKind::Order {
                instrument: Instrument::FutureOption {
                    contract: contract.into(),
                },
                side: Side::Buy,
                qty,
                entry: Some(Exec::Limit(Decimal::new(125, 1))),
                exits: vec![],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints,
                chase: None,
            };
        let fop = kind("NQZ26 C30750", Decimal::ONE, None);
        round_trip_assert_eq(&with_kind(fop.clone()));
        assert_eq!(fop.validate(), Ok(()));
        assert_eq!(fop.word().wire(), "limit");
        assert_eq!(fop.instrument().id(), "NQZ26 C30750");
        assert_eq!(fop.tif(), Tif::Gtc);
        for spelled in ["NQZ26", "AAPL261218C00330000", "NQZ26 X30750"] {
            assert_eq!(
                kind(spelled, Decimal::ONE, None).validate(),
                Err(IntentError::Item(format!(
                    "future_option:{spelled}: not a future option such as NQZ26 C30750"
                ))),
                "{spelled}"
            );
        }
        assert_eq!(
            kind("NQZ26 P30750", Decimal::ZERO, None).validate(),
            Err(IntentError::NonPositiveQty(Decimal::ZERO))
        );
        let blocked = Constraints {
            block: true,
            ..Constraints::default()
        };
        assert_eq!(
            kind("NQZ26 P30750", Decimal::ONE, Some(blocked)).validate(),
            Err(IntentError::OptionOnly("block"))
        );
    }

    /// A calendar is 2..=4 distinct dated legs on one root, bought and sold,
    /// each ratio at least 1, its net above zero, `all_or_none` and `algo`
    /// its only words; it routes as a future.
    #[test]
    fn a_future_spread_is_dated_legs_on_one_root_both_ways() {
        let leg = |contract: &str, side: Side| Leg {
            instrument: Instrument::of_symbol(contract).unwrap(),
            side,
            ratio: 1,
            effect: None,
        };
        let spread =
            |legs: Vec<Leg>, net: NetPrice, constraints: Option<Constraints>| OrderKind::Spread {
                legs,
                qty: Decimal::ONE,
                net,
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints,
                chase: None,
                exits: vec![],
            };
        let calendar = || vec![leg("NQZ26", Side::Buy), leg("NQH27", Side::Sell)];
        let ok = spread(calendar(), NetPrice::Debit(Decimal::new(125, 1)), None);
        round_trip_assert_eq(&with_kind(ok.clone()));
        assert_eq!(ok.validate(), Ok(()));
        assert_eq!(ok.class(), InstrumentClass::Future);
        assert_eq!(ok.word().wire(), "multi_leg");
        assert_eq!(ok.instrument().id(), "NQZ26");
        assert_eq!(spread(calendar(), NetPrice::Even, None).validate(), Ok(()));
        assert_eq!(
            spread(vec![leg("NQZ26", Side::Buy)], NetPrice::Even, None).validate(),
            Err(IntentError::SpreadLegCount(1))
        );
        assert_eq!(
            spread(
                vec![leg("NQZ26", Side::Buy), leg("ESH27", Side::Sell)],
                NetPrice::Even,
                None
            )
            .validate(),
            Err(IntentError::SpreadRoot("ESH27".into()))
        );
        assert_eq!(
            spread(
                vec![leg("NQZ26", Side::Buy), leg("NQH27", Side::Buy)],
                NetPrice::Even,
                None
            )
            .validate(),
            Err(IntentError::SpreadSides)
        );
        let mut zero = calendar();
        zero[1].ratio = 0;
        assert_eq!(
            spread(zero, NetPrice::Even, None).validate(),
            Err(IntentError::ZeroRatio(0))
        );
        assert_eq!(
            spread(calendar(), NetPrice::Credit(Decimal::ZERO), None).validate(),
            Err(IntentError::NonPositiveNetAmount(Decimal::ZERO))
        );
        assert_eq!(
            spread(
                vec![leg("NQZ26", Side::Buy), leg("NQZ26", Side::Sell)],
                NetPrice::Even,
                None
            )
            .validate(),
            Err(IntentError::SpreadLegTwice("NQZ26".into()))
        );
        let aon = Constraints {
            all_or_none: true,
            algo: Some(Algo::Twap {
                pricing: None,
                start_utc: None,
                end_utc: None,
                allow_past_end: None,
            }),
            ..Constraints::default()
        };
        assert_eq!(
            spread(calendar(), NetPrice::Even, Some(aon)).validate(),
            Ok(())
        );
        let routed = Constraints {
            route: Some("CME".into()),
            ..Constraints::default()
        };
        assert_eq!(
            spread(calendar(), NetPrice::Even, Some(routed)).validate(),
            Err(IntentError::SpreadConstraint("route"))
        );
        let hidden = Constraints {
            non_display: true,
            ..Constraints::default()
        };
        assert_eq!(
            spread(calendar(), NetPrice::Even, Some(hidden)).validate(),
            Err(IntentError::SpreadConstraint("non_display"))
        );
    }

    /// A future option's groups are the future's on a future option's
    /// spelling, a weekly's class token included.
    #[test]
    fn a_future_option_group_takes_the_spelling_and_routes_as_its_class() {
        let exit = |take: Option<Decimal>| Tranche {
            qty: Decimal::ONE,
            take,
            stop: Stop {
                price: Decimal::from(15),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        let groups = |contract: &str| {
            [
                (
                    Some(Exec::Limit(Decimal::from(30))),
                    Some(Decimal::from(300)),
                ),
                (Some(Exec::Limit(Decimal::from(30))), None),
                (None, Some(Decimal::from(300))),
            ]
            .map(|(entry, take)| OrderKind::Order {
                instrument: Instrument::FutureOption {
                    contract: contract.into(),
                },
                side: if entry.is_some() {
                    Side::Buy
                } else {
                    Side::Sell
                },
                qty: Decimal::ONE,
                entry,
                exits: vec![exit(take)],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            })
        };
        for (kind, word) in groups("NQZ26 C30500 Q1A")
            .iter()
            .zip(["bracket", "oto", "oco"])
        {
            round_trip_assert_eq(&with_kind(kind.clone()));
            assert_eq!(kind.validate(), Ok(()), "{kind:?}");
            assert_eq!(kind.class(), InstrumentClass::FutureOption);
            assert_eq!(kind.word().wire(), word);
            assert_eq!(kind.instrument().id(), "NQZ26 C30500 Q1A");
            assert_eq!(kind.tranches()[0].stop, exit(None).stop);
        }
        for kind in groups("NQZ26") {
            assert_eq!(
                kind.validate(),
                Err(IntentError::Item(
                    "future_option:NQZ26: not a future option such as NQZ26 C30750".into()
                ))
            );
        }
    }

    /// A regular option writes no `session` key; a curb one round-trips.
    #[test]
    fn an_option_session_is_written_only_off_regular() {
        let mut intent = OrderIntent {
            kind: OrderKind::Order {
                instrument: Instrument::of_symbol("SPX260706C07500000").unwrap(),
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(Decimal::new(5, 2))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: Some(PositionIntentEffect::Open),
                constraints: None,
                chase: None,
            },
            ..xsp_condor_intent()
        };
        let value = serde_json::to_value(&intent).unwrap();
        assert!(value["kind"]["Order"].get("session").is_none());

        if let OrderKind::Order { session, .. } = &mut intent.kind {
            *session = EquitySession::Extended;
        }
        round_trip_assert_eq(&intent);
    }

    #[test]
    fn round_trips_crypto_variant() {
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: "5RH00000".to_string(),
            source: OrderSource::EodFlatten,
            ref_price: Decimal::new(6500000, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Crypto {
                    pair: "BTC-USD".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::new(1, 1),
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Fok,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        round_trip_assert_eq(&intent);
    }

    #[test]
    fn round_trips_every_order_source_variant() {
        // "every variant" is a claim the COMPILER keeps, not the author: this
        // wildcard-free match fails to compile when a variant is added, and the
        // arm it forces is the row to add below. A hand-written list alone is
        // exactly what let a variant sit uncovered.
        fn _every_variant_is_listed_below(s: &OrderSource) {
            match s {
                OrderSource::Seat(_)
                | OrderSource::Human
                | OrderSource::Agent(_)
                | OrderSource::EodFlatten
                | OrderSource::EmergencyFlatten
                | OrderSource::Reconciler
                | OrderSource::Exit(_) => {}
            }
        }
        let sources = vec![
            OrderSource::Seat("seat-1".to_string()),
            OrderSource::Human,
            OrderSource::Agent("claude".to_string()),
            OrderSource::EodFlatten,
            OrderSource::EmergencyFlatten,
            OrderSource::Reconciler,
            OrderSource::Exit(Box::new(OrderSource::Human)),
            OrderSource::Exit(Box::new(OrderSource::Seat("d/s".to_string()))),
        ];
        for source in sources {
            let value = serde_json::to_value(&source).unwrap();
            let back: OrderSource = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(back, source);
            assert_eq!(serde_json::to_value(&back).unwrap(), value);
        }
    }

    #[test]
    fn deny_unknown_fields_rejects_extra_field_on_order_intent() {
        let mut value = serde_json::to_value(xsp_condor_intent()).unwrap();
        value["bogus_extra_field"] = serde_json::json!("nope");
        let err = serde_json::from_value::<OrderIntent>(value).unwrap_err();
        assert!(
            err.to_string().contains("bogus_extra_field")
                || err.to_string().contains("unknown field")
        );
    }

    #[test]
    fn deny_unknown_fields_rejects_extra_field_on_option_leg() {
        let mut value = serde_json::to_value(xsp_leg(480, OptionRight::Put, Side::Sell)).unwrap();
        value["bogus_extra_field"] = serde_json::json!("nope");
        let err = serde_json::from_value::<Leg>(value).unwrap_err();
        assert!(
            err.to_string().contains("bogus_extra_field")
                || err.to_string().contains("unknown field")
        );
    }

    #[test]
    fn deny_unknown_fields_rejects_extra_field_on_order_kind_equity_variant() {
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: "5RH00000".to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(50000, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "QQQ".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::TEN,
                entry: Some(Exec::Limit(Decimal::new(50000, 2))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let mut value = serde_json::to_value(&intent).unwrap();
        value["kind"]["Order"]["BOGUS_FIELD"] = serde_json::json!(1);
        let err = serde_json::from_value::<OrderIntent>(value).unwrap_err();
        assert!(
            err.to_string().contains("BOGUS_FIELD") || err.to_string().contains("unknown field")
        );
    }

    #[test]
    fn deny_unknown_fields_rejects_extra_field_on_order_kind_multi_leg_option_variant() {
        let mut value = serde_json::to_value(xsp_condor_intent()).unwrap();
        value["kind"]["Spread"]["BOGUS_FIELD"] = serde_json::json!(1);
        let err = serde_json::from_value::<OrderIntent>(value).unwrap_err();
        assert!(
            err.to_string().contains("BOGUS_FIELD") || err.to_string().contains("unknown field")
        );
    }

    // -- protective kinds --

    fn protective_pair() -> Tranche {
        Tranche {
            qty: Decimal::ONE,
            take: Some(Decimal::new(11000, 2)),
            stop: Stop {
                price: Decimal::new(9000, 2),
                limit: Some(Decimal::new(8950, 2)),
                adjust: None,
            },
            oca: OcaMode::default(),
        }
    }

    fn bracket_intent() -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: "5RH00000".to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(10000, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "QQQ".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(Decimal::new(10000, 2))),
                exits: vec![protective_pair()],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    fn oco_intent() -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: "5RH00000".to_string(),
            source: OrderSource::Agent("claude".to_string()),
            ref_price: Decimal::new(10000, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "QQQ".to_string(),
                },
                side: Side::Sell,
                qty: Decimal::ONE,
                entry: None,
                exits: vec![Tranche {
                    qty: Decimal::ONE,
                    take: Some(Decimal::new(11000, 2)),
                    stop: Stop {
                        price: Decimal::new(9000, 2),
                        limit: None,
                        adjust: None,
                    },
                    oca: Default::default(),
                }],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    #[test]
    fn round_trips_equity_bracket_variant() {
        round_trip_assert_eq(&bracket_intent());
    }

    #[test]
    fn round_trips_equity_oto_variant() {
        let mut intent = bracket_intent();
        intent.kind = OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "QQQ".to_string(),
            },
            side: Side::Buy,
            qty: Decimal::TEN,
            entry: Some(Exec::Limit(Decimal::new(10000, 2))),
            exits: vec![Tranche {
                qty: Decimal::TEN,
                take: None,
                stop: Stop {
                    price: Decimal::new(9000, 2),
                    limit: None,
                    adjust: None,
                },
                oca: OcaMode::default(),
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        round_trip_assert_eq(&intent);
    }

    #[test]
    fn round_trips_equity_oco_variant() {
        round_trip_assert_eq(&oco_intent());
    }

    #[test]
    fn an_option_group_refuses_a_wrong_effect_and_a_stop_entry() {
        let group =
            |entry: Option<Exec>, side: Side, effect: PositionIntentEffect| OrderKind::Order {
                instrument: Instrument::Option {
                    root: "XSP".into(),
                    expiry: date(2026, 7, 6),
                    strike: Decimal::from(560),
                    right: OptionRight::Call,
                },
                side,
                qty: Decimal::ONE,
                entry,
                exits: vec![protective_pair()],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: None,
                effect: Some(effect),
                constraints: None,
                chase: None,
            };
        let open = PositionIntentEffect::Open;
        assert_eq!(
            group(Some(Exec::Market), Side::Buy, open).validate(),
            Ok(())
        );
        assert_eq!(
            group(Some(Exec::Moc), Side::Buy, open).validate(),
            Err(IntentError::Shape(
                "an exit rides a market, limit, stop or stop limit entry"
            ))
        );
        assert_eq!(
            group(None, Side::Sell, open).validate(),
            Err(IntentError::GroupLegEffect(PositionIntentEffect::Close))
        );
        assert_eq!(
            group(None, Side::Sell, PositionIntentEffect::Close).validate(),
            Ok(())
        );
    }

    #[test]
    fn round_trips_the_new_standalone_protective_execs() {
        for exec in [
            Exec::Stop(Decimal::new(9000, 2)),
            Exec::StopLimit {
                stop: Decimal::new(9000, 2),
                limit: Decimal::new(8950, 2),
            },
        ] {
            let mut intent = bracket_intent();
            intent.kind = OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "QQQ".to_string(),
                },
                side: Side::Sell,
                qty: Decimal::ONE,
                entry: Some(exec),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            };
            round_trip_assert_eq(&intent);
        }
    }

    #[test]
    fn deny_unknown_fields_rejects_extra_field_on_order_kind_equity_bracket_variant() {
        let mut value = serde_json::to_value(bracket_intent()).unwrap();
        value["kind"]["Order"]["exits"][0]["BOGUS_FIELD"] = serde_json::json!(1);
        let err = serde_json::from_value::<OrderIntent>(value).unwrap_err();
        assert!(
            err.to_string().contains("BOGUS_FIELD") || err.to_string().contains("unknown field")
        );
    }

    #[test]
    fn deny_unknown_fields_rejects_extra_field_on_order_kind_equity_oco_variant() {
        let mut value = serde_json::to_value(oco_intent()).unwrap();
        value["kind"]["Order"]["BOGUS_FIELD"] = serde_json::json!(1);
        let err = serde_json::from_value::<OrderIntent>(value).unwrap_err();
        assert!(
            err.to_string().contains("BOGUS_FIELD") || err.to_string().contains("unknown field")
        );
    }

    #[test]
    fn deny_unknown_fields_rejects_extra_field_on_a_tranche_and_its_stop() {
        let mut value = serde_json::to_value(protective_pair()).unwrap();
        value["BOGUS_FIELD"] = serde_json::json!(1);
        assert!(serde_json::from_value::<Tranche>(value).is_err());

        let mut stop = serde_json::to_value(protective_pair().stop).unwrap();
        stop["BOGUS_FIELD"] = serde_json::json!(1);
        assert!(serde_json::from_value::<Stop>(stop).is_err());
    }

    #[test]
    fn validate_rejects_zero_qty_on_both_protective_kinds() {
        for mut intent in [bracket_intent(), oco_intent()] {
            match &mut intent.kind {
                OrderKind::Order { qty, exits, .. } => {
                    *qty = Decimal::ZERO;
                    for t in exits {
                        t.qty = Decimal::ZERO;
                    }
                }
                other => panic!("unexpected kind {other:?}"),
            }
            assert_eq!(
                intent.validate().unwrap_err(),
                IntentError::NonPositiveQty(Decimal::ZERO)
            );
        }
    }

    #[test]
    fn validate_accepts_both_protective_kinds() {
        assert!(bracket_intent().validate().is_ok());
        assert!(oco_intent().validate().is_ok());
    }

    /// A long's take above its entry and its stop below, a short's the
    /// reverse; an OCO's `side` closes, so a sell OCO guards a long.
    #[test]
    fn validate_refuses_an_exit_on_the_wrong_side() {
        let refused = |intent: OrderIntent| intent.validate().unwrap_err().to_string();
        let exits = |intent: &mut OrderIntent, take: i64, stop: i64| {
            let OrderKind::Order { exits, .. } = &mut intent.kind else {
                unreachable!()
            };
            exits[0].take = Some(Decimal::from(take));
            exits[0].stop = Stop {
                price: Decimal::from(stop),
                limit: None,
                adjust: None,
            };
        };
        let mut long = bracket_intent();
        exits(&mut long, 50, 900);
        assert_eq!(
            refused(long.clone()),
            "take 50 is under the stop 900: a long's take is higher"
        );
        exits(&mut long, 150, 120);
        assert_eq!(
            refused(long.clone()),
            "stop 120 is over the entry 100.00: a long's stop is lower"
        );
        exits(&mut long, 95, 90);
        assert_eq!(
            refused(long),
            "take 95 is under the entry 100.00: a long's take is higher"
        );
        let mut short = bracket_intent();
        let OrderKind::Order { side, .. } = &mut short.kind else {
            unreachable!()
        };
        *side = Side::Sell;
        assert_eq!(
            refused(short.clone()),
            "take 110.00 is over the stop 90.00: a short's take is lower"
        );
        exits(&mut short, 90, 110);
        assert!(short.validate().is_ok());
        let mut oco = oco_intent();
        exits(&mut oco, 90, 110);
        assert_eq!(
            refused(oco),
            "take 90 is under the stop 110: a long's take is higher"
        );
    }

    // -- shapes --

    fn with_kind(kind: OrderKind) -> OrderIntent {
        let mut intent = bracket_intent();
        intent.kind = kind;
        intent
    }

    fn equity(exec: Exec, tif: Tif) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "QQQ".to_string(),
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: Some(exec),
            exits: vec![],
            tif,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    /// An instrument whose item does not read back as itself is refused, a
    /// spread's leg too: its order's row, journaled, could never be read again.
    #[test]
    fn an_instrument_whose_item_does_not_read_back_is_refused() {
        let on = |instrument: Instrument| {
            let mut kind = equity(Exec::Limit(Decimal::ONE), Tif::Day);
            if let OrderKind::Order { instrument: at, .. } = &mut kind {
                *at = instrument;
            }
            kind.validate()
        };
        let refused = |instrument: Instrument, why: &str| {
            assert_eq!(
                on(instrument.clone()),
                Err(IntentError::Item(why.into())),
                "{instrument:?}"
            );
        };
        refused(
            Instrument::Equity {
                symbol: "BRK/B".into(),
            },
            "equity:BRK/B: letters, digits, '.' and '-' only",
        );
        refused(
            Instrument::Equity {
                symbol: String::new(),
            },
            "equity:: nothing after the kind",
        );
        refused(
            Instrument::Equity {
                symbol: "brk.b".into(),
            },
            r#"Equity { symbol: "brk.b" } reads back as equity:BRK.B"#,
        );
        refused(
            Instrument::Option {
                root: "XSP".into(),
                expiry: date(2026, 7, 6),
                strike: Decimal::new(-5, 0),
                right: OptionRight::Put,
            },
            "option:XSP260706P-0005000: not an OCC or dated-root option",
        );
        refused(
            Instrument::Future {
                root: "ES".into(),
                year: 2026,
                month: 13,
            },
            "future:ES?26: not a dated contract such as ESZ26",
        );
        assert_eq!(
            on(Instrument::Equity {
                symbol: "BRK.B".into()
            }),
            Ok(())
        );

        let mut condor = xsp_condor_intent();
        if let OrderKind::Spread { legs, .. } = &mut condor.kind {
            legs[1].instrument = Instrument::Option {
                root: "XSP".into(),
                expiry: date(2026, 7, 6),
                strike: Decimal::new(-5, 0),
                right: OptionRight::Put,
            };
        }
        assert_eq!(
            condor.kind.validate(),
            Err(IntentError::Item(
                "option:XSP260706P-0005000: not an OCC or dated-root option".into()
            ))
        );
    }

    fn single_leg() -> OrderKind {
        let leg = xsp_leg(480, OptionRight::Put, Side::Buy);
        OrderKind::Order {
            instrument: leg.instrument,
            side: leg.side,
            qty: Decimal::ONE,
            entry: Some(Exec::StopLimit {
                stop: Decimal::new(120, 2),
                limit: Decimal::new(110, 2),
            }),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: leg.effect,
            constraints: None,
            chase: None,
        }
    }

    #[test]
    fn serde_round_trips_every_shape() {
        let gtd = Tif::Gtd(GoodTill::Date(date(2026, 10, 30)));
        let kinds = [
            equity(
                Exec::TrailingStop(Trail::Amount(Decimal::new(150, 2))),
                Tif::Day,
            ),
            equity(
                Exec::TrailingStop(Trail::Percent(Decimal::new(25, 1))),
                Tif::Gtc,
            ),
            equity(Exec::Loo(Decimal::new(10000, 2)), Tif::Day),
            equity(Exec::Loc(Decimal::new(10000, 2)), Tif::Day),
            equity(Exec::Limit(Decimal::new(10000, 2)), gtd),
            OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "QQQ".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::ZERO,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: Some(Decimal::new(25000, 2)),
                effect: None,
                constraints: None,
                chase: None,
            },
            OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "QQQ".to_string(),
                },
                side: Side::Sell,
                qty: Decimal::ONE,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: Some(PositionIntentEffect::Open),
                constraints: None,
                chase: None,
            },
            OrderKind::Order {
                instrument: Instrument::Crypto {
                    pair: "BTC-USD".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::ZERO,
                entry: Some(Exec::Limit(Decimal::new(6500000, 2))),
                exits: vec![],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: Some(Decimal::new(100, 0)),
                effect: None,
                constraints: None,
                chase: None,
            },
            single_leg(),
        ];
        for kind in kinds {
            round_trip_assert_eq(&with_kind(kind));
        }
        let value = serde_json::to_value(with_kind(equity(Exec::Market, gtd))).unwrap();
        assert_eq!(value["kind"]["Order"]["tif"]["Gtd"], "2026-10-30");
        // Absent is not written: a row from before the field existed reads byte-identical.
        let equity = value["kind"]["Order"].as_object().unwrap();
        assert!(
            !equity.contains_key("notional")
                && !equity.contains_key("effect")
                && !equity.contains_key("constraints")
        );
    }

    #[test]
    fn deny_unknown_fields_rejects_extra_field_on_single_leg_option() {
        let mut value = serde_json::to_value(with_kind(single_leg())).unwrap();
        value["kind"]["Order"]["BOGUS_FIELD"] = serde_json::json!(1);
        let err = serde_json::from_value::<OrderIntent>(value).unwrap_err();
        assert!(
            err.to_string().contains("BOGUS_FIELD") || err.to_string().contains("unknown field"),
            "{err}"
        );
    }

    /// Every size past [`MAX_SIZE`] and price past [`MAX_PRICE`] is refused, so
    /// no product read off a valid order overflows: the drill's crypto limit
    /// of 1e26 at 1000 panicked the kernel's qty × limit.
    #[test]
    fn validate_refuses_a_size_or_price_past_the_ceiling() {
        let kind = |body: serde_json::Value| -> OrderKind {
            serde_json::from_value(body).expect("an order kind")
        };
        let crypto = |qty: &str, notional: Option<&str>, limit: &str| {
            kind(
                serde_json::json!({"Order": {"instrument": {"Crypto": {"pair": "BTC/USD"}},
                "side": "Buy", "qty": qty, "notional": notional, "entry": {"Limit": limit},
                "tif": "Gtc"}}),
            )
        };
        let bracket = |qty: &str, take: &str| {
            kind(
                serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "QQQ"}},
                "side": "Buy", "qty": qty, "entry": {"Limit": "10"}, "tif": "Day",
                "exits": [{"qty": qty, "take": take, "stop": {"price": "9"}}]}}),
            )
        };
        let spread = |net: &str| OrderKind::Spread {
            legs: vec![
                xsp_leg(480, OptionRight::Put, Side::Sell),
                xsp_leg(479, OptionRight::Put, Side::Buy),
            ],
            qty: Decimal::ONE,
            net: NetPrice::Credit(net.parse().unwrap()),
            tif: Tif::Day,
            constraints: None,
            session: EquitySession::Regular,
            chase: None,
            exits: vec![],
        };
        let size = MAX_SIZE.to_string();
        let price = MAX_PRICE.to_string();
        let past = |max: Decimal| (max + Decimal::ONE).to_string();
        for ok in [
            crypto(&size, None, &price),
            crypto("0", Some(&size), &price),
            bracket(&size, &price),
            spread(&price),
        ] {
            assert_eq!(ok.validate(), Ok(()), "{ok:?}");
        }
        let drill = Decimal::from_i128_with_scale(10_i128.pow(26), 0);
        for (refused, err) in [
            (
                crypto(&drill.to_string(), None, "1000"),
                IntentError::TooLarge("qty", MAX_SIZE, drill),
            ),
            (
                crypto("0", Some(&past(MAX_SIZE)), "1000"),
                IntentError::TooLarge("notional", MAX_SIZE, MAX_SIZE + Decimal::ONE),
            ),
            (
                crypto("2", None, &Decimal::MAX.to_string()),
                IntentError::TooLarge("a price", MAX_PRICE, Decimal::MAX),
            ),
            (
                bracket(&past(MAX_SIZE), "11"),
                IntentError::TooLarge("qty", MAX_SIZE, MAX_SIZE + Decimal::ONE),
            ),
            (
                kind(
                    serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "QQQ"}},
                    "side": "Buy", "qty": size, "entry": {"Limit": "10"}, "tif": "Day",
                    "exits": [{"qty": past(MAX_SIZE), "stop": {"price": "9"}},
                        {"qty": "-1", "stop": {"price": "9"}}]}}),
                ),
                IntentError::TooLarge("a tranche's qty", MAX_SIZE, MAX_SIZE + Decimal::ONE),
            ),
            (
                bracket("1", &past(MAX_PRICE)),
                IntentError::TooLarge("a price", MAX_PRICE, MAX_PRICE + Decimal::ONE),
            ),
            (
                spread(&past(MAX_PRICE)),
                IntentError::TooLarge("a price", MAX_PRICE, MAX_PRICE + Decimal::ONE),
            ),
        ] {
            assert_eq!(refused.validate(), Err(err), "{refused:?}");
        }
        let mut intent = with_kind(crypto("1", None, "1000"));
        intent.ref_price = MAX_PRICE + Decimal::ONE;
        assert_eq!(
            intent.validate(),
            Err(IntentError::TooLarge(
                "ref_price",
                MAX_PRICE,
                intent.ref_price
            ))
        );
    }

    #[test]
    fn validate_refuses_qty_beside_notional() {
        let dollars = |qty: Decimal, notional: Decimal| {
            with_kind(OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "QQQ".to_string(),
                },
                side: Side::Buy,
                qty,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: Some(notional),
                effect: None,
                constraints: None,
                chase: None,
            })
        };
        assert_eq!(
            dollars(Decimal::ONE, Decimal::TEN).validate().unwrap_err(),
            IntentError::QtyBesideNotional(Decimal::ONE)
        );
        assert_eq!(
            dollars(Decimal::ZERO, Decimal::ZERO)
                .validate()
                .unwrap_err(),
            IntentError::NonPositiveNotional(Decimal::ZERO)
        );
        assert!(dollars(Decimal::ZERO, Decimal::TEN).validate().is_ok());
        let crypto = with_kind(OrderKind::Order {
            instrument: Instrument::Crypto {
                pair: "BTC/USD".to_string(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: Some(Decimal::TEN),
            effect: None,
            constraints: None,
            chase: None,
        });
        assert_eq!(
            crypto.validate().unwrap_err(),
            IntentError::QtyBesideNotional(Decimal::ONE)
        );
    }

    fn constrained() -> Constraints {
        Constraints {
            all_or_none: true,
            activate: vec![Rule::Price(PriceRule {
                symbol: "SPY".to_string(),
                predicate: Predicate::Gte,
                price: Decimal::new(50000, 2),
                join: Join::Or,
                trigger: None,
                judge: None,
            })],
            activate_at: Some("2026-09-23T13:45:00Z".parse().unwrap()),
            ..Constraints::default()
        }
    }

    #[test]
    fn constraints_round_trip_on_equity_and_future() {
        let mut kind = equity(Exec::Limit(Decimal::new(10000, 2)), Tif::Day);
        if let OrderKind::Order { constraints, .. } = &mut kind {
            *constraints = Some(constrained());
        }
        round_trip_assert_eq(&with_kind(kind.clone()));
        assert!(kind.constraints().is_some());
        let future = OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(constrained()),
            chase: None,
        };
        round_trip_assert_eq(&with_kind(future));
        // `join` defaults to `And`; an empty set is valid and reads as none.
        let rule: PriceRule = serde_json::from_value(
            serde_json::json!({"symbol": "SPY", "predicate": "Lt", "price": "1"}),
        )
        .unwrap();
        assert_eq!(rule.join, Join::And);
        let mut empty = equity(Exec::Market, Tif::Day);
        if let OrderKind::Order { constraints, .. } = &mut empty {
            *constraints = Some(Constraints::default());
        }
        assert!(with_kind(empty.clone()).validate().is_ok());
        assert!(empty.constraints().is_none());
    }

    #[test]
    fn deny_unknown_fields_rejects_extra_field_on_constraints_and_rule() {
        let mut kind = equity(Exec::Market, Tif::Day);
        if let OrderKind::Order { constraints, .. } = &mut kind {
            *constraints = Some(constrained());
        }
        let value = serde_json::to_value(with_kind(kind)).unwrap();
        // A rule's unknown key matches none of the kinds its keys pick.
        for (pointer, words) in [
            ("/kind/Order/constraints", "unknown field"),
            ("/kind/Order/constraints/activate/0", "untagged enum Rule"),
        ] {
            let mut bad = value.clone();
            bad.pointer_mut(pointer).unwrap()["BOGUS_FIELD"] = serde_json::json!(1);
            let err = serde_json::from_value::<OrderIntent>(bad).unwrap_err();
            assert!(err.to_string().contains(words), "{pointer}: {err}");
        }
    }

    #[test]
    fn validate_refuses_a_rule_priced_at_zero() {
        let mut rules = constrained();
        if let Rule::Price(rule) = &mut rules.activate[0] {
            rule.price = Decimal::ZERO;
        }
        let mut kind = equity(Exec::Market, Tif::Day);
        if let OrderKind::Order { constraints, .. } = &mut kind {
            *constraints = Some(rules);
        }
        assert_eq!(
            with_kind(kind).validate().unwrap_err(),
            IntentError::NonPositiveRulePrice(Decimal::ZERO)
        );
    }

    #[test]
    fn judged_rule_with_a_trigger_is_refused() {
        let mut rules = constrained();
        if let Rule::Price(rule) = &mut rules.activate[0] {
            rule.trigger = Some(Trigger::Last);
            rule.judge = Some(crate::supervisor::Judge::Tick);
        }
        let mut kind = equity(Exec::Market, Tif::Day);
        if let OrderKind::Order { constraints, .. } = &mut kind {
            *constraints = Some(rules);
        }
        let err = with_kind(kind).validate().unwrap_err();
        assert_eq!(err, IntentError::TriggerAndJudge);
        assert_eq!(
            err.to_string(),
            "a price rule's trigger is the venue's and judge is Taji's: name one"
        );
    }

    #[test]
    fn judged_rule_reads_and_writes_its_judge() {
        use crate::supervisor::{Judge, QuoteSide};
        let wire = serde_json::json!({"symbol": "SPY", "predicate": "Gte", "price": "1", "judge": {"quote": "mid"}});
        let rule: PriceRule = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(rule.judge, Some(Judge::Quote(QuoteSide::Mid)));
        let mut written = serde_json::to_value(&rule).unwrap();
        written.as_object_mut().unwrap().remove("join");
        assert_eq!(written, wire);
        let tick: PriceRule = serde_json::from_value(
            serde_json::json!({"symbol": "SPY", "predicate": "Gte", "price": "1", "judge": "tick"}),
        )
        .unwrap();
        assert_eq!(tick.judge, Some(Judge::Tick));
    }

    // -- UUIDv7 --

    #[test]
    fn uuidv7_two_ids_are_distinct_and_version_7() {
        let a = taji_types::ids::mint("test");
        let b = taji_types::ids::mint("test");
        assert_ne!(a, b);
        assert_eq!(a.get_version_num(), 7);
        assert_eq!(b.get_version_num(), 7);
    }

    #[test]
    fn ref_price_asof_round_trips_and_is_required() {
        let intent = xsp_condor_intent();
        let value = serde_json::to_value(&intent).unwrap();
        assert_eq!(value["ref_price_asof"], "2026-07-06T14:29:55Z");
        // deny_unknown_fields is satisfied by the new field; dropping it must fail.
        let mut missing = value.clone();
        missing.as_object_mut().unwrap().remove("ref_price_asof");
        assert!(
            serde_json::from_value::<OrderIntent>(missing).is_err(),
            "ref_price_asof is required — no serde default"
        );
    }

    #[test]
    fn an_instruments_id_spells_it_back() {
        for instrument in [
            Instrument::Equity {
                symbol: "AAPL".into(),
            },
            Instrument::Option {
                root: "SPXW".into(),
                expiry: date(2026, 7, 6),
                strike: Decimal::new(50005, 1),
                right: OptionRight::Put,
            },
            Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            Instrument::FutureOption {
                contract: "NQZ26 C30750".into(),
            },
            Instrument::Crypto {
                pair: "BTC/USD".into(),
            },
            Instrument::Forex {
                pair: "EUR/USD".into(),
            },
            Instrument::Index {
                symbol: "$SPX.X".into(),
            },
        ] {
            assert_eq!(
                Instrument::of_symbol(&instrument.id()),
                Some(instrument.clone())
            );
        }
    }

    #[test]
    fn both_option_spellings_are_one_instrument() {
        let ts = Instrument::of_symbol("SPXW 260803C7605");
        assert_eq!(ts, Instrument::of_symbol("SPXW260803C07605000"));
        assert_eq!(ts.map(|i| i.id()).as_deref(), Some("SPXW260803C07605000"));
    }

    /// A corporate action's adjusted root (`GM1`) is still an OCC contract: the
    /// fixed 15-character tail spells it, and its id spells it back.
    #[test]
    fn an_adjusted_root_is_an_option() {
        let adjusted = Instrument::of_symbol("GM1261218C00050000");
        assert_eq!(
            adjusted,
            Some(Instrument::Option {
                root: "GM1".into(),
                expiry: date(2026, 12, 18),
                strike: Decimal::new(50, 0),
                right: OptionRight::Call,
            })
        );
        assert_eq!(
            adjusted.map(|i| i.id()).as_deref(),
            Some("GM1261218C00050000")
        );
    }

    /// Every variant's class, and its serde tag reads back to the same class;
    /// the schema's `oneOf` has no variant this table misses.
    #[test]
    fn an_instrument_round_trips() {
        for instrument in [
            Instrument::Equity {
                symbol: "AAPL".into(),
            },
            Instrument::Option {
                root: "SPXW".into(),
                expiry: date(2026, 7, 6),
                strike: Decimal::new(50005, 1),
                right: OptionRight::Put,
            },
            Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            Instrument::FutureOption {
                contract: "NQZ26 C30750".into(),
            },
            Instrument::Crypto {
                pair: "BTC/USD".into(),
            },
            Instrument::Forex {
                pair: "EUR/USD".into(),
            },
            Instrument::Index {
                symbol: "$SPX.X".into(),
            },
        ] {
            let json = serde_json::to_string(&instrument).unwrap();
            assert_eq!(
                serde_json::from_str::<Instrument>(&json).unwrap(),
                instrument,
                "{json}"
            );
        }
    }

    #[test]
    fn every_kind_has_its_class() {
        let one = Decimal::ONE;
        let exit = |take| Tranche {
            qty: one,
            take,
            stop: Stop {
                price: one,
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        let order = |symbol: &str, entry: Option<Exec>, exits: Vec<Tranche>| OrderKind::Order {
            instrument: Instrument::of_symbol(symbol).unwrap(),
            side: Side::Buy,
            qty: one,
            entry,
            exits,
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let mut table = vec![(xsp_condor_intent().kind, InstrumentClass::Option)];
        for (symbol, class) in [
            ("AAPL", InstrumentClass::Equity),
            ("XSP260706P00480000", InstrumentClass::Option),
            ("MNQZ6", InstrumentClass::Future),
            ("NQZ26 C30750", InstrumentClass::FutureOption),
            ("BTC/USD", InstrumentClass::Crypto),
        ] {
            for (entry, exits) in [
                (Some(Exec::Market), vec![]),
                (Some(Exec::Market), vec![exit(Some(one))]),
                (Some(Exec::Market), vec![exit(None)]),
                (None, vec![exit(Some(one))]),
            ] {
                table.push((order(symbol, entry, exits), class));
            }
        }
        for (kind, class) in &table {
            assert_eq!(kind.class(), *class, "{kind:?}");
            assert_eq!(kind.instrument().class(), *class, "{kind:?}");
        }
        let schema = serde_json::to_value(schemars::schema_for!(OrderKind)).unwrap();
        assert_eq!(schema["oneOf"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_future_is_one_key_for_every_year_spelling() {
        let short = Instrument::of_symbol("ESZ6").unwrap();
        assert_eq!(Instrument::of_symbol("ESZ26"), Some(short.clone()));
        assert_eq!(short.id(), "ESZ26");
        assert_eq!(short.underlying(), "ES");
        for continuous in ["@ES", "ES1!", "ES.c.0"] {
            assert_eq!(Instrument::of_symbol(continuous), None, "{continuous}");
        }
    }

    #[test]
    fn an_options_underlying_is_its_roots_index() {
        let weekly = Instrument::of_symbol("SPXW261120P05650000").unwrap();
        assert_eq!(weekly.underlying(), "SPX");
        assert_eq!(
            Instrument::of_symbol("SPXW  261120P05650000"),
            Some(weekly.clone())
        );
        assert_eq!(
            Instrument::of_symbol(&weekly.id()),
            Some(weekly),
            "of_symbol(id()) is the instrument"
        );
        assert_eq!(
            Instrument::of_symbol("SPY261120P00500000")
                .unwrap()
                .underlying(),
            "SPY"
        );
    }

    #[test]
    fn a_spread_across_an_indexs_roots_is_on_one_underlying() {
        let leg = |occ: &str, side| Leg {
            instrument: Instrument::of_symbol(occ).unwrap(),
            side,
            ratio: 1,
            effect: None,
        };
        let spread = |legs| OrderKind::Spread {
            legs,
            qty: Decimal::ONE,
            net: NetPrice::Credit(Decimal::ONE),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        assert_eq!(
            spread(vec![
                leg("SPX261120P05700000", Side::Sell),
                leg("SPXW261120P05650000", Side::Buy),
            ])
            .validate(),
            Ok(())
        );
        assert_eq!(
            spread(vec![
                leg("SPY261120P00500000", Side::Sell),
                leg("QQQ261120P00450000", Side::Buy),
            ])
            .validate(),
            Err(IntentError::Shape("option legs on one underlying"))
        );
    }

    #[test]
    fn occ_root_is_the_underlying() {
        // `SPX` is the AM-settled monthly, a series of its own beside `SPXW`.
        for (u, root) in [("KO", "KO"), ("F", "F"), ("SPX", "SPX"), ("SPXW", "SPXW")] {
            assert_eq!(occ_root(u), Some(root), "{u}");
        }
        for u in ["GM1", "AAPL7", "ko", "", "TOOLONGX"] {
            assert_eq!(occ_root(u), None, "{u:?}");
        }
    }

    #[test]
    fn occ_symbol_spells_the_contract() {
        let expiry = jiff::civil::date(2026, 12, 18);
        assert_eq!(
            occ_symbol("SPXW", expiry, Decimal::new(90005, 1), OptionRight::Put).as_deref(),
            Some("SPXW261218P09000500")
        );
        assert_eq!(
            occ_symbol("SPY", expiry, Decimal::new(1, 4), OptionRight::Put),
            None
        );
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;

    fn equity(exec: Exec, session: EquitySession) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(exec),
            exits: vec![],
            tif: Tif::Day,
            session,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    /// `Regular` writes no key; `H24` round-trips as `24h`.
    #[test]
    fn a_session_is_written_only_off_regular() {
        let limit = || Exec::Limit(Decimal::new(5, 0));
        let regular = serde_json::to_value(equity(limit(), EquitySession::Regular)).unwrap();
        assert!(regular["Order"].get("session").is_none());
        let h24 = equity(limit(), EquitySession::H24);
        let v = serde_json::to_value(&h24).unwrap();
        assert_eq!(v["Order"]["session"], "24h");
        assert_eq!(serde_json::from_value::<OrderKind>(v).unwrap(), h24);
    }

    /// Off the regular session every venue takes a limit alone.
    #[test]
    fn an_off_regular_session_takes_a_limit() {
        let stop = Exec::Stop(Decimal::new(5, 0));
        for session in [EquitySession::Extended, EquitySession::H24] {
            assert!(
                equity(Exec::Limit(Decimal::ONE), session)
                    .validate()
                    .is_ok()
            );
            assert_eq!(
                equity(stop.clone(), session).validate(),
                Err(IntentError::SessionNeedsLimit)
            );
            assert_eq!(
                equity(Exec::Market, session).validate(),
                Err(IntentError::SessionNeedsLimit)
            );
        }
        assert!(equity(stop, EquitySession::Regular).validate().is_ok());
    }
}

#[cfg(test)]
mod good_till_tests {
    use super::*;

    fn read(s: &str) -> Result<Tif, serde_json::Error> {
        serde_json::from_value(serde_json::json!({ "Gtd": s }))
    }

    #[test]
    fn a_date_reads_as_a_date_and_writes_itself() {
        let tif = read("2026-10-30").unwrap();
        assert_eq!(
            tif,
            Tif::Gtd(GoodTill::Date(jiff::civil::date(2026, 10, 30)))
        );
        assert_eq!(
            serde_json::to_value(tif).unwrap(),
            serde_json::json!({"Gtd": "2026-10-30"})
        );
    }

    #[test]
    fn a_datetime_with_an_offset_reads_as_an_instant() {
        let at: jiff::Timestamp = "2026-10-30T18:30:00Z".parse().unwrap();
        for s in ["2026-10-30T18:30:00Z", "2026-10-30T14:30:00-04:00"] {
            assert_eq!(read(s).unwrap(), Tif::Gtd(GoodTill::At(at)), "{s}");
        }
        let v = serde_json::to_value(Tif::Gtd(GoodTill::At(at))).unwrap();
        assert_eq!(v, serde_json::json!({"Gtd": "2026-10-30T18:30:00Z"}));
        assert_eq!(
            serde_json::from_value::<Tif>(v).unwrap(),
            Tif::Gtd(GoodTill::At(at))
        );
    }

    #[test]
    fn an_offsetless_datetime_is_refused() {
        for s in ["2026-10-30T18:30:00", "2026-10-30 18:30", "tomorrow", ""] {
            assert!(read(s).is_err(), "{s:?}");
        }
    }
}

#[cfg(test)]
mod validate_tests {
    use super::*;

    fn equity(exec: Exec, tif: Tif, session: EquitySession) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(exec),
            exits: vec![],
            tif,
            session,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    fn regular(exec: Exec) -> Result<(), IntentError> {
        equity(exec, Tif::Day, EquitySession::Regular).validate()
    }

    #[test]
    fn a_future_touched_or_trail_limit_price_is_above_zero() {
        let future = |exec| OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(exec),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let (five, zero) = (Decimal::new(5, 0), Decimal::ZERO);
        let trail = Trail::Amount(five);
        assert_eq!(future(Exec::Mit(five)).validate(), Ok(()));
        assert_eq!(
            future(Exec::Mit(zero)).validate(),
            Err(IntentError::NonPositivePrice("trigger", zero))
        );
        assert_eq!(
            future(Exec::TrailingStopLimit {
                trail,
                limit_offset: zero
            })
            .validate(),
            Err(IntentError::NonPositivePrice("limit_offset", zero))
        );
    }

    #[test]
    fn a_shape_price_is_above_zero() {
        let five = Decimal::new(5, 0);
        let trail = Trail::Percent(five);
        for exec in [
            Exec::TrailingStopLimit {
                trail,
                limit_offset: five,
            },
            Exec::Mit(five),
            Exec::Lit {
                trigger: five,
                limit: five,
            },
            Exec::Mtl,
            Exec::Auction(five),
        ] {
            assert_eq!(regular(exec.clone()), Ok(()), "{exec:?}");
        }
        let zero = Decimal::ZERO;
        for (exec, name) in [
            (
                Exec::TrailingStopLimit {
                    trail,
                    limit_offset: zero,
                },
                "limit_offset",
            ),
            (Exec::Mit(zero), "trigger"),
            (
                Exec::Lit {
                    trigger: zero,
                    limit: five,
                },
                "trigger",
            ),
            (
                Exec::Lit {
                    trigger: five,
                    limit: zero,
                },
                "limit",
            ),
            (Exec::Auction(zero), "auction price"),
        ] {
            assert_eq!(
                regular(exec),
                Err(IntentError::NonPositivePrice(name, zero))
            );
        }
    }

    #[test]
    fn minutes_is_a_crypto_orders_alone() {
        let limit = || Exec::Limit(Decimal::new(5, 0));
        assert_eq!(
            equity(limit(), Tif::Minutes, EquitySession::Regular).validate(),
            Err(IntentError::MinutesCryptoOnly)
        );
        let crypto = OrderKind::Order {
            instrument: Instrument::Crypto {
                pair: "BTC/USD".into(),
            },
            side: Side::Buy,
            qty: Decimal::new(1, 3),
            entry: Some(Exec::Limit(Decimal::new(5, 0))),
            exits: vec![],
            tif: Tif::Minutes,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        assert_eq!(crypto.validate(), Ok(()));
    }

    #[test]
    fn an_auction_is_a_regular_day_order() {
        let auction = || Exec::Auction(Decimal::new(5, 0));
        assert_eq!(
            equity(auction(), Tif::Gtc, EquitySession::Regular).validate(),
            Err(IntentError::AuctionTif)
        );
        assert_eq!(
            equity(auction(), Tif::Day, EquitySession::Extended).validate(),
            Err(IntentError::SessionNeedsLimit)
        );
    }

    /// `show_only` takes a limit, and the touched and trail limits are limits.
    #[test]
    fn lit_and_trailing_stop_limit_are_limited() {
        let five = Decimal::new(5, 0);
        let shown = |exec| {
            let mut kind = equity(exec, Tif::Day, EquitySession::Regular);
            if let OrderKind::Order { constraints, .. } = &mut kind {
                *constraints = Some(Constraints {
                    show_only: Some(Decimal::ONE),
                    ..Constraints::default()
                });
            }
            kind.validate()
        };
        assert_eq!(
            shown(Exec::Lit {
                trigger: five,
                limit: five
            }),
            Ok(())
        );
        assert_eq!(
            shown(Exec::TrailingStopLimit {
                trail: Trail::Amount(five),
                limit_offset: five
            }),
            Ok(())
        );
        assert_eq!(
            shown(Exec::Mit(five)),
            Err(IntentError::NeedsLimit("show_only"))
        );
    }

    #[test]
    fn every_word_has_one_wire_spelling() {
        let orders: std::collections::HashSet<_> =
            OrderWord::ALL.iter().map(|w| w.wire()).collect();
        assert_eq!(orders.len(), OrderWord::ALL.len());
        assert_eq!(OrderWord::Vol.wire(), "vol");
        let tifs: std::collections::HashSet<_> = TifWord::ALL.iter().map(|w| w.wire()).collect();
        assert_eq!(tifs.len(), TifWord::ALL.len());
        assert_eq!(Tif::EndOfWeek.word(), "end_of_week");
        assert_eq!(Tif::Dtc.word(), "dtc");
        assert_eq!(Tif::Minutes.word(), "minutes");
        assert_eq!(Tif::Gtx.word(), "gtx");
    }

    fn flagged(exec: Exec, tif: Tif, qty: Decimal, c: Constraints) -> OrderKind {
        let mut kind = equity(exec, tif, EquitySession::Regular);
        if let OrderKind::Order {
            constraints,
            qty: held,
            ..
        } = &mut kind
        {
            *constraints = Some(c);
            *held = qty;
        }
        kind
    }

    fn window(start: &str, end: &str) -> Option<Window> {
        Some(Window {
            start: start.parse().unwrap(),
            end: end.parse().unwrap(),
        })
    }

    /// The gateway venue keeps `duration_secs` on a GTD alone (10272, paper, 2026-09-30).
    #[test]
    fn validate_refuses_duration_secs_off_gtd() {
        let limit = || Exec::Limit(Decimal::new(100, 0));
        let secs = || Constraints {
            duration_secs: Some(60),
            ..Constraints::default()
        };
        for tif in [Tif::Day, Tif::Gtc] {
            let err = flagged(limit(), tif, Decimal::ONE, secs())
                .validate()
                .unwrap_err();
            assert!(err.to_string().contains("duration_secs"), "{err}");
        }
        let gtd = Tif::Gtd(GoodTill::Date(jiff::civil::date(2026, 12, 1)));
        assert_eq!(
            flagged(limit(), gtd, Decimal::ONE, secs()).validate(),
            Ok(())
        );
    }

    /// Every condition and flag in range, on the exec and tif it takes, validates.
    #[test]
    fn validate_takes_each_condition_and_flag_in_range() {
        let limit = Exec::Limit(Decimal::new(100, 0));
        let all = Constraints {
            activate: vec![Rule::Margin(MarginRule {
                predicate: Predicate::Lte,
                cushion: 100,
                join: Join::And,
            })],
            trigger: Some(Trigger::Last),
            rules_cancel: true,
            rules_outside_rth: true,
            discretionary_price: Some(Decimal::new(5, 2)),
            discretionary_to_limit: true,
            min_qty: Some(2),
            sweep_to_fill: true,
            not_held: true,
            active: window("2026-10-01T14:00:00Z", "2026-10-01T15:00:00Z"),
            scale: serde_json::from_value(
                serde_json::json!({"level_size": 1, "increment": "0.05"}),
            )
            .unwrap(),
            inactive: true,
            randomize_size: true,
            randomize_price: true,
            price_mgmt: true,
            marketable_to_bbo: true,
            post_to_ats: Some(1),
            ..Constraints::default()
        };
        assert_eq!(
            flagged(limit, Tif::Gtc, Decimal::TWO, all).validate(),
            Ok(())
        );
        let imbalance = Constraints {
            imbalance_only: true,
            ..Constraints::default()
        };
        for exec in [
            Exec::Moc,
            Exec::Loc(Decimal::ONE),
            Exec::Moo,
            Exec::Loo(Decimal::ONE),
        ] {
            assert_eq!(
                flagged(exec, Tif::Day, Decimal::ONE, imbalance.clone()).validate(),
                Ok(())
            );
        }
    }

    #[test]
    fn validate_refuses_each_condition_and_flag_out_of_range() {
        let limit = || Exec::Limit(Decimal::new(100, 0));
        let one = |c: Constraints| flagged(limit(), Tif::Gtc, Decimal::ONE, c).validate();
        let min = |n| Constraints {
            min_qty: Some(n),
            ..Constraints::default()
        };
        assert_eq!(one(min(0)), Err(IntentError::MinQty(0, Decimal::ONE)));
        assert_eq!(one(min(2)), Err(IntentError::MinQty(2, Decimal::ONE)));
        let half = Decimal::new(15, 1);
        assert_eq!(
            flagged(limit(), Tif::Gtc, half, min(1)).validate(),
            Err(IntentError::MinQty(1, half))
        );
        let margin = Constraints {
            activate: vec![Rule::Margin(MarginRule {
                predicate: Predicate::Lte,
                cushion: 101,
                join: Join::And,
            })],
            ..Constraints::default()
        };
        assert_eq!(one(margin), Err(IntentError::MarginCushion(101)));
        for (word, c) in [
            (
                "post_to_ats",
                Constraints {
                    post_to_ats: Some(0),
                    ..Constraints::default()
                },
            ),
            (
                "duration_secs",
                Constraints {
                    duration_secs: Some(0),
                    ..Constraints::default()
                },
            ),
        ] {
            assert_eq!(one(c), Err(IntentError::Zero(word)));
        }
        let active = |w| Constraints {
            active: w,
            ..Constraints::default()
        };
        let hour = || window("2026-10-01T14:00:00Z", "2026-10-01T15:00:00Z");
        assert_eq!(
            flagged(limit(), Tif::Day, Decimal::ONE, active(hour())).validate(),
            Err(IntentError::ActiveTif)
        );
        assert_eq!(
            one(active(window(
                "2026-10-01T15:00:00Z",
                "2026-10-01T14:00:00Z"
            ))),
            Err(IntentError::ActiveWindow)
        );
        // The gateway venue: 201 "Active time order should be a scale or A/D order" (paper,
        // 2026-09-30).
        assert_eq!(one(active(hour())), Err(IntentError::ActiveNeeds));
        let scaled = Constraints {
            scale: Some(
                serde_json::from_value(serde_json::json!({"level_size": 1, "increment": "0.01"}))
                    .unwrap(),
            ),
            ..active(hour())
        };
        assert_eq!(one(scaled), Ok(()));
        let ad = Constraints {
            algo: Some(serde_json::from_value(serde_json::json!({"strategy": "ad"})).unwrap()),
            ..active(hour())
        };
        assert_eq!(one(ad), Ok(()));
        let to_limit = Constraints {
            discretionary_to_limit: true,
            ..Constraints::default()
        };
        assert_eq!(one(to_limit), Ok(()), "IB's D-Peg needs no discretion");
        for (word, c) in [
            (
                "rules_cancel",
                Constraints {
                    rules_cancel: true,
                    ..Constraints::default()
                },
            ),
            (
                "rules_outside_rth",
                Constraints {
                    rules_outside_rth: true,
                    ..Constraints::default()
                },
            ),
        ] {
            assert_eq!(one(c), Err(IntentError::RulesWithoutRule(word)));
        }
        let cancel_at = Constraints {
            rules_cancel: true,
            activate_at: Some("2026-10-01T15:00:00Z".parse().unwrap()),
            ..Constraints::default()
        };
        assert_eq!(one(cancel_at), Ok(()), "a cancel-at");
        let imbalance = Constraints {
            imbalance_only: true,
            ..Constraints::default()
        };
        assert_eq!(one(imbalance), Err(IntentError::ImbalanceOnly));
    }

    fn call() -> Instrument {
        Instrument::Option {
            root: "AAPL".into(),
            expiry: jiff::civil::date(2026, 12, 18),
            strike: Decimal::from(330),
            right: OptionRight::Call,
        }
    }

    fn single(exec: Exec, tif: Tif, constraints: Option<Constraints>) -> OrderKind {
        OrderKind::Order {
            instrument: call(),
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(exec),
            exits: vec![],
            tif,
            session: EquitySession::Regular,
            notional: None,
            effect: Some(PositionIntentEffect::Open),
            constraints,
            chase: None,
        }
    }

    fn vol() -> Exec {
        Exec::Vol {
            volatility: Decimal::new(25, 2),
            per: VolPer::Annual,
            continuous: false,
            reference: VolReference::NbboAverage,
            stock_range: None,
            hedge: None,
        }
    }

    fn with_vol(edit: impl FnOnce(&mut Exec)) -> Exec {
        let mut exec = vol();
        edit(&mut exec);
        exec
    }

    /// An order carries one hedge, and a hedged order carries `hedge_ref`,
    /// the underlying's price the gate bounds the hedge at; nothing else does.
    /// A row written before `hedge_ref` still reads.
    #[test]
    fn a_hedged_order_is_one_hedge_priced_by_hedge_ref() {
        let hedged = with_vol(|e| {
            if let Exec::Vol { hedge, .. } = e {
                *hedge = Some(VolHedge {
                    exec: Box::new(Exec::Market),
                });
            }
        });
        let delta = Constraints {
            delta_hedge: true,
            ..Constraints::default()
        };
        assert_eq!(
            single(hedged.clone(), Tif::Day, Some(delta.clone())).validate(),
            Err(IntentError::TwoHedges)
        );
        let intent = |kind: OrderKind, hedge: Option<i64>| OrderIntent {
            intent_id: Uuid::nil(),
            account: "A".into(),
            source: OrderSource::Human,
            ref_price: Decimal::ONE,
            ref_price_asof: jiff::Timestamp::UNIX_EPOCH,
            kind,
            hedge_ref: hedge.map(|price| HedgeRef {
                price: Decimal::from(price),
                asof: jiff::Timestamp::UNIX_EPOCH,
            }),
        };
        let plain = single(vol(), Tif::Day, None);
        for kind in [
            single(hedged, Tif::Day, None),
            single(Exec::Limit(Decimal::ONE), Tif::Day, Some(delta)),
        ] {
            assert!(kind.hedged());
            assert_eq!(intent(kind.clone(), Some(250)).validate(), Ok(()));
            assert_eq!(
                intent(kind.clone(), None).validate(),
                Err(IntentError::HedgeUnpriced)
            );
            assert_eq!(
                intent(kind, Some(0)).validate(),
                Err(IntentError::NonPositivePrice("hedge_ref", Decimal::ZERO))
            );
        }
        assert_eq!(
            intent(plain.clone(), Some(250)).validate(),
            Err(IntentError::HedgeRefUnhedged)
        );
        let row = serde_json::to_value(intent(plain, None)).unwrap();
        assert!(row.get("hedge_ref").is_none(), "{row}");
        let read: OrderIntent = serde_json::from_value(row).unwrap();
        assert_eq!(read.hedge_ref, None);
    }

    /// `vol` is a single-leg option's: priced above zero on a Day or Gtc, its
    /// range above zero and ordered, its hedge limit above zero.
    #[test]
    fn vol_validates_on_a_single_leg_option_alone() {
        assert_eq!(single(vol(), Tif::Day, None).validate(), Ok(()));
        assert_eq!(single(vol(), Tif::Gtc, None).validate(), Ok(()));
        assert_eq!(
            single(vol(), Tif::Ioc, None).validate(),
            Err(IntentError::NeedsTif("vol"))
        );
        let zero = with_vol(|e| {
            if let Exec::Vol { volatility, .. } = e {
                *volatility = Decimal::ZERO;
            }
        });
        assert_eq!(
            single(zero, Tif::Day, None).validate(),
            Err(IntentError::NonPositivePrice("volatility", Decimal::ZERO))
        );
        let range = |lower: i64, upper: i64| {
            with_vol(|e| {
                if let Exec::Vol { stock_range, .. } = e {
                    *stock_range = Some(StockRange {
                        lower: Decimal::from(lower),
                        upper: Decimal::from(upper),
                    });
                }
            })
        };
        assert_eq!(single(range(300, 360), Tif::Day, None).validate(), Ok(()));
        for (lower, upper) in [(0, 360), (360, 360), (360, 300)] {
            assert_eq!(
                single(range(lower, upper), Tif::Day, None).validate(),
                Err(IntentError::StockRange),
                "{lower}..{upper}"
            );
        }
        let hedged = |exec: Exec| {
            with_vol(|e| {
                if let Exec::Vol { hedge, .. } = e {
                    *hedge = Some(VolHedge {
                        exec: Box::new(exec),
                    });
                }
            })
        };
        assert_eq!(
            single(hedged(Exec::Market), Tif::Day, None).validate(),
            Ok(())
        );
        assert_eq!(
            single(hedged(Exec::Limit(Decimal::ZERO)), Tif::Day, None).validate(),
            Err(IntentError::NonPositivePrice("hedge limit", Decimal::ZERO))
        );
        assert_eq!(
            single(hedged(Exec::Stop(Decimal::ONE)), Tif::Day, None).validate(),
            Err(IntentError::HedgeWord(OrderWord::Stop))
        );
        let crypto = OrderKind::Order {
            instrument: Instrument::Crypto {
                pair: "BTC/USD".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(vol()),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        assert_eq!(
            crypto.validate(),
            Err(IntentError::WordClass {
                word: OrderWord::Vol,
                class: InstrumentClass::Crypto
            })
        );
        let mut bracket = single(vol(), Tif::Day, None);
        if let OrderKind::Order { exits, .. } = &mut bracket {
            exits.push(Tranche {
                qty: Decimal::ONE,
                take: Some(Decimal::from(10)),
                stop: Stop {
                    price: Decimal::ONE,
                    limit: None,
                    adjust: None,
                },
                oca: OcaMode::default(),
            });
        }
        assert_eq!(
            bracket.validate(),
            Err(IntentError::Shape(
                "an exit rides a market, limit, stop or stop limit entry"
            ))
        );
        assert_eq!(single(vol(), Tif::Day, None).word().wire(), "vol");
    }

    /// A vol exec's defaults read off its two required keys and write back;
    /// the knobs round-trip.
    #[test]
    fn vol_reads_its_defaults_and_round_trips() {
        let bare: Exec = serde_json::from_value(
            serde_json::json!({"Vol": {"volatility": "0.25", "per": "annual"}}),
        )
        .unwrap();
        assert_eq!(bare, vol());
        let full = serde_json::json!({"Vol": {
            "volatility": "0.3", "per": "daily", "continuous": true, "reference": "nbbo",
            "stock_range": {"lower": "300", "upper": "360"},
            "hedge": {"exec": {"Limit": "301.5"}}
        }});
        let read: Exec = serde_json::from_value(full.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), full);
        let market: VolHedge =
            serde_json::from_value(serde_json::json!({"exec": "Market"})).unwrap();
        assert_eq!(*market.exec, Exec::Market);
    }

    /// A constraints value setting `word` alone (beside what it needs).
    fn setting(word: ConstraintWord) -> Constraints {
        let value = match word {
            ConstraintWord::Activate => {
                serde_json::json!({"activate": [{"symbol": "SPY", "predicate": "Gte", "price": "1"}]})
            }
            ConstraintWord::ActivateVolume => serde_json::json!({"activate": [
                {"symbol": "SPY", "predicate": "Gte", "volume": 1}
            ]}),
            ConstraintWord::ActivateChange => serde_json::json!({"activate": [
                {"symbol": "SPY", "predicate": "Gte", "percent": "1"}
            ]}),
            ConstraintWord::ActivateMargin => {
                serde_json::json!({"activate": [{"predicate": "Lte", "cushion": 1}]})
            }
            ConstraintWord::ActivateFill => {
                serde_json::json!({"activate": [{"symbol": "SPY", "class": "Equity"}]})
            }
            ConstraintWord::ActivateAt => {
                serde_json::json!({"activate_at": "2026-12-01T14:00:00Z"})
            }
            ConstraintWord::RulesCancel | ConstraintWord::RulesOutsideRth => {
                serde_json::json!({word.wire(): true, "activate_at": "2026-12-01T14:00:00Z"})
            }
            ConstraintWord::Trigger => serde_json::json!({"trigger": "last"}),
            ConstraintWord::Route => serde_json::json!({"route": "CBOE"}),
            ConstraintWord::Peg => serde_json::json!({"peg": "best"}),
            ConstraintWord::PegOffset => {
                serde_json::json!({"peg": "best", "peg_offset": {"Amount": "0.05"}})
            }
            ConstraintWord::PegOffsetHalf => {
                serde_json::json!({"peg": "best", "peg_offset_half": "0.01"})
            }
            ConstraintWord::PegMinQty | ConstraintWord::PegCompeteSize => {
                serde_json::json!({"peg": "best", word.wire(): 1})
            }
            ConstraintWord::ShowOnly | ConstraintWord::DiscretionaryPrice => {
                serde_json::json!({word.wire(): "1"})
            }
            ConstraintWord::MinQty | ConstraintWord::PostToAts | ConstraintWord::DurationSecs => {
                serde_json::json!({word.wire(): 1})
            }
            // Active rides a scale or the ad algo.
            ConstraintWord::Active => serde_json::json!({"active": {
                "start": "2026-12-01T14:00:00Z", "end": "2026-12-01T15:00:00Z"
            }, "scale": {"level_size": 1, "increment": "0.05"}}),
            ConstraintWord::Scale => {
                serde_json::json!({"scale": {"level_size": 1, "increment": "0.05"}})
            }
            ConstraintWord::Algo => serde_json::json!({"algo": {"strategy": "min_impact"}}),
            ConstraintWord::AddLiquidity => {
                serde_json::json!({"add_liquidity": true, "book_only": true})
            }
            ConstraintWord::TaxLot => serde_json::json!({"tax_lot": "fifo"}),
            ConstraintWord::ActivationPrice => serde_json::json!({"activation_price": "1"}),
            ConstraintWord::StopLink => serde_json::json!({"stop_link": "mark"}),
            ConstraintWord::LimitLink => {
                serde_json::json!({"limit_link": {"basis": "trigger", "unit": "value"}})
            }
            _ => serde_json::json!({word.wire(): true}),
        };
        serde_json::from_value(value).unwrap()
    }

    /// What a single-leg option does with each word: sent where the ibapi
    /// builder that sends it names OPT on its `Products:` line, else refused
    /// naming the builder's list.
    fn on_opt(word: ConstraintWord) -> Option<&'static str> {
        match word {
            ConstraintWord::AllOrNone
            | ConstraintWord::Activate
            | ConstraintWord::ActivateVolume
            | ConstraintWord::ActivateChange
            | ConstraintWord::ActivateMargin
            | ConstraintWord::ActivateFill
            | ConstraintWord::ActivateAt
            | ConstraintWord::Trigger
            | ConstraintWord::RulesCancel
            | ConstraintWord::RulesOutsideRth
            | ConstraintWord::Route
            | ConstraintWord::Peg
            | ConstraintWord::PegOffset
            | ConstraintWord::MinQty
            | ConstraintWord::SweepToFill
            | ConstraintWord::NotHeld
            | ConstraintWord::Active
            | ConstraintWord::Inactive
            | ConstraintWord::RandomizeSize
            | ConstraintWord::RandomizePrice
            | ConstraintWord::Scale
            | ConstraintWord::Algo
            | ConstraintWord::Block
            | ConstraintWord::DeltaHedge
            | ConstraintWord::Adjust
            | ConstraintWord::Oca
            | ConstraintWord::CrossExpiry
            | ConstraintWord::DoNotReduce
            | ConstraintWord::TaxLot
            | ConstraintWord::ActivationPrice
            | ConstraintWord::StopLink
            | ConstraintWord::LimitLink
            | ConstraintWord::AllShares => None,
            ConstraintWord::PegOffsetHalf
            | ConstraintWord::PegMinQty
            | ConstraintWord::PegCompeteSize
            | ConstraintWord::ShowOnly
            | ConstraintWord::NonDisplay
            | ConstraintWord::AddLiquidity
            | ConstraintWord::BookOnly
            | ConstraintWord::DiscretionaryPrice
            | ConstraintWord::DiscretionaryToLimit
            | ConstraintWord::PriceMgmt
            | ConstraintWord::MarketableToBbo
            | ConstraintWord::ImbalanceOnly
            | ConstraintWord::PostToAts
            | ConstraintWord::DurationSecs => Some("STK"),
        }
    }

    /// Each word on a single-leg option limit: admitted or refused by name
    /// with the gateway venue's product list.
    #[test]
    fn a_single_leg_option_takes_each_word_ib_sends_on_opt() {
        let limit = Exec::Limit(Decimal::ONE);
        for word in ConstraintWord::ALL {
            if matches!(
                word,
                ConstraintWord::Adjust | ConstraintWord::Oca | ConstraintWord::CrossExpiry
            ) {
                continue;
            }
            let kind = single(limit.clone(), Tif::Gtc, Some(setting(word)));
            let want = on_opt(word).map_or(Ok(()), |products| {
                Err(IntentError::OptionConstraints(word.wire(), products))
            });
            assert_eq!(kind.validate(), want, "{word:?}");
        }
    }

    /// A peg on an option is `best` alone (REL); each other peg is refused
    /// naming its builder's products.
    #[test]
    fn an_option_peg_is_best_alone() {
        for (peg, word, products) in [
            (serde_json::json!("mid"), "peg mid", "STK"),
            (serde_json::json!("market"), "peg market", "STK"),
            (
                serde_json::json!("best_passive"),
                "peg best_passive",
                "STK, WAR",
            ),
            (
                serde_json::json!({"bench": {"symbol": "SPY", "start": "1", "reference": "500",
                    "change": "0.01", "reference_change": "1"}}),
                "peg bench",
                "STK",
            ),
        ] {
            let c = serde_json::from_value(serde_json::json!({ "peg": peg })).unwrap();
            let kind = single(Exec::Limit(Decimal::ONE), Tif::Day, Some(c));
            assert_eq!(
                kind.validate(),
                Err(IntentError::OptionConstraints(word, products)),
                "{word}"
            );
        }
    }

    /// A combo (the gateway venue's BAG) takes `route`, `all_or_none`, `block` and `algo`
    /// alone; the rest are refused, a stock word naming STK, an option word
    /// the single contract.
    #[test]
    fn a_combo_takes_route_all_or_none_block_and_algo_alone() {
        for word in ConstraintWord::ALL {
            if matches!(
                word,
                ConstraintWord::Adjust | ConstraintWord::Oca | ConstraintWord::CrossExpiry
            ) {
                continue;
            }
            let kind = OrderKind::Spread {
                legs: vec![Leg {
                    instrument: call(),
                    side: Side::Buy,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                }],
                qty: Decimal::ONE,
                net: NetPrice::Debit(Decimal::ONE),
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                constraints: Some(setting(word)),
                chase: None,
                exits: vec![],
            };
            // The first word set (a word's companions included) answers.
            let refused = |word: ConstraintWord| match on_opt(word) {
                _ if matches!(
                    word,
                    ConstraintWord::Route
                        | ConstraintWord::AllOrNone
                        | ConstraintWord::Block
                        | ConstraintWord::Algo
                        | ConstraintWord::DoNotReduce
                        | ConstraintWord::TaxLot
                        | ConstraintWord::ActivationPrice
                ) =>
                {
                    None
                }
                Some(products) => Some(IntentError::OptionConstraints(word.wire(), products)),
                None => Some(IntentError::OptionConstraints(word.wire(), "OPT")),
            };
            let want = setting(word).words().into_iter().find_map(refused);
            assert_eq!(kind.validate(), want.map_or(Ok(()), Err), "{word:?}");
        }
    }

    /// Option legs at two expiries imply `cross_expiry`; at one, nothing.
    #[test]
    fn two_expiries_imply_cross_expiry() {
        let calendar = |far: jiff::civil::Date| {
            let leg = |instrument, side| Leg {
                instrument,
                side,
                ratio: 1,
                effect: Some(PositionIntentEffect::Open),
            };
            let Instrument::Option {
                root,
                strike,
                right,
                ..
            } = call()
            else {
                unreachable!()
            };
            OrderKind::Spread {
                legs: vec![
                    leg(call(), Side::Sell),
                    leg(
                        Instrument::Option {
                            root,
                            expiry: far,
                            strike,
                            right,
                        },
                        Side::Buy,
                    ),
                ],
                qty: Decimal::ONE,
                net: NetPrice::Debit(Decimal::ONE),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            }
        };
        assert_eq!(
            calendar(jiff::civil::date(2027, 1, 15)).words(),
            [ConstraintWord::CrossExpiry]
        );
        assert!(calendar(jiff::civil::date(2026, 12, 18)).words().is_empty());
    }

    /// `block` and `delta_hedge` are option words: an equity or a future
    /// refuses each.
    #[test]
    fn block_and_delta_hedge_take_an_option() {
        for word in [ConstraintWord::Block, ConstraintWord::DeltaHedge] {
            let mut stock = equity(Exec::Limit(Decimal::ONE), Tif::Day, EquitySession::Regular);
            if let OrderKind::Order { constraints, .. } = &mut stock {
                *constraints = Some(setting(word));
            }
            assert_eq!(
                stock.validate(),
                Err(IntentError::OptionOnly(word.wire())),
                "{word:?}"
            );
            let future = OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 12,
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(Decimal::ONE)),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: Some(setting(word)),
                chase: None,
            };
            assert_eq!(
                future.validate(),
                Err(IntentError::OptionOnly(word.wire())),
                "{word:?}"
            );
        }
    }

    /// The shared rules hold on an option too: a scale ladder takes a limit,
    /// a min_qty a whole qty up to it.
    #[test]
    fn an_options_words_keep_their_shared_rules() {
        let scaled = single(Exec::Market, Tif::Day, Some(setting(ConstraintWord::Scale)));
        assert_eq!(scaled.validate(), Err(IntentError::ScaleLimit));
        let c = Constraints {
            min_qty: Some(2),
            ..Constraints::default()
        };
        let kind = single(Exec::Limit(Decimal::ONE), Tif::Day, Some(c));
        assert_eq!(kind.validate(), Err(IntentError::MinQty(2, Decimal::ONE)));
    }

    fn on(instrument: Instrument, entry: Option<Exec>, exits: Vec<Tranche>) -> OrderKind {
        OrderKind::Order {
            instrument,
            side: Side::Buy,
            qty: Decimal::ONE,
            entry,
            exits,
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    fn put() -> Instrument {
        Instrument::of_symbol("SPY261016P00500000").unwrap()
    }

    /// `unpriced` is validate's screen: a fixed price of nothing on an outright equity,
    /// option or future option is refused; a future's may be below zero.
    #[test]
    fn a_fixed_price_of_nothing_is_refused() {
        let (five, zero, minus) = (Decimal::new(5, 0), Decimal::ZERO, -Decimal::ONE);
        let f = Instrument::Equity { symbol: "F".into() };
        let fop = Instrument::FutureOption {
            contract: "ESZ26 C6000".into(),
        };
        let mnq = Instrument::Future {
            root: "MNQ".into(),
            year: 2026,
            month: 12,
        };
        for (instrument, exec, want) in [
            (f.clone(), Exec::Limit(zero), ("unpriced limit", zero)),
            (f.clone(), Exec::Stop(minus), ("unpriced stop", minus)),
            (
                f,
                Exec::StopLimit {
                    stop: five,
                    limit: zero,
                },
                ("unpriced limit", zero),
            ),
            (put(), Exec::Limit(zero), ("unpriced limit", zero)),
            (fop, Exec::Limit(zero), ("unpriced limit", zero)),
        ] {
            assert_eq!(
                on(instrument, Some(exec.clone()), vec![]).validate(),
                Err(IntentError::NonPositivePrice(want.0, want.1)),
                "{exec:?}"
            );
        }
        assert_eq!(on(mnq, Some(Exec::Limit(minus)), vec![]).validate(), Ok(()));
    }

    /// Off the regular session an option, like an equity, is a limit.
    #[test]
    fn an_off_regular_option_takes_a_limit() {
        let session = |exec| {
            let mut kind = on(put(), Some(exec), vec![]);
            if let OrderKind::Order { session, .. } = &mut kind {
                *session = EquitySession::Extended;
            }
            kind
        };
        assert_eq!(
            session(Exec::Market).validate(),
            Err(IntentError::SessionNeedsLimit)
        );
        assert_eq!(session(Exec::Limit(Decimal::ONE)).validate(), Ok(()));
    }

    /// An exit-only OCO rides a class that takes its legs: not an index or a currency pair.
    #[test]
    fn an_oco_on_an_index_or_forex_is_refused() {
        // `on` buys, so with no entry these exits close a short: take under stop.
        let oco = || {
            vec![Tranche {
                qty: Decimal::ONE,
                take: Some(Decimal::new(4, 0)),
                stop: Stop {
                    price: Decimal::new(6, 0),
                    limit: None,
                    adjust: None,
                },
                oca: OcaMode::default(),
            }]
        };
        for instrument in [
            Instrument::Index {
                symbol: "$SPX".into(),
            },
            Instrument::Forex {
                pair: "EUR/USD".into(),
            },
        ] {
            let class = instrument.class();
            assert_eq!(
                on(instrument, None, oco()).validate(),
                Err(IntentError::WordClass {
                    word: OrderWord::Oco,
                    class
                })
            );
        }
        let btc = Instrument::Crypto {
            pair: "BTC/USD".into(),
        };
        assert_eq!(on(btc, None, oco()).validate(), Ok(()));
    }

    /// An option spread, like a future one, names each leg once.
    #[test]
    fn an_option_spread_names_a_leg_once() {
        let leg = |side| Leg {
            instrument: put(),
            side,
            ratio: 1,
            effect: None,
        };
        let spread = OrderKind::Spread {
            legs: vec![leg(Side::Buy), leg(Side::Sell)],
            qty: Decimal::ONE,
            net: NetPrice::Debit(Decimal::ONE),
            tif: Tif::Day,
            constraints: None,
            session: EquitySession::Regular,
            chase: None,
            exits: vec![],
        };
        assert_eq!(
            spread.validate(),
            Err(IntentError::SpreadLegTwice("SPY261016P00500000".into()))
        );
    }

    /// An option or future whose id would name another contract (a strike past the mill
    /// or eight digits, a year past 2099, a month off 1 to 12) is refused, not aliased.
    #[test]
    fn an_instrument_whose_id_aliases_is_refused() {
        let option = |strike: &str, year| Instrument::Option {
            root: "SPY".into(),
            expiry: jiff::civil::date(year, 10, 16),
            strike: strike.parse().unwrap(),
            right: OptionRight::Put,
        };
        let future = |year, month| Instrument::Future {
            root: "ES".into(),
            year,
            month,
        };
        for instrument in [
            option("500.0001", 2026),
            option("-500", 2026),
            option("100000", 2026),
            option("500", 2126),
            future(2126, 12),
            future(2026, 13),
            future(2026, 0),
        ] {
            let kind = on(instrument.clone(), Some(Exec::Limit(Decimal::ONE)), vec![]);
            assert!(
                matches!(kind.validate(), Err(IntentError::Item(_))),
                "{instrument:?}"
            );
        }
    }
}

#[cfg(test)]
mod words_tests {
    use super::*;

    /// Every word spells as serde does and names the field it stands for,
    /// but a rule kind's, which is one kind of `activate` entry, `adjust`
    /// and `oca`, a group's, and `cross_expiry`, a spread's.
    #[test]
    fn each_word_is_its_serde_word_and_its_field() {
        let fields = schemars::schema_for!(Constraints).as_value()["properties"].clone();
        let kinds = [
            ConstraintWord::ActivateVolume,
            ConstraintWord::ActivateChange,
            ConstraintWord::ActivateMargin,
            ConstraintWord::ActivateFill,
            ConstraintWord::Adjust,
            ConstraintWord::Oca,
            ConstraintWord::CrossExpiry,
        ];
        for word in ConstraintWord::ALL {
            assert_eq!(serde_json::json!(word), word.wire(), "{word:?}");
            assert_eq!(
                fields.get(word.wire()).is_some(),
                !kinds.contains(&word),
                "{word:?}"
            );
        }
        assert_eq!(
            fields.as_object().map(serde_json::Map::len),
            Some(ConstraintWord::ALL.len() - kinds.len())
        );
    }

    #[test]
    fn words_are_the_fields_set() {
        assert!(Constraints::default().words().is_empty());
        let c = Constraints {
            all_or_none: true,
            route: Some("ARCX".into()),
            add_liquidity: true,
            book_only: true,
            ..Constraints::default()
        };
        assert_eq!(
            c.words(),
            [
                ConstraintWord::AllOrNone,
                ConstraintWord::Route,
                ConstraintWord::AddLiquidity,
                ConstraintWord::BookOnly,
            ]
        );
    }

    /// `block` and `delta_hedge` are words, written only when set, and a row
    /// written before them still reads.
    #[test]
    fn block_and_delta_hedge_are_words() {
        let c = Constraints {
            block: true,
            delta_hedge: true,
            ..Constraints::default()
        };
        assert!(c.is_set());
        assert_eq!(
            c.words(),
            [ConstraintWord::Block, ConstraintWord::DeltaHedge]
        );
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"all_or_none": false, "block": true, "delta_hedge": true})
        );
        assert_eq!(serde_json::from_value::<Constraints>(v).unwrap(), c);
        let old: Constraints =
            serde_json::from_value(serde_json::json!({"all_or_none": true})).unwrap();
        assert!(!old.block && !old.delta_hedge);
        assert_eq!(
            serde_json::to_value(&old).unwrap(),
            serde_json::json!({"all_or_none": true})
        );
    }

    /// The class table, every orderable cell spelled out.
    #[test]
    fn each_word_is_on_its_classes_alone() {
        use InstrumentClass as C;
        use OrderWord as W;
        let on = |word: W| -> &'static [C] {
            match word {
                W::Market | W::Limit | W::Stop | W::StopLimit | W::TrailingStop => {
                    &[C::Equity, C::Option, C::Crypto, C::Future, C::FutureOption]
                }
                W::TrailingStopLimit | W::Mit => &[C::Equity, C::Future, C::FutureOption],
                W::Moc | W::Moo | W::Loo | W::Loc | W::Lit | W::Mtl | W::Auction => &[C::Equity],
                W::Vol => &[C::Option],
                W::Bracket | W::Oto | W::Oco | W::MultiLeg | W::MultiBracket | W::SpreadStop => &[],
            }
        };
        for word in OrderWord::ALL {
            for class in InstrumentClass::ORDERABLE {
                assert_eq!(
                    word.on(class),
                    on(word).contains(&class),
                    "{word:?} {class:?}"
                );
            }
            assert!(!word.on(C::Index) && !word.on(C::Forex), "{word:?}");
        }
    }

    /// A word off its class is refused by the shape, a single or an entry.
    #[test]
    fn a_word_off_its_class_is_word_class() {
        let future = OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Loo(Decimal::ONE)),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        assert_eq!(
            future.validate(),
            Err(IntentError::WordClass {
                word: OrderWord::Loo,
                class: InstrumentClass::Future
            })
        );
        assert_eq!(
            IntentError::WordClass {
                word: OrderWord::Vol,
                class: InstrumentClass::Equity
            }
            .to_string(),
            "an equity takes no vol"
        );
        assert_eq!(
            IntentError::WordClass {
                word: OrderWord::Loo,
                class: InstrumentClass::Future
            }
            .to_string(),
            "a future takes no loo"
        );
        let moc = OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Moc),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        assert_eq!(
            moc.validate(),
            Err(IntentError::WordClass {
                word: OrderWord::Moc,
                class: InstrumentClass::Future
            })
        );
    }

    /// Externally tagged, PascalCase, as every class's exec was.
    #[test]
    fn exec_round_trips_pascal_case() {
        for (exec, json) in [
            (Exec::Market, serde_json::json!("Market")),
            (Exec::Limit(Decimal::ONE), serde_json::json!({"Limit": "1"})),
        ] {
            assert_eq!(serde_json::to_value(&exec).unwrap(), json);
            assert_eq!(serde_json::from_value::<Exec>(json).unwrap(), exec);
        }
    }
}

#[cfg(test)]
mod rule_tests {
    use super::*;

    fn rules(value: serde_json::Value) -> Vec<Rule> {
        serde_json::from_value(value).unwrap()
    }

    /// A journal row's price rules, written before the other kinds, read as
    /// price rules and write back byte-identical.
    #[test]
    fn a_journal_price_rule_list_still_reads() {
        let old = serde_json::json!([
            {"symbol": "SPY", "predicate": "Gte", "price": "500", "join": "Or"},
            {"symbol": "SPY", "predicate": "Lt", "price": "400", "join": "And"}
        ]);
        let read = rules(old.clone());
        assert!(
            read.iter()
                .all(|r| matches!(r, Rule::Price(p) if p.trigger.is_none())),
            "{read:?}"
        );
        assert_eq!(serde_json::to_value(&read).unwrap(), old);
    }

    /// Each kind is picked by its keys and round-trips; each is its own word.
    #[test]
    fn rule_kinds_are_picked_by_their_keys() {
        let value = serde_json::json!([
            {"symbol": "AAPL", "predicate": "Gte", "price": "300", "join": "And", "trigger": "last"},
            {"symbol": "AAPL", "predicate": "Gte", "volume": 1_000_000_000_u32, "join": "And"},
            {"symbol": "AAPL", "predicate": "Gte", "percent": "50", "join": "And"},
            {"predicate": "Lte", "cushion": 1, "join": "And"},
            {"symbol": "AAPL", "class": "Equity", "join": "Or"}
        ]);
        let read = rules(value.clone());
        assert!(matches!(
            read.as_slice(),
            [
                Rule::Price(PriceRule {
                    trigger: Some(Trigger::Last),
                    ..
                }),
                Rule::Volume(VolumeRule {
                    volume: 1_000_000_000,
                    ..
                }),
                Rule::Change(ChangeRule { .. }),
                Rule::Margin(MarginRule { cushion: 1, .. }),
                Rule::Fill(FillRule {
                    class: InstrumentClass::Equity,
                    join: Join::Or,
                    ..
                }),
            ]
        ));
        assert_eq!(serde_json::to_value(&read).unwrap(), value);
        let c = Constraints {
            activate: read,
            ..Constraints::default()
        };
        assert_eq!(
            c.words(),
            [
                ConstraintWord::Activate,
                ConstraintWord::ActivateVolume,
                ConstraintWord::ActivateChange,
                ConstraintWord::ActivateMargin,
                ConstraintWord::ActivateFill,
                ConstraintWord::Trigger,
            ]
        );
    }

    /// No kind's keys are a subset of another's: a change rule missing its
    /// symbol is an error, never a margin rule.
    #[test]
    fn rule_keys_never_read_as_another_kind() {
        let symbolless = serde_json::json!([{"predicate": "Gte", "percent": 50}]);
        assert!(serde_json::from_value::<Vec<Rule>>(symbolless).is_err());
    }

    /// `trigger` is the word of the order's own and of a price rule's.
    #[test]
    fn rule_trigger_and_the_orders_are_one_word() {
        let own = Constraints {
            trigger: Some(Trigger::DoubleBidAsk),
            ..Constraints::default()
        };
        assert_eq!(own.words(), [ConstraintWord::Trigger]);
        assert_eq!(
            serde_json::to_value(&own).unwrap(),
            serde_json::json!({"all_or_none": false, "trigger": "double_bid_ask"})
        );
        let unpriced = Constraints {
            activate: rules(
                serde_json::json!([{"symbol": "SPY", "predicate": "Gte", "price": "1"}]),
            ),
            ..Constraints::default()
        };
        assert_eq!(unpriced.words(), [ConstraintWord::Activate]);
    }

    /// Every flag is its own word, in `ALL`'s order.
    #[test]
    fn rule_flags_are_each_a_word() {
        let c: Constraints = serde_json::from_value(serde_json::json!({
            "rules_cancel": true, "rules_outside_rth": true, "min_qty": 1,
            "sweep_to_fill": true, "not_held": true,
            "active": {"start": "2026-10-01T14:00:00Z", "end": "2026-10-01T15:00:00Z"},
            "inactive": true, "randomize_size": true, "randomize_price": true,
            "discretionary_price": "0.05", "discretionary_to_limit": true, "price_mgmt": true,
            "marketable_to_bbo": true, "imbalance_only": true, "post_to_ats": 5,
            "duration_secs": 60
        }))
        .unwrap();
        let words: Vec<&str> = c.words().into_iter().map(ConstraintWord::wire).collect();
        assert_eq!(
            words,
            [
                "rules_cancel",
                "rules_outside_rth",
                "discretionary_price",
                "discretionary_to_limit",
                "min_qty",
                "sweep_to_fill",
                "not_held",
                "active",
                "inactive",
                "randomize_size",
                "randomize_price",
                "price_mgmt",
                "marketable_to_bbo",
                "imbalance_only",
                "post_to_ats",
                "duration_secs",
            ]
        );
        assert!(c.is_set());
    }
}

#[cfg(test)]
mod peg_tests {
    use super::*;

    fn limit(c: Constraints) -> Result<(), IntentError> {
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(Decimal::ONE_HUNDRED)),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(c),
            chase: None,
        }
        .validate()
    }

    fn pegged(peg: Peg) -> Constraints {
        Constraints {
            peg: Some(peg),
            ..Constraints::default()
        }
    }

    /// The unit pegs keep their strings; `bench` is tagged and round-trips.
    #[test]
    fn peg_words_spell_as_before_and_bench_is_tagged() {
        for (peg, word) in [
            (Peg::Best, "best"),
            (Peg::Mid, "mid"),
            (Peg::Market, "market"),
            (Peg::BestPassive, "best_passive"),
        ] {
            assert_eq!(serde_json::to_value(&peg).unwrap(), word);
            assert_eq!(peg.wire(), word);
        }
        let bench = serde_json::json!({"bench": {"symbol": "SPY", "start": "100",
            "reference": "600", "change": "0.1", "reference_change": "1", "decrease": true}});
        let read: Peg = serde_json::from_value(bench.clone()).unwrap();
        assert!(matches!(read, Peg::Bench { decrease: true, .. }));
        assert_eq!(read.wire(), "bench");
        assert_eq!(serde_json::to_value(&read).unwrap(), bench);
        let stray = serde_json::json!({"bench": {"symbol": "SPY", "start": "100",
            "reference": "600", "change": "0.1", "reference_change": "1", "offset": "1"}});
        assert!(serde_json::from_value::<Peg>(stray).is_err());
    }

    /// Each peg word is its own word, in `ALL`'s order.
    #[test]
    fn peg_fields_are_each_a_word() {
        let c = Constraints {
            peg: Some(Peg::Mid),
            peg_offset: Some(Offset::Amount(Decimal::new(1, 2))),
            peg_offset_half: Some(Decimal::new(5, 3)),
            peg_min_qty: Some(1),
            peg_compete_size: Some(1),
            route: Some("IBKRATS".into()),
            ..Constraints::default()
        };
        assert_eq!(
            c.words(),
            [
                ConstraintWord::Route,
                ConstraintWord::Peg,
                ConstraintWord::PegOffset,
                ConstraintWord::PegOffsetHalf,
                ConstraintWord::PegMinQty,
                ConstraintWord::PegCompeteSize,
            ]
        );
        assert_eq!(limit(c), Ok(()));
    }

    #[test]
    fn peg_words_need_a_peg() {
        for (word, c) in [
            (
                "peg_offset",
                Constraints {
                    peg_offset: Some(Offset::Amount(Decimal::ONE)),
                    ..Constraints::default()
                },
            ),
            (
                "peg_offset_half",
                Constraints {
                    peg_offset_half: Some(Decimal::ONE),
                    ..Constraints::default()
                },
            ),
            (
                "peg_min_qty",
                Constraints {
                    peg_min_qty: Some(1),
                    ..Constraints::default()
                },
            ),
            (
                "peg_compete_size",
                Constraints {
                    peg_compete_size: Some(1),
                    ..Constraints::default()
                },
            ),
        ] {
            assert_eq!(limit(c), Err(IntentError::NeedsPeg(word)));
        }
    }

    /// A percent offset is `best`'s alone, and not on IBKRATS.
    #[test]
    fn peg_percent_is_best_off_ibkrats() {
        let percent = |peg, route: Option<&str>| Constraints {
            peg_offset: Some(Offset::Percent(Decimal::ONE)),
            route: route.map(Into::into),
            ..pegged(peg)
        };
        assert_eq!(limit(percent(Peg::Best, None)), Ok(()));
        assert_eq!(limit(percent(Peg::Best, Some("SMART"))), Ok(()));
        assert_eq!(
            limit(percent(Peg::Best, Some("IBKRATS"))),
            Err(IntentError::PegPercent)
        );
        for peg in [Peg::Mid, Peg::Market, Peg::BestPassive] {
            assert_eq!(limit(percent(peg, None)), Err(IntentError::PegPercent));
        }
    }

    /// An offset moves the peg off its price, so each is above zero; a scale
    /// ladder steps a plain limit, never a peg.
    #[test]
    fn peg_offsets_are_positive_and_scale_is_unpegged() {
        for (offset, x) in [
            (Offset::Amount(Decimal::ZERO), Decimal::ZERO),
            (Offset::Amount(-Decimal::ONE), -Decimal::ONE),
            (Offset::Percent(Decimal::ZERO), Decimal::ZERO),
        ] {
            let c = Constraints {
                peg_offset: Some(offset),
                ..pegged(Peg::Best)
            };
            assert_eq!(
                limit(c),
                Err(IntentError::NonPositivePrice("peg_offset", x))
            );
        }
        let half = Constraints {
            peg_offset_half: Some(Decimal::ZERO),
            peg_min_qty: Some(1),
            route: Some("IBKRATS".into()),
            ..pegged(Peg::Mid)
        };
        assert_eq!(
            limit(half),
            Err(IntentError::NonPositivePrice(
                "peg_offset_half",
                Decimal::ZERO
            ))
        );
        let scaled = Constraints {
            scale: Some(super::scale_tests::ladder()),
            ..pegged(Peg::Best)
        };
        assert_eq!(limit(scaled), Err(IntentError::ScaleLimit));
    }

    /// A peg's words are an equity's; a future refuses them by `peg`.
    #[test]
    fn peg_and_scale_are_equity_only() {
        assert_eq!(pegged(Peg::Market).equity_only(), Some("peg"));
        let scaled = Constraints {
            scale: Some(super::scale_tests::ladder()),
            ..Constraints::default()
        };
        assert_eq!(scaled.equity_only(), Some("scale"));
    }
}

#[cfg(test)]
mod scale_tests {
    use super::*;

    pub(super) fn ladder() -> Scale {
        Scale {
            level_size: 1,
            sub_level_size: None,
            increment: Decimal::new(1, 2),
            adjust_value: None,
            adjust_interval_secs: None,
            profit_offset: None,
            auto_reset: false,
            init_position: None,
            init_fill_qty: None,
            random_percent: false,
        }
    }

    fn equity(exec: Exec, scale: Scale) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(exec),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(Constraints {
                scale: Some(scale),
                ..Constraints::default()
            }),
            chase: None,
        }
    }

    /// A scale is a word, its bare form omits the defaults, and it takes a
    /// limit alone.
    #[test]
    fn scale_is_a_word_on_a_limit_alone() {
        let px = Decimal::ONE_HUNDRED;
        let kind = equity(Exec::Limit(px), ladder());
        assert_eq!(kind.words(), [ConstraintWord::Scale]);
        assert_eq!(kind.validate(), Ok(()));
        assert_eq!(
            serde_json::to_value(ladder()).unwrap(),
            serde_json::json!({"level_size": 1, "increment": "0.01"})
        );
        for exec in [
            Exec::Market,
            Exec::StopLimit {
                stop: px,
                limit: px,
            },
        ] {
            assert_eq!(
                equity(exec, ladder()).validate(),
                Err(IntentError::ScaleLimit)
            );
        }
    }

    #[test]
    fn scale_levels_and_increment_are_positive() {
        let px = Exec::Limit(Decimal::ONE_HUNDRED);
        let empty = Scale {
            level_size: 0,
            ..ladder()
        };
        assert_eq!(
            equity(px.clone(), empty).validate(),
            Err(IntentError::Zero("scale.level_size"))
        );
        let flat = Scale {
            increment: Decimal::ZERO,
            ..ladder()
        };
        assert_eq!(
            equity(px, flat).validate(),
            Err(IntentError::NonPositivePrice(
                "scale.increment",
                Decimal::ZERO
            ))
        );
    }
}

#[cfg(test)]
mod adjust_tests {
    use super::*;

    fn oto(adjust: Option<Adjust>) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(Decimal::ONE_HUNDRED)),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: None,
                stop: Stop {
                    price: Decimal::new(80, 0),
                    limit: None,
                    adjust,
                },
                oca: OcaMode::default(),
            }],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    /// A stop written before `adjust` reads and writes back byte-identical;
    /// one with it is the kind's `adjust` word.
    #[test]
    fn adjust_is_optional_and_a_word() {
        let bare = serde_json::json!({"price": "80"});
        let read: Stop = serde_json::from_value(bare.clone()).unwrap();
        assert!(read.adjust.is_none());
        assert_eq!(serde_json::to_value(&read).unwrap(), bare);
        assert!(oto(None).words().is_empty());
        let trail = Adjust {
            at: Decimal::new(90, 0),
            to: AdjustTo::TrailingStop {
                stop: Decimal::new(80, 0),
                trail: Trail::Percent(Decimal::TEN),
            },
        };
        let kind = oto(Some(trail));
        assert_eq!(kind.words(), [ConstraintWord::Adjust]);
        assert_eq!(kind.validate(), Ok(()));
        let wire = serde_json::to_value(&kind).unwrap();
        assert_eq!(
            wire["Order"]["exits"][0]["stop"]["adjust"],
            serde_json::json!({"at": "90", "to": {"TrailingStop": {"stop": "80",
                "trail": {"Percent": "10"}}}})
        );
        assert_eq!(serde_json::from_value::<OrderKind>(wire).unwrap(), kind);
    }

    #[test]
    fn adjust_prices_are_positive() {
        let at_zero = Adjust {
            at: Decimal::ZERO,
            to: AdjustTo::Stop(Decimal::ONE),
        };
        assert_eq!(
            oto(Some(at_zero)).validate(),
            Err(IntentError::NonPositivePrice("adjust.at", Decimal::ZERO))
        );
        let limitless = Adjust {
            at: Decimal::ONE,
            to: AdjustTo::StopLimit {
                stop: Decimal::ONE,
                limit: Decimal::ZERO,
            },
        };
        assert_eq!(
            oto(Some(limitless)).validate(),
            Err(IntentError::NonPositivePrice(
                "adjust.to.limit",
                Decimal::ZERO
            ))
        );
    }
}

#[cfg(test)]
mod oca_tests {
    use super::*;

    fn oco(oca: OcaMode) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: None,
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: Some(Decimal::new(200, 0)),
                stop: Stop {
                    price: Decimal::new(80, 0),
                    limit: None,
                    adjust: None,
                },
                oca,
            }],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    /// The default mode is omitted, so a row written before it reads alike;
    /// the others spell in snake case and are the kind's `oca`.
    #[test]
    fn oca_default_is_omitted_and_modes_round_trip() {
        let plain = serde_json::to_value(oco(OcaMode::CancelWithBlock)).unwrap();
        assert!(plain["Order"]["exits"][0].get("oca").is_none(), "{plain}");
        assert_eq!(
            serde_json::from_value::<OrderKind>(plain)
                .unwrap()
                .tranches()[0]
                .oca,
            OcaMode::CancelWithBlock
        );
        for mode in [OcaMode::ReduceWithBlock, OcaMode::ReduceNonBlock] {
            let wire = serde_json::to_value(oco(mode)).unwrap();
            assert_eq!(wire["Order"]["exits"][0]["oca"], mode.wire());
            assert_eq!(
                serde_json::from_value::<OrderKind>(wire)
                    .unwrap()
                    .tranches()[0]
                    .oca,
                mode
            );
        }
        assert!(oco(OcaMode::CancelWithBlock).words().is_empty());
        assert_eq!(oco(OcaMode::ReduceNonBlock).words(), [ConstraintWord::Oca]);
    }
}

#[cfg(test)]
mod algo_tests {
    use super::*;

    fn adaptive() -> Algo {
        Algo::Adaptive {
            priority: Some(AlgoPriority::Normal),
        }
    }

    /// `strategy`'s algo, its members the venue's defaults.
    fn bare(strategy: &str) -> Algo {
        serde_json::from_value(serde_json::json!({ "strategy": strategy })).unwrap()
    }

    fn equity(exec: Exec) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(exec),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(Constraints {
                algo: Some(adaptive()),
                ..Constraints::default()
            }),
            chase: None,
        }
    }

    /// `algo` is a word, and it takes an equity or future limit alone.
    #[test]
    fn algo_is_a_word_on_an_equity_or_future_limit_alone() {
        let px = Decimal::from(100);
        let kind = equity(Exec::Limit(px));
        assert_eq!(kind.words(), [ConstraintWord::Algo]);
        assert_eq!(kind.validate(), Ok(()));
        for exec in [Exec::Market, Exec::Stop(px), Exec::Mtl] {
            assert_eq!(equity(exec).validate(), Err(IntentError::AlgoLimit));
        }
        let future = OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px)),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(Constraints {
                algo: Some(adaptive()),
                ..Constraints::default()
            }),
            chase: None,
        };
        assert_eq!(future.validate(), Ok(()));
        let mut market = future.clone();
        if let OrderKind::Order { entry, .. } = &mut market {
            *entry = Some(Exec::Market);
        }
        assert_eq!(market.validate(), Err(IntentError::AlgoLimit));
        let leg = Leg {
            instrument: Instrument::Option {
                root: "AAPL".into(),
                expiry: jiff::civil::date(2026, 12, 18),
                strike: px,
                right: OptionRight::Call,
            },
            side: Side::Buy,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        let algo = || {
            Some(Constraints {
                algo: Some(adaptive()),
                ..Constraints::default()
            })
        };
        let single = OrderKind::Order {
            instrument: leg.instrument.clone(),
            side: leg.side,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px)),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: leg.effect,
            constraints: algo(),
            chase: None,
        };
        let multi = OrderKind::Spread {
            legs: vec![leg],
            qty: Decimal::ONE,
            net: NetPrice::Debit(px),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: algo(),
            chase: None,
            exits: vec![],
        };
        for kind in [single, multi] {
            assert_eq!(
                kind.validate(),
                Err(IntentError::AlgoClass("adaptive", "equities")),
                "{kind:?}"
            );
        }
    }

    /// The gateway venue's option algos work an option limit, a combo's included, and
    /// nothing else; an equity refuses them.
    #[test]
    fn the_option_algos_work_an_option_limit_alone() {
        let px = Decimal::from(5);
        let algo = |strategy| {
            Some(Constraints {
                algo: Some(bare(strategy)),
                ..Constraints::default()
            })
        };
        let leg = Leg {
            instrument: Instrument::Option {
                root: "AAPL".into(),
                expiry: jiff::civil::date(2026, 12, 18),
                strike: Decimal::from(330),
                right: OptionRight::Call,
            },
            side: Side::Buy,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        let single = |exec, strategy| OrderKind::Order {
            instrument: leg.instrument.clone(),
            side: leg.side,
            qty: Decimal::ONE,
            entry: Some(exec),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: leg.effect,
            constraints: algo(strategy),
            chase: None,
        };
        for strategy in ["balance_impact_risk", "min_impact"] {
            assert!(bare(strategy).option());
            assert_eq!(single(Exec::Limit(px), strategy).validate(), Ok(()));
            assert_eq!(
                single(Exec::Market, strategy).validate(),
                Err(IntentError::AlgoLimit)
            );
            let multi = OrderKind::Spread {
                legs: vec![leg.clone()],
                qty: Decimal::ONE,
                net: NetPrice::Debit(px),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: algo(strategy),
                chase: None,
                exits: vec![],
            };
            assert_eq!(multi.validate(), Ok(()));
            let mut stock = equity(Exec::Limit(px));
            if let OrderKind::Order { constraints, .. } = &mut stock {
                *constraints = algo(strategy);
            }
            assert_eq!(
                stock.validate(),
                Err(IntentError::AlgoClass(strategy, "options"))
            );
        }
    }

    /// Each strategy is a variant of its own whose members are its
    /// parameters; a member another strategy takes is refused at the parse.
    #[test]
    fn an_algo_takes_its_own_members_alone() {
        let parse = |v| serde_json::from_value::<Algo>(v).map_err(|e| e.to_string());
        let err =
            parse(serde_json::json!({"strategy": "vwap", "volume_share": "0.1"})).unwrap_err();
        assert!(err.contains("unknown field `volume_share`"), "{err}");
        let err = parse(serde_json::json!({"strategy": "min_impact", "risk_aversion": "neutral"}))
            .unwrap_err();
        assert!(err.contains("unknown field `risk_aversion`"), "{err}");
        assert!(parse(serde_json::json!({"strategy": "pct_vol"})).is_err());
        assert_eq!(
            parse(
                serde_json::json!({"strategy": "vwap", "max_volume_share": "0.1",
                "start_utc": 1_790_000_000, "allow_past_end": true})
            ),
            Ok(Algo::Vwap {
                max_volume_share: Some(Decimal::new(1, 1)),
                start_utc: Some(1_790_000_000),
                end_utc: None,
                allow_past_end: Some(true),
                no_take_liquidity: None,
                speed_up: None,
            })
        );
        for strategy in [
            "adaptive",
            "vwap",
            "twap",
            "percent_of_volume",
            "arrival_price",
            "close_price",
            "dark_ice",
            "ad",
            "accu_distr",
            "pct_vol_px",
            "pct_vol_sz",
            "pct_vol_tm",
            "balance_impact_risk",
            "min_impact",
        ] {
            assert_eq!(bare(strategy).strategy(), strategy);
        }
    }

    /// The algo is `{strategy, …}`, its bare form the strategy alone, and a
    /// row written before `algo` existed still reads.
    #[test]
    fn algo_round_trips_and_old_rows_read() {
        let c = Constraints {
            algo: Some(adaptive()),
            ..Constraints::default()
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"all_or_none": false,
                "algo": {"strategy": "adaptive", "priority": "normal"}})
        );
        assert_eq!(serde_json::from_value::<Constraints>(v).unwrap(), c);
        assert_eq!(
            serde_json::to_value(bare("ad")).unwrap(),
            serde_json::json!({"strategy": "ad"})
        );
        let old: Constraints =
            serde_json::from_value(serde_json::json!({"all_or_none": true, "min_qty": 1})).unwrap();
        assert_eq!(old.algo, None);
        let old: crate::Asked = serde_json::from_value(serde_json::json!({
            "symbol": "AAPL", "side": "Buy", "qty": "1", "limit": "100", "stop": null, "tif": "Day"
        }))
        .unwrap();
        assert_eq!(old.algo, None);
    }
}

#[cfg(test)]
mod chase {
    use super::*;

    fn px(cents: i64) -> Decimal {
        Decimal::new(cents, 2)
    }

    fn chase(step: i64, cap: i64) -> Option<Chase> {
        Some(Chase {
            every_secs: 15,
            step: px(step),
            cap: px(cap),
            then: ChaseEnd::Hold,
        })
    }

    fn vertical(net: NetPrice, ratios: [u32; 2], chase: Option<Chase>) -> OrderKind {
        let leg = |contract: &str, side, ratio| Leg {
            instrument: Instrument::of_symbol(contract).unwrap(),
            side,
            ratio,
            effect: None,
        };
        OrderKind::Spread {
            legs: vec![
                leg("SPY261016P00500000", Side::Sell, ratios[0]),
                leg("SPY261016P00495000", Side::Buy, ratios[1]),
            ],
            qty: Decimal::ONE,
            net,
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase,
            exits: vec![],
        }
    }

    fn equity(entry: Exec, chase: Option<Chase>) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "SPY".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(entry),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase,
        }
    }

    fn said(kind: &OrderKind) -> String {
        kind.validate().unwrap_err().to_string()
    }

    /// Each refusal names its numbers in the order's words; a credit walks
    /// down, a debit and a buy up.
    #[test]
    fn a_chase_is_refused_in_the_orders_words() {
        let credit = NetPrice::Credit(px(120));
        assert_eq!(
            vertical(credit.clone(), [1, 1], chase(5, 95)).validate(),
            Ok(())
        );
        assert_eq!(
            vertical(NetPrice::Debit(px(120)), [1, 1], chase(5, 145)).validate(),
            Ok(())
        );
        assert_eq!(
            said(&vertical(credit.clone(), [1, 1], chase(5, 145))),
            "cap 1.45 is not past the start 1.20 (a credit's cap is lower)"
        );
        assert_eq!(
            said(&vertical(credit.clone(), [1, 1], chase(50, 95))),
            "step 0.50 is over the 0.25 between 1.20 and 0.95"
        );
        assert_eq!(
            said(&equity(Exec::Limit(px(10_000)), chase(0, 10_100))),
            "step must be > 0, got 0.00"
        );
        assert_eq!(
            said(&equity(
                Exec::Limit(px(10_000)),
                Some(Chase {
                    step: Decimal::new(1, 3),
                    ..chase(1, 10_100).unwrap()
                })
            )),
            "step 0.001 is under the tick 0.01"
        );
        assert_eq!(
            said(&equity(Exec::Market, chase(5, 10_100))),
            "a chase needs a limit or a net price"
        );
        assert_eq!(
            said(&vertical(credit, [2, 2], None)),
            "ratios 2:2 are not in lowest terms"
        );
    }

    /// A step that is not a whole number of the start's ticks, or a cap off
    /// its own tick, would send an off-grid price the venue refuses.
    #[test]
    fn a_chase_walks_whole_ticks_to_an_on_grid_cap() {
        let spy = |step, cap| {
            equity(
                Exec::Limit(px(50_000)),
                Some(Chase {
                    step,
                    cap,
                    ..chase(1, 50_100).unwrap()
                }),
            )
        };
        assert_eq!(
            said(&spy(Decimal::new(15, 3), px(50_100))),
            "step 0.015 is not a multiple of the tick 0.01"
        );
        assert_eq!(
            said(&spy(px(2), Decimal::new(501_005, 3))),
            "cap 501.005 is off the tick 0.01"
        );
        assert_eq!(spy(px(2), px(50_100)).validate(), Ok(()));
    }

    /// An SPX spread's net moves in nickels (an index option's complex ladder), so a
    /// penny step is under its tick where an SPY spread's is not.
    #[test]
    fn an_spx_spreads_chase_steps_on_its_net_ladder() {
        let leg = |contract: &str, side| Leg {
            instrument: Instrument::of_symbol(contract).unwrap(),
            side,
            ratio: 1,
            effect: None,
        };
        let spx = OrderKind::Spread {
            legs: vec![
                leg("SPX261120P05700000", Side::Sell),
                leg("SPXW261120P05650000", Side::Buy),
            ],
            qty: Decimal::ONE,
            net: NetPrice::Credit(px(120)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: chase(1, 95),
            exits: vec![],
        };
        assert_eq!(said(&spx), "step 0.01 is under the tick 0.05");
        assert_eq!(
            vertical(NetPrice::Credit(px(120)), [1, 1], chase(1, 95)).validate(),
            Ok(())
        );
    }

    /// `then` defaults to `hold`, and a kind with no chase writes none.
    #[test]
    fn a_chase_round_trips_and_is_absent_unasked() {
        let kind = vertical(NetPrice::Credit(px(120)), [1, 1], chase(5, 95));
        let json = serde_json::to_value(&kind).unwrap();
        assert_eq!(
            json["Spread"]["chase"],
            serde_json::json!({"every_secs": 15, "step": "0.05", "cap": "0.95", "then": "hold"})
        );
        let read: Chase = serde_json::from_value(
            serde_json::json!({"every_secs": 15, "step": "0.05", "cap": "0.95"}),
        )
        .unwrap();
        assert_eq!(read.then, ChaseEnd::Hold);
        let plain = serde_json::to_value(vertical(NetPrice::Even, [1, 1], None)).unwrap();
        assert!(plain["Spread"].get("chase").is_none());
        assert!(plain["Spread"].get("exits").is_none());
    }

    /// A spread's exits sit on their side of the entry's net in its word, and
    /// sum to its qty as an order's tranches do.
    #[test]
    fn a_spread_exit_is_refused_on_the_wrong_side() {
        let exit = |qty: i64, take: Option<i64>, stop: i64| Tranche {
            qty: Decimal::from(qty),
            take: take.map(px),
            stop: Stop {
                price: px(stop),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        let with = |net: NetPrice, exits: Vec<Tranche>| match vertical(net, [1, 1], None) {
            OrderKind::Spread {
                legs,
                qty,
                net,
                tif,
                session,
                constraints,
                chase,
                ..
            } => OrderKind::Spread {
                legs,
                qty,
                net,
                tif,
                session,
                constraints,
                chase,
                exits,
            },
            other => other,
        };
        let credit = || NetPrice::Credit(px(120));
        assert_eq!(
            with(credit(), vec![exit(1, Some(60), 240)]).validate(),
            Ok(())
        );
        assert_eq!(
            with(NetPrice::Debit(px(100)), vec![exit(1, Some(200), 50)]).validate(),
            Ok(())
        );
        assert_eq!(
            said(&with(credit(), vec![exit(1, None, 60)])),
            "stop 0.60 is under the credit 1.20: a credit's stop is higher"
        );
        assert_eq!(
            said(&with(credit(), vec![exit(1, Some(150), 240)])),
            "take 1.50 is over the credit 1.20: a credit's take is lower"
        );
        assert_eq!(
            said(&with(NetPrice::Debit(px(100)), vec![exit(1, None, 150)])),
            "stop 1.50 is over the debit 1.00: a debit's stop is lower"
        );
        assert_eq!(
            said(&with(
                credit(),
                vec![exit(1, None, 240), exit(1, None, 300)]
            )),
            "an order's tranches must sum to its qty 1, got 2"
        );
        let wire = serde_json::to_value(with(credit(), vec![exit(1, Some(60), 240)])).unwrap();
        assert_eq!(
            wire["Spread"]["exits"],
            serde_json::json!([{"qty": "1", "take": "0.60", "stop": {"price": "2.40"}}])
        );
    }
}

#[cfg(test)]
mod screen {
    use super::*;

    fn on(instrument: Instrument, entry: Exec) -> OrderKind {
        OrderKind::Order {
            instrument,
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(entry),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    fn aapl() -> Instrument {
        Instrument::Equity {
            symbol: "AAPL".into(),
        }
    }

    /// One screen for the sim and live: an equity limit of nothing is
    /// `unpriced limit`; a future's limit may be negative.
    #[test]
    fn a_zero_equity_limit_is_unpriced_limit() {
        let zero = Exec::Limit(Decimal::ZERO);
        assert_eq!(unpriced(&on(aapl(), zero)), Some("unpriced limit"));
        let mnq = Instrument::Future {
            root: "MNQ".into(),
            year: 2026,
            month: 12,
        };
        assert_eq!(unpriced(&on(mnq, Exec::Limit(-Decimal::ONE))), None);
    }

    /// A continuous future names no contract, so no venue takes an order on
    /// it, padded or in any vendor's roll spelling; a dated future (a brokerage's
    /// too), an equity, an index, an option and a coin pass.
    #[test]
    fn a_continuous_future_is_untradable() {
        let kind = |s: &str| {
            let inst = Instrument::of_symbol(s).unwrap_or(Instrument::Equity { symbol: s.into() });
            on(inst, Exec::Limit(Decimal::ONE))
        };
        let padded = |s: &str| on(Instrument::Equity { symbol: s.into() }, Exec::Market);
        for s in ["@ES", "ES1!", "ES.c.0", "ES.v.0", "ES.n.1", "/ES", "/MES"] {
            assert_eq!(untradable(&kind(s)), Some("continuous"), "{s}");
        }
        for s in [" @ES", "ES1! "] {
            assert_eq!(untradable(&padded(s)), Some("continuous"), "{s:?}");
        }
        assert_eq!(
            untradable_reason(&padded(" @ES")),
            Some((
                "continuous",
                "@ES is a continuous future, not a contract; name a dated one (ESZ26)".into()
            ))
        );
        for s in [
            "ESZ26",
            "/ESZ26",
            "AAPL",
            "BRK.B",
            "$SPX",
            "SPY261016P00500000",
            "BTC/USD",
            "BTCUSD",
        ] {
            assert_eq!(untradable(&kind(s)), None, "{s}");
        }
    }

    /// A future option never trades at or below zero.
    #[test]
    fn a_zero_future_option_limit_is_unpriced_limit() {
        let fop = Instrument::FutureOption {
            contract: "ESZ26 C6000".into(),
        };
        let zero = Exec::Limit(Decimal::ZERO);
        assert_eq!(unpriced(&on(fop, zero)), Some("unpriced limit"));
    }

    /// A volatility order of no volatility is `unpriced volatility`.
    #[test]
    fn a_zero_volatility_is_unpriced_volatility() {
        let vol = Exec::Vol {
            volatility: Decimal::ZERO,
            per: VolPer::Annual,
            continuous: false,
            reference: VolReference::NbboAverage,
            stock_range: None,
            hedge: None,
        };
        let put = Instrument::of_symbol("SPY261016P00500000").unwrap();
        assert_eq!(unpriced(&on(put, vol)), Some("unpriced volatility"));
    }
}
