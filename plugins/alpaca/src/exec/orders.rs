//! `OrderIntent` -> Alpaca order-body translation.
//!
//! Auction orders are MARKET-ON-CLOSE and MARKET-ON-OPEN. In the neutral intent
//! model these are NOT a distinct order type: they are `Exec::Moc` / `Exec::Moo`,
//! which this module maps to Alpaca's `type=market` + `time_in_force=cls`/`opg`
//! (Alpaca itself has no distinct "auction order type", only a market order
//! carrying an auction TIF).
//!
//! This module is the ONLY place that mapping lives. It is intentionally strict
//! (no silent defaults): every order shape it does not send -- a non-equity
//! `OrderKind`, an illegal `extended_hours` combination, a `Limit` with no usable
//! price, a non-positive quantity -- is a LOUD `Err`, never a silent coercion. A
//! wrong TIF would fill at the wrong point and void the slippage measurement, so
//! the translation refuses anything it was not built to send.
//!
//! # `Market` and `Limit` are SENDABLE shapes
//!
//! A backstop beneath an auction order re-sells a residual as a plain MARKET
//! order, which is executable because the market is open after the opening
//! auction; refusing every non-auction `exec` would halt a seat while it
//! was trying to sell.
//!
//! - `exec` maps four ways: `Moc`/`Moo` keep `type=market` + the auction TIF;
//!   `Market` is `type=market` + the intent's own TIF; `Limit(px)` is
//!   `type=limit` + `limit_price`.
//! - `extended_hours: true` is legal on `Limit` + `Day|Gtc` and refused on every
//!   other shape. Verbatim, `https://docs.alpaca.markets/us/docs/orders-at-alpaca`
//!   (fetched 2026-08-20): *"Only limit orders with `time_in_force` set to `day` or
//!   `gtc` orders are accepted as extended hours eligible."*
//!   `extended_hours` + an auction TIF is not a thing Alpaca can honour at all --
//!   `cls`/`opg` ARE time-in-force values.
//!
//! # The TIF rule is a measured matrix
//!
//! [`LEGALITY`] is the shape x TIF table; each cell names its evidence, a frame
//! captured from Alpaca's PAPER endpoint where one exists. `market` + `gtc` is
//! accepted (HTTP 200). `ioc` is refused outside market hours, in Alpaca's words
//! `{"code":42210000,"message":"ioc orders are only accepted during market hours"}`:
//! a session-conditional refusal, so those cells are permitted and carry
//! [`Evidence::CapturedSessionConditional`]; their accept half is unmeasured.
//!
//! Auction TIFs are not probeable outside their submission window (Alpaca accepts
//! `cls` only inside the MOC window), so those cells carry
//! [`Evidence::DeployedAuctionWire`]: they are pinned by the byte tests below and by
//! paper fills through this serializer.
//!
//! **`Tif` is the time dimension of continuous-market shapes only; auction
//! participation is a SHAPE** (`Exec::Moc`/`Moo`), never a TIF. So an auction
//! exec stamped with a non-`Day` TIF is refused rather than silently ignored: the
//! stamped field would otherwise be dead data that reads as meaningful. The same
//! rule is recorded on `taji_plugin::vendor::brokerage::intent::Tif` itself.
//!
//! **Strictness that follows from the types:**
//! - `taji_plugin::vendor::brokerage::intent::Side` is an exhaustive
//!   2-variant enum (`Buy`/`Sell`), so a sideless `OrderKind::Order` cannot be
//!   built. "Not a shape this adapter sends" is `rejects_non_equity_order_kind`
//!   (a `Future` intent handed to this translator).
//! - `OrderKind::Order` carries a `tif: Tif` field independent of `exec`. This
//!   module requires `tif == Tif::Day` for both `Moc`/`Moo` and rejects any TIF the
//!   adapter does not itself emit, independent of `exec`.
//! - `extended_hours: true` is refused for `Moc`/`Moo`: auction orders are always
//!   regular-session, and the request never carries an `extended_hours` field for
//!   them (omitted from the JSON entirely), so a caller asking for both is a
//!   caller bug, not something to silently drop.
//!
//! # The protective vocabulary
//!
//! First, the standalone resting protectives:
//! [`Exec::Stop`] / [`Exec::StopLimit`] map to `type=stop` /
//! `type=stop_limit` carrying the intent's own TIF, each [`LEGALITY`] cell backed by a
//! frame from the same paper capture run as the market/limit rows.
//!
//! **The ioc nuance, and why it is spelled differently here than for
//! market/limit.** `stop x ioc` and `stop_limit x ioc` are REFUSED, not
//! session-conditional-permitted. Their captured refusal frames carry the
//! SESSION message (`"ioc orders are only accepted during market hours"`)
//! because Alpaca's session check ran before its TIF-legality check -- but the
//! sibling `fok` frames from the same run carry the unconditional rule
//! verbatim: `"stop orders only support DAY or GTC time_in_force"`
//! and `"stop_limit orders only support DAY or GTC
//! time_in_force"`. The vendor's own general rule
//! covers ioc, so the accept half is not merely unmeasured -- it is denied by a
//! rule Alpaca stated in the same run, and refusing is the safe direction.
//!
//! Second, the protective GROUPS: an equity [`OrderKind::Order`] with one exit
//! tranche (a bracket, an OTO, an OCO) serializes to one POST
//! carrying `order_class` plus nested `take_profit`/`stop_loss` objects (an OTO
//! carries `stop_loss` alone). Body layout read from
//! `https://docs.alpaca.markets/us/docs/orders-at-alpaca` (fetched 2026-09-01).
//! Verbatim from that page: bracket `"time_in_force` must be `day` or
//! `gtc`"`, `"Extended hours are not supported. extended_hours must be "false"
//! or omitted."`, `"Both take_profit.limit_price and stop_loss.stop_price must
//! be present"`; and for OCO, the `"type` parameter must always be `limit`"`
//! with the two legs carried in the same nested objects. **No group cell has a
//! captured frame**: beyond a paper check that a stop and a
//! stop-limit bracket entry are accepted, the group rules here are
//! DOCUMENTED, not measured, and the lifecycle drill
//! (`engine/crates/taji-open/tests/lifecycle_drill.rs` steps 1b/3b)
//! is what measures them. Refusals on this path quote the doc, never a fixture.
//!
//! Third, the one-spelling rule: `order_class` is carried by the `OrderKind`'s
//! shape ([`OrderKind::word`]), never by `Exec`. No exits IS `simple`; one
//! tranche with a take IS `bracket`, without one `oto`; no entry IS `oco`.

use rust_decimal::Decimal;
use serde::Serialize;
use taji_plugin::vendor::brokerage::intent::{
    Exec, Instrument, NetPrice, OptionRight, OrderIntent, OrderKind, OrderWord,
    PositionIntentEffect, Side, Stop, Tif, Trail, occ_root,
};
use taji_plugin::vendor::brokerage::{
    BrokerageError, InstrumentClass, OrderCoverage, SessionSet, Tri,
};

use super::BROKER_ID;

/// The `POST /v2/orders` request body for an equity, option or crypto order.
///
/// `client_order_id` is the caller-derived id (see `exec::coid`), passed through so
/// Alpaca echoes it back, keying reconciliation to the `OrderIntent`.
///
/// # Why the two optional fields are `Option` + `skip_serializing_if`
///
/// This is a SERIALIZE-only request body, not a config or a wire type we parse, so
/// `skip_serializing_if` is not a silent default -- it IS the wire shape, and it is
/// the convention this workspace uses for request bodies. Both fields are OMITTED from
/// the JSON rather than sent as `null`/`false`:
///
/// - `limit_price` exists only for `type=limit`; Alpaca requires it there and has no
///   use for it otherwise.
/// - `extended_hours` is omitted for every regular-session order, so the auction
///   bodies stay byte-identical: the two auction serialization tests below assert
///   the exact JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AlpacaOrderRequest {
    pub symbol: String,
    /// `None` iff `notional` is sent instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qty: Option<String>,
    /// Dollars instead of shares.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notional: Option<String>,
    pub side: String,
    /// Alpaca's order-type field is literally `type`.
    #[serde(rename = "type")]
    pub order_type: String,
    pub time_in_force: String,
    pub client_order_id: String,
    /// `Some` iff the intent names an effect; omitted lets the venue infer it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_intent: Option<String>,
    /// Exactly one of the two is `Some` iff `type=trailing_stop`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trail_price: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trail_percent: Option<String>,
    /// `Some` iff `type=limit|stop_limit`. Omitted from the JSON otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_price: Option<String>,
    /// `Some(true)` iff the caller asked for an extended-hours order. Omitted
    /// otherwise -- never sent as an explicit `false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extended_hours: Option<bool>,
    /// `Some` iff `type=stop|stop_limit`. Omitted from the JSON otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_price: Option<String>,
    /// `Some("bracket")` | `Some("oto")` | `Some("oco")`. OMITTED for a simple
    /// order rather than sent as `"simple"`: that keeps every pre-B5 body
    /// byte-identical, which the exact-JSON pins in this file are what enforce.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_class: Option<String>,
    /// `Some` iff `order_class` is `bracket` or `oco` — the group's take-profit leg.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub take_profit: Option<TakeProfitLeg>,
    /// `Some` iff `order_class` is `Some` — the group's stop-loss leg.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_loss: Option<StopLossLeg>,
}

/// The body of a `PATCH /v2/orders/{id}` — a REPRICE under its own
/// `client_order_id` ([`super::coid::replace_client_order_id`]).
///
/// Alpaca's PATCH admits `qty`, `time_in_force` and `trail` too
/// (`trading-api.json`, read 2026-10-05). None is a field here:
/// `ReplaceRequest` cannot express a quantity, a duration or a trail.
///
/// Both fields are optional and omitted when absent; the one constructor of the
/// request that fills this (`ReplaceRequest::new`) already refuses the all-absent
/// ask, so an empty body cannot be built from a valid one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AlpacaReplaceRequest {
    pub client_order_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_price: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_price: Option<String>,
}

/// The `take_profit` nested object of a `bracket`/`oco` POST. Alpaca requires
/// `limit_price` on it (doc fetched 2026-09-01; module doc).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TakeProfitLeg {
    pub limit_price: String,
}

/// The `stop_loss` nested object of a `bracket`/`oto`/`oco` POST. `stop_price` is
/// mandatory; `limit_price` present makes the leg a stop-LIMIT rather than a
/// plain stop, and is omitted when absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StopLossLeg {
    pub stop_price: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_price: Option<String>,
}

/// `POST /v2/orders` body for an `order_class=mleg` option order. No top-level
/// `symbol`/`side`: the venue derives both from `legs`. Shape measured 2026-09-03
/// on Alpaca paper.
///
/// A SEPARATE struct rather than making [`AlpacaOrderRequest`]'s `symbol`/`side`
/// optional: those two being required are what make an equity body correct at
/// compile time, and the exact-JSON pins below exist so the auction bytes
/// never change. Two structs keep both true by construction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AlpacaMlegOrderRequest {
    /// Always `"mleg"`.
    pub order_class: String,
    /// Contracts of the combo, integer.
    pub qty: String,
    /// Alpaca's order-type field is literally `type`. Always `"limit"`.
    #[serde(rename = "type")]
    pub order_type: String,
    /// SIGNED net -- see [`mleg_limit_price`].
    pub limit_price: String,
    pub time_in_force: String,
    pub client_order_id: String,
    pub legs: Vec<AlpacaMlegLeg>,
}

/// One leg of an [`AlpacaMlegOrderRequest`]. The venue mints a child ORDER per
/// leg with its own `client_order_id`; this is only the request side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AlpacaMlegLeg {
    /// OCC, Alpaca's unpadded 19-char spelling ([`occ_symbol`]).
    pub symbol: String,
    pub ratio_qty: String,
    /// `"buy"` | `"sell"`.
    pub side: String,
    /// `buy_to_open` | `buy_to_close` | `sell_to_open` | `sell_to_close`.
    pub position_intent: String,
}

/// The SHAPE dimension of the legality matrix: `Exec` with its price
/// payloads erased, so the matrix can be a `const` table. Exhaustive and
/// payload-free by design -- a new `Exec` variant must add an arm to
/// [`shape_of`] and rows to [`LEGALITY`], and the compiler is what says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Market,
    Limit,
    Stop,
    StopLimit,
    Moc,
    Moo,
    TrailingStop,
    Loo,
    Loc,
}

/// What backs one cell of [`LEGALITY`]. Every cell names its evidence, and the
/// KIND of evidence is part of the table rather than a comment, because the four
/// kinds are not interchangeable: two are captured frames, one is a deployed wire,
/// and one is a modelling rule with no vendor frame at all. Collapsing them to
/// "documented" is how an unmeasured cell starts reading as a measured one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Evidence {
    /// A frame captured from Alpaca paper. Its HTTP status agrees with
    /// `permitted`: 2xx for a permitted cell, 4xx for a refused one.
    Captured,
    /// Captured, but the captured frame is a SESSION-conditional refusal: the cell
    /// was probed with the market closed and Alpaca's own message says the TIF is
    /// accepted during market hours. The cell is PERMITTED on the strength of that
    /// message; the accept half is unmeasured, and an RTH capture would make it
    /// [`Self::Captured`].
    CapturedSessionConditional,
    /// The deployed auction wire. An auction TIF cannot be probed outside its
    /// submission window -- an after-hours POST of `time_in_force=cls` returns a
    /// session artifact, not evidence -- so the evidence is the byte-pin tests in
    /// this file plus paper fills through this serializer.
    DeployedAuctionWire,
    /// No vendor frame, and none is owed: `Tif` is the time dimension of
    /// CONTINUOUS-market shapes only. Auction participation is a SHAPE
    /// (`Exec::Moc`/`Moo`), so an auction exec stamped with a non-`Day` TIF
    /// is a caller bug refused here rather than a cell to measure. Refusing rather
    /// than ignoring matters: a silently-dropped TIF is dead data that reads as
    /// meaningful.
    AuctionShapeRule,
}

/// One `(shape x tif)` cell of the measured matrix.
#[derive(Debug, Clone, Copy)]
struct TifCell {
    shape: Shape,
    tif: Tif,
    permitted: bool,
    evidence: Evidence,
}

/// **The measured `(shape x time_in_force)` legality matrix.** All 36 cells of
/// `{Market, Limit, Stop, StopLimit, Moc, Moo, TrailingStop, Loo, Loc} x {Day, Gtc, Ioc, Fok}`
/// appear exactly once
/// (pinned by `legality_matrix_covers_every_shape_and_tif_exactly_once`), so the
/// lookup is total and no combination can fall through to a default.
///
/// This table is DATA, measured on 2026-08-27 at 23:10 ET against
/// `paper-api.alpaca.markets`, not doctrine (the module doc).
const LEGALITY: &[TifCell] = &[
    // --- market: day/gtc/fok measured accepted; ioc session-conditional ---
    TifCell {
        shape: Shape::Market,
        tif: Tif::Day,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::Market,
        tif: Tif::Gtc,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::Market,
        tif: Tif::Ioc,
        permitted: true,
        evidence: Evidence::CapturedSessionConditional,
    },
    TifCell {
        shape: Shape::Market,
        tif: Tif::Fok,
        permitted: true,
        evidence: Evidence::Captured,
    },
    // --- limit: same envelope as market ---
    TifCell {
        shape: Shape::Limit,
        tif: Tif::Day,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::Limit,
        tif: Tif::Gtc,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::Limit,
        tif: Tif::Ioc,
        permitted: true,
        evidence: Evidence::CapturedSessionConditional,
    },
    TifCell {
        shape: Shape::Limit,
        tif: Tif::Fok,
        permitted: true,
        evidence: Evidence::Captured,
    },
    // --- auctions: Day is the only TIF an auction exec may carry ---
    TifCell {
        shape: Shape::Moc,
        tif: Tif::Day,
        permitted: true,
        evidence: Evidence::DeployedAuctionWire,
    },
    TifCell {
        shape: Shape::Moc,
        tif: Tif::Gtc,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
    TifCell {
        shape: Shape::Moc,
        tif: Tif::Ioc,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
    TifCell {
        shape: Shape::Moc,
        tif: Tif::Fok,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
    TifCell {
        shape: Shape::Moo,
        tif: Tif::Day,
        permitted: true,
        evidence: Evidence::DeployedAuctionWire,
    },
    TifCell {
        shape: Shape::Moo,
        tif: Tif::Gtc,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
    TifCell {
        shape: Shape::Moo,
        tif: Tif::Ioc,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
    TifCell {
        shape: Shape::Moo,
        tif: Tif::Fok,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
    // --- stop / stop_limit: day+gtc accepted, ioc+fok REFUSED. All eight cells
    // come from the same 2026-08-27 23:10-ET capture run as the rows above.
    //
    // ioc is REFUSED here where it is session-conditional-PERMITTED for
    // market/limit, and the asymmetry is deliberate: the captured ioc frames
    // carry the session message (Alpaca's session check ran first), but the
    // sibling fok frames from the same run carry the unconditional rule --
    // "stop orders only support DAY or GTC time_in_force" -- which covers ioc
    // too. A vendor rule stated verbatim beats the ordering artifact of one
    // probe, and refusing is the safe direction. See the module doc. ---
    TifCell {
        shape: Shape::Stop,
        tif: Tif::Day,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::Stop,
        tif: Tif::Gtc,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::Stop,
        tif: Tif::Ioc,
        permitted: false,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::Stop,
        tif: Tif::Fok,
        permitted: false,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::StopLimit,
        tif: Tif::Day,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::StopLimit,
        tif: Tif::Gtc,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::StopLimit,
        tif: Tif::Ioc,
        permitted: false,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::StopLimit,
        tif: Tif::Fok,
        permitted: false,
        evidence: Evidence::Captured,
    },
    // --- trailing stop: "trailing stop orders support only "day" or "gtc"
    // time_in_force", verbatim in both refused frames ---
    TifCell {
        shape: Shape::TrailingStop,
        tif: Tif::Day,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::TrailingStop,
        tif: Tif::Gtc,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::TrailingStop,
        tif: Tif::Ioc,
        permitted: false,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::TrailingStop,
        tif: Tif::Fok,
        permitted: false,
        evidence: Evidence::Captured,
    },
    // --- limit auctions: `type=limit` carrying opg|cls; Day only, as MOC/MOO ---
    TifCell {
        shape: Shape::Loo,
        tif: Tif::Day,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::Loo,
        tif: Tif::Gtc,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
    TifCell {
        shape: Shape::Loo,
        tif: Tif::Ioc,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
    TifCell {
        shape: Shape::Loo,
        tif: Tif::Fok,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
    TifCell {
        shape: Shape::Loc,
        tif: Tif::Day,
        permitted: true,
        evidence: Evidence::Captured,
    },
    TifCell {
        shape: Shape::Loc,
        tif: Tif::Gtc,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
    TifCell {
        shape: Shape::Loc,
        tif: Tif::Ioc,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
    TifCell {
        shape: Shape::Loc,
        tif: Tif::Fok,
        permitted: false,
        evidence: Evidence::AuctionShapeRule,
    },
];

/// The measured `extended_hours` rule, kept as a rule rather than a third table
/// axis because Alpaca states it as one, verbatim in a reject frame this crate
/// captured:
/// `{"code":42210000,"message":"extended hours order must be DAY or GTC limit orders"}`.
///
/// The adapter permits `extended_hours` on `Limit` + `Day|Gtc`, the vendor's own
/// envelope -- `Limit` + `Gtc` is measured, HTTP 200,
/// on paper.
const EXTENDED_HOURS_VENDOR_ENVELOPE: &str = "extended hours order must be DAY or GTC limit orders";

/// Alpaca's words for a trailing stop sent with `extended_hours`, verbatim from
/// the paper account (HTTP 403).
const TRAILING_STOP_EXTENDED_HOURS: &str =
    "trailing stop orders do not support extended hours trading";

impl Shape {
    const fn word(self) -> OrderWord {
        match self {
            Shape::Market => OrderWord::Market,
            Shape::Limit => OrderWord::Limit,
            Shape::Stop => OrderWord::Stop,
            Shape::StopLimit => OrderWord::StopLimit,
            Shape::Moc => OrderWord::Moc,
            Shape::Moo => OrderWord::Moo,
            Shape::TrailingStop => OrderWord::TrailingStop,
            Shape::Loo => OrderWord::Loo,
            Shape::Loc => OrderWord::Loc,
        }
    }
}

/// An [`OrderCoverage`] flag the builder can send and a paper frame must
/// back before it is declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flag {
    Notional,
    Fractional,
    Short,
    /// `extended_hours` sent 20:00-04:00 ET: `CreateOrderRequest.extended_hours`
    /// is "eligible for execution in the pre-market, after-hours, and overnight
    /// sessions", so the `24h` order is the extended-hours limit.
    H24,
}

/// The measured flags. Every entry is [`Evidence::Captured`] with a 2xx frame;
/// a flag with no entry stays off.
const FLAG_EVIDENCE: &[(Flag, Evidence)] = &[
    (Flag::Notional, Evidence::Captured),
    (Flag::Fractional, Evidence::Captured),
    (Flag::Short, Evidence::Captured),
    (Flag::H24, Evidence::Captured),
];

fn flag_measured(flag: Flag) -> bool {
    FLAG_EVIDENCE.iter().any(|(f, _)| *f == flag)
}

/// What the equity path sends: every shape and TIF with a permitted
/// [`LEGALITY`] cell, the flags in [`FLAG_EVIDENCE`], plus the three
/// protective groups.
pub(super) fn equity_orders() -> OrderCoverage {
    let mut orders = OrderCoverage {
        kinds: Vec::new(),
        tifs: Vec::new(),
        sessions: SessionSet {
            regular: true,
            // A limit takes `extended_hours` (`EXTENDED_HOURS_VENDOR_ENVELOPE`).
            extended: true,
            h24: flag_measured(Flag::H24),
            pre: false,
            post: false,
        },
        notional: flag_measured(Flag::Notional),
        fractional: flag_measured(Flag::Fractional),
        short: if flag_measured(Flag::Short) {
            Tri::Yes
        } else {
            Tri::Unverified
        },
        ..OrderCoverage::default()
    };
    for cell in LEGALITY.iter().filter(|cell| cell.permitted) {
        let (kind, tif) = (cell.shape.word(), cell.tif.tif_word());
        if !orders.kinds.contains(&kind) {
            orders.kinds.push(kind);
        }
        if !orders.tifs.contains(&tif) {
            orders.tifs.push(tif);
        }
    }
    orders.kinds.extend([
        OrderWord::Bracket,
        OrderWord::Oto,
        OrderWord::Oco,
        OrderWord::MultiBracket,
    ]);
    orders
}

/// The shape of an exec, with prices erased; a shape Alpaca has no order type
/// for is refused by name.
fn shape_of(exec: &Exec) -> Result<Shape, BrokerageError> {
    Ok(match exec {
        Exec::Market => Shape::Market,
        Exec::Limit(_) => Shape::Limit,
        Exec::Stop(_) => Shape::Stop,
        Exec::StopLimit { .. } => Shape::StopLimit,
        Exec::Moc => Shape::Moc,
        Exec::Moo => Shape::Moo,
        Exec::TrailingStop(_) => Shape::TrailingStop,
        Exec::Loo(_) => Shape::Loo,
        Exec::Loc(_) => Shape::Loc,
        Exec::TrailingStopLimit { .. }
        | Exec::Mit(_)
        | Exec::Lit { .. }
        | Exec::Mtl
        | Exec::Auction(_)
        | Exec::Vol { .. } => return Err(unsent_exec(exec)),
    })
}

fn unsent_exec(exec: &Exec) -> BrokerageError {
    BrokerageError::unsent(BROKER_ID, exec.order_word().wire())
}

/// The refusal for a kind no builder here takes, or `None` for one that is
/// Alpaca's to send.
pub(super) fn unsent_kind(kind: &OrderKind) -> Option<BrokerageError> {
    let unsent = |shape: &str| Some(BrokerageError::unsent(BROKER_ID, shape));
    match (kind, kind.class()) {
        (OrderKind::Spread { .. }, InstrumentClass::Option) => None,
        (OrderKind::Spread { .. }, _) => unsent("future_spread"),
        (_, InstrumentClass::Future) => unsent("future"),
        (_, InstrumentClass::FutureOption) => unsent("future_option"),
        (_, InstrumentClass::Forex | InstrumentClass::Index) => unsent(kind.class().wire()),
        (OrderKind::Order { exits, .. }, _) if exits.len() > 1 => {
            unsent(OrderWord::MultiBracket.wire())
        }
        (
            OrderKind::Order { exits, .. },
            class @ (InstrumentClass::Option | InstrumentClass::Crypto),
        ) if !exits.is_empty() => unsent(&format!("{} {}", class.wire(), kind.word().wire())),
        (OrderKind::Order { .. }, _) => None,
    }
}

/// The [`LEGALITY`] cell for `(shape, tif)`. Total by construction -- the table
/// carries all 36 combinations and a test pins that -- so `None` is unreachable;
/// it is still returned rather than panicked on, because this is the money path
/// and an unreachable panic is still a panic.
fn legality_cell(shape: Shape, tif: Tif) -> Option<&'static TifCell> {
    LEGALITY.iter().find(|c| c.shape == shape && c.tif == tif)
}

/// Alpaca's `time_in_force` spelling for a CONTINUOUS-market TIF. Never used for
/// an auction exec: `Moc`/`Moo` own the `cls`/`opg` spellings outright (auction participation is a shape, not a duration), and the auction arms name
/// those literals directly rather than routing through here.
fn tif_wire(tif: Tif) -> Result<&'static str, BrokerageError> {
    match tif {
        Tif::Day => Ok("day"),
        Tif::Gtc => Ok("gtc"),
        Tif::Ioc => Ok("ioc"),
        Tif::Fok => Ok("fok"),
        Tif::Gtd(_)
        | Tif::Dtc
        | Tif::Gtx
        | Tif::Minutes
        | Tif::EndOfWeek
        | Tif::EndOfMonth
        | Tif::NextEndOfMonth => Err(BrokerageError::unsent(
            BROKER_ID,
            &format!("tif {}", tif.word()),
        )),
    }
}

/// The refusal message for an unpermitted [`LEGALITY`] cell. Each kind of evidence
/// produces its OWN message, because "why this cell is refused" differs in kind:
/// a vendor frame quotes the vendor, and a modelling rule quotes the rule.
fn refusal_for(intent: &OrderIntent, cell: &TifCell) -> String {
    let TifCell {
        shape,
        tif,
        evidence,
        ..
    } = cell;
    match evidence {
        Evidence::AuctionShapeRule => format!(
            "Alpaca order {} is an auction exec ({shape:?}) stamped tif={tif:?} -- auction \
             participation is a SHAPE in this model, not a duration, so the only TIF an auction \
             exec may carry is Tif::Day and the serializer alone owns the cls|opg wire mapping. \
             Refused rather than ignored: a silently-dropped TIF is dead data that reads as \
             meaningful",
            intent.intent_id,
        ),
        Evidence::Captured | Evidence::CapturedSessionConditional => {
            format!(
                "Alpaca order {} has shape={shape:?} tif={tif:?}, which Alpaca refuses -- see the \
                 captured reject frame",
                intent.intent_id,
            )
        }
        Evidence::DeployedAuctionWire => format!(
            "Alpaca order {} has shape={shape:?} tif={tif:?}, refused by the deployed auction \
             wire contract",
            intent.intent_id,
        ),
    }
}

/// A price bound for the wire: positive, and `normalize()`d so a `Decimal`
/// carrying trailing zeros (`100.5000`) goes on the wire as `100.5` rather than
/// in whatever shape the caller happened to construct it.
///
/// A non-positive price is a VALUE error (`OrderRejected`), not a shape error --
/// the shape is one this adapter sends; the number inside it is bad. NOT rounded
/// to a tick: no source in this repo establishes Alpaca's sub-penny rule, so
/// inventing one here would be a fitted guard. Alpaca's own rejection is the
/// authority and surfaces as `OrderRejected` from the POST.
fn positive_price(
    intent: &OrderIntent,
    px: Decimal,
    label: &str,
) -> Result<String, BrokerageError> {
    if px <= Decimal::ZERO {
        return Err(BrokerageError::OrderRejected(format!(
            "Alpaca order {} carries {label} {px} -- a {label} must be positive",
            intent.intent_id,
        )));
    }
    Ok(px.normalize().to_string())
}

/// The wire quantity of a simple order: positive, sent as spelled. A fractional
/// quantity goes to the venue, whose own refusal (fractional is `day` only) is
/// the authority.
fn positive_qty(intent: &OrderIntent, qty: Decimal) -> Result<String, BrokerageError> {
    if qty <= Decimal::ZERO {
        return Err(BrokerageError::OrderRejected(format!(
            "Alpaca order {} quantity must be positive, was {qty}",
            intent.intent_id,
        )));
    }
    Ok(qty.normalize().to_string())
}

/// The wire quantity of a protective group: positive, whole shares. A
/// fractional BRACKET is undocumented at the vendor and no frame has measured one.
fn whole_positive_qty(intent: &OrderIntent, qty: Decimal) -> Result<String, BrokerageError> {
    let qty_str = positive_qty(intent, qty)?;
    if !qty.fract().is_zero() {
        return Err(BrokerageError::OrderRejected(format!(
            "Alpaca order {} is a protective group, whose quantity must be whole shares, was \
             {qty}",
            intent.intent_id,
        )));
    }
    Ok(qty_str)
}

/// The three protective GROUP kinds, flattened into the one shape they share. A
/// bracket and an OTO have an entry (`Some`), an OCO is exit-only on an
/// already-owned position (`None`), which selects the wire `type`; an OTO is a
/// bracket with no take-profit. Written as one builder rather than three because
/// every other rule -- TIF envelope, price checks, quantity, leg emission -- is
/// identical, and Alpaca documents the OCO legs as working "exactly the same way
/// as the two legs of bracket orders".
struct ProtectiveGroup<'a> {
    order_class: &'static str,
    symbol: &'a str,
    side: Side,
    qty: Decimal,
    /// `Some` = bracket/OTO (this is the ENTRY exec); `None` = OCO.
    entry: Option<&'a Exec>,
    tif: Tif,
    /// The bracket's/OTO's, as asked; an OCO has no session to ask for.
    extended_hours: bool,
    /// `None` only for an OTO.
    take_profit: Option<Decimal>,
    stop: &'a Stop,
}

/// The vendor's TIF envelope for a protective group, verbatim from
/// `https://docs.alpaca.markets/us/docs/orders-at-alpaca` (fetched 2026-09-01).
const GROUP_TIF_VENDOR_ENVELOPE: &str = "time_in_force must be day or gtc";

/// Serialize a bracket / OTO / OCO group into its single POST body.
///
/// **Nothing on this path is backed by a captured frame.** No probe this crate
/// has ever run sent `order_class`, so every rule below but the entry types is
/// the vendor's DOC speaking, not a measurement, and the refusals say so rather
/// than citing a fixture that does not exist. The lifecycle drill
/// (`engine/crates/taji-open/tests/lifecycle_drill.rs`, steps 1b/3b)
/// is the measurement, and until it has run green the acceptance of this body is
/// UNMEASURED.
///
/// Rules applied, documented at that page (2026-09-01) unless marked measured:
/// - `time_in_force` must be `day` or `gtc`.
/// - A bracket entry is `market`, `limit`, `stop` or `stop_limit`: measured
///   2026-11-24 on paper, a `type=stop` and a `type=stop_limit` bracket each
///   answered 200 `accepted` with legs `[limit held, stop held]`. An auction
///   entry carries a cls/opg TIF the group's day|gtc envelope forbids.
/// - An OCO's `type` "must always be `limit`", and it carries no top-level
///   `limit_price` -- the take-profit leg's price is the limit.
/// - Both `take_profit.limit_price` and `stop_loss.stop_price` must be present;
///   a `stop_loss.limit_price` makes that leg a stop-limit. An OTO carries
///   `stop_loss` alone (vendor text, not measured).
///
/// Deliberately NOT enforced here, for the reason the `Limit` precedent already
/// states: no take-profit-above-stop relation check, no $0.01 base-price
/// threshold check, no OCO position/`qty_available` check. The venue enforces
/// share availability and price relations, and a fabricated local guard is the
/// fitted-guard anti-pattern -- it would refuse orders Alpaca accepts and drift
/// silently when the vendor rule moves.
fn build_protective_group(
    intent: &OrderIntent,
    group: ProtectiveGroup<'_>,
    client_order_id: String,
) -> Result<AlpacaOrderRequest, BrokerageError> {
    let ProtectiveGroup {
        order_class,
        symbol,
        side,
        qty,
        entry,
        tif,
        extended_hours,
        take_profit,
        stop,
    } = group;

    let time_in_force = tif_wire(tif)?;
    if !matches!(tif, Tif::Day | Tif::Gtc) {
        return Err(BrokerageError::Unsupported(format!(
            "Alpaca order {} is an order_class={order_class} group stamped tif={tif:?} -- \
             Alpaca's own words, docs.alpaca.markets/us/docs/orders-at-alpaca fetched \
             2026-09-01: {GROUP_TIF_VENDOR_ENVELOPE:?}. DOCUMENTED, not measured: no probe \
             has ever sent order_class, so there is no captured frame to cite",
            intent.intent_id,
        )));
    }

    // `type` + the top-level `limit_price` and `stop_price`, which exist only
    // for an entry.
    let (order_type, limit_price, stop_price) = match entry {
        // OCO: exit-only, so there is no entry to type. Alpaca: the `type`
        // parameter "must always be limit", and the example body carries no
        // top-level `limit_price` -- the take-profit leg's price is the limit.
        None => ("limit", None, None),
        Some(Exec::Market) => ("market", None, None),
        Some(Exec::Limit(px)) => (
            "limit",
            Some(positive_price(intent, *px, "entry limit price")?),
            None,
        ),
        Some(Exec::Stop(px)) => (
            "stop",
            None,
            Some(positive_price(intent, *px, "entry stop price")?),
        ),
        Some(Exec::StopLimit { stop, limit }) => (
            "stop_limit",
            Some(positive_price(intent, *limit, "entry limit price")?),
            Some(positive_price(intent, *stop, "entry stop price")?),
        ),
        Some(other) => {
            return Err(BrokerageError::Unsupported(format!(
                "Alpaca order {} is an order_class={order_class} group whose entry is {other:?} \
                 -- a bracket entry is market, limit, stop or stop_limit at Alpaca (measured \
                 2026-11-24 on paper); an auction exec carries a cls/opg TIF the group's own \
                 day|gtc envelope forbids",
                intent.intent_id,
            )));
        }
    };

    let take_profit = take_profit
        .map(|px| {
            positive_price(intent, px, "take-profit limit price")
                .map(|limit_price| TakeProfitLeg { limit_price })
        })
        .transpose()?;
    let stop_loss = StopLossLeg {
        stop_price: positive_price(intent, stop.price, "stop-loss stop price")?,
        limit_price: stop
            .limit
            .map(|px| positive_price(intent, px, "stop-loss limit price"))
            .transpose()?,
    };

    Ok(AlpacaOrderRequest {
        symbol: symbol.to_string(),
        qty: Some(whole_positive_qty(intent, qty)?),
        notional: None,
        side: side_wire(side).to_string(),
        order_type: order_type.to_string(),
        time_in_force: time_in_force.to_string(),
        client_order_id,
        position_intent: None,
        trail_price: None,
        trail_percent: None,
        limit_price,
        // Sent as asked. Alpaca, verbatim: "Extended hours are not supported.
        // extended_hours must be false or omitted" -- and its 403 40310000 is
        // the caller's failed request, not a refusal this adapter invents.
        extended_hours: extended_hours.then_some(true),
        // The exit's stop lives in `stop_loss`; the top level is the entry's.
        stop_price,
        order_class: Some(order_class.to_string()),
        take_profit,
        stop_loss: Some(stop_loss),
    })
}

/// Alpaca's `side` spelling. Exhaustive `Buy`/`Sell` -- there is no "sideless"
/// shape at the type level.
fn side_wire(side: Side) -> &'static str {
    match side {
        Side::Buy => "buy",
        Side::Sell => "sell",
    }
}

/// THE sign rule. Alpaca prices an mleg by signed net: negative = the account
/// RECEIVES (credit), positive = the account PAYS (debit). Measured 2026-09-03:
/// a credit open sent a negative price and filled at a negative `filled_avg_price`.
///
/// `NetPrice` is a positive magnitude plus a direction tag (`OrderIntent::validate`
/// rejects a non-positive amount), so the sign is ARITHMETIC here, never string
/// concatenation -- inverting it is the money-losing failure mode.
fn mleg_limit_price(net: &NetPrice) -> Result<String, BrokerageError> {
    match net {
        NetPrice::Credit(amount) => Ok((-*amount).normalize().to_string()),
        NetPrice::Debit(amount) => Ok(amount.normalize().to_string()),
        // A "0" mleg limit has never been sent to Alpaca from here, so there is
        // no measured answer to what the venue does with it.
        NetPrice::Even => Err(BrokerageError::Unsupported(
            "Alpaca mleg orders carry a SIGNED net limit price and NetPrice::Even would send \
             \"0\", a shape no capture from this account has ever exercised -- refusing rather \
             than guessing what the venue does with a zero-net combo"
                .to_string(),
        )),
    }
}

/// Alpaca's unpadded 19-char OCC spelling: root + `YYMMDD` + `C|P` + strike x 1000
/// zero-padded to 8 (`SPXW260903P07640000`, measured 2026-09-03). `root` is the
/// chain symbol VERBATIM -- `SPXW` for the PM-settled weekly, not `SPX` -- and
/// comes from [`occ_root`], never from the intent's gate underlying.
///
/// Alpaca-specific and deliberately not generalized: another venue's spelling
/// (TradeStation's is 21 bytes) belongs in its own function in its own adapter,
/// not behind a shared abstraction over this one.
pub fn occ_symbol(
    root: &str,
    expiry: jiff::civil::Date,
    right: OptionRight,
    strike: Decimal,
) -> Result<String, BrokerageError> {
    if root.is_empty()
        || !root
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return Err(BrokerageError::Unsupported(format!(
            "OCC root {root:?} is not an Alpaca chain symbol -- expected a non-empty [A-Z0-9] \
             root such as \"SPXW\""
        )));
    }
    let scaled = strike * Decimal::from(1000);
    if scaled.is_sign_negative()
        || !scaled.fract().is_zero()
        || scaled >= Decimal::from(100_000_000)
    {
        return Err(BrokerageError::Unsupported(format!(
            "OCC strike {strike} does not encode: strike x 1000 must be a whole number in \
             0..100000000 (Alpaca's 8-digit strike field)"
        )));
    }
    let right_char = match right {
        OptionRight::Call => 'C',
        OptionRight::Put => 'P',
    };
    let strike_field = scaled.normalize().to_string();
    Ok(format!(
        "{root}{}{right_char}{strike_field:0>8}",
        expiry.strftime("%y%m%d")
    ))
}

/// Alpaca's `position_intent` spelling for one leg.
fn position_intent_wire(side: Side, effect: PositionIntentEffect) -> &'static str {
    match (side, effect) {
        (Side::Buy, PositionIntentEffect::Open) => "buy_to_open",
        (Side::Buy, PositionIntentEffect::Close) => "buy_to_close",
        (Side::Sell, PositionIntentEffect::Open) => "sell_to_open",
        (Side::Sell, PositionIntentEffect::Close) => "sell_to_close",
    }
}

/// Translate an option `OrderKind::Spread` into the one `order_class=mleg` POST
/// body the venue accepted and filled on 2026-09-03.
///
/// Only the MEASURED envelope is sendable: `type=limit`, `time_in_force=day`, a
/// whole-contract `qty`, and a signed net limit. Everything else is a loud `Err`
/// rather than a guess -- no probe from this account has exercised a non-`day`
/// mleg, a market mleg, or a zero-net combo.
///
/// Each leg is spelled with its own [`occ_root`], since a spread on one underlying
/// may mix series (`SPX` settles in the morning, `SPXW` in the afternoon); an
/// adjusted or mini root is refused.
///
/// # Errors
/// `BrokerageError::Unsupported` for a shape this adapter does not send (a
/// kind other than an option spread, a non-`Day` TIF, `NetPrice::Even`, an unencodable
/// strike, or a leg with no OCC series root) and `BrokerageError::OrderRejected` for an
/// otherwise-correct shape carrying a bad VALUE (a fractional contract quantity)
/// -- the same split `build_alpaca_order` uses.
pub fn build_alpaca_mleg_order(
    intent: &OrderIntent,
    client_order_id: String,
) -> Result<AlpacaMlegOrderRequest, BrokerageError> {
    let OrderKind::Spread {
        legs,
        qty,
        net,
        tif,
        session,
        ..
    } = &intent.kind
    else {
        return Err(BrokerageError::Unsupported(format!(
            "Alpaca mleg translator only sends option spreads; got {:?}",
            intent.kind
        )));
    };
    if !session.is_regular() {
        return Err(BrokerageError::unsent(
            BROKER_ID,
            &format!("option session {}", session.wire()),
        ));
    }

    if *tif != Tif::Day {
        return Err(BrokerageError::Unsupported(format!(
            "Alpaca order {} is an order_class=mleg combo stamped tif={tif:?} -- only \
             time_in_force=day is measured for mleg, and a TIF \
             this adapter has never sent is refused rather than guessed",
            intent.intent_id,
        )));
    }

    // Contracts are whole. Same error variant the equity path uses for a
    // fractional share qty: the shape is one this adapter sends, the number
    // inside it is bad.
    if !qty.fract().is_zero() {
        return Err(BrokerageError::OrderRejected(format!(
            "Alpaca order {} quantity must be whole contracts, was {qty}",
            intent.intent_id,
        )));
    }

    // `validate()` has already bounded legs to 1..=4 with every ratio >= 1.
    let wire_legs = legs
        .iter()
        .map(|leg| {
            let Instrument::Option {
                root,
                expiry,
                strike,
                right,
            } = &leg.instrument
            else {
                return Err(BrokerageError::Unsupported(format!(
                    "Alpaca mleg leg {} is not an option",
                    leg.instrument.id()
                )));
            };
            let root = occ_root(root).ok_or_else(|| {
                BrokerageError::Unsupported(format!(
                    "Alpaca order {} has a leg on {root:?}, which has no OCC series root (a \
                     digit marks an adjusted or mini contract); refusing rather than guessing",
                    intent.intent_id
                ))
            })?;
            Ok(AlpacaMlegLeg {
                symbol: occ_symbol(root, *expiry, *right, *strike)?,
                ratio_qty: leg.ratio.to_string(),
                side: side_wire(leg.side).to_string(),
                position_intent: position_intent_wire(
                    leg.side,
                    leg.effect.unwrap_or(PositionIntentEffect::Open),
                )
                .to_string(),
            })
        })
        .collect::<Result<Vec<_>, BrokerageError>>()?;

    Ok(AlpacaMlegOrderRequest {
        order_class: "mleg".to_string(),
        qty: qty.normalize().to_string(),
        order_type: "limit".to_string(),
        limit_price: mleg_limit_price(net)?,
        time_in_force: "day".to_string(),
        client_order_id,
        legs: wire_legs,
    })
}

/// Translates an `OrderIntent` into an Alpaca auction-market request.
///
/// `client_order_id` is derived by the caller (`broker::coid_of`) and passed in
/// verbatim -- this module owns only the order-SHAPE translation, not the id
/// derivation.
///
/// # Errors
/// Returns `BrokerageError::Unsupported` for a combination this adapter does not
/// send (a non-`Equity` `OrderKind`, a `(shape, tif)` cell [`LEGALITY`] refuses, or
/// `extended_hours: true` on anything but a `Limit`) and
/// `BrokerageError::OrderRejected` for an
/// otherwise-correct shape with a bad VALUE (non-positive or fractional quantity, a
/// non-positive limit price) -- mirroring the `Unsupported`-for-shape /
/// `OrderRejected`-for-value split `RhFuturesBroker::place_impl` already established
/// in this workspace.
pub fn build_alpaca_order(
    intent: &OrderIntent,
    client_order_id: String,
) -> Result<AlpacaOrderRequest, BrokerageError> {
    // A protective GROUP takes its own path: one POST whose `order_class`
    // makes the venue mint the child legs. It shares no wire field layout with
    // a simple order beyond symbol/side/qty, and consults no LEGALITY cell --
    // the matrix's axes are the standalone `Exec` shapes, and no captured frame
    // for `order_class` exists at all.
    if let Some(oca) = intent
        .kind
        .tranches()
        .iter()
        .map(|t| t.oca)
        .find(|oca| !oca.is_cancel())
    {
        return Err(BrokerageError::unsent(
            BROKER_ID,
            &format!("oca {}", oca.wire()),
        ));
    }
    if let Some(refusal) = unsent_kind(&intent.kind) {
        return Err(refusal);
    }
    if let OrderKind::Order {
        instrument: Instrument::Equity { symbol },
        side,
        qty,
        entry,
        exits,
        tif,
        session,
        ..
    } = &intent.kind
        && let [exit] = exits.as_slice()
    {
        let order_class = match (entry, exit.take) {
            (Some(_), Some(_)) => "bracket",
            (Some(_), None) => "oto",
            (None, Some(_)) => "oco",
            (None, None) => return Err(BrokerageError::unsent(BROKER_ID, "oco without a take")),
        };
        return build_protective_group(
            intent,
            ProtectiveGroup {
                order_class,
                symbol,
                side: *side,
                qty: *qty,
                entry: entry.as_ref(),
                tif: *tif,
                extended_hours: entry.is_some() && !session.is_regular(),
                take_profit: exit.take,
                stop: &exit.stop,
            },
            client_order_id,
        );
    }
    if matches!(
        intent.kind.class(),
        InstrumentClass::Option | InstrumentClass::Crypto
    ) {
        return build_plain_order(intent, client_order_id);
    }
    if intent.kind.constraints().is_some() {
        return Err(BrokerageError::unsent(BROKER_ID, "constraints"));
    }
    let OrderKind::Order {
        instrument: Instrument::Equity { symbol },
        side,
        qty,
        entry: Some(exec),
        tif,
        session,
        notional,
        effect,
        ..
    } = &intent.kind
    else {
        return Err(BrokerageError::Unsupported(format!(
            "build_alpaca_order sends equity, single-leg option and crypto orders; got {:?}",
            intent.kind
        )));
    };

    // --- (shape x tif): the MEASURED legality matrix, not a policy ---
    //
    // Checked BEFORE the exec mapping so a TIF refusal is reported as a TIF refusal
    // regardless of exec, and so the arms below can name the wire TIF knowing the
    // cell is permitted (`LEGALITY`).
    let shape = shape_of(exec)?;
    let wire_tif = tif_wire(*tif)?;
    let Some(cell) = legality_cell(shape, *tif) else {
        return Err(BrokerageError::Unsupported(format!(
            "Alpaca order {} has shape={shape:?} tif={tif:?}, which the legality matrix does not \
             cover -- LEGALITY is meant to be total over every (shape, tif) pair; this is an \
             adapter bug, not a caller bug",
            intent.intent_id,
        )));
    };
    if !cell.permitted {
        return Err(BrokerageError::Unsupported(refusal_for(intent, cell)));
    }

    // --- exec -> (Alpaca order type, time_in_force, limit_price) ---
    //
    // Auction orders are `type=market` carrying an auction TIF -- Alpaca has no
    // distinct auction ORDER TYPE (module doc), and the auction cells above have
    // already established `tif == Day`, so the auction wire is byte-identical to
    // what it has always been. The two continuous shapes carry the intent's own TIF.
    let mut stop_price: Option<String> = None;
    let (mut trail_price, mut trail_percent) = (None, None);
    let (order_type, time_in_force, limit_price) = match exec {
        Exec::Moc => ("market", "cls", None),
        Exec::Moo => ("market", "opg", None),
        Exec::Loo(px) => (
            "limit",
            "opg",
            Some(positive_price(intent, *px, "limit price")?),
        ),
        Exec::Loc(px) => (
            "limit",
            "cls",
            Some(positive_price(intent, *px, "limit price")?),
        ),
        Exec::TrailingStop(Trail::Amount(px)) => {
            trail_price = Some(positive_price(intent, *px, "trail price")?);
            ("trailing_stop", wire_tif, None)
        }
        Exec::TrailingStop(Trail::Percent(pct)) => {
            trail_percent = Some(positive_price(intent, *pct, "trail percent")?);
            ("trailing_stop", wire_tif, None)
        }
        Exec::Market => ("market", wire_tif, None),
        // The standalone resting protectives. `stop_price` is the trigger;
        // `stop_limit` additionally rests as a limit once triggered. Prices are
        // VALUE-checked (`OrderRejected`) and normalized exactly as `Limit`'s
        // is, and for the same reason: no source in this repo establishes
        // Alpaca's sub-penny rule, so rounding one here would be a fitted guard.
        // No stop-vs-market price-RELATION check either -- the venue's own
        // rejection is the authority.
        Exec::Stop(px) => {
            stop_price = Some(positive_price(intent, *px, "stop price")?);
            ("stop", wire_tif, None)
        }
        Exec::StopLimit { stop, limit } => {
            stop_price = Some(positive_price(intent, *stop, "stop price")?);
            (
                "stop_limit",
                wire_tif,
                Some(positive_price(intent, *limit, "limit price")?),
            )
        }
        // A VALUE error, not a shape error: `Limit` is a shape this adapter sends;
        // a non-positive price is a bad number inside it. Alpaca requires
        // `limit_price` on `type=limit`.
        Exec::Limit(px) => (
            "limit",
            wire_tif,
            Some(positive_price(intent, *px, "limit price")?),
        ),
        Exec::TrailingStop(Trail::Ticks(_)) => {
            return Err(BrokerageError::unsent(BROKER_ID, "a trail in ticks"));
        }
        Exec::TrailingStopLimit { .. }
        | Exec::Mit(_)
        | Exec::Lit { .. }
        | Exec::Mtl
        | Exec::Auction(_)
        | Exec::Vol { .. } => return Err(unsent_exec(exec)),
    };

    // --- extended_hours: legal ONLY on a limit (Alpaca constraint, NOT policy) ---
    //
    // Verbatim, https://docs.alpaca.markets/us/docs/orders-at-alpaca (2026-08-20):
    // "Only limit orders with time_in_force set to day or gtc orders are accepted as
    // extended hours eligible." `cls`/`opg` ARE time-in-force values, so
    // `extended_hours` + an auction exec is not merely unsupported here -- it is
    // uninterpretable at the vendor. Only the SHAPE half is refused here: a
    // `Limit` stamped `ioc`/`fok` is sent as asked and the vendor's own refusal
    // comes back as the caller's failed request.
    // Alpaca's one flag covers the `24h` session too (`Flag::H24`).
    let extended_hours = if !session.is_regular() {
        if shape == Shape::TrailingStop {
            return Err(BrokerageError::Unsupported(format!(
                "Alpaca order {} requested extended_hours=true on a trailing stop -- Alpaca's own \
                 words, measured: {TRAILING_STOP_EXTENDED_HOURS:?}",
                intent.intent_id,
            )));
        }
        if shape != Shape::Limit {
            return Err(BrokerageError::Unsupported(format!(
                "Alpaca order {} requested extended_hours=true with exec={exec:?} -- Alpaca's own \
                 words, measured: {EXTENDED_HOURS_VENDOR_ENVELOPE:?}, \
                 so an auction, market or \
                 stop-family exec cannot be extended-hours",
                intent.intent_id,
            )));
        }
        Some(true)
    } else {
        // Omitted from the JSON entirely, never an explicit `false` -- see
        // `AlpacaOrderRequest`.
        None
    };

    // Dollars replace shares on the wire; `validate()` has already refused both.
    let (qty, notional) = match notional {
        Some(dollars) => (None, Some(dollars.normalize().to_string())),
        None => (Some(positive_qty(intent, *qty)?), None),
    };

    Ok(AlpacaOrderRequest {
        symbol: symbol.clone(),
        qty,
        notional,
        side: side_wire(*side).to_string(),
        order_type: order_type.to_string(),
        time_in_force: time_in_force.to_string(),
        client_order_id,
        position_intent: effect.map(|e| position_intent_wire(*side, e).to_string()),
        trail_price,
        trail_percent,
        limit_price,
        extended_hours,
        stop_price,
        // A simple order sends no `order_class` key at all (see the field doc).
        order_class: None,
        take_profit: None,
        stop_loss: None,
    })
}

/// A single-leg option or a crypto order: `type` market|limit|stop|stop_limit
/// off [`Exec`], no `order_class`. Option `symbol` is the OCC contract
/// (`CreateOrderRequest.symbol`), rooted by [`occ_root`] where the underlying
/// has a row there and by the underlying itself otherwise; `side` and
/// `position_intent` are the leg's. A crypto `symbol` is the pair as spelled
/// (`BTC/USD`, docs.alpaca.markets/docs/crypto-trading).
///
/// TIFs are the vendor's per class: option `day|gtc`
/// (docs.alpaca.markets/docs/options-trading-overview), crypto `gtc|ioc` and no
/// plain stop (…/crypto-trading); anything else is refused unsent. Crypto's
/// $10 floor (403 `cost basis must be >= minimal amount of order 10`) is the
/// venue's to answer.
fn build_plain_order(
    intent: &OrderIntent,
    client_order_id: String,
) -> Result<AlpacaOrderRequest, BrokerageError> {
    let OrderKind::Order {
        instrument,
        side,
        qty,
        entry: Some(exec),
        tif,
        session,
        notional,
        ..
    } = &intent.kind
    else {
        return Err(BrokerageError::Unsupported(format!(
            "build_plain_order takes a single-leg option or crypto; got {:?}",
            intent.kind
        )));
    };
    let (symbol, position_intent) = match instrument {
        Instrument::Option {
            root: underlying,
            expiry,
            strike,
            right,
        } => {
            if !session.is_regular() {
                return Err(BrokerageError::unsent(
                    BROKER_ID,
                    &format!("option session {}", session.wire()),
                ));
            }
            if !matches!(tif, Tif::Day | Tif::Gtc) {
                return Err(BrokerageError::unsent(
                    BROKER_ID,
                    &format!("option tif {}", tif.word()),
                ));
            }
            if !qty.fract().is_zero() {
                return Err(BrokerageError::OrderRejected(format!(
                    "Alpaca order {} quantity must be whole contracts, was {qty}",
                    intent.intent_id,
                )));
            }
            let root = occ_root(underlying).unwrap_or(underlying);
            (
                occ_symbol(root, *expiry, *right, *strike)?,
                Some(position_intent_wire(*side, intent.kind.option_effect()).to_string()),
            )
        }
        Instrument::Crypto { pair } => {
            if !matches!(tif, Tif::Gtc | Tif::Ioc) {
                return Err(BrokerageError::unsent(
                    BROKER_ID,
                    &format!("crypto tif {}", tif.word()),
                ));
            }
            if matches!(exec, Exec::Stop(_)) {
                return Err(BrokerageError::unsent(BROKER_ID, "crypto stop"));
            }
            // Measured 2026-09-23 on paper: 422 `stop_limit orders only support
            // DAY or GTC time_in_force`.
            if matches!((exec, tif), (Exec::StopLimit { .. }, Tif::Ioc)) {
                return Err(BrokerageError::unsent(BROKER_ID, "crypto stop_limit ioc"));
            }
            (pair.clone(), None)
        }
        other => {
            return Err(BrokerageError::Unsupported(format!(
                "build_plain_order takes a single-leg option or crypto; got {other:?}"
            )));
        }
    };
    let (side, qty, tif) = (*side, *qty, *tif);
    // An option's notional is refused by `validate()`; a crypto's is sent.
    let notional = *notional;
    let (mut limit_price, mut stop_price) = (None, None);
    let order_type = match exec {
        Exec::Market => "market",
        Exec::Limit(px) => {
            limit_price = Some(positive_price(intent, *px, "limit price")?);
            "limit"
        }
        Exec::Stop(px) => {
            stop_price = Some(positive_price(intent, *px, "stop price")?);
            "stop"
        }
        Exec::StopLimit { stop, limit } => {
            stop_price = Some(positive_price(intent, *stop, "stop price")?);
            limit_price = Some(positive_price(intent, *limit, "limit price")?);
            "stop_limit"
        }
        Exec::TrailingStop(_) => {
            return Err(BrokerageError::unsent(BROKER_ID, "trailing stop"));
        }
        Exec::Moc
        | Exec::Moo
        | Exec::Loo(_)
        | Exec::Loc(_)
        | Exec::TrailingStopLimit { .. }
        | Exec::Mit(_)
        | Exec::Lit { .. }
        | Exec::Mtl
        | Exec::Auction(_)
        | Exec::Vol { .. } => return Err(unsent_exec(exec)),
    };
    let (qty, notional) = match notional {
        Some(dollars) => (None, Some(dollars.normalize().to_string())),
        None => (Some(positive_qty(intent, qty)?), None),
    };
    Ok(AlpacaOrderRequest {
        symbol,
        qty,
        notional,
        side: side_wire(side).to_string(),
        order_type: order_type.to_string(),
        time_in_force: tif_wire(tif)?.to_string(),
        client_order_id,
        position_intent,
        trail_price: None,
        trail_percent: None,
        limit_price,
        extended_hours: None,
        stop_price,
        order_class: None,
        take_profit: None,
        stop_loss: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use taji_plugin::vendor::brokerage::EquitySession;
    use taji_plugin::vendor::brokerage::intent::{
        Instrument, Leg, OcaMode, OrderSource, Side, Stop, Tranche,
    };

    fn equity_intent(
        symbol: &str,
        side: Side,
        qty: Decimal,
        exec: Exec,
        tif: Tif,
        session: EquitySession,
    ) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "alpaca-acct-1".to_string(),
            source: OrderSource::Seat("strategy".to_string()),
            ref_price: Decimal::new(15000, 2),
            ref_price_asof: "2026-07-06T20:58:00Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.to_string(),
                },
                side,
                qty,
                entry: Some(exec),
                exits: vec![],
                tif,
                session,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    #[test]
    fn moc_buy_serializes_exactly() {
        let intent = equity_intent(
            "AAPL",
            Side::Buy,
            Decimal::from(37),
            Exec::Moc,
            Tif::Day,
            EquitySession::Regular,
        );
        let req = build_alpaca_order(
            &intent,
            "taji-00000003-0000-4000-8000-000000000003".to_string(),
        )
        .expect("MOC buy must translate");
        let value = serde_json::to_value(&req).unwrap();
        assert_eq!(
            value,
            json!({
                "symbol": "AAPL",
                "qty": "37",
                "side": "buy",
                "type": "market",
                "time_in_force": "cls",
                "client_order_id": "taji-00000003-0000-4000-8000-000000000003",
            })
        );
    }

    #[test]
    fn moo_sell_serializes_exactly() {
        let intent = equity_intent(
            "MSFT",
            Side::Sell,
            Decimal::from(5),
            Exec::Moo,
            Tif::Day,
            EquitySession::Regular,
        );
        let req = build_alpaca_order(
            &intent,
            "taji-00000004-0000-4000-8000-000000000004".to_string(),
        )
        .expect("MOO sell must translate");
        let value = serde_json::to_value(&req).unwrap();
        assert_eq!(
            value,
            json!({
                "symbol": "MSFT",
                "qty": "5",
                "side": "sell",
                "type": "market",
                "time_in_force": "opg",
                "client_order_id": "taji-00000004-0000-4000-8000-000000000004",
            })
        );
    }

    /// A market order is never silently coerced into something else: the exact
    /// wire body is pinned. This is the market-on-open sweep leg -- the backstop
    /// beneath the MOO flatten -- so `time_in_force` MUST be `day` and
    /// there must be no `limit_price` and no `extended_hours` key at all.
    #[test]
    fn market_sell_serializes_exactly_and_carries_no_optional_keys() {
        let intent = equity_intent(
            "AAPL",
            Side::Sell,
            Decimal::from(10),
            Exec::Market,
            Tif::Day,
            EquitySession::Regular,
        );
        let req = build_alpaca_order(
            &intent,
            "taji-00000005-0000-4000-8000-000000000005".to_string(),
        )
        .expect("a MARKET sell must translate -- this is the opg sweep leg");
        let value = serde_json::to_value(&req).unwrap();
        assert_eq!(
            value,
            json!({
                "symbol": "AAPL",
                "qty": "10",
                "side": "sell",
                "type": "market",
                "time_in_force": "day",
                "client_order_id": "taji-00000005-0000-4000-8000-000000000005",
            })
        );
    }

    /// A limit's contract is pinned by the exact body, as its sibling above.
    ///
    /// `limit_price` is present and `extended_hours` is still ABSENT -- a limit is
    /// not implicitly an extended-hours order, and a caller that wants one must ask.
    #[test]
    fn limit_buy_serializes_exactly_with_its_price_and_no_extended_hours() {
        let intent = equity_intent(
            "AAPL",
            Side::Buy,
            Decimal::from(10),
            Exec::Limit(Decimal::new(10000, 2)),
            Tif::Day,
            EquitySession::Regular,
        );
        let req =
            build_alpaca_order(&intent, "c2".to_string()).expect("a LIMIT buy must translate");
        let value = serde_json::to_value(&req).unwrap();
        assert_eq!(
            value,
            json!({
                "symbol": "AAPL",
                "qty": "10",
                "side": "buy",
                "type": "limit",
                "time_in_force": "day",
                "limit_price": "100",
                "client_order_id": "c2",
            })
        );
    }

    /// The one combination Alpaca actually honours for extended hours:
    /// `type=limit` + `time_in_force=day` + `extended_hours=true`. Its one
    /// flag covers the `24h` session too.
    #[test]
    fn an_extended_hours_limit_is_the_one_legal_extended_hours_shape() {
        for session in [EquitySession::Extended, EquitySession::H24] {
            let intent = equity_intent(
                "AAPL",
                Side::Buy,
                Decimal::from(3),
                Exec::Limit(Decimal::new(12345, 2)),
                Tif::Day,
                session,
            );
            let req = build_alpaca_order(&intent, "c8".to_string())
                .expect("limit + day + extended_hours is legal at Alpaca");
            let value = serde_json::to_value(&req).unwrap();
            assert_eq!(
                value,
                json!({
                    "symbol": "AAPL",
                    "qty": "3",
                    "side": "buy",
                    "type": "limit",
                    "time_in_force": "day",
                    "limit_price": "123.45",
                    "extended_hours": true,
                    "client_order_id": "c8",
                }),
                "{session:?}"
            );
        }
    }

    /// A limit price with trailing zeros normalizes rather than going on the wire in
    /// whatever shape the caller's `Decimal` happened to carry.
    #[test]
    fn a_limit_price_is_normalized_before_it_reaches_the_wire() {
        let intent = equity_intent(
            "AAPL",
            Side::Buy,
            Decimal::from(1),
            Exec::Limit(Decimal::new(1005000, 4)), // 100.5000
            Tif::Day,
            EquitySession::Regular,
        );
        let req = build_alpaca_order(&intent, "c9".to_string()).unwrap();
        assert_eq!(req.limit_price.as_deref(), Some("100.5"));
    }

    /// A VALUE error, not a shape error -- `Limit` is a shape this adapter sends, so
    /// a bad price inside it is `OrderRejected`, matching the qty guards.
    #[test]
    fn rejects_non_positive_limit_price() {
        for px in [Decimal::ZERO, Decimal::new(-100, 2)] {
            let intent = equity_intent(
                "AAPL",
                Side::Buy,
                Decimal::from(10),
                Exec::Limit(px),
                Tif::Day,
                EquitySession::Regular,
            );
            let err = build_alpaca_order(&intent, "c10".to_string()).unwrap_err();
            assert!(
                matches!(err, BrokerageError::OrderRejected(_)),
                "px={px} got {err:?}"
            );
        }
    }

    #[test]
    fn rejects_non_day_tif() {
        let intent = equity_intent(
            "AAPL",
            Side::Buy,
            Decimal::from(10),
            Exec::Moc,
            Tif::Gtc,
            EquitySession::Regular,
        );
        let err = build_alpaca_order(&intent, "c3".to_string()).unwrap_err();
        assert!(matches!(err, BrokerageError::Unsupported(_)), "got {err:?}");
    }

    /// The guard refuses `extended_hours` on exactly the combinations Alpaca cannot honour.
    ///
    /// This is the half that must never regress: `cls`/`opg` ARE time-in-force
    /// values, and Alpaca accepts extended-hours orders only as `type=limit` with
    /// `day|gtc`, so `extended_hours` on an auction exec is uninterpretable at the
    /// vendor rather than merely unsupported here. `Market` is refused for the same
    /// reason -- a market order cannot be extended-hours eligible.
    #[test]
    fn rejects_extended_hours_on_every_exec_that_is_not_a_limit() {
        for exec in [
            Exec::Moc,
            Exec::Moo,
            Exec::Loo(Decimal::new(10000, 2)),
            Exec::Loc(Decimal::new(10000, 2)),
            Exec::Market,
            Exec::Stop(Decimal::new(40000, 2)),
            Exec::StopLimit {
                stop: Decimal::new(40000, 2),
                limit: Decimal::new(40001, 2),
            },
        ] {
            let label = format!("{exec:?}");
            let intent = equity_intent(
                "AAPL",
                Side::Buy,
                Decimal::from(10),
                exec,
                Tif::Day,
                EquitySession::Extended,
            );
            let err = build_alpaca_order(&intent, "c4".to_string()).unwrap_err();
            assert!(
                matches!(err, BrokerageError::Unsupported(_)),
                "exec={label} got {err:?}"
            );
            assert!(
                err.to_string().contains(EXTENDED_HOURS_VENDOR_ENVELOPE),
                "the refusal must quote Alpaca's own measured words: {err}"
            );
        }
    }

    /// `leg`'s contract on `underlying`'s chain, as one plain option order.
    fn single(
        underlying: impl Into<String>,
        leg: Leg,
        qty: Decimal,
        exec: Exec,
        tif: Tif,
    ) -> OrderKind {
        let Instrument::Option {
            expiry,
            strike,
            right,
            ..
        } = leg.instrument
        else {
            panic!("an option leg");
        };
        OrderKind::Order {
            instrument: Instrument::Option {
                root: underlying.into(),
                expiry,
                strike,
                right,
            },
            side: leg.side,
            qty,
            entry: Some(exec),
            exits: vec![],
            tif,
            session: EquitySession::Regular,
            notional: None,
            effect: leg.effect,
            constraints: None,
            chase: None,
        }
    }

    // ---- the protective vocabulary ----

    fn pair(take_profit: Decimal, stop_price: Decimal, limit_price: Option<Decimal>) -> Tranche {
        Tranche {
            qty: Decimal::ONE,
            take: Some(take_profit),
            stop: Stop {
                price: stop_price,
                limit: limit_price,
                adjust: None,
            },
            oca: OcaMode::default(),
        }
    }

    fn aapl(
        side: Side,
        qty: Decimal,
        entry: Option<Exec>,
        tif: Tif,
        session: EquitySession,
        exit: Tranche,
    ) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".to_string(),
            },
            side,
            qty,
            entry,
            exits: vec![Tranche { qty, ..exit }],
            tif,
            session,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    fn bracket_intent(
        qty: Decimal,
        entry: Exec,
        tif: Tif,
        session: EquitySession,
        p: Tranche,
    ) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "alpaca-acct-1".to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(15000, 2),
            ref_price_asof: "2026-07-06T20:58:00Z".parse().unwrap(),
            kind: aapl(Side::Buy, qty, Some(entry), tif, session, p),
        }
    }

    fn oco_intent(tif: Tif, p: Tranche) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "alpaca-acct-1".to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(15000, 2),
            ref_price_asof: "2026-07-06T20:58:00Z".parse().unwrap(),
            kind: aapl(
                Side::Sell,
                Decimal::ONE,
                None,
                tif,
                EquitySession::Regular,
                p,
            ),
        }
    }

    /// Alpaca has no reduce mode: the pair cancels its sibling, so any other
    /// `oca` is refused by name before a request is built.
    #[test]
    fn a_reduce_oca_is_unsent() {
        let p = pair(Decimal::from(200), Decimal::from(100), None);
        for mode in [
            taji_plugin::vendor::brokerage::OcaMode::ReduceWithBlock,
            taji_plugin::vendor::brokerage::OcaMode::ReduceNonBlock,
        ] {
            let mut bracket = bracket_intent(
                Decimal::ONE,
                Exec::Limit(Decimal::from(150)),
                Tif::Day,
                EquitySession::Regular,
                p.clone(),
            );
            let mut oco = oco_intent(Tif::Day, p.clone());
            for intent in [&mut bracket, &mut oco] {
                if let OrderKind::Order { exits, .. } = &mut intent.kind {
                    exits[0].oca = mode;
                }
                let err = build_alpaca_order(intent, "c-oca".to_string()).unwrap_err();
                assert_eq!(
                    err.to_string(),
                    BrokerageError::unsent(BROKER_ID, &format!("oca {}", mode.wire())).to_string()
                );
            }
        }
    }

    #[test]
    fn stop_day_serializes_exactly() {
        let intent = equity_intent(
            "AAPL",
            Side::Buy,
            Decimal::from(1),
            Exec::Stop(Decimal::new(40000, 2)),
            Tif::Day,
            EquitySession::Regular,
        );
        let req = build_alpaca_order(&intent, "c40".to_string()).expect("stop day translates");
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({
                "symbol": "AAPL",
                "qty": "1",
                "side": "buy",
                "type": "stop",
                "time_in_force": "day",
                "stop_price": "400",
                "client_order_id": "c40",
            })
        );
    }

    #[test]
    fn stop_limit_gtc_serializes_exactly() {
        let intent = equity_intent(
            "AAPL",
            Side::Buy,
            Decimal::from(1),
            Exec::StopLimit {
                stop: Decimal::new(40000, 2),
                limit: Decimal::new(40001, 2),
            },
            Tif::Gtc,
            EquitySession::Regular,
        );
        let req =
            build_alpaca_order(&intent, "c41".to_string()).expect("stop_limit gtc translates");
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({
                "symbol": "AAPL",
                "qty": "1",
                "side": "buy",
                "type": "stop_limit",
                "time_in_force": "gtc",
                "limit_price": "400.01",
                "stop_price": "400",
                "client_order_id": "c41",
            })
        );
    }

    /// The bracket body, pinned exactly. `order_class`, `take_profit`,
    /// `stop_loss` and the nested `stop_price` are fields no probe this crate
    /// ever ran has sent -- the drill (step 3b) is what measures that Alpaca
    /// accepts them, and this pin is what stops the bytes drifting underneath it.
    #[test]
    fn bracket_serializes_exactly() {
        let intent = bracket_intent(
            Decimal::ONE,
            Exec::Limit(Decimal::new(10000, 2)),
            Tif::Day,
            EquitySession::Regular,
            pair(Decimal::new(12000, 2), Decimal::new(9000, 2), None),
        );
        let req = build_alpaca_order(&intent, "c42".to_string()).expect("bracket translates");
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({
                "symbol": "AAPL",
                "qty": "1",
                "side": "buy",
                "type": "limit",
                "time_in_force": "day",
                "limit_price": "100",
                "client_order_id": "c42",
                "order_class": "bracket",
                "take_profit": { "limit_price": "120" },
                "stop_loss": { "stop_price": "90" },
            })
        );
    }

    fn oto_intent(tif: Tif) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "alpaca-acct-1".to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(15000, 2),
            ref_price_asof: "2026-07-06T20:58:00Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AAPL".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(Decimal::new(10000, 2))),
                exits: vec![Tranche {
                    qty: Decimal::ONE,
                    take: None,
                    stop: Stop {
                        price: Decimal::new(9000, 2),
                        limit: None,
                        adjust: None,
                    },
                    oca: OcaMode::default(),
                }],
                tif,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    /// The OTO body: a bracket with no `take_profit` key at all. Vendor text,
    /// not a captured frame.
    #[test]
    fn oto_serializes_exactly() {
        let req =
            build_alpaca_order(&oto_intent(Tif::Gtc), "c47".to_string()).expect("oto translates");
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({
                "symbol": "AAPL",
                "qty": "1",
                "side": "buy",
                "type": "limit",
                "time_in_force": "gtc",
                "limit_price": "100",
                "client_order_id": "c47",
                "order_class": "oto",
                "stop_loss": { "stop_price": "90" },
            })
        );
    }

    #[test]
    fn an_ioc_oto_is_refused_quoting_the_vendor_doc() {
        let err = build_alpaca_order(&oto_intent(Tif::Ioc), "c48".to_string()).unwrap_err();
        assert!(matches!(err, BrokerageError::Unsupported(_)), "got {err:?}");
        assert!(err.to_string().contains("order_class=oto"), "{err}");
    }

    /// The bracket's session is SENT, not refused here. Alpaca answers a bracket
    /// beside `extended_hours: true` with HTTP 403 `40310000`, and that refusal
    /// is the caller's failed request -- an adapter that refused it locally would
    /// be a guess standing in front of the venue's own answer.
    #[test]
    fn an_extended_hours_bracket_is_sent_with_the_flag() {
        let intent = bracket_intent(
            Decimal::ONE,
            Exec::Limit(Decimal::new(10000, 2)),
            Tif::Day,
            EquitySession::Extended,
            pair(Decimal::new(12000, 2), Decimal::new(9000, 2), None),
        );
        let req = build_alpaca_order(&intent, "c42".to_string()).expect("bracket translates");
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({
                "symbol": "AAPL",
                "qty": "1",
                "side": "buy",
                "type": "limit",
                "time_in_force": "day",
                "limit_price": "100",
                "client_order_id": "c42",
                "extended_hours": true,
                "order_class": "bracket",
                "take_profit": { "limit_price": "120" },
                "stop_loss": { "stop_price": "90" },
            })
        );
    }

    /// The OCO body. `type` is `limit` with NO top-level `limit_price` -- Alpaca:
    /// "the `type` parameter must always be limit", and its own example body
    /// carries none, the take-profit leg's price being the limit. A stop-loss
    /// `limit_price` makes that leg a stop-LIMIT.
    #[test]
    fn oco_serializes_exactly() {
        let intent = oco_intent(
            Tif::Gtc,
            pair(
                Decimal::new(12000, 2),
                Decimal::new(9000, 2),
                Some(Decimal::new(8950, 2)),
            ),
        );
        let req = build_alpaca_order(&intent, "c43".to_string()).expect("oco translates");
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({
                "symbol": "AAPL",
                "qty": "1",
                "side": "sell",
                "type": "limit",
                "time_in_force": "gtc",
                "client_order_id": "c43",
                "order_class": "oco",
                "take_profit": { "limit_price": "120" },
                "stop_loss": { "stop_price": "90", "limit_price": "89.5" },
            })
        );
    }

    #[test]
    fn rejects_non_positive_stop_prices_as_values() {
        for exec in [
            Exec::Stop(Decimal::ZERO),
            Exec::StopLimit {
                stop: Decimal::new(40000, 2),
                limit: Decimal::new(-1, 0),
            },
        ] {
            let label = format!("{exec:?}");
            let intent = equity_intent(
                "AAPL",
                Side::Buy,
                Decimal::ONE,
                exec,
                Tif::Day,
                EquitySession::Regular,
            );
            let err = build_alpaca_order(&intent, "c45".to_string()).unwrap_err();
            assert!(
                matches!(err, BrokerageError::OrderRejected(_)),
                "{label} got {err:?}"
            );
        }
    }

    /// The group TIF envelope is the vendor's doc, and the refusal says so --
    /// there is no captured frame for it to cite and it must not pretend there is.
    #[test]
    fn protective_groups_refuse_ioc_and_fok_quoting_the_vendor_doc() {
        let bracket = bracket_intent(
            Decimal::ONE,
            Exec::Limit(Decimal::new(10000, 2)),
            Tif::Ioc,
            EquitySession::Regular,
            pair(Decimal::new(12000, 2), Decimal::new(9000, 2), None),
        );
        let oco = oco_intent(
            Tif::Fok,
            pair(Decimal::new(12000, 2), Decimal::new(9000, 2), None),
        );
        for intent in [bracket, oco] {
            let err = build_alpaca_order(&intent, "c46".to_string()).unwrap_err();
            assert!(matches!(err, BrokerageError::Unsupported(_)), "got {err:?}");
            assert!(
                err.to_string().contains(GROUP_TIF_VENDOR_ENVELOPE),
                "the refusal must quote the vendor doc: {err}"
            );
            assert!(
                err.to_string().contains("DOCUMENTED, not measured"),
                "the refusal must not read as a measured one: {err}"
            );
        }
    }

    /// A stop and a stop-limit entry carry the bracket's legs, the entry's
    /// prices at the top level (measured accepted 2026-11-24 on paper).
    #[test]
    fn a_stop_and_a_stop_limit_bracket_serialize_exactly() {
        let stop = bracket_intent(
            Decimal::ONE,
            Exec::Stop(Decimal::new(10500, 2)),
            Tif::Gtc,
            EquitySession::Regular,
            pair(Decimal::new(12000, 2), Decimal::new(9000, 2), None),
        );
        assert_eq!(
            serde_json::to_value(build_alpaca_order(&stop, "c49".to_string()).unwrap()).unwrap(),
            json!({
                "symbol": "AAPL",
                "qty": "1",
                "side": "buy",
                "type": "stop",
                "time_in_force": "gtc",
                "stop_price": "105",
                "client_order_id": "c49",
                "order_class": "bracket",
                "take_profit": { "limit_price": "120" },
                "stop_loss": { "stop_price": "90" },
            })
        );
        let stop_limit = bracket_intent(
            Decimal::ONE,
            Exec::StopLimit {
                stop: Decimal::new(10500, 2),
                limit: Decimal::new(10550, 2),
            },
            Tif::Day,
            EquitySession::Regular,
            pair(Decimal::new(12000, 2), Decimal::new(9000, 2), None),
        );
        assert_eq!(
            serde_json::to_value(build_alpaca_order(&stop_limit, "c50".to_string()).unwrap())
                .unwrap(),
            json!({
                "symbol": "AAPL",
                "qty": "1",
                "side": "buy",
                "type": "stop_limit",
                "time_in_force": "day",
                "limit_price": "105.5",
                "stop_price": "105",
                "client_order_id": "c50",
                "order_class": "bracket",
                "take_profit": { "limit_price": "120" },
                "stop_loss": { "stop_price": "90" },
            })
        );
    }

    #[test]
    fn a_bracket_entry_is_never_an_auction() {
        for entry in [Exec::Moc, Exec::Moo] {
            let label = format!("{entry:?}");
            let intent = bracket_intent(
                Decimal::ONE,
                entry,
                Tif::Day,
                EquitySession::Regular,
                pair(Decimal::new(12000, 2), Decimal::new(9000, 2), None),
            );
            let err = build_alpaca_order(&intent, "c47".to_string()).unwrap_err();
            assert!(
                matches!(err, BrokerageError::Unsupported(_)),
                "{label} got {err:?}"
            );
        }
        // ... and a MARKET entry is legal, carrying no top-level limit_price.
        let intent = bracket_intent(
            Decimal::ONE,
            Exec::Market,
            Tif::Gtc,
            EquitySession::Regular,
            pair(Decimal::new(12000, 2), Decimal::new(9000, 2), None),
        );
        let req = build_alpaca_order(&intent, "c48".to_string()).expect("market entry translates");
        assert_eq!(req.order_type, "market");
        assert_eq!(req.limit_price, None);
    }

    #[test]
    fn rejects_fractional_bracket_quantity() {
        let intent = bracket_intent(
            Decimal::new(15, 1),
            Exec::Limit(Decimal::new(10000, 2)),
            Tif::Day,
            EquitySession::Regular,
            pair(Decimal::new(12000, 2), Decimal::new(9000, 2), None),
        );
        let err = build_alpaca_order(&intent, "c49".to_string()).unwrap_err();
        assert!(
            matches!(err, BrokerageError::OrderRejected(_)),
            "got {err:?}"
        );
    }

    #[test]
    fn rejects_non_positive_pair_prices_as_values() {
        let cases = [
            pair(Decimal::ZERO, Decimal::new(9000, 2), None),
            pair(Decimal::new(12000, 2), Decimal::ZERO, None),
            pair(
                Decimal::new(12000, 2),
                Decimal::new(9000, 2),
                Some(Decimal::new(-1, 0)),
            ),
        ];
        for p in cases {
            let label = format!("{p:?}");
            let intent = bracket_intent(
                Decimal::ONE,
                Exec::Limit(Decimal::new(10000, 2)),
                Tif::Day,
                EquitySession::Regular,
                p,
            );
            let err = build_alpaca_order(&intent, "c50".to_string()).unwrap_err();
            assert!(
                matches!(err, BrokerageError::OrderRejected(_)),
                "{label} got {err:?}"
            );
        }
    }

    /// `limit` + `gtc` + `extended_hours` is the vendor's own envelope --
    /// measured HTTP 200 on paper.
    #[test]
    fn an_extended_hours_gtc_limit_is_sent() {
        let intent = equity_intent(
            "AAPL",
            Side::Buy,
            Decimal::from(1),
            Exec::Limit(Decimal::new(10000, 2)),
            Tif::Gtc,
            EquitySession::Extended,
        );
        let req = build_alpaca_order(&intent, "c20".to_string()).expect("limit gtc extended sends");
        let body = serde_json::to_value(&req).unwrap();
        assert_eq!(body["time_in_force"], "gtc");
        assert_eq!(body["extended_hours"], true);
    }

    /// `Moc`/`Moo` require a stamped `Tif::Day`, because auction participation
    /// is a shape in this model and a non-`Day` TIF on an auction exec would be dead
    /// data reading as meaningful.
    #[test]
    fn auction_execs_still_require_a_stamped_day_tif() {
        let px = Decimal::new(10000, 2);
        for exec in [Exec::Moc, Exec::Moo, Exec::Loo(px), Exec::Loc(px)] {
            for tif in [Tif::Gtc, Tif::Ioc, Tif::Fok] {
                let label = format!("{exec:?}");
                let intent = equity_intent(
                    "AAPL",
                    Side::Buy,
                    Decimal::from(10),
                    exec.clone(),
                    tif,
                    EquitySession::Regular,
                );
                let err = build_alpaca_order(&intent, "c11".to_string()).unwrap_err();
                assert!(
                    matches!(err, BrokerageError::Unsupported(_)),
                    "exec={label} tif={tif:?} got {err:?}"
                );
                assert!(
                    err.to_string().contains("auction participation is a SHAPE"),
                    "the refusal must name the rule it enforces: {err}"
                );
            }
        }
    }

    /// The continuous shapes carry the intent's own TIF onto the wire,
    /// byte-for-byte, for every permitted cell. `market` + `gtc` is in this list
    /// because Alpaca accepted it (HTTP 200).
    #[test]
    fn continuous_shapes_serialize_the_intents_own_tif() {
        let cases: [(Exec, Tif, &str, &str); 8] = [
            (Exec::Market, Tif::Day, "market", "day"),
            (Exec::Market, Tif::Gtc, "market", "gtc"),
            (Exec::Market, Tif::Ioc, "market", "ioc"),
            (Exec::Market, Tif::Fok, "market", "fok"),
            (
                Exec::Limit(Decimal::new(10000, 2)),
                Tif::Day,
                "limit",
                "day",
            ),
            (
                Exec::Limit(Decimal::new(10000, 2)),
                Tif::Gtc,
                "limit",
                "gtc",
            ),
            (
                Exec::Limit(Decimal::new(10000, 2)),
                Tif::Ioc,
                "limit",
                "ioc",
            ),
            (
                Exec::Limit(Decimal::new(10000, 2)),
                Tif::Fok,
                "limit",
                "fok",
            ),
        ];
        for (exec, tif, want_type, want_tif) in cases {
            let label = format!("{exec:?} x {tif:?}");
            let intent = equity_intent(
                "AAPL",
                Side::Buy,
                Decimal::from(1),
                exec,
                tif,
                EquitySession::Regular,
            );
            let req = build_alpaca_order(&intent, "c12".to_string())
                .unwrap_or_else(|e| panic!("{label} must translate: {e}"));
            assert_eq!(req.order_type, want_type, "{label}");
            assert_eq!(req.time_in_force, want_tif, "{label}");
        }
    }

    #[test]
    fn a_fractional_quantity_is_sent_as_spelled() {
        let intent = equity_intent(
            "AAPL",
            Side::Buy,
            Decimal::new(150, 2),
            Exec::Limit(Decimal::new(10000, 2)),
            Tif::Day,
            EquitySession::Regular,
        );
        let req = build_alpaca_order(&intent, "c5".to_string()).unwrap();
        assert_eq!(req.qty.as_deref(), Some("1.5"));
    }

    fn with_sizing(
        mut intent: OrderIntent,
        dollars: Option<Decimal>,
        how: Option<PositionIntentEffect>,
    ) -> OrderIntent {
        if let OrderKind::Order {
            qty,
            notional,
            effect,
            ..
        } = &mut intent.kind
        {
            if dollars.is_some() {
                *qty = Decimal::ZERO;
            }
            *notional = dollars;
            *effect = how;
        }
        intent
    }

    #[test]
    fn m2a_shapes_serialize_exactly() {
        let limit = Exec::Limit(Decimal::new(10000, 2));
        let buy = |exec, tif| {
            equity_intent(
                "AAPL",
                Side::Buy,
                Decimal::ONE,
                exec,
                tif,
                EquitySession::Regular,
            )
        };
        let cases = [
            (
                buy(
                    Exec::TrailingStop(Trail::Amount(Decimal::new(5000, 2))),
                    Tif::Day,
                ),
                json!({"symbol": "AAPL", "qty": "1", "side": "buy", "type": "trailing_stop",
                       "time_in_force": "day", "client_order_id": "c", "trail_price": "50"}),
            ),
            (
                buy(
                    Exec::TrailingStop(Trail::Percent(Decimal::from(20))),
                    Tif::Gtc,
                ),
                json!({"symbol": "AAPL", "qty": "1", "side": "buy", "type": "trailing_stop",
                       "time_in_force": "gtc", "client_order_id": "c", "trail_percent": "20"}),
            ),
            (
                buy(Exec::Loo(Decimal::new(10000, 2)), Tif::Day),
                json!({"symbol": "AAPL", "qty": "1", "side": "buy", "type": "limit",
                       "time_in_force": "opg", "client_order_id": "c", "limit_price": "100"}),
            ),
            (
                buy(Exec::Loc(Decimal::new(10000, 2)), Tif::Day),
                json!({"symbol": "AAPL", "qty": "1", "side": "buy", "type": "limit",
                       "time_in_force": "cls", "client_order_id": "c", "limit_price": "100"}),
            ),
            (
                with_sizing(
                    buy(limit.clone(), Tif::Day),
                    Some(Decimal::new(500, 2)),
                    None,
                ),
                json!({"symbol": "AAPL", "notional": "5", "side": "buy", "type": "limit",
                       "time_in_force": "day", "client_order_id": "c", "limit_price": "100"}),
            ),
            (
                with_sizing(
                    equity_intent(
                        "AAPL",
                        Side::Sell,
                        Decimal::ONE,
                        Exec::Limit(Decimal::new(68000, 2)),
                        Tif::Day,
                        EquitySession::Regular,
                    ),
                    None,
                    Some(PositionIntentEffect::Open),
                ),
                json!({"symbol": "AAPL", "qty": "1", "side": "sell", "type": "limit",
                       "time_in_force": "day", "client_order_id": "c", "limit_price": "680",
                       "position_intent": "sell_to_open"}),
            ),
        ];
        for (intent, want) in cases {
            let req = build_alpaca_order(&intent, "c".to_string())
                .unwrap_or_else(|e| panic!("{:?}: {e}", intent.kind));
            assert_eq!(serde_json::to_value(&req).unwrap(), want);
        }
    }

    #[test]
    fn rejects_non_positive_quantity() {
        let intent = equity_intent(
            "AAPL",
            Side::Buy,
            Decimal::ZERO,
            Exec::Moc,
            Tif::Day,
            EquitySession::Regular,
        );
        let err = build_alpaca_order(&intent, "c6".to_string()).unwrap_err();
        assert!(
            matches!(err, BrokerageError::OrderRejected(_)),
            "got {err:?}"
        );
    }

    #[test]
    fn declared_equity_orders_equal_legality() {
        use taji_plugin::vendor::brokerage::intent::OrderWord;
        let declared = super::super::broker::alpaca_capabilities().equity.orders;
        let groups = [
            OrderWord::Bracket,
            OrderWord::Oto,
            OrderWord::Oco,
            OrderWord::MultiBracket,
        ];
        for cell in LEGALITY.iter().filter(|cell| cell.permitted) {
            assert!(declared.kinds.contains(&cell.shape.word()), "{cell:?}");
            assert!(declared.tifs.contains(&cell.tif.tif_word()), "{cell:?}");
        }
        for word in &declared.kinds {
            assert!(
                groups.contains(word)
                    || LEGALITY
                        .iter()
                        .any(|cell| cell.permitted && cell.shape.word() == *word),
                "{word:?} is declared with no permitted cell behind it"
            );
        }
        for word in &declared.tifs {
            assert!(
                LEGALITY
                    .iter()
                    .any(|cell| cell.permitted && cell.tif.tif_word() == *word),
                "{word:?} is declared with no permitted cell behind it"
            );
        }
        assert!(groups.iter().all(|group| declared.kinds.contains(group)));
    }

    #[test]
    fn refuses_m1_shapes_by_venue_and_shape() {
        use taji_plugin::vendor::brokerage::intent::Exec;
        let px = Decimal::new(15000, 2);
        let equity = |exec, tif| {
            equity_intent(
                "AAPL",
                Side::Buy,
                Decimal::ONE,
                exec,
                tif,
                EquitySession::Regular,
            )
        };
        let with = |kind: OrderKind| OrderIntent {
            kind,
            ..equity(Exec::Market, Tif::Day)
        };
        let refused = |intent: OrderIntent| match build_alpaca_order(&intent, "c".to_string()) {
            Err(BrokerageError::Unsupported(words)) => words,
            other => panic!("{:?} -> {other:?}", intent.kind),
        };
        let leg = Leg {
            instrument: Instrument::Option {
                root: "AAPL".to_string(),
                expiry: jiff::civil::date(2026, 10, 16),
                strike: px,
                right: OptionRight::Call,
            },
            side: Side::Buy,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        for (intent, shape) in [
            (
                equity(
                    Exec::Limit(px),
                    Tif::Gtd(taji_plugin::vendor::brokerage::GoodTill::Date(
                        jiff::civil::date(2026, 10, 30),
                    )),
                ),
                "tif gtd",
            ),
            (equity(Exec::Limit(px), Tif::Dtc), "tif dtc"),
            (equity(Exec::Limit(px), Tif::Gtx), "tif gtx"),
            (
                equity(
                    Exec::TrailingStopLimit {
                        trail: Trail::Percent(px),
                        limit_offset: px,
                    },
                    Tif::Day,
                ),
                "trailing_stop_limit",
            ),
            (equity(Exec::Mit(px), Tif::Day), "mit"),
            (
                equity(
                    Exec::Lit {
                        trigger: px,
                        limit: px,
                    },
                    Tif::Day,
                ),
                "lit",
            ),
            (equity(Exec::Mtl, Tif::Day), "mtl"),
            (equity(Exec::Auction(px), Tif::Day), "auction"),
            (
                with(OrderKind::Order {
                    instrument: Instrument::Future {
                        root: "MNQ".into(),
                        year: 2026,
                        month: 12,
                    },
                    side: Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(taji_plugin::vendor::brokerage::intent::Exec::Market),
                    exits: vec![],
                    tif: Tif::Day,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                }),
                "future",
            ),
            (
                with(single(
                    "AAPL".to_string(),
                    leg.clone(),
                    Decimal::ONE,
                    Exec::Market,
                    Tif::Ioc,
                )),
                "option tif ioc",
            ),
            (
                with(OrderKind::Order {
                    instrument: Instrument::Crypto {
                        pair: "BTC/USD".to_string(),
                    },
                    side: Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(Exec::Market),
                    exits: vec![],
                    tif: Tif::Day,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                }),
                "crypto tif day",
            ),
            (
                with(OrderKind::Order {
                    instrument: Instrument::Crypto {
                        pair: "BTC/USD".to_string(),
                    },
                    side: Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(Exec::Stop(px)),
                    exits: vec![],
                    tif: Tif::Gtc,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                }),
                "crypto stop",
            ),
            (
                with(OrderKind::Order {
                    instrument: Instrument::Crypto {
                        pair: "BTC/USD".to_string(),
                    },
                    side: Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(Exec::StopLimit {
                        stop: px,
                        limit: px,
                    }),
                    exits: vec![],
                    tif: Tif::Ioc,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                }),
                "crypto stop_limit ioc",
            ),
        ] {
            assert_eq!(refused(intent), format!("alpaca does not send {shape}"));
        }
    }

    fn plain_intent(kind: OrderKind) -> OrderIntent {
        OrderIntent {
            kind,
            ..equity_intent(
                "AAPL",
                Side::Buy,
                Decimal::ONE,
                Exec::Market,
                Tif::Day,
                EquitySession::Regular,
            )
        }
    }

    /// A single-leg option is one simple POST on the OCC symbol, the leg's side
    /// and its position intent; the root is `occ_root`'s where it has one.
    #[test]
    fn single_leg_option_serializes_exactly() {
        use taji_plugin::vendor::brokerage::intent::Exec;
        let leg = |strike: Decimal| Leg {
            instrument: Instrument::Option {
                root: "F".to_string(),
                expiry: jiff::civil::date(2026, 10, 16),
                strike,
                right: OptionRight::Call,
            },
            side: Side::Buy,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        let intent = plain_intent(single(
            "F".to_string(),
            leg(Decimal::from(25)),
            Decimal::ONE,
            Exec::StopLimit {
                stop: Decimal::new(50, 2),
                limit: Decimal::new(55, 2),
            },
            Tif::Gtc,
        ));
        let req = build_alpaca_order(&intent, "c1".to_string()).unwrap();
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({"symbol": "F261016C00025000", "qty": "1", "side": "buy",
                   "type": "stop_limit", "time_in_force": "gtc", "client_order_id": "c1",
                   "position_intent": "buy_to_open", "limit_price": "0.55",
                   "stop_price": "0.5"})
        );
        let spx = plain_intent(single(
            "SPX".to_string(),
            leg(Decimal::from(7640)),
            Decimal::ONE,
            Exec::Market,
            Tif::Day,
        ));
        let req = build_alpaca_order(&spx, "c2".to_string()).unwrap();
        assert_eq!(req.symbol, "SPX261016C07640000");
        let half = plain_intent(single(
            "F".to_string(),
            leg(Decimal::from(25)),
            Decimal::new(5, 1),
            Exec::Market,
            Tif::Day,
        ));
        assert!(matches!(
            build_alpaca_order(&half, "c3".to_string()),
            Err(BrokerageError::OrderRejected(_))
        ));
    }

    /// Every kind and TIF the option row declares goes out as
    /// `CreateOrderRequest` spells it; a sell to open is `sell_to_open`.
    #[test]
    fn every_declared_option_shape_serializes() {
        use taji_plugin::vendor::brokerage::intent::Exec;
        let declared = super::super::broker::alpaca_capabilities().option.orders;
        let execs = [
            (Exec::Market, "market", json!({})),
            (
                Exec::Limit(Decimal::new(1, 2)),
                "limit",
                json!({"limit_price": "0.01"}),
            ),
            (
                Exec::Stop(Decimal::from(5)),
                "stop",
                json!({"stop_price": "5"}),
            ),
            (
                Exec::StopLimit {
                    stop: Decimal::from(5),
                    limit: Decimal::new(505, 2),
                },
                "stop_limit",
                json!({"stop_price": "5", "limit_price": "5.05"}),
            ),
        ];
        for (exec, word, prices) in execs {
            for (tif, tif_word) in [(Tif::Day, "day"), (Tif::Gtc, "gtc")] {
                assert!(declared.tifs.contains(&tif.tif_word()));
                for (side, wire_side, intent_word) in [
                    (Side::Buy, "buy", "buy_to_open"),
                    (Side::Sell, "sell", "sell_to_open"),
                ] {
                    let intent = plain_intent(OrderKind::Order {
                        instrument: Instrument::Option {
                            root: "F".to_string(),
                            expiry: jiff::civil::date(2026, 11, 20),
                            strike: Decimal::from(28),
                            right: OptionRight::Call,
                        },
                        side,
                        qty: Decimal::ONE,
                        entry: Some(exec.clone()),
                        exits: vec![],
                        tif,
                        session: EquitySession::Regular,
                        notional: None,
                        effect: Some(PositionIntentEffect::Open),
                        constraints: None,
                        chase: None,
                    });
                    let mut want = json!({"symbol": "F261120C00028000", "qty": "1",
                        "side": wire_side, "type": word, "time_in_force": tif_word,
                        "client_order_id": "c", "position_intent": intent_word});
                    for (key, value) in prices.as_object().unwrap() {
                        want[key] = value.clone();
                    }
                    let req = build_alpaca_order(&intent, "c".to_string()).unwrap();
                    assert_eq!(serde_json::to_value(&req).unwrap(), want);
                }
            }
        }
        assert_eq!(declared.kinds.len(), 4);
        assert_eq!(declared.short, Tri::Yes);
    }

    /// A vol order is IB's word; Alpaca refuses it by name.
    #[test]
    fn a_vol_option_is_unsent() {
        use taji_plugin::vendor::brokerage::intent::Exec;
        let intent = plain_intent(OrderKind::Order {
            instrument: Instrument::Option {
                root: "F".to_string(),
                expiry: jiff::civil::date(2026, 10, 16),
                strike: Decimal::from(25),
                right: OptionRight::Call,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Vol {
                volatility: Decimal::new(25, 2),
                per: taji_plugin::vendor::brokerage::VolPer::Annual,
                continuous: false,
                reference: taji_plugin::vendor::brokerage::VolReference::NbboAverage,
                stock_range: None,
                hedge: None,
            }),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: Some(PositionIntentEffect::Open),
            constraints: None,
            chase: None,
        });
        let err = build_alpaca_order(&intent, "c1".to_string()).unwrap_err();
        assert_eq!(
            err.to_string(),
            BrokerageError::unsent(BROKER_ID, "vol").to_string()
        );
    }

    /// Crypto sends the pair verbatim, `notional` in place of `qty`, and no
    /// `position_intent`.
    #[test]
    fn crypto_serializes_exactly() {
        use taji_plugin::vendor::brokerage::intent::Exec;
        let intent = plain_intent(OrderKind::Order {
            instrument: Instrument::Crypto {
                pair: "BTC/USD".to_string(),
            },
            side: Side::Sell,
            qty: Decimal::new(1, 4),
            entry: Some(Exec::Limit(Decimal::from(250_000))),
            exits: vec![],
            tif: Tif::Ioc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        let req = build_alpaca_order(&intent, "c1".to_string()).unwrap();
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({"symbol": "BTC/USD", "qty": "0.0001", "side": "sell", "type": "limit",
                   "time_in_force": "ioc", "client_order_id": "c1", "limit_price": "250000"})
        );
        let dollars = plain_intent(OrderKind::Order {
            instrument: Instrument::Crypto {
                pair: "BTC/USD".to_string(),
            },
            side: Side::Buy,
            qty: Decimal::ZERO,
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: Some(Decimal::from(10)),
            effect: None,
            constraints: None,
            chase: None,
        });
        let req = build_alpaca_order(&dollars, "c2".to_string()).unwrap();
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({"symbol": "BTC/USD", "notional": "10", "side": "buy", "type": "market",
                   "time_in_force": "gtc", "client_order_id": "c2"})
        );
    }

    /// The lookup [`build_alpaca_order`] relies on is TOTAL: every
    /// `Shape x {Day, Gtc, Ioc, Fok}` pair appears in
    /// [`LEGALITY`] exactly once. Without this, a missing row would fall through
    /// the `find` to the adapter-bug refusal and a legitimate shape would be
    /// refused for a reason that names the wrong culprit.
    #[test]
    fn legality_matrix_covers_every_shape_and_tif_exactly_once() {
        let shapes = [
            Shape::Market,
            Shape::Limit,
            Shape::Stop,
            Shape::StopLimit,
            Shape::Moc,
            Shape::Moo,
            Shape::TrailingStop,
            Shape::Loo,
            Shape::Loc,
        ];
        let tifs = [Tif::Day, Tif::Gtc, Tif::Ioc, Tif::Fok];
        assert_eq!(
            LEGALITY.len(),
            shapes.len() * tifs.len(),
            "the matrix must be exactly the cross product, no more and no fewer"
        );
        for shape in shapes {
            for tif in tifs {
                let hits = LEGALITY
                    .iter()
                    .filter(|c| c.shape == shape && c.tif == tif)
                    .count();
                assert_eq!(hits, 1, "{shape:?} x {tif:?} appears {hits} times");
                assert!(legality_cell(shape, tif).is_some());
            }
        }
    }

    /// New byte-pins for the serializations the measured matrix opened. Pinned as
    /// EXACT bodies for the same reason the auction pins are: a widening that
    /// quietly changed the bytes is what these tests exist to catch.
    #[test]
    fn market_gtc_serializes_exactly() {
        let intent = equity_intent(
            "AAPL",
            Side::Buy,
            Decimal::from(1),
            Exec::Market,
            Tif::Gtc,
            EquitySession::Regular,
        );
        let req = build_alpaca_order(&intent, "c30".to_string()).expect("market gtc translates");
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({
                "symbol": "AAPL",
                "qty": "1",
                "side": "buy",
                "type": "market",
                "time_in_force": "gtc",
                "client_order_id": "c30",
            })
        );
    }

    #[test]
    fn limit_fok_serializes_exactly() {
        let intent = equity_intent(
            "AAPL",
            Side::Buy,
            Decimal::from(1),
            Exec::Limit(Decimal::new(10000, 2)),
            Tif::Fok,
            EquitySession::Regular,
        );
        let req = build_alpaca_order(&intent, "c31".to_string()).expect("limit fok translates");
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({
                "symbol": "AAPL",
                "qty": "1",
                "side": "buy",
                "type": "limit",
                "time_in_force": "fok",
                "limit_price": "100",
                "client_order_id": "c31",
            })
        );
    }

    #[test]
    fn rejects_non_equity_order_kind() {
        // A shape this equity-only translator never sends.
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "alpaca-acct-1".to_string(),
            source: OrderSource::Seat("strategy".to_string()),
            ref_price: Decimal::new(2100000, 2),
            ref_price_asof: "2026-07-06T20:58:00Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 6,
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(taji_plugin::vendor::brokerage::intent::Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let err = build_alpaca_order(&intent, "c7".to_string()).unwrap_err();
        assert!(matches!(err, BrokerageError::Unsupported(_)), "got {err:?}");
    }

    // ---------------- order_class=mleg option orders ----------------

    fn spxw_leg(strike: &str, right: OptionRight, side: Side) -> Leg {
        Leg {
            instrument: Instrument::Option {
                root: "SPXW".to_string(),
                expiry: jiff::civil::date(2026, 12, 18),
                strike: strike.parse().unwrap(),
                right,
            },
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        }
    }

    /// A four-leg condor, legs in a fixed order.
    fn spxw_condor_intent(net: NetPrice, qty: Decimal, tif: Tif, underlying: &str) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "PA0000000001".to_string(),
            source: OrderSource::Seat("demo".to_string()),
            ref_price: Decimal::new(710000, 2),
            ref_price_asof: "2026-12-14T13:45:00Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: [
                    spxw_leg("7000", OptionRight::Put, Side::Sell),
                    spxw_leg("6975", OptionRight::Put, Side::Buy),
                    spxw_leg("7150", OptionRight::Call, Side::Sell),
                    spxw_leg("7175", OptionRight::Call, Side::Buy),
                ]
                .into_iter()
                .map(|mut leg| {
                    if let Instrument::Option { root: u, .. } = &mut leg.instrument {
                        *u = underlying.to_string();
                    }
                    leg
                })
                .collect(),
                qty,
                net,
                tif,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    #[test]
    fn mleg_limit_price_signs_credit_negative_and_debit_positive() {
        let d = |s: &str| Decimal::from_str_exact(s).unwrap();
        assert_eq!(
            mleg_limit_price(&NetPrice::Credit(d("0.30"))).unwrap(),
            "-0.3"
        );
        assert_eq!(
            mleg_limit_price(&NetPrice::Credit(d("0.25"))).unwrap(),
            "-0.25"
        );
        assert_eq!(
            mleg_limit_price(&NetPrice::Debit(d("0.35"))).unwrap(),
            "0.35"
        );
        assert!(matches!(
            mleg_limit_price(&NetPrice::Even).unwrap_err(),
            BrokerageError::Unsupported(_)
        ));
    }

    #[test]
    fn occ_symbol_matches_alpaca_unpadded_spelling() {
        let sep = jiff::civil::date(2026, 12, 18);
        assert_eq!(
            occ_symbol("SPXW", sep, OptionRight::Put, Decimal::from(7000)).unwrap(),
            "SPXW261218P07000000"
        );
        assert_eq!(
            occ_symbol("SPXW", sep, OptionRight::Call, Decimal::from(7175)).unwrap(),
            "SPXW261218C07175000"
        );
        assert_eq!(
            occ_symbol(
                "SPXW",
                sep,
                OptionRight::Put,
                Decimal::from_str_exact("7002.5").unwrap()
            )
            .unwrap(),
            "SPXW261218P07002500"
        );
        // Sub-tenth-of-a-cent strike: not encodable in the 8-digit field.
        assert!(
            occ_symbol(
                "SPXW",
                sep,
                OptionRight::Put,
                Decimal::from_str_exact("7002.0005").unwrap()
            )
            .is_err()
        );
        // 100000 x 1000 overflows the 8-digit field.
        assert!(occ_symbol("SPXW", sep, OptionRight::Call, Decimal::from(100_000)).is_err());
        assert!(occ_symbol("", sep, OptionRight::Call, Decimal::from(7000)).is_err());
        assert!(occ_symbol("spxw", sep, OptionRight::Call, Decimal::from(7000)).is_err());
    }

    #[test]
    fn mleg_refuses_unmeasured_shapes() {
        let credit = || NetPrice::Credit(Decimal::from_str_exact("0.25").unwrap());
        let coid = || "yb-1".to_string();

        // Only time_in_force=day is measured for mleg.
        let gtc = spxw_condor_intent(credit(), Decimal::ONE, Tif::Gtc, "SPXW");
        assert!(matches!(
            build_alpaca_mleg_order(&gtc, coid()).unwrap_err(),
            BrokerageError::Unsupported(_)
        ));

        // A "0" net has never been sent.
        let even = spxw_condor_intent(NetPrice::Even, Decimal::ONE, Tif::Day, "SPXW");
        assert!(matches!(
            build_alpaca_mleg_order(&even, coid()).unwrap_err(),
            BrokerageError::Unsupported(_)
        ));

        // Contracts are whole -- a VALUE error, not a shape error.
        let fractional = spxw_condor_intent(
            credit(),
            Decimal::from_str_exact("1.5").unwrap(),
            Tif::Day,
            "SPXW",
        );
        assert!(matches!(
            build_alpaca_mleg_order(&fractional, coid()).unwrap_err(),
            BrokerageError::OrderRejected(_)
        ));
    }

    /// `SPX` is the AM-settled monthly series, never mapped onto `SPXW`.
    #[test]
    fn mleg_legs_spell_the_underlying_named() {
        let intent = spxw_condor_intent(
            NetPrice::Credit(Decimal::from_str_exact("0.25").unwrap()),
            Decimal::ONE,
            Tif::Day,
            "SPX",
        );
        let req = build_alpaca_mleg_order(&intent, "yb-1".to_string()).expect("an SPX condor");
        assert_eq!(
            req.legs
                .iter()
                .map(|l| l.symbol.as_str())
                .collect::<Vec<_>>(),
            vec![
                "SPX261218P07000000",
                "SPX261218P06975000",
                "SPX261218C07150000",
                "SPX261218C07175000",
            ]
        );
    }

    /// A spread may mix the monthly and the weekly series: each leg is spelled with its own.
    #[test]
    fn mleg_legs_each_spell_their_own_root() {
        let mut intent = spxw_condor_intent(
            NetPrice::Credit(Decimal::from_str_exact("0.25").unwrap()),
            Decimal::ONE,
            Tif::Day,
            "SPX",
        );
        let OrderKind::Spread { legs, .. } = &mut intent.kind else {
            unreachable!()
        };
        *legs = vec![
            legs[0].clone(),
            spxw_leg("6975", OptionRight::Put, Side::Buy),
        ];
        intent.validate().expect("both legs are on SPX");
        let req = build_alpaca_mleg_order(&intent, "yb-1".to_string()).expect("an SPX vertical");
        assert_eq!(
            req.legs
                .iter()
                .map(|l| l.symbol.as_str())
                .collect::<Vec<_>>(),
            vec!["SPX261218P07000000", "SPXW261218P06975000"]
        );
    }

    /// An adjusted root has no OCC series root this tree can spell.
    #[test]
    fn mleg_on_an_adjusted_root_is_refused() {
        let intent = spxw_condor_intent(
            NetPrice::Credit(Decimal::from_str_exact("0.25").unwrap()),
            Decimal::ONE,
            Tif::Day,
            "GM1",
        );
        let err = build_alpaca_mleg_order(&intent, "yb-1".to_string()).unwrap_err();
        let msg = format!("{err:?}");
        assert!(matches!(err, BrokerageError::Unsupported(_)), "{msg}");
        assert!(
            msg.contains("GM1") && msg.contains("no OCC series root"),
            "{msg}"
        );
    }

    /// A standard equity underlying is its own OCC root.
    #[test]
    fn mleg_f_debit_vertical_spells_the_underlying_as_root() {
        let leg = |strike: &str, side| Leg {
            instrument: Instrument::Option {
                root: "F".to_string(),
                expiry: jiff::civil::date(2026, 10, 16),
                strike: strike.parse().unwrap(),
                right: OptionRight::Call,
            },
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        let mut intent = spxw_condor_intent(
            NetPrice::Debit(Decimal::from_str_exact("0.05").unwrap()),
            Decimal::ONE,
            Tif::Day,
            "F",
        );
        let OrderKind::Spread { legs, .. } = &mut intent.kind else {
            unreachable!()
        };
        *legs = vec![leg("13", Side::Buy), leg("13.5", Side::Sell)];
        let req = build_alpaca_mleg_order(&intent, "yb-1".to_string())
            .expect("an F vertical spells on the F chain");
        assert_eq!(
            req.legs
                .iter()
                .map(|l| l.symbol.as_str())
                .collect::<Vec<_>>(),
            vec!["F261016C00013000", "F261016C00013500"]
        );
        assert!(Decimal::from_str_exact(&req.limit_price).unwrap() > Decimal::ZERO);
    }

    /// `build_alpaca_order` keeps refusing an mleg intent: `place_impl` branches
    /// on the kind and never hands it one.
    #[test]
    fn the_equity_translator_still_refuses_a_multi_leg_option() {
        let intent = spxw_condor_intent(
            NetPrice::Credit(Decimal::from_str_exact("0.25").unwrap()),
            Decimal::ONE,
            Tif::Day,
            "SPXW",
        );
        assert!(matches!(
            build_alpaca_order(&intent, "c9".to_string()).unwrap_err(),
            BrokerageError::Unsupported(_)
        ));
    }
}
