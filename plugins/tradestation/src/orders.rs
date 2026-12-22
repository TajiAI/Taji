//! Order-execution wire types and pure normalization.
//!
//! Everything in this module is offline-testable: no network, no `TsClient`.
//! The broker modules decide WHICH network call feeds these shapes.
//!
//! # Evidence classes
//!
//! A claim marked MEASURED was captured off the vendor's wire. One marked
//! DOCUMENTED comes from the vendor's v3 OpenAPI document or the open-source
//! v3 client `github.com/antonio-hickey/tradestation-rs`'s typed structs and
//! mock fixtures -- a third party's reading, strictly weaker. Where the two
//! could conflict, MEASURED wins. A claim neither settles is marked
//! **UNMEASURED**, never inferred from a sibling endpoint.
//!
//! # Vendor-additive JSON fields: loud-fail on what we read, tolerate the rest
//!
//! [`TsOrder`], [`TsOrderLeg`] and [`TsOrdersEnvelope`] do not
//! `deny_unknown_fields`: an unmodelled key on a vendor response is not a
//! caught bug, it is a halted reconcile caused by the vendor shipping a
//! feature (order rows carry `"Routing"`, which this crate does not read). **Required = exactly the fields this crate
//! reads**, so a rename or removal of one of THOSE still loud-fails;
//! everything else is `Option` or absent from the struct. The drift signal is
//! [`census_and_warn_once`]: every [`TsOrdersEnvelope::parse_page`] call scans
//! the envelope, each order and each leg for keys outside
//! [`ENVELOPE_KNOWN_KEYS`]/[`ORDER_KNOWN_KEYS`]/[`LEG_KNOWN_KEYS`] and logs each
//! distinct one once per process. `TsTimeInForce` and `TsOrderRequest` are
//! OUTBOUND shapes this crate constructs and keep `deny_unknown_fields`.
//!
//! `NextToken` is different in kind: its presence means `Orders[]` is NOT the
//! whole answer, so tolerating it like an extra field would silently treat a
//! truncated order list as complete. Both broker modules send `pageSize` on
//! both order reads, and [`collect_pages`] follows the cursor to exhaustion,
//! decoding every page through the same [`TsOrdersEnvelope::parse_page`]. A
//! cursor still present after [`MAX_ORDER_PAGES`] pages, or one handed back a
//! second time, refuses the read.
//!
//! # Two rejection shapes
//!
//! A malformed write (`orderconfirm`, `orders`) returns a clean 4xx with
//! `{"Error", "Message"}` (MEASURED, 12/12 invalid cases). A well-formed order
//! the venue refuses is a 200: measured with the refusal in `Orders[]`, and
//! documented (OpenAPI `OrderResponses`) with refused members in a top-level
//! `Errors[]` beside the accepted ones; [`placement_members`] reads both. Reads
//! (`balances`, `positions`, `orders`, `historicalorders`) carry an
//! `Errors: []` array **inside** a 200, present even when empty.
//! [`TsOrdersEnvelope`] and the positions parser check `Errors` is empty as
//! part of a successful read.
//!
//! # Foreign rows: every documented value decodes
//!
//! An account's `/orders` and `/historicalorders` listings carry every order on
//! it, including ones placed outside Taji, and those rows are immutable and stay
//! in the 729-day window. A row that refuses to decode fails `orders_since`,
//! which fails the reconcile pass (`stadium/src/reconcile.rs`), and a refusal
//! that repeats every pass halts placement (`stadium/src/actor.rs`). Dropping
//! a foreign row instead would hide it from reconcile's non-halting
//! out-of-scope classification. So **every value the vendor DOCUMENTS must
//! decode, and only genuinely undecodable rows may refuse**:
//!
//! | Refusal | Raised by | Disposition |
//! |---|---|---|
//! | required key missing (`OrderID`, `Status`, `OpenedDateTime`, `Legs`; leg `BuyOrSell`/`ExecQuantity`/`QuantityOrdered`/`Symbol`) | [`TsOrdersEnvelope::parse_page`] | Refuses the whole page: a row without them cannot be described. |
//! | `Errors[]` non-empty, or a `NextToken` that is not a non-empty string | [`TsOrdersEnvelope::parse_page`] | Envelope-level, about a failed read. |
//! | a cursor past [`MAX_ORDER_PAGES`], or a repeated one | [`collect_pages`] | The bound's derivation is in [`MAX_ORDER_PAGES`]'s doc. |
//! | unknown `Status` | [`normalize_state`] | [`STATUS_TABLE`] is v3's own 37-entry `enum`; only a code the vendor adds later refuses. |
//! | `FLL` with `exec_qty == 0` | [`normalize_state`] | Self-contradictory; no documented value produces it. |
//! | non-numeric `ExecQuantity` / `QuantityOrdered` | [`order_exec_qty`], [`fill_completeness`], [`build_legs`] | Guessing a quantity is a money-path lie. |
//! | over-fill (`exec_qty > sum(QuantityOrdered)`) | [`fill_completeness`] -> `Contradiction` | A shape the vendor's contract does not describe; see [`fill_completeness`]'s doc. Positions are read independently, so the position stays visible to reconcile. |
//! | leg `BuyOrSell` outside the four documented values | [`to_side`] | All four (`Buy`, `Sell`, `SellShort`, `BuyToCover`) decode; see [`BUY_OR_SELL_TABLE`]. |
//! | filled leg with no or a non-numeric `ExecutionPrice`; order with no `ClosedDateTime` | [`build_legs`] | Only when an [`Execution`] is synthesized ([`ExecutionSynthesis::CompleteFill`] or [`ExecutionSynthesis::TerminalPartial`]). |
//! | partial fill | [`refuse_incomplete_fill`], via [`build_legs`] under [`ExecutionSynthesis::CompleteFill`] | Unreachable on the reconcile path, where a partial is [`ExecutionSynthesis::TerminalPartial`]. |
//! | unparseable `OpenedDateTime` on the reconcile window filter | [`parse_opened_at`] | The v3 schema types it `date-time`; dropping the row would hide a live order from reconcile. |
//! | unparseable `OpenedDateTime` on a read-back candidate | `options_broker::matches_placement` / [`matches_readback`] | Checked LAST, after legs and price: a row that matched everything else may be this placement, so treating it as a non-match could collapse `Ambiguous` to `One`. |
//! | unreadable direction on a read-back candidate | [`readback_direction`] | A NON-MATCH, not an error: a row proven to carry an undocumented direction is not this placement. |
//!
//! # What this module does NOT cover
//!
//! - **The successful `POST /v3/orderexecution/orders` response shape** is not
//!   modelled as a struct. [`find_order_id`] searches its two candidate
//!   locations; [`echoed_routes`] searches those two plus
//!   `Confirmations[0].Route`, where `orderconfirm` echoes it (MEASURED). A
//!   MISMATCHED route is a hard error, an ABSENT one a loud warning; see
//!   [`route_echo`].
//! - **Whether a leg's `ExecutionPrice` prices its WHOLE `ExecQuantity`.**
//!   [`build_legs`] assumes so and emits ONE [`Execution`] per leg.
//!   **UNMEASURED**: every measured leg has `ExecQuantity` `"1"` or `"0"`, where
//!   an aggregate and a per-fill price are indistinguishable. The order's
//!   top-level [`TsOrder::filled_price`] is parsed but unused.
//! - **A populated FUTURES `Position` object** has not been captured; the
//!   options case is MEASURED (see [`parse_positions`]).
//! - **`StopPrice` on a status row** is unmeasured. [`TsOrder`] omits it, and a
//!   StopMarket row decodes like any other, `StopPrice` counted by
//!   [`census_and_warn_once`].

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::str::FromStr;

use taji_plugin::vendor::brokerage::{Execution, InstrumentPosition, LegState, NetPrice, Side};

use crate::error::TsError;

/// The default route, sent explicitly when the intent names none; a named one
/// is a route `Id` off [`routes_url`]. Either way the echo must equal what was
/// sent ([`route_echo`]).
///
/// `Route: "CME"` is ACCEPTED (HTTP 200) and SILENTLY COERCED to
/// `"Intelligent"` server-side (measured on 9/9 cells of an order-type x
/// duration matrix). Omitting `Route` also resolves to `"Intelligent"` -- but
/// an omitted field is a vendor default that can change silently, so this
/// crate always sends the value explicitly and CHECKS the echo
/// ([`route_echo`]) rather than trusting the coercion to keep resolving the
/// same way forever.
///
/// # The route list is EMPTY for futures and POPULATED for options
///
/// `GET /v3/orderexecution/routes` returns 36 routes, byte-identical sim vs
/// live: **16 `["STOCK"]`, 20
/// `["STOCKOPTION","INDEXOPTION"]` (`CBOE`, `ISE`, `MIAX`, `BOX`, `PHLX`, ...),
/// and ZERO futures.** Both broker modules send this same value, and that
/// asymmetry is why they justify tolerating an ABSENT echo differently -- there
/// is nothing for a futures order to be misrouted TO, while an `INDEXOPTION`
/// order has 20 candidates. See [`route_echo`] and each caller's own match
/// arms.
///
/// A route echoed as something other than this value is a hard error on BOTH
/// asset classes. Measured support for that being a real check rather than a
/// hair-trigger: every captured options row echoes `"Routing": "Intelligent"`
/// -- the value sent, not a resolved exchange -- on both a resting and a filled
/// four-leg SPXW spread.
///
/// Deliberately NOT tested against `Route: "CME"` in this module's tests --
/// that would pin the vendor's silent-coercion behavior as if it were a
/// contract.
pub const ROUTE: &str = "Intelligent";

/// The outbound body for both `POST /v3/orderexecution/orderconfirm` (preview,
/// unused by this adapter) and `POST /v3/orderexecution/orders` (real
/// placement) -- MEASURED to share one request shape (byte-identical request
/// bodies for every one of 6 paired cases).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TsOrderRequest {
    #[serde(rename = "AccountID")]
    pub account_id: String,
    #[serde(rename = "Symbol")]
    pub symbol: String,
    /// A whole-contract count, pre-formatted (e.g. `"1"`) -- see
    /// [`whole_contract_quantity`].
    #[serde(rename = "Quantity")]
    pub quantity: String,
    #[serde(rename = "OrderType")]
    pub order_type: String,
    #[serde(rename = "TradeAction")]
    pub trade_action: String,
    /// `crate::equity_broker::time_in_force`'s: `GTD` carries `Expiration`.
    #[serde(rename = "TimeInForce")]
    pub time_in_force: serde_json::Value,
    #[serde(rename = "Route")]
    pub route: String,
    #[serde(rename = "LimitPrice", skip_serializing_if = "Option::is_none")]
    pub limit_price: Option<String>,
    #[serde(rename = "StopPrice", skip_serializing_if = "Option::is_none")]
    pub stop_price: Option<String>,
    /// [`advanced_options`] of the intent's constraints.
    #[serde(rename = "AdvancedOptions", skip_serializing_if = "Option::is_none")]
    pub advanced_options: Option<serde_json::Value>,
    /// The venue's dedupe key -- see [`order_confirm_id`] for the derivation
    /// and the collision-resistance argument. Never `skip_serializing_if`:
    /// every placement this crate makes is retry-eligible, and an order sent
    /// without a key cannot be recovered from a duplicate refusal if a retry is
    /// later needed for it.
    #[serde(rename = "OrderConfirmID")]
    pub order_confirm_id: String,
}

/// The `Constraints` words `advanced_options` sends.
pub const CONSTRAINTS: [taji_plugin::vendor::brokerage::ConstraintWord; 11] = {
    use taji_plugin::vendor::brokerage::ConstraintWord as W;
    [
        W::AllOrNone,
        W::Activate,
        W::ActivateAt,
        W::Trigger,
        W::Route,
        W::Peg,
        W::ShowOnly,
        W::NonDisplay,
        W::AddLiquidity,
        W::BookOnly,
        W::DiscretionaryPrice,
    ]
};

/// `Constraints` as `AdvancedOptions` fields: `AllOrNone`, one
/// `MarketActivationRules` row per price rule (`RuleType: Price`, its
/// `trigger` as the `TriggerKey`, `STT` when none, its `LogicOperator` the
/// `join` of the rule before it), `TimeActivationRules`,
/// `PegValue` (`BEST`/`MID`), `ShowOnlyQuantity`, `NonDisplay`,
/// `AddLiquidity`, `BookOnly`, `DiscretionaryPrice`; `route` rides the
/// order's `Route`. Echoed on the row as `AON;`, `CND=SPY>2000(STT);`,
/// `TIM=19:00:00;` (measured, `100000062`/`63`); the rest's request shape is
/// the OpenAPI's and their echo strings are unmeasured. A bid/ask trigger is
/// `SBA`/`DBA`, which the venue reads per side (a buy waits on the ask, a sell
/// on the bid; `/activationtriggers`); `SAB`/`DAB`, the inverse, have no word.
///
/// # Errors
/// `Unsupported` naming what TradeStation has no key for: a word outside
/// [`CONSTRAINTS`], a trigger on the order's own stop, a `last_or_bid_ask`
/// or `midpoint` trigger, an `activate_at` on another UTC day than `now`'s:
/// the venue reads its time of day alone (OpenAPI `TimeActivationRules`), so
/// tomorrow's would activate today.
pub fn advanced_options(
    c: &taji_plugin::vendor::brokerage::intent::Constraints,
    now: jiff::Timestamp,
) -> Result<serde_json::Value, taji_plugin::vendor::brokerage::BrokerageError> {
    use taji_plugin::vendor::brokerage::intent::{Join, Rule, Trigger};
    let unsent =
        |word: &str| taji_plugin::vendor::brokerage::BrokerageError::unsent("tradestation", word);
    let other: Vec<&str> = c
        .words()
        .into_iter()
        .filter(|word| !CONSTRAINTS.contains(word))
        .map(taji_plugin::vendor::brokerage::ConstraintWord::wire)
        .collect();
    if !other.is_empty() {
        return Err(unsent(&other.join(", ")));
    }
    if c.trigger.is_some() {
        return Err(unsent("trigger on the order's own stop"));
    }
    let mut options = serde_json::Map::new();
    if c.all_or_none {
        options.insert("AllOrNone".into(), true.into());
    }
    if !c.activate.is_empty() {
        let mut rules = Vec::with_capacity(c.activate.len());
        // The venue ignores the first rule's.
        let mut joined = Join::And;
        for rule in &c.activate {
            // Every other kind is a word outside `CONSTRAINTS`, refused above.
            let Rule::Price(r) = rule else {
                return Err(unsent(rule.word().wire()));
            };
            let key = match r.trigger {
                None | Some(Trigger::Last) => "STT",
                Some(Trigger::DoubleLast) => "DTT",
                Some(Trigger::BidAsk) => "SBA",
                Some(Trigger::DoubleBidAsk) => "DBA",
                Some(Trigger::LastOrBidAsk) => return Err(unsent("trigger last_or_bid_ask")),
                Some(Trigger::Midpoint) => return Err(unsent("trigger midpoint")),
            };
            rules.push(serde_json::json!({
                "RuleType": "Price",
                "Symbol": r.symbol,
                "Predicate": r.predicate,
                "TriggerKey": key,
                "Price": r.price.normalize().to_string(),
                "LogicOperator": std::mem::replace(&mut joined, r.join),
            }));
        }
        options.insert("MarketActivationRules".into(), rules.into());
    }
    if let Some(at) = c.activate_at {
        let day = |t: jiff::Timestamp| t.in_tz("UTC").map(|z| z.date()).ok();
        if day(at) != day(now) {
            return Err(unsent(
                "activate_at on another UTC day: the venue reads its time of day alone",
            ));
        }
        options.insert(
            "TimeActivationRules".into(),
            serde_json::json!([{"TimeUtc": at.to_string()}]),
        );
    }
    if let Some(peg) = &c.peg {
        let word = match peg {
            taji_plugin::vendor::brokerage::Peg::Best => "BEST",
            taji_plugin::vendor::brokerage::Peg::Mid => "MID",
            other => return Err(unsent(&format!("peg {}", other.wire()))),
        };
        options.insert("PegValue".into(), word.into());
    }
    if let Some(shown) = c.show_only {
        options.insert(
            "ShowOnlyQuantity".into(),
            shown.normalize().to_string().into(),
        );
    }
    if c.non_display {
        options.insert("NonDisplay".into(), true.into());
    }
    if c.add_liquidity {
        options.insert("AddLiquidity".into(), true.into());
    }
    if c.book_only {
        options.insert("BookOnly".into(), true.into());
    }
    if let Some(px) = c.discretionary_price {
        options.insert(
            "DiscretionaryPrice".into(),
            px.normalize().to_string().into(),
        );
    }
    Ok(serde_json::Value::Object(options))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TsTimeInForce {
    #[serde(rename = "Duration")]
    pub duration: String,
}

/// A `Legs[]` entry on an OUTBOUND multi-leg request.
///
/// Deliberately a separate type from [`TsOrderLeg`], which is the INBOUND
/// per-leg status row. They share a name on the wire and nothing else: the
/// outbound leg carries exactly three fields, and the inbound one carries
/// fill bookkeeping (`ExecQuantity`, `ExecutionPrice`) that has no meaning on
/// a request. Merging them would have forced every fill field to be
/// `Option` on a struct whose whole job is to loud-fail when a fill field is
/// missing.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TsRequestLeg {
    #[serde(rename = "Symbol")]
    pub symbol: String,
    #[serde(rename = "Quantity")]
    pub quantity: String,
    #[serde(rename = "TradeAction")]
    pub trade_action: &'static str,
}

/// The outbound body for a MULTI-LEG order.
///
/// # Why this is a separate struct from [`TsOrderRequest`]
///
/// It carries NO top-level `Symbol`/`Quantity`/`TradeAction`, and that
/// absence is the measured contract, not an omission. Of the three layouts
/// tried against the real endpoint (measured 2026-08-02):
///
/// | Layout | Result |
/// |---|---|
/// | every leg in `Legs[]`, no top-level trio (**this struct**) | HTTP 200, vendor recognises `Iron Condor`, all 4 legs |
/// | top-level trio populated AND every leg repeated in `Legs[]` | HTTP 200, same result -- the trio is ignored |
/// | top-level trio carries leg 1, `Legs[]` the remaining 3 | HTTP 200 and **SILENTLY DROPS leg 1** -- summary reads `Custom`, 3 legs |
///
/// That third layout is the one the v2 swagger's "top-level required" wording
/// most naturally suggests, and it is accepted without complaint while
/// placing a materially different position. Expressing the trio on this
/// struct at all -- even as `Option` -- would make that shape representable;
/// it is therefore not a field.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TsMultiLegOrderRequest {
    #[serde(rename = "AccountID")]
    pub account_id: String,
    #[serde(rename = "OrderType")]
    pub order_type: &'static str,
    #[serde(rename = "TimeInForce")]
    pub time_in_force: TsTimeInForce,
    #[serde(rename = "Route")]
    pub route: String,
    /// Signed. See [`net_limit_price`] -- the sign is the ONLY thing that
    /// distinguishes a credit from a debit on a spread.
    #[serde(rename = "LimitPrice")]
    pub limit_price: String,
    #[serde(rename = "Legs")]
    pub legs: Vec<TsRequestLeg>,
    /// `AllOrNone` off the kind's constraints.
    #[serde(rename = "AdvancedOptions", skip_serializing_if = "Option::is_none")]
    pub advanced_options: Option<serde_json::Value>,
    /// The venue's dedupe key. See [`TsOrderRequest::order_confirm_id`]'s doc
    /// (shared reasoning, `order_confirm_id` the shared derivation) -- never
    /// `skip_serializing_if`, for the identical reason.
    #[serde(rename = "OrderConfirmID")]
    pub order_confirm_id: String,
}

/// The four option `TradeAction` values, from `(side, opening?)`.
///
/// Options never use the bare `BUY`/`SELL` that equities and futures use; the
/// v2 spec's own enum annotates all four of these `- options`. Getting the
/// open/close half wrong is not cosmetic: closing with `...TOOPEN` asks the
/// venue to establish a NEW opposite position rather than retire the held
/// one, which on a four-leg spread doubles the leg count instead of flattening it.
#[must_use]
pub fn option_trade_action(side: Side, opening: bool) -> &'static str {
    match (side, opening) {
        (Side::Buy, true) => "BUYTOOPEN",
        (Side::Buy, false) => "BUYTOCLOSE",
        (Side::Sell, true) => "SELLTOOPEN",
        (Side::Sell, false) => "SELLTOCLOSE",
    }
}

/// Render a spread's net price into the signed `LimitPrice` string the venue
/// expects: **negative is a credit, positive is a debit.**
///
/// # This sign is the whole contract, and the vendor will not check it
///
/// Measured 2026-08-02. Calibrated
/// first against single legs whose direction is not in doubt -- BUY one call
/// at `LimitPrice "1.00"` echoes `DebitCreditEstimatedCost "100"`, SELL one
/// call at the same price echoes `"-100"` -- which fixes positive as the debit
/// direction.
///
/// On a SPREAD the vendor cannot read direction off `TradeAction` (the legs
/// disagree), and it does not try to infer it from the structure either. Both
/// a textbook credit vertical and a textbook debit vertical echo `"100"` when
/// sent at `"1.00"` and `"-100"` when sent at `"-1.00"`: the sign we send is
/// the sign we get, always, at HTTP 200 either way.
///
/// So a net-credit spread sent at a positive limit is accepted and priced as
/// a DEBIT -- paying to enter a position meant to collect, with the vendor's
/// own summary still naming the structure (`Iron Condor`). There is no venue-side
/// guardrail. This function is the only place that sign is decided.
#[must_use]
pub fn net_limit_price(net: &NetPrice) -> String {
    match net {
        // `validate()` has already refused a non-positive amount, so the
        // negation here cannot produce a confusing "-0" or flip a
        // caller-supplied negative back to a debit.
        NetPrice::Credit(amount) => format!("-{}", amount.normalize()),
        NetPrice::Debit(amount) => amount.normalize().to_string(),
        NetPrice::Even => "0".to_string(),
    }
}

/// Derive the `OrderConfirmID` this crate sends on every placement, from the
/// caller's `intent_id` (`taji_plugin::vendor::brokerage::intent::OrderIntent::intent_id`,
/// always a UUIDv7 minted via `taji_types::ids::mint`). Takes the
/// raw 16 bytes (`Uuid::as_bytes()`) rather than a `uuid::Uuid` parameter, so
/// this crate does not need `uuid` as a direct dependency merely to spell a
/// type name -- every caller already holds a `Uuid` value via
/// `taji_brokerage`'s public API and can call `.as_bytes()` on it without
/// naming the crate that defines the type.
///
/// # Why base64, not a truncated hex string -- this is NOT a truncation
///
/// `OrderConfirmID` is measured to be honoured as a venue dedupe key, capped
/// at 22 characters: `"Order failed. OrderConfirmID must be unique and no
/// longer than 22 characters."`
/// (measured). A UUID's hyphenated form is 36 characters and its bare
/// hex form is 32 -- both too long, and any encoding that fits 128 bits into
/// 22 characters could be mistaken for a lossy truncation. **This one is
/// not, and that distinction is the entire collision-resistance argument.**
///
/// Base64 encodes 6 bits per character. `128 bits / 6 bits-per-char = 21.33`,
/// so `ceil(...) = 22` is the INFORMATION-THEORETIC MINIMUM length any
/// encoding using an alphabet of at most 64 symbols needs to represent a full
/// 128-bit value LOSSLESSLY -- no encoding into a printable alphabet this
/// size could ever do better. [`base64_url_unpadded`] hits that minimum
/// exactly: all 128 bits of the UUID are consumed, and exactly FOUR bits of
/// the output are spare -- `22 chars * 6 bits/char = 132` bits carrying a
/// 128-bit input, so `132 - 128 = 4`. Those 4 are the LOW NIBBLE of the final
/// character, which [`base64_url_unpadded`] builds as `(n >> 12) & 0x3F` from
/// `n = b15 << 16`, i.e. `(b15 & 0x03) << 4` -- its low 4 bits are structurally
/// zero. That is standard for a 16-byte input under this scheme: 16 is not a
/// multiple of 3, so the last 3-byte group is short by 2 bytes and contributes
/// one full byte -- 8 of that group's 12 encodable bits, leaving 4.
///
/// The mapping from a 16-byte input to a 22-character output is INJECTIVE (a
/// bijection onto its image -- the image is not every 22-character string,
/// precisely because that final low nibble is pinned to zero): distinct inputs
/// always produce distinct outputs. There is no hashing, folding, or
/// discarding anywhere in the encode path; each of the 22 output characters is
/// a fixed, invertible function of specific input bits, and every one of the
/// 128 input bits appears in exactly one of them.
/// `tests::order_confirm_id_round_trips_byte_for_byte_through_an_independent_decoder`
/// checks that claim the only way it can be checked: a test-only decoder
/// reassembles the 16 input bytes out of the 22 characters -- alphabet index,
/// 6-bit regrouping, never a re-run of the encoder -- and asserts they equal
/// the input, over all-zero, all-ones, a UUIDv7-shaped vector, fixed
/// adversarial bit patterns, and all 256 values of the final byte (the byte a
/// truncating scheme would drop). That decoder is a LEFT INVERSE: wherever it
/// round-trips, the encode step provably discarded nothing. It runs on a
/// finite vector set, so it is a CHECK ON the structural argument above, not a
/// substitute for it. The same test re-measures the 4-spare-bit figure
/// directly (it asserts 4 bits remain after 16 bytes are emitted, and that
/// they are zero).
///
/// The neighbouring `tests::order_confirm_id_is_deterministic_and_every_bit_survives`
/// proves something strictly WEAKER -- Hamming-1 sensitivity, that flipping
/// any one input bit changes the output. Sensitivity does not imply
/// injectivity; do not cite it as this bijection's evidence.
///
/// So this step introduces ZERO additional collision risk beyond whatever risk
/// already exists in UUIDv7 minting two equal UUIDs -- the question
/// addressed next.
///
/// Contrast a HEX-based scheme (`chars().take(22)` on the 32-character hex
/// form): it keeps only the first 22 of 32 hex characters -- 88 of the UUID's
/// 128 bits survive, discarding the low 40 bits entirely. A hex-based key
/// would need a collision argument bounded to those SURVIVING 88 bits, not
/// the full 128; base64 needs no such narrower argument because nothing is
/// discarded.
///
/// # Collision probability, argued rather than assumed
///
/// Because the encoding is lossless, an `OrderConfirmID` collision requires
/// an `intent_id` collision first. A UUIDv7's layout (RFC 9562 §5.7):
/// a 48-bit millisecond Unix timestamp, a 4-bit version field, then 12+62 =
/// 74 bits that the `uuid` crate's v7 minting fills with fresh randomness (not
/// a monotonic counter), plus a 2-bit variant field. Two intents minted in
/// the exact same millisecond therefore still collide with probability only
/// `2^-74` per pair. Order volumes are single/low-double digits per session;
/// even at an absurd 2^30 (~1 billion) intents
/// ever minted, the birthday-bound collision probability is on the order of
/// `2^60 / 2^75 ~= 2^-15` -- far below any threshold this workspace treats as
/// real risk anywhere else (compare the UUIDv7 collision floor every OTHER
/// consumer of `intent_id` as a dedupe key already relies on, per that
/// field's own doc: "the idempotency key mapped to broker-side dedupe keys").
/// This function adds nothing to that floor; it only re-spells the same 128
/// bits more compactly.
///
/// # The "session/date component", for free
///
/// UUIDv7's leading 48 bits ARE the current millisecond timestamp, so this
/// function's leading ~8 output characters vary deterministically with the
/// calendar day (indeed the hour and second) the intent was minted, with no
/// separate date field bolted on. That is what makes the key unique across a
/// day boundary REGARDLESS of the venue's own `OrderConfirmID` key-space
/// scoping (per-session vs. per-calendar-day vs. permanent), which is
/// unmeasured: a retry happens SECONDS after the original POST and always
/// stays inside the same TradeStation trade day, so a daily (or session)
/// key-space reset can never be reached by any retry this crate issues.
///
/// # The length `debug_assert_eq!` is inert in release -- it is not a runtime guard
///
/// The `debug_assert_eq!(id.len(), 22, ...)` in the body below compiles to
/// NOTHING whenever `debug-assertions` is off, which is Cargo's default for
/// `--release`, and nothing in this workspace turns it back on (the root
/// `Cargo.toml` has no `[profile]` section, and no manifest anywhere in the
/// tree sets `debug-assertions`). In every release build -- i.e. every
/// deployed binary -- that line is absent and guarantees nothing at runtime.
/// It documents a STRUCTURAL invariant rather than checking a data-dependent
/// one: a 16-byte input can only ever encode to 22 characters, the length does
/// not vary with the bytes, so there is no release-time failure mode for it to
/// catch. It does execute under `cargo test`, which builds the test profile
/// with assertions live. The invariant is ENFORCED by
/// `tests::order_confirm_id_is_always_exactly_22_characters_for_any_16_bytes`,
/// not by the `debug_assert_eq!`.
#[must_use]
pub fn order_confirm_id(intent_id_bytes: [u8; 16]) -> String {
    let id = base64_url_unpadded(&intent_id_bytes);
    debug_assert_eq!(
        id.len(),
        22,
        "a 16-byte input must always encode to exactly 22 base64url characters"
    );
    id
}

/// RFC 4648 `base64url` (alphabet `A-Za-z0-9-_`), unpadded. Hand-rolled
/// rather than a dependency: this crate has no `base64` crate today, and the
/// encoding this module needs is exactly ONE fixed-size case
/// ([`order_confirm_id`]'s 16-byte UUID), not a general-purpose codec worth a
/// new dependency for.
///
/// URL-safe alphabet chosen defensively over the standard one (`+`/`/`):
/// nothing on the wire here is a URL, but a value that might appear in logs,
/// error-message text, or a future query-string context is safer carrying no
/// character that ever needs escaping anywhere. A real vendor-generated
/// `OrderConfirmID` HAS been observed using the standard alphabet including
/// `/` (a test fixture, `"Tq7mZ2kWn4Lp/Rx9Ya3vBd"`), which is evidence the
/// venue's field tolerates arbitrary printable characters, not evidence this
/// crate should prefer them.
fn base64_url_unpadded(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).map_or(0, |&b| u32::from(b));
        let b2 = chunk.get(2).map_or(0, |&b| u32::from(b));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((n >> 18) & 0x3F) as usize] as char);
        out.push(ALPHABET[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((n >> 6) & 0x3F) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(n & 0x3F) as usize] as char);
        }
    }
    out
}

/// Detect a venue REFUSAL that arrived as an HTTP 200.
///
/// # Why a 2xx is not an acceptance
///
/// A MALFORMED request is always a clean 4xx, never a 200 (measured). A
/// **well-formed order the venue refuses** is a 200 whose `Orders[0]` carries
/// an `Error` and a `Message` alongside a real `OrderID` (measured):
///
/// ```json
/// {"Orders":[{"Error":"FAILED",
///             "Message":"Order failed. Reason: Only GTC/GTC+/GTD/GTD+ orders when markets are closed",
///             "OrderID":"100000017"}]}
/// ```
///
/// or, as documented, a 200 whose refused member sits in `Errors[]` (see
/// [`placement_members`]).
///
/// A caller that treats 2xx as acceptance reads that as a successful ack and
/// hands stadium an order id for something the venue never accepted.
///
/// Returns the refused attempt's own `OrderID` and the vendor's reason when
/// the answer's first member is a refusal, `None` when it is not.
#[must_use]
pub fn placement_rejection(resp: &serde_json::Value) -> Option<(Option<&str>, String)> {
    let (id, refusal) = placement_members(resp).into_iter().next()?;
    Some((id, refusal?))
}

/// Each member of a placement answer, `Orders[]` then `Errors[]`: its
/// `OrderID`, and the venue's refusal when it is one.
///
/// An `Orders[]` member is a refusal when it carries an `Error` -- keyed on the
/// PRESENCE of `Error`, not on its value being the literal `"FAILED"`: only one
/// refusal string has ever been observed, and pinning it would let any other
/// refusal code through as an acceptance. Every `Errors[]` member is a refusal
/// (OpenAPI `OrderResponses`, POST `/v3/orderexecution/orders` and
/// `/ordergroups`).
#[must_use]
pub fn placement_members(resp: &serde_json::Value) -> Vec<(Option<&str>, Option<String>)> {
    use serde_json::Value;
    let members = |key: &str| {
        resp.get(key)
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    let placed = members("Orders").iter().map(|m| {
        let error = m.get("Error").and_then(Value::as_str);
        let id = m.get("OrderID").and_then(Value::as_str);
        (id, error.map(|e| refusal(m, e)))
    });
    let refused = members("Errors").iter().map(|m| {
        let error = m
            .get("Error")
            .and_then(Value::as_str)
            .unwrap_or("<no Error>");
        let id = m.get("OrderID").and_then(Value::as_str);
        (id, Some(refusal(m, error)))
    });
    placed.chain(refused).collect()
}

/// The venue's refusal of a PUT or a DELETE inside a 2xx: an `Error` on the
/// answer itself or on a member [`placement_members`] reads.
#[must_use]
pub fn change_refusal(resp: &serde_json::Value) -> Option<String> {
    match resp.get("Error").and_then(serde_json::Value::as_str) {
        Some(error) => Some(refusal(resp, error)),
        None => placement_members(resp).into_iter().find_map(|m| m.1),
    }
}

/// `answer`'s refusal in the venue's words, `error` its `Error`.
fn refusal(answer: &serde_json::Value, error: &str) -> String {
    let message = answer.get("Message").and_then(serde_json::Value::as_str);
    format!("{error}: {}", message.unwrap_or("<no Message>"))
}

/// The orders a place of this adapter was already answered with: a read-back
/// for another place adopts none of them.
#[derive(Default)]
pub(crate) struct Placed(std::sync::Mutex<std::collections::HashSet<String>>);

impl Placed {
    pub(crate) fn add(&self, order_id: &str) {
        let mut ids = self.0.lock().expect("never poisoned");
        ids.insert(order_id.to_string());
    }

    /// Whether a read-back may adopt `order`. A rejected one it may not: it may
    /// be an earlier attempt's, and the one hunted live.
    pub(crate) fn may_adopt(&self, order: &TsOrder) -> bool {
        !order.status.eq_ignore_ascii_case("REJ")
            && !(self.0.lock().expect("never poisoned")).contains(&order.order_id)
    }
}

/// Parse the ORIGINAL order's id out of a duplicate-`OrderConfirmID`
/// refusal's `RejectReason`, e.g. `"duplicate order [100000034]"` ->
/// `Some("100000034")`.
///
/// # The measured shape, and why callers parse `RejectReason` rather than the
/// placement POST's own immediate response
///
/// The IMMEDIATE `POST /v3/orderexecution/orders` response for a refused
/// duplicate does NOT name the original order. Measured, it is
/// `{"Error":"FAILED","Message":"Order failed. OrderConfirmID must be unique \
/// and no longer than 22 characters.","OrderID":"100000035"}` -- ONE combined
/// message covering BOTH conditions the field enforces (uniqueness AND
/// length), and the `OrderID` it carries is the REJECTED ATTEMPT's own id
/// (`100000035`), never the original order's. The original's id appears only
/// on the rejected order's OWN status row (fetched via a subsequent
/// `/orders`/`/historicalorders` read, exactly like every other read-back
/// this crate performs), in `RejectReason`:
/// `{"OrderID":"100000035","RejectReason":"duplicate order \
/// [100000034]","Status":"REJ"}`. Recovering the original therefore requires
/// locating the rejected attempt's row and reading THIS field off it, which
/// is why callers do a lookup rather than parsing the immediate POST
/// response.
///
/// Returns `None` for any string that is not this exact shape -- a genuine
/// (non-duplicate) rejection reason must never be mistaken for one that names
/// an adoptable order, and an id containing anything but ASCII digits has
/// never been measured, so it is refused rather than passed through unparsed.
#[must_use]
pub fn duplicate_order_id(reject_reason: &str) -> Option<&str> {
    let inner = reject_reason
        .strip_prefix("duplicate order [")?
        .strip_suffix(']')?;
    (!inner.is_empty() && inner.bytes().all(|b| b.is_ascii_digit())).then_some(inner)
}

/// Decode a `GET /v3/brokerage/accounts/{a}/orders/{ids}` response
/// ("GetOrdersByOrderID"), refusing a HALF-BOGUS batch rather than silently
/// returning only the rows that DID resolve.
///
/// # The hazard this closes
///
/// Measured 2026-08-03: a batch of one
/// real id and one bogus id returns HTTP **200** with `Orders: [<the real
/// row>]` **and** `Errors: [{"Error":"NotFound","Message":"Order ID not \
/// found.","OrderID":"1"}]` both populated. A decoder that reads `Orders[]`
/// and ignores `Errors[]` sees a short list and cannot tell it from a
/// complete one -- the same shape the unpaginated-order-list gap
/// ([`TsOrdersEnvelope`]'s own doc, `NextToken`) wore, in a field a naive
/// decoder never looks at. This crate's convention on every OTHER read
/// endpoint is identical (module doc, "The two different rejection shapes":
/// reads carry `Errors: []` present-even-when-empty inside a 200, and
/// [`TsOrdersEnvelope::parse_page`] already refuses a non-empty one); this
/// function gives `GetOrdersByOrderID` the same treatment.
///
/// A single BOGUS id sent ALONE returns HTTP **404** instead
/// (measured), which never reaches this function at all --
/// it surfaces as `TsError::Api` from the GET itself, before any body is
/// handed here.
///
/// # Errors
///
/// `TsError::UnrecognizedValue` when `Errors` is missing (this crate's
/// "required = exactly what we read" convention -- module doc) or non-empty
/// (fail-closed: the caller must not treat a partial success as a complete
/// answer), or when `Orders` is missing or any row fails to decode as
/// [`TsOrder`].
pub fn parse_orders_by_id(body: &serde_json::Value) -> Result<Vec<TsOrder>, TsError> {
    let errors = body
        .get("Errors")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            TsError::UnrecognizedValue(format!(
                "GetOrdersByOrderID response has no Errors[] array -- every measured read-endpoint \
             envelope carries one, present even when empty (module doc, \"The two different \
             rejection shapes\"): {body}"
            ))
        })?;
    if !errors.is_empty() {
        return Err(TsError::UnrecognizedValue(format!(
            "GetOrdersByOrderID returned a non-empty Errors[] array -- a half-bogus batch is HTTP \
             200 with BOTH Orders[] and Errors[] populated, \
             so this crate treats the whole \
             call as failed rather than trusting the rows that DID resolve: {errors:?}"
        )));
    }
    let orders = body
        .get("Orders")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            TsError::UnrecognizedValue(format!(
                "GetOrdersByOrderID response has no Orders[] array: {body}"
            ))
        })?;
    orders
        .iter()
        .cloned()
        .map(serde_json::from_value)
        .collect::<std::result::Result<Vec<TsOrder>, _>>()
        .map_err(TsError::Json)
}

/// Whether a non-2xx HTTP status on a placement `POST` leaves the outcome
/// UNKNOWN -- i.e. the order may still be live at the venue.
///
/// One predicate, two callers ([`crate::futures_broker`]'s and
/// [`crate::options_broker`]'s `place_submit`), because getting it different in
/// the two adapters would mean one of them silently reporting a live order as a
/// definite failure.
///
/// # The line this draws, and where it comes from
///
/// [`crate::http::TsClient::post_json`] maps a placement's every non-2xx, a
/// 429 named or bare, to [`TsError::Api`] before any body is read (only a
/// budget held before the send answers [`TsError::RateLimited`], unsent), so
/// the status code is the only thing available to classify on. Split:
///
/// | Status | What the venue said | Placement outcome |
/// |---|---|---|
/// | 4xx | it ANSWERED, and the answer was no (bad request, bad credential, unsupported) | DEFINITE non-placement -- `Err` |
/// | 5xx | it did not answer: the request may have reached order execution and been processed with the response lost | **UNKNOWN** |
/// | 429 | a throttle; the vendor never says it precedes order entry, and a proxy's could follow a landed order | **UNKNOWN** |
/// | 408 | the request timed out at the venue or a proxy, which does not say how far it got | **UNKNOWN** |
/// | 3xx | the request was not processed at this URL at all (the order clients follow no redirects) | DEFINITE non-placement -- `Err` |
///
/// # This is NOT a licence to retry
///
/// The status classes here coincide exactly with [`TsError::is_recoverable`]'s
/// `Api` arm (`error.rs:101`) -- and a test pins that they still do, so the two
/// cannot drift apart unnoticed -- but the ACTION is the opposite one.
/// `is_recoverable` answers "may I send this again?"; on a placement the answer
/// is permanently no, because TradeStation echoes no client order id on the
/// order object and a second `POST` places a second order (this module's
/// `OrderConfirmID` section). The only recovery is the read-back QUERY.
#[must_use]
pub fn placement_outcome_unknown(status: u16) -> bool {
    status >= 500 || matches!(status, 408 | 429)
}

/// A `Legs[]` entry inside a `TsOrder` -- the per-contract fill/quantity
/// bookkeeping on a status row (MEASURED on historical orders).
///
/// **Required = exactly the fields this crate reads.** No
/// `deny_unknown_fields` -- see the module doc. DOCUMENTED equity legs omit
/// `Underlying`/`ExpirationDate`, so no unread field is named here.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct TsOrderLeg {
    #[serde(rename = "BuyOrSell")]
    pub buy_or_sell: String,
    #[serde(rename = "ExecQuantity")]
    pub exec_quantity: String,
    /// Absent (not `null` -- the KEY itself is missing) when `ExecQuantity`
    /// is `"0"` (MEASURED, `Status: "OUT"`; a DOCUMENTED `EXP` equity order
    /// has the same shape). Present as a JSON string when a fill occurred.
    ///
    /// **UNMEASURED: whether this is the price for the leg's WHOLE
    /// `ExecQuantity` or the price of one constituent fill.** [`build_legs`]
    /// treats it as the former -- it pairs this price with the full
    /// `ExecQuantity` in a single [`Execution`]. Every captured leg has
    /// `ExecQuantity` `"1"` or `"0"`, where the two readings coincide. The
    /// DOCUMENTED bodies carry larger `ExecQuantity` values (`"2"`, `"250"`,
    /// `"1000"`) each paired with a single `ExecutionPrice`, consistent with
    /// the aggregate reading. If it is a single-fill price on a multi-fill
    /// leg, every synthesized [`Execution`] on a partially-filled order
    /// carries the wrong money value. See also [`TsOrder::filled_price`].
    #[serde(rename = "ExecutionPrice")]
    pub execution_price: Option<String>,
    #[serde(rename = "QuantityOrdered")]
    pub quantity_ordered: String,
    #[serde(rename = "Symbol")]
    pub symbol: String,
    /// `"Open"` / `"Close"` on an option leg row (MEASURED); read for an option
    /// order's `Asked.effect`.
    #[serde(rename = "OpenOrClose")]
    pub open_or_close: Option<String>,
}

/// Every JSON key [`TsOrderLeg`] decodes. Used only by
/// [`census_and_warn_once`]; the type itself does not `deny_unknown_fields`.
const LEG_KNOWN_KEYS: &[&str] = &[
    "BuyOrSell",
    "ExecQuantity",
    "ExecutionPrice",
    "OpenOrClose",
    "QuantityOrdered",
    "Symbol",
];

/// One row of `GET /orders` or `GET /historicalorders`'s `Orders[]` array.
///
/// **Required = exactly the fields this crate reads.** No
/// `deny_unknown_fields` -- see the module doc.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct TsOrder {
    /// `Option` defensively: every MEASURED row is historical/terminal and
    /// carries this field, but no captured row is still-open, so whether a
    /// genuinely OPEN order omits `ClosedDateTime` is unmeasured. Treating it
    /// as required would risk a loud-fail on the one case (open orders) this
    /// adapter reads most routinely.
    #[serde(rename = "ClosedDateTime")]
    pub closed_date_time: Option<String>,
    /// `Option`, not required: NEVER read by this crate ([`build_legs`]
    /// synthesizes its [`Execution`] prices from the per-leg
    /// [`TsOrderLeg::execution_price`] instead), kept only because it is the
    /// other candidate for the open aggregate-vs-fill question -- see that
    /// field's doc. Measured `"0"` on a zero-fill order and the fill price on
    /// a 1-lot fill, which does not separate the two readings.
    #[serde(rename = "FilledPrice")]
    pub filled_price: Option<String>,
    #[serde(rename = "Legs")]
    pub legs: Vec<TsOrderLeg>,
    /// Present only on Limit orders (measured: 3 of 4 sampled rows have it;
    /// the Market-order row does not).
    #[serde(rename = "LimitPrice")]
    pub limit_price: Option<String>,
    #[serde(rename = "OpenedDateTime")]
    pub opened_date_time: String,
    #[serde(rename = "OrderID")]
    pub order_id: String,
    #[serde(rename = "Status")]
    pub status: String,
    /// Why the venue rejected this order, present on a `REJ`/`Rejected` row.
    /// Added for the duplicate-`OrderConfirmID` recovery path: the ORIGINAL
    /// order's id is named here (`"duplicate order [100000034]"`, see
    /// [`duplicate_order_id`]), never on the immediate placement POST
    /// response, which carries only the ambiguous combined "must be unique
    /// and no longer than 22 characters" message (measured). `Option`, not
    /// required: absent on every non-`REJ` row this crate has ever measured.
    #[serde(rename = "RejectReason")]
    pub reject_reason: Option<String>,
    /// `Order.OrderType`: `Market`, `Limit`, `StopMarket` or `StopLimit`. Read to
    /// tell a group's target leg from its stop.
    #[serde(rename = "OrderType")]
    pub order_type: Option<String>,
    /// `Order.StopPrice`, present on a stop or stop-limit row (and on a trailing
    /// stop, where it is the venue's current trigger).
    #[serde(rename = "StopPrice")]
    pub stop_price: Option<String>,
    /// `Order.ConditionalOrders`: measured on SIM 2026-09-23 (bracket
    /// `100000052`) as `OSO` on a parent naming each child, `OSP` on a child
    /// naming its parent, and `BRK`/`OCO` naming a sibling. Absent on a plain
    /// order.
    #[serde(rename = "ConditionalOrders", default)]
    pub conditional_orders: Vec<TsRelationship>,
}

/// One `OrderRelationship` row of [`TsOrder::conditional_orders`].
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct TsRelationship {
    #[serde(rename = "Relationship")]
    pub relationship: String,
    #[serde(rename = "OrderID")]
    pub order_id: String,
}

/// Every JSON key [`TsOrder`] decodes. Used only by [`census_and_warn_once`];
/// the type itself does not `deny_unknown_fields`.
const ORDER_KNOWN_KEYS: &[&str] = &[
    "ClosedDateTime",
    "FilledPrice",
    "Legs",
    "LimitPrice",
    "OpenedDateTime",
    "OrderID",
    "RejectReason",
    "Status",
    "OrderType",
    "StopPrice",
    "ConditionalOrders",
];

/// The envelope both `GET /orders` and `GET /historicalorders` return.
/// `Errors` typed as `Vec<serde_json::Value>` rather than a committed shape:
/// every measured capture has it empty (never populated), so this crate has
/// no evidence for what a populated entry looks like and does not guess.
///
/// No `deny_unknown_fields` -- see the module doc. `Errors`/`Orders` remain
/// required -- both are read on every parse.
///
/// # `NextToken` says the array is not the whole answer
///
/// A paginated read carries a top-level `NextToken`. Its presence does not
/// mean one row carries an extra field; it means the `Orders[]` array itself
/// is not the whole answer. The `since` window this crate requests is clamped
/// to 729 days (`crate::futures_broker`'s `CLAMPED_LOOKBACK`), which maximizes
/// both the number of orders a read can return and the odds of paging.
/// Silently decoding a `NextToken`-bearing envelope would treat a truncated
/// order list as the complete one, and stadium's reconcile reads that output
/// on both the Phase A adoption pool and the Phase B/C terminal-patching paths
/// -- a truncated view there is WORSE than a halt, because it has no visible
/// symptom.
///
/// [`TsOrdersEnvelope::parse_page`] therefore RETURNS the cursor rather than
/// hiding it, and no caller may discard it: [`collect_pages`] is the only
/// production entry point and it follows the cursor to exhaustion. A
/// `NextToken` present but JSON `null` is treated as absent -- UNMEASURED, but
/// the more plausible reading of a "no next page" trailing marker than an
/// actual cursor value, and following it would ask the vendor for a page keyed
/// by the literal string `null`.
///
/// # The paging contract, MEASURED (2026-08-03)
///
/// The v3 spec documents `pageSize` on both
/// `/v3/brokerage/accounts/{accounts}/orders` and
/// `/v3/brokerage/accounts/{accounts}/historicalorders`:
///
/// > "The number of requests returned per page when paginating responses. **If
/// > not provided, results will not be paginated and a maximum of 600 orders
/// > is returned.**"
///
/// and on `nextToken` alongside it:
///
/// > "An encrypted token with a lifetime of 1 hour for use with paginated order
/// > responses. This is returned with paginated results, and used in only the
/// > subsequent request which will return a new nextToken until there are fewer
/// > returned orders than the requested pageSize."
///
/// (the v3 OpenAPI document,
/// the `pageSize` and `nextToken` parameters on both paths; `pageSize`'s schema
/// is `{"type":"integer","minimum":1,"default":600,"maximum":600}`.)
///
/// Measured 2026-08-03: pagination forced on sim against a 28-order account,
/// so the population was far below any cap:
///
/// | `pageSize` | rows returned | `NextToken` | page 2 |
/// |---|---|---|---|
/// | omitted | 28 | **absent** | -- |
/// | `1` | 1 | **present** | 1 row, cursor ADVANCED, token still present |
/// | `600` | 28 | absent | -- |
/// | `28` (== population) | 28 | **absent** | -- |
/// | `27` (== population - 1) | 27 | **present** | the 28th row, and **no** token |
///
/// Three things follow, and all three are load-bearing for [`collect_pages`]:
///
/// 1. **A `NextToken` appears if and only if the vendor withheld rows.** The
///    `28` / `27` pair is the whole rule: same account, same instant, one row of
///    difference, and the token appears exactly on the truncating side.
/// 2. **The last page is marked by the ABSENCE of a token** -- measured on page
///    2 of the `27` arm. That is the loop's termination condition, and it is
///    measured rather than inferred.
/// 3. **The cursor ADVANCES** -- page 2 of both paginated arms held different
///    `OrderID`s than page 1. A cursor that returned page one again would make
///    a follow-the-cursor loop spin.
///
/// The one thing that capture does NOT settle is behaviour at the 600-row
/// boundary itself: the account held 28 orders, so `pageSize=600` was never
/// actually forced to withhold. The measured `27`/`28` pair is what licenses believing it will --
/// it was measured at `27`/`28`, and nothing in the vendor's description makes
/// 600 a special value (the schema's own default is 600).
///
/// [`ORDER_PAGE_SIZE`] is sent on both reads, which is what makes any of this
/// reachable -- see that constant's doc.
#[derive(Debug, Clone, Deserialize)]
pub struct TsOrdersEnvelope {
    #[serde(rename = "Errors")]
    pub errors: Vec<serde_json::Value>,
    #[serde(rename = "Orders")]
    pub orders: Vec<TsOrder>,
}

/// The `pageSize` every order-list read sends, and the only reason it is sent.
///
/// **This value is not a tuning knob. It is what makes truncation
/// REPRESENTABLE.** Omitting `pageSize` puts the vendor on its unpaginated
/// path, which returns at most 600 orders and emits no `NextToken` -- so a
/// truncated list is indistinguishable from a complete one, and neither the
/// cursor loop nor any guard can see it (see [`TsOrdersEnvelope`]'s doc for
/// the full argument and the measurement).
///
/// 600 is the schema maximum (`{"minimum":1,"default":600,"maximum":600}` on
/// both order paths), so
/// it cannot shrink any answer this crate would otherwise have received. Below
/// 600 rows the response is byte-for-byte what it was before; at 600 rows the
/// vendor withholds, a `NextToken` appears, and [`collect_pages`] fetches the
/// rest instead of reporting a short list as complete.
///
/// **Do not lower it.** A smaller page paginates routine reads for no gain:
/// every page is another round trip inside
/// [`crate::futures_broker::READ_OP_BUDGET`], and the row count is identical
/// either way. Measured directly: `pageSize=27` on a 28-order account produced
/// a token where `28` did not.
pub const ORDER_PAGE_SIZE: u32 = 600;

/// Every JSON key [`TsOrdersEnvelope`] decodes. Used only by
/// [`census_and_warn_once`].
const ENVELOPE_KNOWN_KEYS: &[&str] = &["Errors", "Orders"];

/// Every key in a raw JSON object `row` that is not in `known`. Pure and
/// side-effect free; a non-object `row` returns empty rather than erroring --
/// every call site here already knows `row` is an object, since it came from
/// an array [`TsOrdersEnvelope::parse_page`] itself iterated out of a body that
/// will separately be validated by `serde_json::from_value`.
fn unknown_keys(row: &serde_json::Value, known: &[&str]) -> Vec<String> {
    row.as_object()
        .map(|obj| {
            obj.keys()
                .filter(|k| !known.contains(&k.as_str()))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Filter `keys` down to the ones NOT already present in `seen` --
/// `"{context}::{key}"`, so the same key text under two different types
/// (`TsOrder` vs `TsOrderLeg`) is tracked independently -- inserting each
/// newly-seen one into `seen` as it goes. Pure with respect to the process:
/// no global state, no logging, just a `BTreeSet` the caller owns.
///
/// Split out from [`census_and_warn_once`] specifically so the dedup LOGIC is
/// unit-testable against a caller-local `BTreeSet` rather than the
/// process-global [`WARNED_UNKNOWN_KEYS`]. A test that asserted "first call
/// warns, second does not" directly against that global was deterministic in
/// isolation but shared state with every other test in the same `cargo
/// test` binary -- default parallel execution makes the actual interleaving
/// nondeterministic, and a test whose pass/fail depends on it is worse than
/// no test (it reads as flaky and gets re-run until green rather than fixed).
/// A local `BTreeSet` has no such neighbor.
fn newly_seen(
    seen: &mut std::collections::BTreeSet<String>,
    context: &str,
    keys: Vec<String>,
) -> Vec<String> {
    keys.into_iter()
        .filter(|key| seen.insert(format!("{context}::{key}")))
        .collect()
}

/// Process-lifetime memory of which `"{context}::{key}"` pairs have already
/// been logged, so a vendor-additive field warns once per process rather
/// than once per read (`orders_since` runs on every reconcile tick).
static WARNED_UNKNOWN_KEYS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::BTreeSet<String>>,
> = std::sync::OnceLock::new();

/// The compensating control for the drift signal `deny_unknown_fields` used
/// to provide on [`TsOrder`]/[`TsOrderLeg`]/[`TsOrdersEnvelope`] (module doc,
/// "loud-fail on what we depend on, tolerate what we don't"): log every
/// distinct unrecognized key ONCE per process rather than silently dropping
/// it or halting the read on it. `context` names the type the key was seen
/// on (`"TsOrder"`, `"TsOrderLeg"`, `"TsOrdersEnvelope"`) so the log line is
/// actionable without re-deriving which removal let the key through.
///
/// A thin wrapper: [`newly_seen`] carries the actual dedup logic (and its own
/// tests), so this function has exactly one job left to prove -- that it
/// wires that logic to the real process-global [`WARNED_UNKNOWN_KEYS`] and
/// logs -- and exactly one test exercises it for that reason.
fn census_and_warn_once(context: &str, keys: Vec<String>) {
    let seen = WARNED_UNKNOWN_KEYS
        .get_or_init(|| std::sync::Mutex::new(std::collections::BTreeSet::new()));
    let mut seen = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for key in newly_seen(&mut seen, context, keys) {
        log::warn!(
            "tradestation {context} response carried an unrecognized key {key:?} -- a vendor-\
             additive field this crate does not read, not treated as a decode failure \
             (this type deliberately does not deny unknown fields; see this module's doc). \
             Logged once per process."
        );
    }
}

impl TsOrdersEnvelope {
    /// Decode ONE page, and hand its cursor back to the caller.
    ///
    /// **There is exactly one decoder** (this one), and it is deliberately not
    /// paired with a lenient sibling: a second, cursor-blind decode path is how
    /// a truncated order list gets treated as complete. The cursor is a return
    /// VALUE rather than an internal refusal because the honest response to it
    /// depends on something this function cannot see -- whether the caller is
    /// willing to fetch the next page. [`collect_pages`] is that caller, and it
    /// is the only production one.
    ///
    /// Fails closed on a non-empty `Errors[]` -- measured always empty on every
    /// captured read; a populated array on a 200 is treated as a failed read
    /// rather than silently trusted, matching the trait's fail-closed contract
    /// on the money path.
    ///
    /// Runs `census_and_warn_once` over the envelope itself, every order, and
    /// every leg BEFORE the typed decode, so an unmodelled key is observed rather than silently unaccounted for -- see
    /// the module doc. Every page pays this, not just the first: drift on
    /// page 7 is the same drift.
    ///
    /// A `NextToken` present but JSON `null` reads as `None` -- see
    /// [`TsOrdersEnvelope`]'s doc for why that reading rather than a refusal.
    pub fn parse_page(body: &serde_json::Value) -> Result<(Self, Option<String>), TsError> {
        let next_token = match body.get("NextToken").filter(|v| !v.is_null()) {
            None => None,
            Some(serde_json::Value::String(s)) if !s.is_empty() => Some(s.clone()),
            // Never a silent `None`. A cursor that is present, non-null
            // and NOT a usable string means the vendor changed the pagination
            // contract; reading it as "no more pages" would silently truncate
            // the list, which is the exact failure the cursor exists to prevent.
            Some(other) => {
                return Err(TsError::UnrecognizedValue(format!(
                    "orders read carried a top-level NextToken this crate cannot use as a cursor \
                     ({other}) -- every documented value is a non-empty opaque string. \
                     Refusing rather than reading it as \"no more pages\", which would treat a \
                     truncated order list as the whole list with no visible symptom."
                )));
            }
        };
        census_and_warn_once("TsOrdersEnvelope", unknown_keys(body, ENVELOPE_KNOWN_KEYS));
        if let Some(orders) = body.get("Orders").and_then(|v| v.as_array()) {
            for order in orders {
                census_and_warn_once("TsOrder", unknown_keys(order, ORDER_KNOWN_KEYS));
                if let Some(legs) = order.get("Legs").and_then(|v| v.as_array()) {
                    for leg in legs {
                        census_and_warn_once("TsOrderLeg", unknown_keys(leg, LEG_KNOWN_KEYS));
                    }
                }
            }
        }
        let env: TsOrdersEnvelope = serde_json::from_value(body.clone()).map_err(|e| {
            TsError::UnrecognizedValue(format!(
                "orders envelope did not match the decoded shape: {e}"
            ))
        })?;
        if !env.errors.is_empty() {
            return Err(TsError::UnrecognizedValue(format!(
                "orders read carried {} entries in Errors[] -- never observed populated, \
                 so a non-empty array is treated as a failed read rather than \
                 silently accepted: {:?}",
                env.errors.len(),
                env.errors
            )));
        }
        Ok((env, next_token))
    }
}

/// The most pages [`collect_pages`] will fetch for ONE order-list read before
/// refusing.
///
/// # Why a bound exists at all
///
/// An unbounded loop against a paging endpoint is its own hazard: a vendor that
/// returned a cursor forever would spin inside stadium's sequential actor. The
/// MEASURED evidence says it does not happen -- the cursor advances and the
/// last page carries no token ([`TsOrdersEnvelope`]'s doc, points 2 and 3) --
/// so this bound is a backstop against a contract change, not the mechanism the
/// normal path relies on.
///
/// The OTHER shape of that hazard -- a cursor pointing back at a page already
/// fetched -- does **not** reach this bound. [`collect_pages`] remembers every
/// cursor it has followed and refuses a repeat immediately, with its own
/// message; see its "a cursor that does not advance" section for why leaving
/// that case to this bound was the wrong answer. So a read that reaches this
/// number has genuinely fetched that many DISTINCT pages, which is what makes
/// the population derivation below the right way to size it.
///
/// It is also NOT the throughput control. Wall time is already bounded by the
/// total-operation budgets that wrap every `ExecutionOps` method
/// ([`crate::futures_broker::READ_OP_BUDGET`] 25s,
/// [`crate::futures_broker::PLACE_PHASE_BUDGET`] 4s), and an expiry there is
/// a RETRYABLE `BrokerageError::Network`, which is strictly better than this
/// refusal. So the bound is set for POPULATION, not for latency, and set high:
/// its only failure direction that matters is being too LOW, which would
/// refuse every read once an account's history outgrows it.
///
/// # The derivation
///
/// | Input | Value | Source |
/// |---|---|---|
/// | rows per page | 600 | [`ORDER_PAGE_SIZE`] |
/// | window this crate reads | 729 calendar days ~ 500 US trading sessions | `crate::futures_broker::CLAMPED_LOOKBACK` |
/// | orders per session, a heavy automated strategy | 51-75 | an estimate, not a measurement |
///
/// 500 sessions x 75 orders = 37,500 rows = 63 pages for one strategy alone, on
/// an account that may carry other orders too. 128 pages is 76,800 rows: ~154
/// orders per session, every session, for the whole 729-day window -- roughly
/// 2x that estimate.
///
/// At 45-75 orders per session, 600 rows arrives in **8 to 13 trading
/// sessions**, after which `/historicalorders` returns a cursor on every read
/// forever, because the rows are immutable history.
pub const MAX_ORDER_PAGES: u32 = 128;

/// Follow an order-list read's `NextToken` cursor to exhaustion, returning
/// every row from every page.
///
/// `get` performs one HTTP GET and hands back the decoded JSON body; keeping it
/// a parameter is what lets this module stay network-free and offline-testable
/// (module doc) while the paging LOGIC -- the part that can silently truncate a
/// reconcile view -- lives here with the rest of the order decoding, in one
/// implementation both broker modules call.
///
/// Every page goes through [`TsOrdersEnvelope::parse_page`]: the same census,
/// the same typed decode, the same `Errors[]` refusal. There is no second,
/// looser decoder for pages 2..n.
///
/// # What it refuses
///
/// Two things, and they are different failures with different messages:
///
/// 1. **A cursor still present after [`MAX_ORDER_PAGES`] distinct pages** -- a
///    population this crate will not represent in one reconcile view.
/// 2. **A cursor that does not advance** -- see below.
///
/// Proceeding past either would hand stadium's reconcile a list that is short
/// by an unknown amount with no visible symptom, which is worse than a halt.
/// Everything else is FETCHED rather than refused.
///
/// # A cursor that does not advance is caught the moment it repeats
///
/// Every cursor followed on one read is remembered, and a token handed back a
/// second time refuses immediately rather than being followed again. The
/// measured contract is that the cursor ADVANCES ([`TsOrdersEnvelope`]'s doc,
/// point 3) -- so a repeat means that contract no longer
/// holds, and the honest response is to say so.
///
/// [`MAX_ORDER_PAGES`] alone would eventually terminate such a loop, and that
/// is not good enough for three reasons:
///
/// - It would spend 128 round trips first, inside
///   [`crate::futures_broker::READ_OP_BUDGET`] (25s). The budget would almost
///   certainly expire first, and a budget expiry surfaces as a **retryable**
///   `BrokerageError::Network` -- so a permanently stuck cursor would be
///   retried forever instead of being reported as the contract break it is.
/// - `out` would carry the same page's rows 128 times over. A duplicated row
///   set is a worse input to reconcile than a short one, and the refusal that
///   eventually fired would misreport the row count.
/// - The two failures want different messages. "This account holds more orders
///   than one view can carry" and "the vendor's cursor is stuck" call for
///   different actions, and a single message covering both would name a cause
///   the code cannot distinguish.
///
/// A `BTreeSet` of tokens catches an immediate repeat and any longer cycle
/// alike; both are the same defect (a cursor that never terminates), and
/// neither needs the bound to notice it.
///
/// The cursor is appended as `nextToken=<value>` to the SAME URL, preserving
/// `pageSize` and `since` -- the measured shape, `{base}{suffix}&nextToken={t}`,
/// under which the cursor advanced. It is
/// appended through `reqwest::Url`'s own serializer rather than by string
/// concatenation, so an opaque token containing `+` or `/` -- both ordinary
/// base64 alphabet characters, and the token is documented as "encrypted" --
/// is percent-encoded instead of being silently reinterpreted by the server as
/// a space or a path separator.
pub async fn collect_pages<F, Fut>(url: &str, mut get: F) -> Result<Vec<TsOrder>, TsError>
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = Result<serde_json::Value, TsError>>,
{
    let mut out: Vec<TsOrder> = Vec::new();
    let mut next = Some(url.to_string());
    // Every cursor already followed on THIS read. See the "a cursor that does
    // not advance" section above for why the repeat is caught here rather than
    // left to MAX_ORDER_PAGES.
    let mut followed: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for _ in 0..MAX_ORDER_PAGES {
        let Some(page_url) = next.take() else {
            return Ok(out);
        };
        let body = get(page_url).await?;
        let (env, token) = TsOrdersEnvelope::parse_page(&body)?;
        out.extend(env.orders);
        next = match token {
            None => None,
            Some(t) => {
                if !followed.insert(t.clone()) {
                    return Err(TsError::UnrecognizedValue(format!(
                        "orders read at {url} was handed a NextToken it has already followed on \
                         this same read, after {} pages ({} rows) -- the cursor is not advancing, \
                         so following it again would re-fetch a page already counted and could \
                         only ever terminate at MAX_ORDER_PAGES. Refusing now: the measured \
                         contract is that the cursor ADVANCES (TsOrdersEnvelope's doc, point 3), \
                         a repeat means that contract no longer holds, and \
                         the rows collected so far are both incomplete and partly duplicated -- \
                         which is worse than a halt on a path stadium's reconcile reads to decide \
                         whether an order exists.",
                        followed.len(),
                        out.len()
                    )));
                }
                Some(next_page_url(url, &t)?)
            }
        };
    }
    if next.is_none() {
        return Ok(out);
    }
    Err(TsError::UnrecognizedValue(format!(
        "orders read at {url} still carried a NextToken after {MAX_ORDER_PAGES} pages \
         ({} rows), every cursor distinct -- refusing to keep paging. This account holds more \
         orders in the 729-day window than this crate is willing to represent in one reconcile \
         view. (A STUCK cursor cannot reach this branch: a repeated token is refused the moment it \
         repeats, above.) Proceeding with what was fetched would hand stadium's reconcile a list \
         short by an unknown amount with no visible symptom, which is worse than refusing \
         outright. See MAX_ORDER_PAGES for the bound's derivation.",
        out.len()
    )))
}

/// The `/historicalorders` rows a broker last read, kept while every one is
/// terminal: closed rows never change, so the next listing on the same venue
/// day with a `since` on the same day reuses them and reads `/orders` alone. A
/// row the venue still works, or a status the table does not know, is re-read
/// every pass.
///
/// A row that leaves `/orders` now lives only in `/historicalorders` (the
/// evening trade-date roll moves a day's closed rows there at an instant
/// nobody has measured), so the held rows are dropped the moment an `/orders`
/// id they were read beside is gone.
///
/// Matched by `since`'s day, not its instant: the listing's `UNIX_EPOCH` is
/// clamped to `now - 729 days` ([`crate::futures_broker::clamp_since_to_vendor_cap`]),
/// a new instant every pass. A held read never starts later than the one it
/// answers, so it is never short.
#[derive(Default)]
pub(crate) struct HistoryHeld(std::sync::Mutex<Option<Held>>);

struct Held {
    since: jiff::Timestamp,
    day: jiff::civil::Date,
    rows: Vec<TsOrder>,
    /// The `/orders` ids of the latest pass.
    open: std::collections::HashSet<String>,
}

fn order_ids(rows: &[TsOrder]) -> std::collections::HashSet<String> {
    rows.iter().map(|r| r.order_id.clone()).collect()
}

fn venue_day(now: jiff::Timestamp) -> Option<jiff::civil::Date> {
    now.in_tz(crate::futures_broker::VENUE_TZ)
        .ok()
        .map(|z| z.date())
}

impl HistoryHeld {
    /// The held rows when they answer `(since, now)`: read on `now`'s venue day,
    /// from `since`'s venue day, no later than `since`, and no row has left
    /// `/orders` since. `open` is this pass's `/orders` read; every pass that
    /// reads `/orders` calls this, whether or not it reads history.
    pub(crate) fn remembered(
        &self,
        since: jiff::Timestamp,
        now: jiff::Timestamp,
        open: &[TsOrder],
    ) -> Option<Vec<TsOrder>> {
        let mut held = self.0.lock().expect("history is never poisoned");
        let now_open = order_ids(open);
        match held.as_mut() {
            Some(h) if h.open.is_subset(&now_open) => h.open = now_open,
            _ => *held = None,
        }
        let day = venue_day(now)?;
        held.as_ref()
            .filter(|h| h.day == day && h.since <= since && venue_day(h.since) == venue_day(since))
            .map(|h| h.rows.clone())
    }

    /// Hold `rows` for `(since, now)`, read beside the `/orders` rows `open`,
    /// when every row is terminal; else hold nothing.
    pub(crate) fn remember(
        &self,
        since: jiff::Timestamp,
        now: jiff::Timestamp,
        rows: &[TsOrder],
        open: &[TsOrder],
    ) {
        let held = venue_day(now)
            .filter(|_| {
                rows.iter()
                    .all(|r| is_terminal_status(&r.status) == Some(true))
            })
            .map(|day| Held {
                since,
                day,
                rows: rows.to_vec(),
                open: order_ids(open),
            });
        *self.0.lock().expect("history is never poisoned") = held;
    }
}

/// `url` with `nextToken=<token>` appended, preserving every parameter already
/// on it (`pageSize`, and `since` on the historical read).
///
/// Pure and offline-testable, split out from [`collect_pages`] for that reason
/// -- URL assembly on the money path is exactly the kind of string work that
/// looks obviously right and is not.
fn next_page_url(url: &str, token: &str) -> Result<String, TsError> {
    let mut parsed = reqwest::Url::parse(url).map_err(|e| {
        TsError::InvalidRequest(format!(
            "cannot follow an orders cursor: {url} is not a parseable URL ({e})"
        ))
    })?;
    parsed.query_pairs_mut().append_pair("nextToken", token);
    Ok(parsed.to_string())
}

/// Parse `GET /positions`'s body into the neutral `InstrumentPosition` list.
/// The FLAT case (`Positions: []`) is MEASURED (sim/live x futures/margin, all
/// `{"Errors": [], "Positions": []}`) and returns `Ok(vec![])`.
///
/// # Evidence for the populated case
///
/// A populated body was captured on sim with two four-leg SPXW spreads open;
/// this module's tests keep its shape, with generated values, as
/// `measured_populated_positions_json`:
///
/// | Fact | Value |
/// |---|---|
/// | rows | 8 (`Errors: []`) |
/// | `AssetType` | `INDEXOPTION` x8 |
/// | `LongShort` | `Short` x4, `Long` x4 |
/// | `Quantity` | `"-1"` on every `Short`, `"1"` on every `Long` |
/// | `Symbol` | the vendor spelling, e.g. `"SPXW 260612C5880"` |
/// | keys per row | 23, identical on all 8 |
///
/// `"Short"` rows carry a NEGATIVE `Quantity`, as the vendor's own doc says
/// ("NOTE: This value is negative for short positions"). A
/// `"Short"`-with-POSITIVE-`Quantity` row has never been seen, which is why
/// [`warn_once_short_sign_observation`] exists. A populated FUTURES row is
/// uncaptured, and the equity case is DOCUMENTED-only (a populated body from
/// `github.com/antonio-hickey/tradestation-rs`'s mock-server fixture, cited in
/// the tests as `positions_populated_equity.json`).
///
/// # The decode: three load-bearing fields, decoded by agreement
///
/// | Field | JSON shape | Role |
/// |---|---|---|
/// | `Symbol` | string | `instrument_id` |
/// | `Quantity` | string, e.g. `"1000"` | magnitude, via `.abs()` |
/// | `LongShort` | string, exactly `"Long"` or `"Short"` | sign |
///
/// All three are loud-fail if missing or unparseable -- never defaulted,
/// never row-skipped: a silently dropped position row is a position
/// stadium's reconcile does not know exists.
///
/// `InstrumentPosition::side_quantity` is SIGNED (`+` long, `-` short), and
/// `Quantity` ALSO encodes sign, independently of `LongShort`. `LongShort` is
/// the sign authority, `Quantity.abs()` the magnitude authority, and:
/// - a NEGATIVE `Quantity` on a `"Long"` row is a contradiction -- `Err`,
///   naming both values, because the two authorities disagree and this
///   decoder does not pick a winner;
/// - a POSITIVE `Quantity` on a `"Short"` row also contradicts the vendor's
///   stated convention, and is accepted DELIBERATELY, for liveness: `.abs()`
///   still recovers the magnitude, and there is no THIRD field to break the
///   tie. The residual: a vendor `LongShort` mislabel pointing the same
///   direction as the local book would reconcile a wrong-sign world as
///   clean. [`warn_once_short_sign_observation`] makes the case visible;
/// - `Quantity` parsing to exactly zero is `Err` regardless of `LongShort` --
///   a zero-quantity row would make reconcile believe the account is flat
///   while a row for it still exists.
///
/// # Unknown keys on the position row
///
/// Positions are decoded straight off `serde_json::Value`, and the neutral
/// projection is total over exactly the three fields above, so an
/// unrecognized sibling key carries no money meaning (the documented fixture
/// carries `MaintenanceMargin`, which the reference client does not model
/// either). [`parse_position_row`] runs the same once-per-process census as
/// the order rows, against [`POSITION_KNOWN_KEYS`].
///
/// # Not filtered by `AssetType`
///
/// A row of another asset class on the account is account activity, and
/// stadium's reconcile is the right place for that to surface -- not a filter
/// silently dropped in this decoder.
pub fn parse_positions(body: &serde_json::Value) -> Result<Vec<InstrumentPosition>, TsError> {
    let errors = body
        .get("Errors")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            TsError::UnrecognizedValue(
                "positions response missing an Errors[] array (present on every measured read)"
                    .to_string(),
            )
        })?;
    if !errors.is_empty() {
        return Err(TsError::UnrecognizedValue(format!(
            "positions read carried {} entries in Errors[] -- treated as a failed read",
            errors.len()
        )));
    }
    let positions = body
        .get("Positions")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            TsError::UnrecognizedValue("positions response missing a Positions[] array".to_string())
        })?;
    positions.iter().map(parse_position_row).collect()
}

/// Every JSON key [`parse_position_row`] decodes. Used only by
/// [`census_and_warn_once`] -- the manual decode itself enforces nothing
/// against this list (see [`parse_positions`]'s doc).
const POSITION_KNOWN_KEYS: &[&str] = &["Symbol", "Quantity", "LongShort", "AveragePrice"];

/// Process-lifetime memory of which `Short`-row sign observations
/// (`"negative"`/`"positive"`) have already been logged -- mirrors
/// [`WARNED_UNKNOWN_KEYS`]'s reasoning: `positions` runs on every reconcile
/// tick, so this warns once per process rather than once per read.
static WARNED_SHORT_SIGN_OBSERVATIONS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::BTreeSet<String>>,
> = std::sync::OnceLock::new();

/// Which sign-observation key (if any) a `LongShort`/`Quantity` pair should
/// warn on. Pure and side-effect free -- the same split
/// [`census_and_warn_once`] makes from [`newly_seen`], for the same reason:
/// the DECISION is unit-testable directly (including the property that a
/// `"Long"` row -- even the contradiction case, `"Long"` + negative
/// `Quantity`, which [`parse_position_row`] refuses before this is ever
/// called -- never returns `Some`); only the process-global wiring in
/// [`warn_once_short_sign_observation`] needs its own, non-assertive
/// integration test.
fn short_sign_observation_key(long_short: &str, quantity: Decimal) -> Option<&'static str> {
    if long_short != "Short" {
        return None;
    }
    Some(if quantity.is_sign_negative() {
        "negative"
    } else {
        "positive"
    })
}

/// Logs, once per process per sign, the convention a `Short` position row
/// carries: [`parse_position_row`] accepts BOTH a negative `Quantity` (the
/// vendor's documented convention) and a positive one (for liveness, not
/// because it is expected).
///
/// The only `Short` rows ever captured are 4 `INDEXOPTION` rows, every one
/// `Quantity: "-1"` (`measured_populated_positions_json`). The warning stays
/// because a populated FUTURES positions body has never been captured, and
/// per-asset-class spelling differences are real on this API (`Route` vs
/// `Routing`, request vs response `BuyOrSell` casing); and because the
/// `"positive"` branch, the one this warning exists to surface, is unobserved.
fn warn_once_short_sign_observation(instrument_id: &str, quantity_str: &str, key: &'static str) {
    let seen = WARNED_SHORT_SIGN_OBSERVATIONS
        .get_or_init(|| std::sync::Mutex::new(std::collections::BTreeSet::new()));
    let mut seen = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !newly_seen(&mut seen, "PositionShortSign", vec![key.to_string()]).is_empty() {
        log::warn!(
            "tradestation position row {instrument_id:?} is LongShort=\"Short\" with Quantity \
             {quantity_str:?} -- a {key} Quantity on a Short row (see parse_positions's own doc, \
             the \"decoded by agreement\" section, for why both are accepted). Logging the \
             observed sign convention because the only Short rows this crate has ever captured are \
             INDEXOPTION (4 rows, all negative) -- the FUTURES convention is still unmeasured. \
             Logged once per process."
        );
    }
}

/// Decode one `Positions[]` entry. See [`parse_positions`]'s doc for the
/// sign/magnitude decode-by-agreement reasoning this implements.
fn parse_position_row(row: &serde_json::Value) -> Result<InstrumentPosition, TsError> {
    census_and_warn_once("PositionRow", unknown_keys(row, POSITION_KNOWN_KEYS));
    let instrument_id = row
        .get("Symbol")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            TsError::UnrecognizedValue(format!("position row missing a string Symbol: {row}"))
        })?
        .to_string();
    let quantity_str = row
        .get("Quantity")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            TsError::UnrecognizedValue(format!(
                "position row {instrument_id:?} missing a string Quantity: {row}"
            ))
        })?;
    let quantity = Decimal::from_str(quantity_str).map_err(|e| {
        TsError::UnrecognizedValue(format!(
            "position row {instrument_id:?} Quantity {quantity_str:?} is not numeric: {e}"
        ))
    })?;
    let long_short = row
        .get("LongShort")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            TsError::UnrecognizedValue(format!(
                "position row {instrument_id:?} missing a string LongShort: {row}"
            ))
        })?;
    if quantity.is_zero() {
        return Err(TsError::UnrecognizedValue(format!(
            "position row {instrument_id:?} has Quantity {quantity_str:?}, which parses to zero -- a \
             zero-quantity position row would make reconcile believe the account is flat while a row \
             exists for it"
        )));
    }
    if let Some(key) = short_sign_observation_key(long_short, quantity) {
        warn_once_short_sign_observation(&instrument_id, quantity_str, key);
    }
    let side_quantity = match long_short {
        "Long" if quantity.is_sign_negative() => {
            return Err(TsError::UnrecognizedValue(format!(
                "position row {instrument_id:?} is LongShort=\"Long\" but Quantity={quantity_str:?} is \
                 negative -- LongShort is the sign authority and Quantity is the magnitude authority; a \
                 negative Quantity on a Long row is a contradiction between the two, not a case to guess \
                 past"
            )));
        }
        "Long" => quantity,
        "Short" => -quantity.abs(),
        other => {
            return Err(TsError::UnrecognizedValue(format!(
                "position row {instrument_id:?} LongShort {other:?} is neither \"Long\" nor \"Short\""
            )));
        }
    };
    let avg_entry_price = match row.get("AveragePrice").and_then(|v| v.as_str()) {
        None | Some("") => None,
        Some(text) => Some(Decimal::from_str(text).map_err(|e| {
            TsError::UnrecognizedValue(format!(
                "position row {instrument_id:?} AveragePrice {text:?} is not numeric: {e}"
            ))
        })?),
    };
    Ok(InstrumentPosition {
        instrument_id,
        side_quantity,
        avg_entry_price,
        current_price: None,
    })
}

// ------------------------------------------------------- status normalization --

/// Every TradeStation order `Status` code the v3 API can emit:
/// `(code, is_terminal, provenance)`.
///
/// # Source: the vendor's own v3 enumeration (37 rows)
///
/// `components.schemas.Status` and `components.schemas.HistoricalStatus` in
/// the v3 OpenAPI document.
/// The two schemas carry byte-identical `enum` arrays (37 entries each) and
/// byte-identical `description` strings, so `/orders` and `/historicalorders`
/// share one status vocabulary and this one table serves both.
///
/// Completeness is not cosmetic. [`normalize_state`] refuses any code outside
/// this table, and both read paths turn that refusal into a money-path halt:
///
/// | Path | What an unmapped code does |
/// |---|---|
/// | `order_status` | the `Err` reaches the caller; no fills journaled, the order is left open at the venue |
/// | `orders_since` | ONE unmapped row fails the WHOLE pass -- not just that row; the reconcile driver then halts Global |
///
/// An unrelated order on the account resting in `DIS`/`REC`/`PLA`, or an
/// `EXE` (Option Exercise) / `ASS` (Option Assignment), is enough.
///
/// # `is_terminal` is the VENDOR's four-way grouping, not this crate's reading
///
/// The v3 `description` field does not merely list the codes; it files every
/// one of them under one of four headings, and those headings are exactly
/// what this column encodes:
///
/// | Vendor heading | `is_terminal` | Codes |
/// |---|---|---|
/// | `Open` | `false` | ACK ASS BRC BRF BRO CHG CND COR DIS DOA DON ECN EXE FPR LAT OPN OSO OTHER PLA REC RJC RPD RSN STP STT SUS UCN (27) |
/// | `Canceled` | `true` | CAN EXP OUT RJR SCN TSC UCH (7) |
/// | `Rejected` | `true` | REJ (1) |
/// | `Filled` | `true` | FLL FLP (2) |
///
/// v3 states the classification itself, so the column follows the vendor's
/// own words rather than a reading of each code's prose description.
///
/// `CSN` is deliberately ABSENT. The v3 description carries it struck through
/// as `~CSN - Cancel Sent~ **(Deprecated)**` and it is NOT in either schema's
/// `enum` array; adding it would put a code in this table that the vendor's
/// own machine-readable contract says cannot arrive.
///
/// # Where the vendor's grouping is surprising, and why it stands anyway
///
/// Five `Open` codes read as though they were final: `DOA` (Dead), `BRF`
/// (Bracket Filled), `COR` (Fill Corrected), `EXE` (Option Exercise), `ASS`
/// (Option Assignment). They are encoded non-terminal regardless, because
/// this table's job is to transcribe the vendor's contract rather than
/// improve on it, and because the two errors are not symmetric:
///
/// | Error | Cost |
/// |---|---|
/// | wrongly NON-terminal | `StadiumHandle::submit`'s 32 s record wait expires and the order is left open, which a later pass can still resolve |
/// | wrongly TERMINAL | a terminal journaled for an order still working at the venue: an audit lie with a live position behind it |
///
/// Whether any of those five actually rests non-terminally on a v3 wire is
/// **UNMEASURED** -- stated as a residual, not hedged. Observing one is what
/// would license overriding the vendor's grouping, exactly as `REJ` below was
/// overridden by measurement and nothing else.
///
/// # Provenance column: what has actually been seen on the v3 wire
///
/// Four codes, from a live `/stream/orders` connect snapshot (35 frames,
/// sim-api, market open): `OUT` x17, `REJ` x9, `FLL` x2, `ACK` x2. Every other
/// row is DOCUMENTED-ONLY -- named by the vendor's spec, never seen by this
/// crate.
///
/// # The `REJ` row
///
/// A captured v3 rejection, a 4-leg SPXW order the venue refused, carries all
/// four of: `"Status": "REJ"`, `"StatusDescription": "Rejected"`, a populated
/// `"RejectReason"`, and a `"ClosedDateTime"` equal to its `"OpenedDateTime"`.
/// The order never progressed. That is terminal by the venue's own closure
/// stamp, and `REJ` is the sole member of v3's own `Rejected` category. (The v2
/// description calls it "not final status", which is wrong for v3.)
///
/// A non-terminal `REJ` would make [`normalize_state`] hand stadium the
/// passthrough `"rej"`, which reconcile's `map_broker_terminal` does not
/// recognise as any `TerminalState`, so a permanently-dead order would read as
/// working on every pass. `REJ` maps to `"rejected"`, which that same function
/// understands as `TerminalState::Rejected`.
///
/// # The `TSC` row
///
/// v3 files `TSC - Trade Server Canceled` under **`Canceled`**, alongside
/// `CAN`, `EXP` and `OUT`, though its v2 description reads non-final.
/// Non-terminal would repeat the `REJ` defect: lowercase passthrough `"tsc"`
/// -> reconcile's `map_broker_terminal` returns `None` -> a dead order read as
/// working on every pass.
///
/// # The `EXP` row, and case
///
/// The v2 swagger is internally inconsistent: its prose reads
/// `* EXP = Expired Orders` while its `enum:` list spells it `Exp`. v3's `enum`
/// settles it: `EXP`, uppercase. No measured capture contains an `EXP` row.
/// [`normalize_state`] and [`is_terminal_status`] match `status` against this
/// table with `eq_ignore_ascii_case` (not `==`), so a
/// transcription-only case difference is not a second unrecognized-code
/// refusal waiting to happen -- this module's test suite asserts, as a
/// property over the table itself, that no two of the 37 codes collide when
/// compared case-insensitively, which is what makes that comparison safe
/// rather than merely convenient. (They cannot: 36 are distinct three-letter
/// codes and the 37th, `OTHER`, is five letters.) An unrecognized code is
/// still a hard refusal; only the CASE of an otherwise-exact code is
/// forgiving.
///
/// `EXP` also maps to its own `"expired"` state rather than `"cancelled"` --
/// see [`normalize_state`]'s `EXP` case.
pub const STATUS_TABLE: &[(&str, bool, &str)] = &[
    // ---- v3 category `Open` (27 codes) -> NON-terminal ----
    ("ACK", false, "OBSERVED"),          // Received -- 2 frames
    ("ASS", false, "DOCUMENTED-ONLY"),   // Option Assignment
    ("BRC", false, "DOCUMENTED-ONLY"),   // Bracket Canceled
    ("BRF", false, "DOCUMENTED-ONLY"),   // Bracket Filled
    ("BRO", false, "DOCUMENTED-ONLY"),   // Broken
    ("CHG", false, "DOCUMENTED-ONLY"),   // Change
    ("CND", false, "DOCUMENTED-ONLY"),   // Condition Met
    ("COR", false, "DOCUMENTED-ONLY"),   // Fill Corrected
    ("DIS", false, "DOCUMENTED-ONLY"),   // Dispatched
    ("DOA", false, "DOCUMENTED-ONLY"),   // Dead
    ("DON", false, "DOCUMENTED-ONLY"),   // Queued
    ("ECN", false, "DOCUMENTED-ONLY"),   // Expiration Cancel Request
    ("EXE", false, "DOCUMENTED-ONLY"),   // Option Exercise
    ("FPR", false, "DOCUMENTED-ONLY"),   // Partial Fill (Alive)
    ("LAT", false, "DOCUMENTED-ONLY"),   // Too Late to Cancel
    ("OPN", false, "DOCUMENTED-ONLY"),   // Sent
    ("OSO", false, "DOCUMENTED-ONLY"),   // OSO Order
    ("OTHER", false, "DOCUMENTED-ONLY"), // "OrderStatus" not mapped
    ("PLA", false, "DOCUMENTED-ONLY"),   // Sending
    ("REC", false, "DOCUMENTED-ONLY"),   // Big Brother Recall Request
    ("RJC", false, "DOCUMENTED-ONLY"),   // Cancel Request Rejected
    ("RPD", false, "DOCUMENTED-ONLY"),   // Replace Pending
    ("RSN", false, "DOCUMENTED-ONLY"),   // Replace Sent
    ("STP", false, "DOCUMENTED-ONLY"),   // Stop Hit
    ("STT", false, "DOCUMENTED-ONLY"),   // "OrderStatus" Message
    ("SUS", false, "DOCUMENTED-ONLY"),   // Suspended
    ("UCN", false, "DOCUMENTED-ONLY"),   // Cancel Sent
    // ---- v3 category `Canceled` (7 codes) -> TERMINAL ----
    ("CAN", true, "DOCUMENTED-ONLY"), // Canceled
    ("EXP", true, "DOCUMENTED-ONLY"), // Expired -- maps to "expired", not "cancelled"
    ("OUT", true, "OBSERVED"),        // UROut -- 17 frames
    ("RJR", true, "DOCUMENTED-ONLY"), // Change Request Rejected
    ("SCN", true, "DOCUMENTED-ONLY"), // Big Brother Recall
    // TERMINAL on the v3 spec's own `Canceled` grouping -- see this table's
    // "The `TSC` row" section.
    ("TSC", true, "DOCUMENTED-ONLY"), // Trade Server Canceled
    ("UCH", true, "DOCUMENTED-ONLY"), // Replaced
    // ---- v3 category `Rejected` (1 code) -> TERMINAL ----
    // TERMINAL and OBSERVED -- see this table's "The `REJ` row" section.
    ("REJ", true, "OBSERVED"), // Rejected
    // ---- v3 category `Filled` (2 codes) -> TERMINAL ----
    ("FLL", true, "OBSERVED"),        // Filled -- 2 frames
    ("FLP", true, "DOCUMENTED-ONLY"), // Partial Fill (UROut) -- see refuse_incomplete_fill
];

/// Whether `status` is a terminal code, per [`STATUS_TABLE`]. `None` when
/// `status` isn't one of the 37 known rows -- callers that need a definite
/// answer should have already routed through [`normalize_state`], which
/// refuses an unrecognized code outright; this accessor exists for callers
/// (e.g. `cancelable` on an already-normalized snapshot) that just want the
/// terminal flag without re-deriving the full state string.
///
/// Case-insensitive match, like [`normalize_state`] -- see [`STATUS_TABLE`]'s
/// doc for why (the `EXP`/`Exp` transcription defect).
#[must_use]
pub fn is_terminal_status(status: &str) -> Option<bool> {
    STATUS_TABLE
        .iter()
        .find(|(code, _, _)| code.eq_ignore_ascii_case(status))
        .map(|(_, terminal, _)| *terminal)
}

/// Can this order row change anyone's view of venue truth?
///
/// `false` when the row is TERMINAL and executed ZERO **as this endpoint
/// reports it**: it is no working order, and nothing it says can change what
/// `positions_impl` will independently report. That pair is the whole test, and
/// it is the licence a reader needs to SKIP a row whose fields do not decode
/// instead of failing the pass that contains it.
///
/// **Read "executed zero" as a statement about the ROW, not about the order.**
/// `/historicalorders` renders a multi-leg SPREAD order as one synthetic leg
/// with every quantity `"0"`, so an order that filled all four of its legs
/// reports zero here (MEASURED: `Status "FLL"`, `ExecQuantity "0"` in the
/// order-list answer, `ExecQuantity "1"` on each of 4 legs in the brokerage
/// order stream for the same order).
///
/// # Why a skip is safer here than a refusal
///
/// A measured `REJ` row carries one leg with `BuyOrSell "Unknown"` -- a fifth
/// value TradeStation's own OpenAPI does not document for
/// `components.schemas.OrderLeg.BuyOrSell`. [`to_side`] refuses it, correctly;
/// a direction that cannot be read must never be guessed. But refusing the ROW
/// fails the whole `orders_since` pass, and the row is immutable history
/// inside a [`VENDOR_MAX_LOOKBACK_DAYS`](crate::futures_broker::VENDOR_MAX_LOOKBACK_DAYS)-day
/// window, so the failure is PERMANENT -- a SIM balance reset does not purge
/// order history (measured). The chain: `orders_since` -> `Err` ->
/// `reconcile_pass` -> `StadiumError::Brokerage` -> retry budget ->
/// `HaltTaxonomy::ReconcileRetryBudgetExhausted` at `HaltScope::Global` -> every
/// placement refused, and on restart the boot pass propagates.
///
/// # What is deliberately NOT asserted
///
/// This does NOT claim `ExecQuantity` is globally authoritative, and it does not
/// claim a row it rejects is EMPTY. Rows carry `Status "FLL"` WITH an aggregate
/// exec_qty of 0 -- a contradiction of FLL's own documented meaning -- and this
/// sides with the QUANTITY, which on the measured evidence is the side that is
/// WRONG about the world: the order filled and the endpoint collapsed it. So the
/// honest statement of what this function decides is "the venue is not telling us
/// enough here for the row to be usable", not "there is nothing here".
///
/// **The residual cost is therefore real, and it is bounded to one thing:
/// ATTRIBUTION.** A genuinely filled multi-leg order can be skipped, and what is
/// lost is the ability to say "that order was ours and it filled". What is NOT
/// lost is the position, and that is what makes the skip survivable: POSITION
/// EXISTENCE does not come from this feed. `positions_impl` is a separate call
/// answering a separate question, and stadium's reconcile reads it. A position
/// whose originating order was skipped still appears, and lands as
/// `ForeignActivity`: reported, unadopted, LOUD.
///
/// Ownership is NOT part of the test, and that is deliberate: whether a row is
/// "ours" is stadium's question, answered from its journal, and this crate cannot
/// see it -- and a row this endpoint will not describe is equally unusable
/// whoever placed it.
///
/// Every `orders_since` implementation consults this, so the identical row
/// shape skips on every broker.
#[must_use]
pub fn row_holds_nothing(order: &TsOrder) -> bool {
    is_terminal_status(&order.status) == Some(true)
        && order_exec_qty(order).is_ok_and(|q| q == rust_decimal::Decimal::ZERO)
}

/// How many skipped order ids [`SkipLedger`] names before truncating to
/// `+N more`. Five is enough to recognise a familiar set at a glance and short
/// enough that the line stays one line; the FULL list is at `debug!`, one row
/// per line, so nothing is lost by truncating here.
pub const SKIPPED_ID_PREVIEW: usize = 5;

/// One `orders_since` pass's worth of SKIPPED rows, collapsed into a single
/// `warn!`, said once per distinct set by [`SkipWarned`].
///
/// One line per skipped row would repeat the same sentence on every boot and
/// every reconcile poll, burying a genuinely new refusal. [`Self::summary`]
/// says why a row may be dropped and that non-terminal rows still refuse; the
/// per-row detail moves to `debug!` at the call site. Its callers are
/// `TsOptionsBroker::orders_impl`, `TsFuturesBroker::orders_impl` and
/// `TsEquityBroker::snapshots`, as for [`row_holds_nothing`].
#[derive(Debug, Default)]
pub struct SkipLedger {
    ids: Vec<String>,
    by_status: std::collections::BTreeMap<String, u32>,
    reasons: std::collections::BTreeSet<String>,
}

impl SkipLedger {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Note one skipped row. `reason` is the decode error as the caller saw it,
    /// stringified; [`strip_row_context`] removes the per-row decoration so two
    /// rows that failed identically collapse to one entry.
    pub fn record(&mut self, order: &TsOrder, reason: &str) {
        self.ids.push(order.order_id.clone());
        *self.by_status.entry(order.status.clone()).or_default() += 1;
        self.reasons.insert(strip_row_context(reason).to_string());
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// The single line, or `None` when nothing was skipped.
    ///
    /// Pure and separate from [`SkipWarned::warn`] so the wording can be unit-tested
    /// without a log capture -- the same split [`newly_seen`] takes from
    /// [`census_and_warn_once`], and for the same reason.
    #[must_use]
    pub fn summary(&self) -> Option<String> {
        if self.ids.is_empty() {
            return None;
        }
        let mut preview = self
            .ids
            .iter()
            .take(SKIPPED_ID_PREVIEW)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        if self.ids.len() > SKIPPED_ID_PREVIEW {
            preview.push_str(&format!(" +{} more", self.ids.len() - SKIPPED_ID_PREVIEW));
        }
        let statuses = self
            .by_status
            .iter()
            .map(|(s, n)| format!("{s}={n}"))
            .collect::<Vec<_>>()
            .join(", ");
        let reasons = self
            .reasons
            .iter()
            .map(|r| format!("[{r}]"))
            .collect::<Vec<_>>()
            .join(" ");
        Some(format!(
            "{} order row(s) did not decode and are being SKIPPED rather than refused. Statuses: \
             {statuses}. Orders: {preview}. Distinct reason(s): {reasons}. Each is TERMINAL with \
             zero executed quantity AS THIS ENDPOINT REPORTS IT, so it is no working order and \
             nothing it says can change what positions_impl independently reports -- but it is NOT \
             necessarily empty: /historicalorders renders a multi-leg spread as one synthetic \
             zero-quantity leg, so a genuinely filled spread lands here and its fill cannot be \
             ATTRIBUTED to its order (the position itself still surfaces, unadopted, as \
             ForeignActivity). Refusing instead would fail every orders_since pass for as long as \
             the row stays in the {}-day window -- permanent. A \
             non-terminal row, or one with executions, still REFUSES. Said once per distinct set \
             of orders; full per-row detail at DEBUG.",
            self.ids.len(),
            crate::futures_broker::VENDOR_MAX_LOOKBACK_DAYS,
        ))
    }
}

/// The last set of skipped order ids a broker warned about: the kernel lists
/// orders every second, and the same set said every pass is noise.
#[derive(Debug, Default)]
pub struct SkipWarned(std::sync::Mutex<Vec<String>>);

impl SkipWarned {
    /// `ledger`'s summary when its id set differs from the last one seen, else
    /// `None`. An empty pass resets the set, so the same rows returning warn again.
    pub fn line(&self, ledger: &SkipLedger) -> Option<String> {
        let mut ids = ledger.ids.clone();
        ids.sort();
        let mut last = self.0.lock().expect("skip-warned is never poisoned");
        if *last == ids {
            return None;
        }
        *last = ids;
        ledger.summary()
    }

    /// Emit [`Self::line`] as one `warn!`, or nothing.
    pub fn warn(&self, ledger: &SkipLedger) {
        if let Some(line) = self.line(ledger) {
            log::warn!("{line}");
        }
    }
}

/// Undo `TsOptionsBroker::row_err`'s per-row decoration, so two rows that failed
/// for the SAME reason dedupe to one entry in [`SkipLedger::summary`].
///
/// That decorator prefixes every message with
/// `order {id} (Status {s:?}, {n} leg(s), OpenedDateTime {t:?}): `, which makes
/// every string unique per row -- 25 rows would report 25 "distinct" reasons and
/// the set would be worthless. The split is on the FIRST `"): "`, which is that
/// prefix's terminator: the only other `)` it contains is in `leg(s)`, and that
/// one is followed by `,`, not `: `.
///
/// A message with no such prefix is returned unchanged, which is the futures
/// adapter's case -- `TsFuturesBroker::snapshot_from_order` maps through
/// `map_err` with no decoration at all.
#[must_use]
pub fn strip_row_context(reason: &str) -> &str {
    match reason.split_once("): ") {
        Some((prefix, rest)) if prefix.starts_with("order ") => rest,
        _ => reason,
    }
}

/// Map a TradeStation `(Status, aggregate exec_quantity)` pair into stadium's
/// lowercase lifecycle vocab. NOT a pure `&str -> String` on `status` alone --
/// `exec_qty` decides the terminal outcome, because `FLP` ("partially-filled
/// and remaining canceled") is exactly what an IOC market order does on a
/// thin book, including the total-miss case where NOTHING filled. Mapping
/// that to `"filled"` unconditionally is classified `Irreconcilable` on sight
/// by stadium's reconcile (a "filled" order with zero executions is a
/// contradiction the journal has no representation for).
///
/// Rules, applied AFTER `status` is confirmed terminal via [`STATUS_TABLE`]:
/// - non-terminal code: lowercase passthrough (stadium keeps polling),
///   REGARDLESS of `exec_qty` -- a still-open order can carry partial fills
///   without being done.
/// - terminal code, `exec_qty > 0`: `"filled"`. **This function cannot check
///   whether that fill is COMPLETE** -- `exec_qty` is already summed across
///   legs by [`order_exec_qty`], so a four-leg spread whose put side filled and
///   whose call side did not arrives here as a single positive number. See
///   [`refuse_incomplete_fill`] and [`normalize_order_state`], which is the
///   entry point a caller holding the whole [`TsOrder`] should use instead.
/// - terminal code, `exec_qty == 0`: `"cancelled"` -- its own class, never
///   `"filled"` -- EXCEPT:
///   - `REJ`: `"rejected"`, a refusal is not a withdrawal;
///   - `EXP`: `"expired"`, an expiry is not a withdrawal either;
///   - `FLL` (`"Filled"`), where a zero-quantity fill contradicts the code's
///     own name; that combination is REFUSED rather than silently relabeled.
///     It is real: `/historicalorders` renders a multi-leg SPREAD order as ONE
///     synthetic leg (`Spread: "IronCondor"`, `Symbol: "IronCondor"`,
///     `BuyOrSell: "Unknown"`, every quantity `"0"`), so the zero is the
///     PROJECTION's zero, not the order's: the brokerage order stream reports
///     the same order with 4 legs at `ExecQuantity "1"` each (MEASURED). So
///     `(FLL, 0)` means "this endpoint is not telling us the quantity".
///     Emitting `"filled"` would journal a fill whose size this crate does
///     not know; emitting `"cancelled"` would journal a withdrawal that never
///     happened. Refusing is the only honest third answer -- and
///     `orders_since` survives the refusal by SKIPPING the row
///     ([`row_holds_nothing`]), never by relabeling it.
/// - a code outside the 37-row table at all: refused. Getting this wrong
///   leaves a dead order read as working on every pass -- a loud `Err` here
///   is far cheaper.
///
/// Every state string this function can return (`"filled"`, `"cancelled"`,
/// `"rejected"`, `"expired"`) is one reconcile's `map_broker_terminal`
/// recognises as a `TerminalState`; a lowercase passthrough is deliberately
/// one it does not, which is what keeps the order working. Emitting a
/// terminal-intent string that function does NOT carry would leave a dead
/// order working forever, so the four above are the only terminal strings
/// this function may ever grow.
///
/// The table lookup is CASE-INSENSITIVE (`eq_ignore_ascii_case`, not `==`) --
/// see [`STATUS_TABLE`]'s doc. Safe specifically because no two of the 37
/// codes collide when compared case-insensitively (a property this module's
/// tests enforce); an unrecognized code is still refused.
pub fn normalize_state(status: &str, exec_qty: Decimal) -> Result<String, TsError> {
    let (_, terminal, _) = STATUS_TABLE
        .iter()
        .find(|(code, _, _)| code.eq_ignore_ascii_case(status))
        .ok_or_else(|| {
            TsError::UnrecognizedValue(format!(
                "unrecognized TradeStation order Status {status:?} -- not one of the 37 rows in \
             STATUS_TABLE (the v3 Status/HistoricalStatus enum, \
             the vendor's v3 spec downloaded \
             2026-08-11; it carries no version string, so the date is the citation), even \
             case-insensitively; refusing to guess whether it is terminal"
            ))
        })?;
    if !terminal {
        return Ok(status.to_ascii_lowercase());
    }
    if exec_qty > Decimal::ZERO {
        return Ok("filled".to_string());
    }
    // A rejection is its own terminal class, NOT a cancellation. Both end
    // the order, but they are different audit events: `"cancelled"` on a
    // venue refusal would journal a withdrawal stadium never made. Checked
    // before the generic zero-fill fallback below, which would otherwise
    // swallow it. See [`STATUS_TABLE`]'s "The `REJ` row" section.
    if status.eq_ignore_ascii_case("REJ") {
        return Ok("rejected".to_string());
    }
    // An EXPIRY is not a cancellation either, for the identical audit-fidelity
    // reason the `REJ` case above gives: `"cancelled"` on an order the venue
    // aged out would journal a withdrawal stadium never made. `EXP` is v3's
    // `Expired` (STATUS_TABLE's `EXP` section), and reconcile's
    // `map_broker_terminal` carries `"expired" => Some(TerminalState::Expired)`;
    // a terminal-intent string it does NOT recognise would fall through to
    // `None` and leave a dead order working.
    if status.eq_ignore_ascii_case("EXP") {
        return Ok("expired".to_string());
    }
    // `eq_ignore_ascii_case`, not `==`: an exact match here, between two
    // case-insensitive comparisons, would let a `"Fll"` resolve as terminal via
    // the table lookup, miss this guard, and fall through to `"cancelled"`.
    if status.eq_ignore_ascii_case("FLL") {
        return Err(TsError::UnrecognizedValue(format!(
            "Status {status:?} (v3 `FLL`, \"Filled\") arrived with an aggregate exec_qty of 0 -- \
             this contradicts FLL's own documented meaning. OBSERVED, not hypothetical: \
             /historicalorders renders a multi-leg SPREAD order as one synthetic leg with every \
             quantity \"0\", so the zero is that projection's, not the order's (orders 100000024 \
             and 100000021; the brokerage \
             stream reports 100000024 the same day with 4 legs at ExecQuantity 1 each). Refusing \
             rather than emitting \"filled\" (a fill whose size this crate does not know) or \
             \"cancelled\" (a withdrawal that never happened)"
        )));
    }
    Ok("cancelled".to_string())
}

/// [`normalize_state`] for a caller that holds the whole [`TsOrder`] and is on
/// the PLACEMENT/TRACKING path: the same verdict, plus the cross-leg
/// completeness check `(status, exec_qty)` alone cannot express, disposed as a
/// refusal ([`refuse_incomplete_fill`]).
///
/// **This is the entry point `snapshot_from_order` should call when it is
/// answering "may I journal a `Filled` for an order I just placed?".** The
/// reconcile read path calls [`normalize_state_for_reconcile`] instead --
/// see [`fill_completeness`]'s two-question table for why one row gets two
/// different answers.
///
/// The two-step `order_exec_qty` -> `normalize_state` sequence cannot
/// distinguish a whole fill from a partial one, and on a 4-leg spread that
/// distinction is the difference between a `Filled` terminal and a two-leg
/// naked spread.
pub fn normalize_order_state(order: &TsOrder) -> Result<String, TsError> {
    let exec_qty = order_exec_qty(order)?;
    let state = normalize_state(&order.status, exec_qty)?;
    if state == "filled" {
        refuse_incomplete_fill(order, exec_qty)?;
    }
    Ok(state)
}

/// [`normalize_state`] for the RECONCILE READ path (`orders_since`): the same
/// verdict, except that a terminal PARTIAL fill is REPORTED rather than
/// refused: by its own zero-fill word where that is `"cancelled"` or
/// `"expired"` (`FLP` is `"cancelled"`), which stadium's fold reads over the
/// executions as a terminal partial, else as [`TERMINAL_PARTIAL_STATE`] (an
/// `FLL` short of its legs, a `REJ` over a fill).
///
/// `orders_since` answers "what does the venue believe exists?", and refusing
/// to describe a row this crate fully understands makes reconcile blind rather
/// than safe -- permanently, because the row is immutable history (see
/// [`fill_completeness`]'s doc).
///
/// What each stadium path does with a row reported this way:
///
/// | stadium path | What happens |
/// |---|---|
/// | `order_status` | **Never sees this state.** `order_status` passes [`SnapshotPurpose::PlacementOrTracking`], the strict arm, so [`refuse_incomplete_fill`] refuses with `TsError::UnrecognizedValue`, which `map_err` maps to `BrokerageError::Provider` |
/// | reconcile (`orders_since`) | TERMINALIZES it by its word (`stadium::reconcile::map_broker_terminal` maps `"cancelled"`, `"expired"` and [`TERMINAL_PARTIAL_STATE`]). The reconcile patch loop synthesizes one `LegFilled` per execution the snapshot carries, then the single `OrderTerminated`. The executed quantity lands in the ledger and the terminal does not claim the order filled whole |
///
/// # What the snapshot's legs carry in this case
///
/// The executions that DID trade. [`build_legs`] is called with
/// [`ExecutionSynthesis::TerminalPartial`] or, by its own word,
/// [`ExecutionSynthesis::Working`]; each synthesizes an [`Execution`] for every
/// leg with `ExecQuantity > 0` while skipping [`refuse_incomplete_fill`] (the
/// order is KNOWN to be incomplete; refusing it here is exactly what the
/// reconcile path must not do). Withholding them would journal a terminal for
/// an order whose fills were dropped.
pub fn normalize_state_for_reconcile(order: &TsOrder) -> Result<String, TsError> {
    let exec_qty = order_exec_qty(order)?;
    let state = normalize_state(&order.status, exec_qty)?;
    if state != "filled" {
        return Ok(state);
    }
    match fill_completeness(order, exec_qty)? {
        FillCompleteness::Complete => Ok(state),
        FillCompleteness::Partial(why) => match normalize_state(&order.status, Decimal::ZERO) {
            Ok(word) if word == "cancelled" || word == "expired" => Ok(word),
            _ => {
                log::warn!(
                    "{why} REPORTED to stadium's reconcile as {TERMINAL_PARTIAL_STATE:?} rather \
                     than \"filled\": the venue holds a partial position and reconcile must be \
                     told it exists. Refusing the row instead would fail EVERY orders_since pass \
                     for as long as this row stays in the 729-day window, which is permanent. \
                     Stadium TERMINALIZES this string as TerminalState::PartiallyFilled \
                     (map_broker_terminal) and its Phase B/C patch journals a LegFilled for every \
                     execution this snapshot carries, so the executed quantity reaches the ledger \
                     and the terminal does not claim the order filled whole."
                );
                Ok(TERMINAL_PARTIAL_STATE.to_string())
            }
        },
        FillCompleteness::Contradiction(why) => Err(TsError::UnrecognizedValue(format!(
            "{why} This is the ONE row shape orders_since still refuses (rule 3), and the refusal \
             is permanent for as long as the row is in the window. Defensible today -- this shape \
             has never been observed, so there is no triggering value to design a ReconcileView-\
             only report against -- see fill_completeness's own doc for the SnapshotPurpose split \
             this does not take."
        ))),
    }
}

/// WHICH QUESTION a snapshot is being built to answer. The two questions get
/// different answers out of the same row, and the difference is money-path
/// load-bearing -- see [`fill_completeness`]'s two-question table.
///
/// An enum rather than a `bool` deliberately: `snapshot_from_order(order,
/// true)` at a call site says nothing about what `true` means, and this
/// parameter decides whether a partially-filled spread is refused or reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotPurpose {
    /// "May I journal a `Filled` for an order I just placed?" -- `place_order`'s
    /// resolution, the attribute read-back, and `order_status`. A partial fill
    /// is REFUSED here.
    PlacementOrTracking,
    /// "What does the venue believe exists?" -- `orders_since`, stadium's
    /// reconcile view. A partial fill is REPORTED here
    /// ([`normalize_state_for_reconcile`]).
    ReconcileView,
}

/// [`normalize_order_state`] or [`normalize_state_for_reconcile`], per
/// `purpose`. One dispatch, so neither broker module re-derives which question
/// it is asking.
pub fn normalize_state_for(order: &TsOrder, purpose: SnapshotPurpose) -> Result<String, TsError> {
    match purpose {
        SnapshotPurpose::PlacementOrTracking => normalize_order_state(order),
        SnapshotPurpose::ReconcileView => normalize_state_for_reconcile(order),
    }
}

/// The state string a terminal PARTIAL fill whose code is neither a cancel nor
/// an expiry (an `FLL` short of its legs, a `REJ` over a fill) is REPORTED as,
/// on the reconcile read path only -- see [`normalize_state_for_reconcile`].
///
/// # It IS the fifth terminal string, deliberately
///
/// `stadium::event::TerminalState` carries a `PartiallyFilled` variant, and
/// `stadium::reconcile::map_broker_terminal` has an arm for this string. So a
/// row reported this way IS terminalized, as a partial, and the executions
/// that DID trade are journaled as `LegFilled` rows against it (which is why
/// [`build_legs`] does not withhold them -- see [`ExecutionSynthesis`]).
///
/// # Why not `"partially_filled"`
///
/// `"partially_filled"` is a homonym: it is Alpaca's RAW, still-WORKING order
/// status (`taji_alpaca::exec::broker::normalize_alpaca_status` passes it
/// through as a non-terminal), and it is `SimBroker`'s still-working tracking
/// state in stadium (`Script::PerLegPartials`, which `map_broker_terminal`'s `_`
/// arm keeps working). Terminalizing that spelling would falsely terminalize a
/// live working order. `"terminal_partial"` has exactly one meaning: the venue
/// is DONE and executed strictly more than nothing and strictly less than
/// everything.
///
/// The pin in the other direction --
/// `stadium::reconcile`'s `the_venue_terminal_partial_string_is_still_what_the_adapter_reports`
/// -- reads THIS declaration out of this file and fails if it is respelled.
pub const TERMINAL_PARTIAL_STATE: &str = "terminal_partial";

/// Whether an order's legs say its fill was whole, partial, or self-contradictory.
///
/// One predicate, three dispositions -- the same split
/// `census_and_warn_once` makes from `newly_seen`, and for a sharper
/// reason: the two callers are asking DIFFERENT QUESTIONS of the same row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FillCompleteness {
    /// Every leg executed exactly what it ordered.
    Complete,
    /// The venue executed LESS than was ordered, in a way this crate fully
    /// understands. Carries the human-readable description.
    Partial(String),
    /// The row disagrees with itself in a way this crate does NOT understand --
    /// today, only an aggregate `ExecQuantity` GREATER than the total
    /// `QuantityOrdered`. Carries the human-readable description.
    Contradiction(String),
}

/// Classify an order's fill completeness. `exec_qty` is the aggregate from
/// [`order_exec_qty`].
///
/// # Why
///
/// [`order_exec_qty`] sums `ExecQuantity` ACROSS legs, and [`normalize_state`]
/// calls any terminal code with a positive aggregate `"filled"`. On a 4-leg
/// iron condor whose put spread filled and whose call spread did not, that
/// aggregate is `2 > 0`, so stadium would journal a `Filled` terminal for a
/// position that is actually a two-leg naked spread.
///
/// # A VERDICT, not a refusal
///
/// The two callers ask different questions, and only one is answered by
/// refusing:
///
/// | Question | Caller | Right answer to a partial |
/// |---|---|---|
/// | "May I journal a `Filled` for an order I just placed?" | [`normalize_order_state`], and [`build_legs`] on [`ExecutionSynthesis::CompleteFill`] | **Refuse.** A false `Filled` on a 4-leg spread journals a complete position where a naked spread exists. |
/// | "What does the venue believe exists?" | [`normalize_state_for_reconcile`], via `orders_since` | **Report it.** Refusing to describe a row we fully understand makes reconcile BLIND, not safe. |
///
/// Refusing on the second would be catastrophic rather than merely loud. An
/// IOC market order that partially fills with the remainder cancelled (`FLP`)
/// is an ordinary outcome on a thin book, and the row is immutable history: it
/// stays in `/orders` for the trade date and in `/historicalorders` for the
/// whole 729-day window, so EVERY subsequent `orders_since` call would fail
/// identically -> `reconcile_pass` -> `Err` -> the retry budget ->
/// `HaltTaxonomy::ReconcileRetryBudgetExhausted`, and at boot the
/// epoch-anchored pass propagates.
///
/// A whole-pass failure beats per-row leniency when the row is *undecodable*
/// -- an unknown `Status` code has a remedy (add it to [`STATUS_TABLE`]). A
/// partial fill is the opposite: fully decoded and completely understood, with
/// NO remedy at all.
///
/// # `FLP`'s wire shape has NEVER been captured
///
/// `FLP` is v3's `Partial Fill (UROut)`. No measured or DOCUMENTED row carries
/// it (sim fills whole or rests). So two readings of the wire shape are both
/// live, and this check is written to be correct under both:
///
/// | Reading | What the venue does with an unfilled leg | Caught by |
/// |---|---|---|
/// | A | emits the leg with `ExecQuantity: "0"` (the shape every measured zero-fill leg uses) | the cross-leg rule |
/// | B | omits the leg from `Legs[]` entirely | rule 4 -- it is NOT detectable from the leg array, which is exactly why `FLP` is never called Complete |
///
/// # The four rules
///
/// 1. **Any present leg with `ExecQuantity == 0`** while the aggregate is
///    positive: a cross-leg partial -> `Partial`.
/// 2. **`exec_qty < sum(QuantityOrdered)`**: a within-leg partial (e.g. 1 of 2
///    contracts) -> `Partial`.
/// 3. **`exec_qty > sum(QuantityOrdered)`**: an OVER-fill -> `Contradiction`,
///    which BOTH callers refuse. An over-fill is not a partial, so
///    [`TERMINAL_PARTIAL_STATE`] would be a false label for it, and unlike a
///    partial it is not a row this crate understands -- it is a wire-shape
///    violation never observed on any endpoint. This is the one row shape that
///    can still poison an `orders_since` pass permanently -- see "Over-fill on
///    the reconcile path" below.
/// 4. **`FLP` that survives 1-3** -> `Partial`. Under reading B a truncated
///    `Legs[]` looks complete, and `FLP` means by the vendor's own definition
///    that the order did not completely fill -- so `Complete` on an `FLP` row
///    is either reading B lying to us or the code contradicting itself. Neither
///    licenses a `Filled` journal entry.
///
/// `exec_qty <= 0` is `Complete` by construction and never reaches the rules:
/// terminal orders with no fills are `"cancelled"`/`"expired"`/`"rejected"`,
/// and a non-terminal order is EXPECTED to be partially filled and says nothing
/// false by being so.
///
/// # Over-fill on the reconcile path
///
/// "No correct decode exists, so refuse" is sufficient on
/// [`SnapshotPurpose::PlacementOrTracking`], where a wrong guess journals a
/// lie. On [`SnapshotPurpose::ReconcileView`] the question is whether such a
/// row should halt every `orders_since` pass. [`normalize_state_for_reconcile`]
/// answers that differently for `Partial` (it reports it) but still refuses
/// `Contradiction`. Reporting
/// [`TERMINAL_PARTIAL_STATE`] on `ReconcileView` only would be the split. It is
/// not taken because this shape has never been observed, so there is no wire
/// value to design or test it against. `positions` is read independently of
/// `orders_since` (`stadium::reconcile::reconcile_pass`), so an over-filled
/// position still surfaces to reconcile while this refusal blocks the
/// order-level view.
pub fn fill_completeness(order: &TsOrder, exec_qty: Decimal) -> Result<FillCompleteness, TsError> {
    if exec_qty <= Decimal::ZERO {
        return Ok(FillCompleteness::Complete);
    }
    let mut ordered_total = Decimal::ZERO;
    let mut unfilled_legs = Vec::new();
    for (i, leg) in order.legs.iter().enumerate() {
        let exec = Decimal::from_str(&leg.exec_quantity).map_err(|e| {
            TsError::UnrecognizedValue(format!(
                "order {} leg {i} ExecQuantity {:?} is not numeric: {e}",
                order.order_id, leg.exec_quantity
            ))
        })?;
        let ordered = Decimal::from_str(&leg.quantity_ordered).map_err(|e| {
            TsError::UnrecognizedValue(format!(
                "order {} leg {i} QuantityOrdered {:?} is not numeric: {e}",
                order.order_id, leg.quantity_ordered
            ))
        })?;
        ordered_total += ordered;
        if exec.is_zero() {
            unfilled_legs.push(format!("{i}:{}", leg.symbol));
        }
    }
    if !unfilled_legs.is_empty() {
        return Ok(FillCompleteness::Partial(format!(
            "order {} carries Status {:?} with an aggregate ExecQuantity of {exec_qty} but {} of \
             its {} legs executed NOTHING ({}) -- the fill is partial ACROSS legs, so calling it \
             \"filled\" would report a complete position where a partial one exists (a half-filled \
             4-leg spread is a naked spread). A placement answer has no partial terminal; the \
             refresh pass reads it as one. See fill_completeness's own doc.",
            order.order_id,
            order.status,
            unfilled_legs.len(),
            order.legs.len(),
            unfilled_legs.join(", ")
        )));
    }
    if exec_qty > ordered_total {
        return Ok(FillCompleteness::Contradiction(format!(
            "order {} carries Status {:?} with an aggregate ExecQuantity of {exec_qty} against a \
             total QuantityOrdered of only {ordered_total} -- the venue reports executing MORE than \
             was ordered. That is a wire-shape violation this crate has never observed and does not \
             understand, not an ordinary partial fill, so it is refused on every path rather than \
             labelled (rule 3 in fill_completeness's doc).",
            order.order_id, order.status
        )));
    }
    if exec_qty < ordered_total {
        return Ok(FillCompleteness::Partial(format!(
            "order {} carries Status {:?} with an aggregate ExecQuantity of {exec_qty} against a \
             total QuantityOrdered of {ordered_total} -- the fill is partial WITHIN a leg, so \
             calling it \"filled\" would report a quantity the venue never executed. A placement \
             answer has no partial terminal; the refresh pass reads it as one.",
            order.order_id, order.status
        )));
    }
    if order.status.eq_ignore_ascii_case("FLP") {
        return Ok(FillCompleteness::Partial(format!(
            "order {} carries Status {:?} (v3 `FLP`, \"Partial Fill (UROut)\") yet every leg it \
             reports looks completely filled ({exec_qty} of {ordered_total}). FLP's own definition \
             says the order did NOT completely fill, so either the venue omits unfilled legs from \
             Legs[] -- in which case this leg array is truncated and its completeness is an \
             illusion -- or the code contradicts its own row. FLP's wire shape has NEVER been \
             captured by this crate (see fill_completeness's doc), so this is treated as partial \
             rather than picking one of the two readings on the money path.",
            order.order_id, order.status
        )));
    }
    Ok(FillCompleteness::Complete)
}

/// Refuse to call an order `"filled"` when its legs say the fill was PARTIAL --
/// the PLACEMENT/TRACKING disposition of [`fill_completeness`].
///
/// It answers "may I journal a `Filled` for an order I just placed?", and for
/// that question a partial fill has no honest label:
/// `TerminalState::PartiallyFilled` is a terminal the refresh pass reads off
/// the venue, not a placement answer, so a loud refusal is the only truthful
/// answer, and it mirrors the `FLL`-with-zero-quantity refusal in
/// [`normalize_state`] for the same reason.
///
/// The reconcile read path asks a different question and gets a different
/// answer -- see [`normalize_state_for_reconcile`] and [`fill_completeness`]'s
/// two-question table.
pub fn refuse_incomplete_fill(order: &TsOrder, exec_qty: Decimal) -> Result<(), TsError> {
    match fill_completeness(order, exec_qty)? {
        FillCompleteness::Complete => Ok(()),
        FillCompleteness::Partial(why) | FillCompleteness::Contradiction(why) => {
            Err(TsError::UnrecognizedValue(format!(
                "{why} Refused rather than relabeled, because this is the placement/tracking path."
            )))
        }
    }
}

/// Sum a `TsOrder`'s per-leg `ExecQuantity` into the aggregate `exec_qty`
/// [`normalize_state`] needs. Loud-fail on a non-numeric leg quantity (every measured `ExecQuantity` is a clean integer string).
pub fn order_exec_qty(order: &TsOrder) -> Result<Decimal, TsError> {
    order.legs.iter().try_fold(Decimal::ZERO, |acc, leg| {
        Decimal::from_str(&leg.exec_quantity)
            .map(|q| acc + q)
            .map_err(|e| {
                TsError::UnrecognizedValue(format!(
                    "order {} leg ExecQuantity {:?} is not numeric: {e}",
                    order.order_id, leg.exec_quantity
                ))
            })
    })
}

/// Every value a status row's per-leg `BuyOrSell` can carry:
/// `(value, neutral side, provenance)`.
///
/// # Source: the vendor's own v3 enumeration
///
/// `components.schemas.OrderLeg.BuyOrSell` in
/// the v3 OpenAPI document
/// verbatim: *"Identifies whether the order is a buy or
/// sell. Valid values are `Buy`, `Sell`, `SellShort`, or `BuyToCover`."*
/// `components.schemas.OrderLeg1.BuyOrSell` carries the same
/// sentence byte-identically, so `/orders` and `/historicalorders` share one
/// vocabulary and this one table serves both -- exactly as [`STATUS_TABLE`]
/// does for `Status`/`HistoricalStatus`.
///
/// Unlike `Status` the field is a free `"type": "string"` in both schemas, with
/// no `enum` array to transcribe; the four values come from the `description`
/// text alone. Stated rather than glossed: a fifth value the prose does
/// not name would not violate the machine-readable contract, which is why an
/// unrecognized value is still a hard refusal below.
///
/// # Provenance column
///
/// `Buy` x57 and `Sell` x54 across the 111 legs of 30 captured order frames.
/// `SellShort` and `BuyToCover` have NEVER been observed by this crate and are
/// DOCUMENTED-ONLY.
///
/// # Why the two unobserved rows are decoded rather than refused
///
/// The no-silent-defaults rule is against SILENT defaults, not against decoding
/// a value the vendor documents. Both carry an unambiguous direction and no
/// money meaning this crate does not already model -- a short sale IS a sell,
/// a buy-to-cover IS a buy, and the neutral [`Side`] has no open/close axis
/// for the remaining nuance to be lost from. Refusing `SellShort` instead would
/// fail every `orders_since` pass for 729 days on any account where an equity
/// short sale was placed outside Taji, with no remedy (the row is immutable
/// history) -- the chain [`fill_completeness`]'s doc traces.
///
/// The ROW class is MEASURED: a captured account carries an equity order this
/// crate did not place (one `Symbol: "SPY"` leg among 110 `INDEXOPTION` legs).
/// `SellShort` and `BuyToCover` are the two values such a row can carry that
/// this table's first two rows cannot express.
///
/// # A fifth value the vendor does not document, and what the schema does NOT say
///
/// `"Unknown"` is real and routine: `/historicalorders` renders a multi-leg
/// SPREAD order as one synthetic leg carrying it (the brokerage order stream
/// carries the same orders' 4 real legs).
///
/// It is deliberately NOT in this table, and the reason has to be stated
/// carefully. `components.schemas.OrderLeg.BuyOrSell` and `OrderLeg1.BuyOrSell`
/// are `{"type": "string"}` properties whose description reads "Valid values are
/// `Buy`, `Sell`, `SellShort`, or `BuyToCover`" -- **prose, with no `enum`**
/// (the v3 OpenAPI document). So a body carrying `"Unknown"` breaks no
/// machine-checkable rule, and [`to_side`]'s refusal rests on the vendor's
/// DESCRIPTION rather than on a type constraint. That is a good enough reason to
/// refuse -- a direction that cannot be read must never be guessed, and there is
/// no `Side` that means "unknown" -- but it is not the reason "the schema forbids
/// it", and this doc does not claim it is.
pub const BUY_OR_SELL_TABLE: &[(&str, Side, &str)] = &[
    ("Buy", Side::Buy, "OBSERVED"),               // 57 legs, order stream
    ("Sell", Side::Sell, "OBSERVED"),             // 54 legs, order stream
    ("SellShort", Side::Sell, "DOCUMENTED-ONLY"), // an equity short sale IS a sell
    ("BuyToCover", Side::Buy, "DOCUMENTED-ONLY"), // covering a short IS a buy
];

/// A status row's per-leg `BuyOrSell` -> the neutral [`Side`], per
/// [`BUY_OR_SELL_TABLE`].
///
/// # Case-INsensitive
///
/// Aligned with `options_broker::row_direction`, which reads the SAME wire
/// field, and with [`STATUS_TABLE`]'s lookup: a transcription-level case
/// difference is not a real behavior change. [`build_legs`] calls this for
/// EVERY leg of EVERY row, including rows Taji did not place, and
/// `orders_since` propagates one leg's error into a whole-pass failure. A row
/// is immutable history, so a single `"BUY"` where this expected `"Buy"` would
/// fail every subsequent `orders_since` call for as long as that row stays in
/// the 729-day window. An unrecognized VALUE is still a hard refusal; only its
/// CASE is forgiven.
///
/// The case-insensitive comparison is safe over four values for the same
/// reason it is over 37 status codes: no two collide when compared that way (a
/// property this module's tests enforce over the table rather than assume).
///
/// # EXE / ASS rows are uncaptured
///
/// `STATUS_TABLE` carries `EXE` (Option Exercise) and `ASS` (Option
/// Assignment), both DOCUMENTED-ONLY. A venue-generated exercise or assignment
/// row appears at every option expiry and is generated by the venue rather
/// than by any request this crate sent, so it is the row family most likely to
/// spell a field differently. Its wire shape has never been captured, so this
/// function's robustness to it rests on the argument above, not on a fixture.
fn to_side(buy_or_sell: &str) -> Result<Side, TsError> {
    BUY_OR_SELL_TABLE
        .iter()
        .find(|(value, _, _)| value.eq_ignore_ascii_case(buy_or_sell))
        .map(|(_, side, _)| *side)
        .ok_or_else(|| {
            TsError::UnrecognizedValue(format!(
                "leg BuyOrSell {buy_or_sell:?} is none of \"Buy\", \"Sell\", \"SellShort\" or \
                 \"BuyToCover\", even case-insensitively -- the four values \
                 components.schemas.OrderLeg.BuyOrSell (and OrderLeg1.BuyOrSell) DESCRIBE in \
                 the OpenAPI document (the vendor's v3 spec, downloaded \
                 2026-08-11; it carries no version string, so the date is the citation). Those \
                 four are stated in PROSE with no schema-level enum, so a body returning \
                 something else breaks no machine-checkable rule -- the constraint is the \
                 vendor's own description, and this refusal rests on that, not on a type. \
                 Refusing to guess a direction. Known source of \"Unknown\": /historicalorders \
                 renders a multi-leg spread as ONE synthetic leg carrying it (see \
                 the order-list capture)"
            ))
        })
}

/// How [`build_legs`] synthesizes [`Execution`]s for this snapshot, and
/// whether it first ASSERTS that every leg executed what it ordered.
///
/// Three answers, on the type:
///
/// | Variant | `refuse_incomplete_fill` runs | Executions synthesized |
/// |---|---|---|
/// | [`Self::CompleteFill`] | YES -- the caller has ASSERTED the whole order filled | yes, per leg with `ExecQuantity > 0` |
/// | [`Self::TerminalPartial`] | no -- the caller has already CLASSIFIED this row incomplete | yes, per leg with `ExecQuantity > 0` |
/// | [`Self::Working`] | no | yes, per leg with `ExecQuantity > 0`: the cumulative so far |
///
/// `TerminalPartial`, and `Working` over a cancelled or expired partial, are
/// reachable only from the reconcile read path
/// ([`normalize_state_for_reconcile`]); the placement/tracking path still
/// refuses a partial outright -- that path's state is either `"filled"` or an
/// `Err`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionSynthesis {
    /// The order's normalized state is `"filled"`: every leg is asserted to
    /// have executed its full `QuantityOrdered`, and [`refuse_incomplete_fill`]
    /// enforces that assertion before any leg is built.
    CompleteFill,
    /// The order's normalized state is [`TERMINAL_PARTIAL_STATE`]: the venue is
    /// done and executed strictly less than was ordered. The legs that traded
    /// carry their executions; the legs that did not carry none.
    TerminalPartial,
    /// Anything else -- an open order, a zero-fill terminal (no leg with
    /// `ExecQuantity > 0`, so nothing to synthesize), or a cancel or an expiry
    /// over part of the order, which the reconcile path reports by its word. An open order's partial is
    /// reported as it grows: the SAME `{order_id}:{leg}` id carrying a larger
    /// cumulative each read, which stadium books as `{order_id}:{leg}@{cum}`
    /// increments (`stadium::halt::cumulative_increments`).
    Working,
}

impl ExecutionSynthesis {
    /// The one place a normalized state string decides this. Both TradeStation
    /// broker modules call it, so neither re-derives the mapping.
    pub fn for_state(state: &str) -> Self {
        match state {
            "filled" => Self::CompleteFill,
            TERMINAL_PARTIAL_STATE => Self::TerminalPartial,
            _ => Self::Working,
        }
    }
}

/// Build the neutral `LegState`s for a status snapshot, synthesizing an
/// [`Execution`] on a leg when `executions` says to AND that leg's own
/// `ExecQuantity > 0` (see [`ExecutionSynthesis`] for the three verdicts).
/// `execution_id` is keyed `{order_id}:{leg}` (`leg` = the 0-based index into
/// `Legs[]`) so a genuine multi-leg fill gets one execution id per leg rather
/// than one id collapsing every leg together, which would make the journal's
/// `(broker, execution_id)` dedupe silently swallow every leg but the first.
///
/// MEASURED: a 4-leg SPXW spread filled whole, one `ExecutionPrice` per leg
/// (18.8 / 0.6 / 0.4 / 0.1), decoded to `100000024:0`..`:3`. Single-leg is a
/// FUTURES property, not an account property -- which is what
/// [`matches_readback`]'s leg-count check rests on.
///
/// An open order's legs carry their cumulative so far under the same id
/// ([`ExecutionSynthesis::Working`]); stadium books each growth once.
///
/// # `CompleteFill` is an ASSERTION about every leg, and is checked
///
/// [`ExecutionSynthesis::CompleteFill`] means the caller has already classified
/// the whole order `"filled"`. A leg with `ExecQuantity == 0` under that
/// classification would be a leg that never traded, sitting inside a snapshot
/// labelled complete -- the half-fill in [`fill_completeness`]'s doc,
/// expressed one layer down, and it is refused here for the same reason: there
/// is no honest `LegState` for it.
///
/// This is the SECOND enforcement point, deliberately. [`normalize_order_state`]
/// is the first and gives the better message, but it only fires for callers
/// that adopt it; `build_legs` already receives the verdict on every production
/// path, so the guard is live regardless.
///
/// **The guard fires on `CompleteFill` and nothing else, which is exactly how
/// the reconcile read path stays live.** A caller that classified the row
/// [`TERMINAL_PARTIAL_STATE`] (or by its cancel or expiry) rather than
/// `"filled"` passes [`ExecutionSynthesis::TerminalPartial`] (or `Working`),
/// so no refusal fires -- the row's
/// incompleteness is the thing already known about it, and refusing it would
/// blind reconcile to a position that exists. It gets the executions that DID
/// trade, because stadium journals them (see [`normalize_state_for_reconcile`]'s
/// "what the snapshot's legs carry"). That is the mechanism by which one row
/// can be refused on the placement path and reported on the reconcile path.
pub fn build_legs(
    order: &TsOrder,
    executions: ExecutionSynthesis,
) -> Result<Vec<LegState>, TsError> {
    if executions == ExecutionSynthesis::CompleteFill {
        refuse_incomplete_fill(order, order_exec_qty(order)?)?;
    }
    order
        .legs
        .iter()
        .enumerate()
        .map(|(i, leg)| {
            let side = to_side(&leg.buy_or_sell)?;
            let qty = Decimal::from_str(&leg.exec_quantity)
                .map_err(|e| TsError::UnrecognizedValue(format!("order {} leg {i} ExecQuantity {:?} is not numeric: {e}", order.order_id, leg.exec_quantity)))?;
            let executions = if qty > Decimal::ZERO {
                let price_str = leg.execution_price.as_deref().ok_or_else(|| {
                    TsError::UnrecognizedValue(format!(
                        "order {} leg {i} has ExecQuantity {qty} > 0 but no ExecutionPrice -- a filled \
                         leg without a fill price is a wire-shape violation this crate refuses to \
                         paper over",
                        order.order_id
                    ))
                })?;
                let price = Decimal::from_str(price_str)
                    .map_err(|e| TsError::UnrecognizedValue(format!("order {} leg {i} ExecutionPrice {price_str:?} is not numeric: {e}", order.order_id, i = i)))?;
                // NOT `unwrap_or_default()`. `Execution::timestamp` is
                // the journal's only wire-provenance stamp for this fill, and
                // an empty string is a plausible-looking wrong value that
                // survives every downstream check -- the same class as the
                // `Stamp` seam in `crate::error`. Every measured filled row
                // carries `ClosedDateTime`; the field is `Option` only because an
                // OPEN order's shape is unmeasured (see `TsOrder::closed_date_time`).
                // An open row states no fill instant, so its partial wears the
                // instant the order opened, the one the row does state.
                let timestamp = match (&order.closed_date_time, executions) {
                    (Some(closed), _) => closed.clone(),
                    (None, ExecutionSynthesis::Working) => order.opened_date_time.clone(),
                    (None, _) => {
                        return Err(TsError::UnrecognizedValue(format!(
                            "order {} leg {i} synthesizes an Execution (terminal order, ExecQuantity \
                             {qty} > 0) but the order carries no ClosedDateTime -- refusing to stamp a \
                             money-path fill with an empty string",
                            order.order_id
                        )));
                    }
                };
                vec![Execution {
                    corrects: None,
                    price,
                    quantity: qty,
                    timestamp,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: Some(format!("{}:{i}", order.order_id)),
                }]
            } else {
                Vec::new()
            };
            Ok(LegState {
                instrument_id: leg.symbol.clone(),
                side,
                executions,
                role: None,
                order_id: None,
                state: None,
                tranche: None,
                price: None,
                filled: Some(qty),
                limit: None,
            })
        })
        .collect()
}

// ---------------------------------------------- placement-response probing --

/// Locate `OrderID` in a `POST /v3/orderexecution/orders` success body.
/// Searches two locations because the real shape is UNMEASURED (see this
/// module's doc).
pub fn find_order_id(resp: &serde_json::Value) -> Option<&str> {
    resp.get("Orders")
        .and_then(|o| o.as_array())
        .and_then(|a| a.first())
        .and_then(|o| o.get("OrderID"))
        .and_then(|v| v.as_str())
        .or_else(|| resp.get("OrderID").and_then(|v| v.as_str()))
}

/// Every location in a placement response where this crate looks for a route
/// echo, paired with the value found there. Returns ALL hits rather than the
/// first, so a response that carries a route in two places and DISAGREES with
/// itself is caught instead of being decided by an arbitrary search order.
///
/// # The request spells it `Route`; the READ-BACK spells it `Routing`
///
/// The two spellings are not interchangeable: every echo the vendor emits on an
/// order object is keyed `Routing`, so searching only `Route` would make
/// [`route_echo`] return [`RouteEcho::Absent`] for a response that WAS
/// carrying an echo, and the mismatch check could never fire.
///
/// | Location | Evidence class | Citation |
/// |---|---|---|
/// | `Confirmations[0].Route` | MEASURED | 12/12 `orderconfirm` cells, every one `"Intelligent"`. The `orderconfirm` preview is the only endpoint measured to use the `Route` spelling |
/// | `Orders[0].Routing` | MEASURED, one layer up | `"Routing": "Intelligent"` on the order object of a resting and a filled 4-leg SPXW spread; in every DOCUMENTED equity status row. `Orders[0]` is where a placement response nests an order object |
/// | `Routing` (bare) | MEASURED, flat-object shape | a `/v3/brokerage/stream/accounts/{id}/orders` frame IS a bare order object with `Routing` at the top level (30 order frames, `Routing == "Intelligent"`) |
/// | `Orders[0].Route` | speculative | the request spelling, one layer up |
/// | `Route` (bare) | speculative | the request spelling |
///
/// `Confirmations[0].Routing` is deliberately NOT searched. Every measured
/// confirmation object spells it `Route`; adding the other spelling there
/// would be inventing a shape rather than recording one. The two speculative
/// `Route` locations remain because the real `POST /v3/orderexecution/orders`
/// success body has never been captured.
#[must_use]
pub fn echoed_routes(resp: &serde_json::Value) -> Vec<(&'static str, &str)> {
    let mut found = Vec::new();
    let first_of = |key: &str| -> Option<&serde_json::Value> { resp.get(key)?.as_array()?.first() };
    if let Some(r) = first_of("Confirmations")
        .and_then(|c| c.get("Route"))
        .and_then(|v| v.as_str())
    {
        found.push(("Confirmations[0].Route", r));
    }
    if let Some(r) = first_of("Orders")
        .and_then(|o| o.get("Routing"))
        .and_then(|v| v.as_str())
    {
        found.push(("Orders[0].Routing", r));
    }
    if let Some(r) = first_of("Orders")
        .and_then(|o| o.get("Route"))
        .and_then(|v| v.as_str())
    {
        found.push(("Orders[0].Route", r));
    }
    if let Some(r) = resp.get("Routing").and_then(|v| v.as_str()) {
        found.push(("Routing", r));
    }
    if let Some(r) = resp.get("Route").and_then(|v| v.as_str()) {
        found.push(("Route", r));
    }
    found
}

/// `GET /v3/orderexecution/routes`.
#[must_use]
pub fn routes_url(client: &crate::http::TsClient) -> String {
    client.v3_url("orderexecution/routes")
}

/// `{"Routes": [{Id, Name, AssetTypes}]}`, the OpenAPI example's shape: its
/// `Routes` schema names the ELEMENT, so the wrapper is pinned off the example
/// alone (unmeasured).
pub fn parse_routes(
    body: &serde_json::Value,
) -> Result<Vec<taji_plugin::vendor::brokerage::VenueRoute>, TsError> {
    let rows = body
        .get("Routes")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            TsError::UnrecognizedValue(format!("routes answered without Routes[]: {body}"))
        })?;
    rows.iter()
        .map(|r| {
            let text = |key: &str| {
                r.get(key)
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| {
                        TsError::UnrecognizedValue(format!("a route without {key}: {r}"))
                    })
            };
            Ok(taji_plugin::vendor::brokerage::VenueRoute {
                id: text("Id")?,
                name: text("Name")?,
                asset_types: r
                    .get("AssetTypes")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|t| t.as_str().map(str::to_string))
                    .collect(),
            })
        })
        .collect()
}

/// The three-way verdict on a placement response's `Route` echo. Deliberately
/// NOT a `Result`: the absent case is not a failure (see [`route_echo`]).
#[derive(Debug, PartialEq)]
pub enum RouteEcho<'a> {
    /// Every location that carried a route carried the one sent.
    Matches,
    /// A route echo disagreed with what was sent. The caller MUST treat this as
    /// fatal -- see [`route_echo`].
    Mismatch {
        location: &'static str,
        got: &'a str,
    },
    /// No searched location carried a route at all.
    Absent,
}

/// Classify a placement response's `Route` echo. The echo is the only way to
/// know where an order actually routed: `Route: "CME"` is silently coerced to
/// `"Intelligent"` server-side (see [`ROUTE`]'s doc), so trusting the request
/// we sent rather than the echo would be trusting a vendor default that can
/// change without notice.
///
/// # This function CLASSIFIES; the caller decides severity
///
/// Deliberately: there are two callers with different
/// facts behind them ([`crate::futures_broker::TsFuturesBroker`]'s
/// `place_submit` and [`crate::options_broker::TsOptionsBroker`]'s). Both treat
/// [`RouteEcho::Mismatch`] as FATAL, with the acked `OrderID` carried INTO the
/// error text. Both treat [`RouteEcho::Absent`] as a WARNING -- but for
/// arguments that do not transfer between them, so each states its own in its
/// own match arm rather than inheriting this one. See [`ROUTE`]'s "The route
/// list is EMPTY for futures and POPULATED for options".
///
/// # Why absent is not an error, and mismatched still is
///
/// Refusing an absent echo BEFORE [`find_order_id`] would discard a live
/// order's id along with the refusal: an orphan at the venue with no
/// `OrderAcked` in stadium's journal, unadoptable by reconcile Phase A because
/// `ExecutionOps::expected_ref` is `None` for both adapters. That failure mode
/// is strictly worse than the risk it guards. For FUTURES the venue has no
/// futures route to begin with (36 routes, zero futures) and all 12 measured
/// order-execution responses echo the same `"Intelligent"` regardless of what
/// was requested, so a MISSING echo tells us nothing new. For OPTIONS that
/// reason is FALSE -- 20 of those 36 routes are `["STOCKOPTION","INDEXOPTION"]`
/// -- and the options caller justifies the same disposition on different
/// grounds; read it there. A MISMATCHED echo tells us the one thing this check
/// exists to catch on either asset class, so it stays fatal on both.
///
/// The DOCUMENTED placement success body,
/// `{"Orders":[{"Message":"...","OrderID":"1000000009"}]}`, carries `OrderID`
/// at exactly `Orders[0].OrderID` and NO `Route` key anywhere: an absent echo
/// is the EXPECTED success shape, so refusing it would refuse every placement
/// (see `TsOptionsBroker::check_route_echo`; tested in
/// `route_echo_on_the_documented_placement_body_is_absent`). It is a third
/// party's mock fixture, not a captured wire frame, so absent stays a warning
/// rather than being relied on as proof.
#[must_use]
pub fn route_echo<'a>(resp: &'a serde_json::Value, sent: &str) -> RouteEcho<'a> {
    let found = echoed_routes(resp);
    if let Some(&(location, got)) = found.iter().find(|(_, r)| *r != sent) {
        return RouteEcho::Mismatch { location, got };
    }
    if found.is_empty() {
        RouteEcho::Absent
    } else {
        RouteEcho::Matches
    }
}

// --------------------------------------------------------- quantity/side --

/// An order size must be a whole number of contracts, formatted with no
/// decimal point (every measured `Quantity` request field is `"1"`, `"3"`,
/// never `"1.0"`).
///
/// Used by BOTH asset classes -- [`crate::futures_broker`] for a futures
/// contract count and [`crate::options_broker`] for a per-leg option contract
/// count (`qty * leg.ratio`), so the refusal message names no asset class.
pub fn whole_contract_quantity(qty: Decimal) -> Result<String, TsError> {
    if !qty.fract().is_zero() {
        return Err(TsError::InvalidRequest(format!(
            "order qty {qty} must be a whole number of contracts -- neither a futures contract nor \
             an option contract is divisible, and every measured TradeStation Quantity request \
             field is an integer string (\"1\", \"3\", never \"1.0\")"
        )));
    }
    Ok(qty.trunc().to_string())
}

pub fn trade_action(side: Side) -> &'static str {
    match side {
        Side::Buy => "BUY",
        Side::Sell => "SELL",
    }
}

// ------------------------------------------------------- read-back matching --

/// Parse a status row's `OpenedDateTime`, loudly. Never a silent `false`/skip:
/// a row whose open stamp cannot be read is a row this crate cannot place in
/// time, and dropping it silently is fail-open data loss on the money path --
/// it can drop the very order a read-back is hunting for, or hide a live order
/// from stadium's reconcile view. Every measured row is a clean RFC 3339 `Z`
/// stamp.
pub fn parse_opened_at(order: &TsOrder) -> Result<jiff::Timestamp, TsError> {
    order.opened_date_time.parse::<jiff::Timestamp>().map_err(|e| {
        TsError::UnrecognizedValue(format!(
            "order {} OpenedDateTime {:?} is not a parseable timestamp: {e} -- refusing to silently \
             drop the row (every measured row is RFC 3339)",
            order.order_id, order.opened_date_time
        ))
    })
}

/// How far BEFORE the placement instant a read-back is willing to look, on top
/// of truncating to whole seconds.
///
/// Two independent reasons the raw `t_pre` cannot be the floor:
///
/// 1. **Granularity.** `t_pre` is the wall clock -- nanoseconds --
///    while the vendor stamps `OpenedDateTime` to whole SECONDS
///    (`"2025-03-20T23:53:21Z"`). An order accepted in the same second the POST
///    left the process is stamped at that second's :00 nanosecond, which is
///    strictly BEFORE `t_pre` -- so comparing against `t_pre` would filter out
///    the one candidate it exists to find, every time. This is worth 1s on its
///    own.
/// 2. **Clock skew.** The comparison is host-clock (`t_pre`) against
///    vendor-clock (`OpenedDateTime`). Nothing in this system pins the two
///    together.
///
/// 5s = 1s of truncation quantum + 4s of skew allowance. The direction of the
/// error matters: widening the window can only ADD candidates, and an extra
/// candidate produces [`ReadbackOutcome::Ambiguous`] -> `Err` -> manual
/// reconciliation, whereas a too-narrow window produces
/// [`ReadbackOutcome::NoMatch`] -> `Err` on an order that DID land. Both are
/// errors; only the second one silently mis-describes the world.
pub const READBACK_SKEW_TOLERANCE: jiff::SignedDuration = jiff::SignedDuration::from_secs(5);

/// The floor a read-back matches against: `t_pre` truncated to whole seconds,
/// less [`READBACK_SKEW_TOLERANCE`]. Callers must use this for BOTH the
/// `historicalorders?since=` query window and the in-memory comparison -- a
/// query narrower than the comparison silently starves it of candidates.
#[must_use]
pub fn readback_floor(t_pre: jiff::Timestamp) -> jiff::Timestamp {
    let truncated = jiff::Timestamp::from_second(t_pre.as_second())
        .expect("truncating to whole seconds never leaves the valid range");
    truncated
        .saturating_sub(READBACK_SKEW_TOLERANCE)
        .expect("jiff's saturating_sub only errors on SignedDuration::MIN; this is 5 seconds")
}

/// The direction a status row's `BuyOrSell` expresses, for READ-BACK MATCHING
/// only -- `"BUY"`, `"SELL"`, or `None` when this crate cannot read it.
///
/// Shared by both adapters' matchers so they cannot drift apart on the casing
/// convention: the response spells `"Buy"`/`"Sell"` while the request spells
/// `"BUY"`/`"SELL"` (futures) or `"BUYTOOPEN"`/`"SELLTOOPEN"` (options), all
/// three measured. Compared case-insensitively for the same reason
/// [`STATUS_TABLE`] is -- a transcription-only case difference must not be a
/// silent non-match.
///
/// # All four documented values decode; only truly unrecognized ones are `None`
///
/// [`to_side`] accepts all four values `components.schemas.OrderLeg.BuyOrSell`
/// documents (`Buy`, `Sell`, `SellShort`, `BuyToCover`) and REFUSES anything
/// else, because it decodes a row stadium will be told about. This function
/// decodes the same four. A candidate it ADMITS still has to clear the
/// caller's SYMBOL and quantity comparison, and `SellShort`/`BuyToCover` are
/// equity-shorting vocabulary, while every order these matchers hunt carries
/// an OCC option symbol or a futures contract symbol, so decoding them cannot
/// admit a candidate the symbol comparison would not already exclude:
/// - **`None`, not `Err`.** This predicate runs over EVERY order on the
///   account, including ones Taji did not place.
///   because one foreign row is odd turns a resolvable placement into a manual
///   reconciliation; excluding a row this function PROVES carries a direction
///   outside the vendor's own four-value vocabulary can only ever produce
///   [`ReadbackOutcome::NoMatch`], which is an error naming the placement --
///   never a wrongly-adopted order Taji did not place. (A row this function
///   RECOGNIZES but that still fails to match some other field is excluded by
///   THAT field instead -- see [`matches_readback`] and
///   `options_broker::matches_placement`'s own doc for where the analogous
///   claim about the STAMP check is narrower than this one.)
/// - **Four values, decoded by construction, not four values trusted as
///   proof of ownership.** Recognizing `SellShort`/`BuyToCover` only sharpens
///   which comparison excludes a foreign row (symbol, now, instead of an
///   unrecognized direction); it does not relax any comparison a genuine
///   placement of this crate's own needs to pass, because this crate never
///   sends either value itself.
///   `options_broker::tests::a_foreign_short_sale_row_does_not_poison_the_whole_orders_since_pass`
///   is the measured foreign-row shape (a real `SPY` `SellShort` leg) that the
///   symbol comparison excludes;
///   `orders::tests::readback_direction_decodes_all_four_documented_values`
///   pins the decode itself.
#[must_use]
pub fn readback_direction(buy_or_sell: &str) -> Option<&'static str> {
    match () {
        () if buy_or_sell.eq_ignore_ascii_case("Buy") => Some("BUY"),
        () if buy_or_sell.eq_ignore_ascii_case("Sell") => Some("SELL"),
        () if buy_or_sell.eq_ignore_ascii_case("SellShort") => Some("SELL"),
        () if buy_or_sell.eq_ignore_ascii_case("BuyToCover") => Some("BUY"),
        () => None,
    }
}

/// Whether a status row's `LimitPrice` (or `StopPrice`) is the price a
/// placement ASKED for.
///
/// # Why a read-back has to compare this at all
///
/// An entry walk that re-prices a spread submits rung after rung of the SAME
/// legs: the four OCC symbols, the four quantities and the four directions are
/// IDENTICAL across rungs and only the price moves. A walk that advances on a
/// wire reject with no delay sends rung n-1 and rung n well inside
/// [`READBACK_SKEW_TOLERANCE`]. Leg identity plus an opening-time floor
/// therefore does NOT separate one rung from the next -- the price is the only
/// field that does.
///
/// # `None` semantics
///
/// `LimitPrice` is measured present on Limit rows and absent on the Market row
/// ([`TsOrder::limit_price`]), and this crate sends it exactly when it places a
/// Limit order. So `(None, None)` matches -- a Market placement against a row
/// carrying no limit -- and either half present alone does not.
///
/// # Parsed, not string-compared, and the reason is one-directional
///
/// Both MEASURED multi-leg rows echo the request string character-identically:
/// asked 40.00 credit -> `"LimitPrice": "-40"`, asked 0.05 credit ->
/// `"LimitPrice": "-0.05"`. Two rows do not pin the vendor to a canonical
/// rendering, and the two possible mistakes are not symmetric: a re-formatted
/// echo (`"-0.050"`, `"-1.30"`) denotes the SAME price, and string equality
/// would read it as a different rung and lose the very placement the read-back
/// exists to find. Numeric equality accepts exactly the strings that denote
/// the same price and nothing more, so it can never admit a candidate string
/// comparison would have excluded on price.
///
/// [`Decimal::from_str_exact`], not `from_str`: the latter silently ROUNDS a
/// value with more precision than `Decimal` can hold, which would make two
/// different prices compare equal. Refusing is the fail-closed direction.
///
/// The sign is part of the comparison and must be: a net CREDIT is a NEGATIVE
/// `LimitPrice` and the venue does not check it ([`net_limit_price`]), so
/// `"-1.3"` and `"1.3"` are opposite economics and must not match.
///
/// An UNPARSEABLE row price is a non-match, not an error -- same direction as
/// [`readback_direction`], and for the same reason.
#[must_use]
pub fn price_matches(sent: Option<&str>, row: Option<&str>) -> bool {
    match (sent, row) {
        (None, None) => true,
        (Some(s), Some(r)) => match (Decimal::from_str_exact(s), Decimal::from_str_exact(r)) {
            (Ok(s), Ok(r)) => s == r,
            _ => false,
        },
        _ => false,
    }
}

/// Whether `order` is a plausible candidate for the "did my failed placement
/// actually land?" read-back: opened at or after `floor`, carrying
/// EXACTLY ONE leg with the `(Symbol, direction, Quantity)` this placement
/// attempted, at the `LimitPrice` and `StopPrice` it asked for: the key is
/// `(Symbol, direction, Quantity, LimitPrice, StopPrice)`.
///
/// `buy_or_sell` is the RESPONSE-side casing (`"Buy"`/`"Sell"`,
/// [`TsOrderLeg::buy_or_sell`]) -- NOT the REQUEST-side `"BUY"`/`"SELL"`
/// [`trade_action`] produces; these two fields are measured to use different
/// casing conventions. `limit_price` and `stop_price` are the REQUEST's,
/// `None` where the order type sends none; `OrderType` is not compared.
///
/// `floor` MUST come from [`readback_floor`], never from a raw `t_pre` -- see
/// that function's doc for the two reasons.
///
/// # The key, and why each part
///
/// | Check | Why it matters |
/// |---|---|
/// | exactly one leg | this adapter's request ([`TsOrderRequest`]) carries exactly one `Symbol`, so a MULTI-leg row is not the placement being hunted; `any(leg)` would adopt a spread one of whose legs collided |
/// | [`readback_direction`] on both sides | the matcher and [`to_side`] read the SAME field on the SAME row, and an exact-case comparison disagreeing with a case-insensitive decoder is a false `NoMatch` on this adapter's OWN order |
/// | [`price_matches`] | when the legs are identical by construction the price is the only field separating one submission from the next; a Market placement `(None, None)` also cannot adopt a foreign LIMIT row sharing its contract, direction and size |
///
/// A 5xx, 408 or 429 on the placement POST reaches this read-back
/// ([`placement_outcome_unknown`]).
///
/// # The unparseable `OpenedDateTime` is checked LAST
///
/// Each broker's `readback_after_uncertain_placement` loop calls this predicate on EVERY
/// row in the window, rows Taji did not place included, and propagates its
/// `Err` with `?` -- so checking the stamp first would let a single resting
/// order with a malformed stamp abort every read-back while that row rests,
/// whatever its legs. The order is: leg count, price, then
/// leg/contract/direction -- every field this crate can PROVE differs,
/// cheapest first -- and only a row that passes ALL of them reaches the stamp.
/// Once a row has matched on contract, direction, quantity and price,
/// excluding it BECAUSE its stamp cannot be parsed is no longer a free
/// non-match: more than one such row can be resting at once (see
/// [`price_matches`]'s doc), and silently dropping the one whose stamp fails to
/// parse can collapse [`ReadbackOutcome::Ambiguous`] to [`ReadbackOutcome::One`].
/// So the stamp check still ends in `Err`, not `Ok(false)`.
pub fn matches_readback(
    order: &TsOrder,
    contract: &str,
    buy_or_sell: &str,
    quantity: &str,
    limit_price: Option<&str>,
    stop_price: Option<&str>,
    floor: jiff::Timestamp,
) -> Result<bool, TsError> {
    if order.legs.len() != 1 {
        return Ok(false);
    }
    if !price_matches(limit_price, order.limit_price.as_deref())
        || !price_matches(stop_price, order.stop_price.as_deref())
    {
        return Ok(false);
    }
    let Some(sent_dir) = readback_direction(buy_or_sell) else {
        return Ok(false);
    };
    if !order.legs.iter().any(|leg| {
        leg.symbol == contract
            && readback_direction(&leg.buy_or_sell) == Some(sent_dir)
            && leg.quantity_ordered == quantity
    }) {
        return Ok(false);
    }
    Ok(parse_opened_at(order)? >= floor)
}

/// The three-way decision: zero matches is `Err` (zero is not
/// proof the order did not land), exactly one is adopted, two or more is
/// `Err` naming every candidate (cannot disambiguate).
pub enum ReadbackOutcome<'a> {
    NoMatch,
    One(&'a TsOrder),
    Ambiguous(Vec<&'a str>),
}

pub fn resolve_readback(candidates: &[TsOrder]) -> ReadbackOutcome<'_> {
    match candidates.len() {
        0 => ReadbackOutcome::NoMatch,
        1 => ReadbackOutcome::One(&candidates[0]),
        _ => ReadbackOutcome::Ambiguous(candidates.iter().map(|o| o.order_id.as_str()).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decode a body in a test that is about the ROW shape rather than about
    /// pagination, discarding the cursor.
    ///
    /// Deliberately a TEST helper and not a production convenience: production
    /// reads go through [`collect_pages`], which is the only caller entitled to
    /// decide what a cursor means. A `parse`-shaped function on the type itself
    /// would let a future read silently drop one.
    fn parse_env(body: &serde_json::Value) -> Result<TsOrdersEnvelope, TsError> {
        TsOrdersEnvelope::parse_page(body).map(|(env, _)| env)
    }

    /// The instant every `advanced_options` here reads as now.
    fn noon() -> jiff::Timestamp {
        "2026-10-01T12:00:00Z".parse().unwrap()
    }

    // ------------------------------------------------- TsOrderRequest --

    /// Golden test against the measured `orderconfirm` Market/IOC/BUY request
    /// body, PLUS the `OrderConfirmID` field every placement carries; every
    /// OTHER key matches the captured body exactly.
    #[test]
    fn order_request_serializes_to_the_measured_market_ioc_shape() {
        let req = TsOrderRequest {
            account_id: "<ACCT>".to_string(),
            symbol: "MNQU26".to_string(),
            quantity: "1".to_string(),
            order_type: "Market".to_string(),
            trade_action: "BUY".to_string(),
            time_in_force: serde_json::json!({"Duration": "IOC"}),
            route: ROUTE.to_string(),
            limit_price: None,
            stop_price: None,
            advanced_options: None,
            order_confirm_id: "AAAAAAAAAAAAAAAAAAAAAA".to_string(),
        };
        let value = serde_json::to_value(&req).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "AccountID": "<ACCT>",
                "OrderConfirmID": "AAAAAAAAAAAAAAAAAAAAAA",
                "OrderType": "Market",
                "Quantity": "1",
                "Route": "Intelligent",
                "Symbol": "MNQU26",
                "TimeInForce": {"Duration": "IOC"},
                "TradeAction": "BUY",
            })
        );
    }

    /// Golden test against the measured Limit/DAY/BUY request body, plus
    /// `OrderConfirmID` -- see the sibling test's doc.
    #[test]
    fn order_request_serializes_to_the_measured_limit_day_shape() {
        let req = TsOrderRequest {
            account_id: "<ACCT>".to_string(),
            symbol: "MNQU26".to_string(),
            quantity: "1".to_string(),
            order_type: "Limit".to_string(),
            trade_action: "BUY".to_string(),
            time_in_force: serde_json::json!({"Duration": "DAY"}),
            route: ROUTE.to_string(),
            limit_price: Some("20000".to_string()),
            stop_price: None,
            advanced_options: None,
            order_confirm_id: "AAAAAAAAAAAAAAAAAAAAAA".to_string(),
        };
        let value = serde_json::to_value(&req).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "AccountID": "<ACCT>",
                "LimitPrice": "20000",
                "OrderConfirmID": "AAAAAAAAAAAAAAAAAAAAAA",
                "OrderType": "Limit",
                "Quantity": "1",
                "Route": "Intelligent",
                "Symbol": "MNQU26",
                "TimeInForce": {"Duration": "DAY"},
                "TradeAction": "BUY",
            })
        );
    }

    // ------------------------------------------ OrderConfirmID / dedupe --

    #[test]
    fn base64_url_unpadded_matches_known_rfc4648_vectors() {
        // RFC 4648 §10 test vectors, unpadded. None of these bytes hit the
        // '+'/'/' vs '-'/'_' alphabet boundary -- they pin the core
        // algorithm; the next test pins the URL-safe alphabet specifically.
        assert_eq!(base64_url_unpadded(b""), "");
        assert_eq!(base64_url_unpadded(b"f"), "Zg");
        assert_eq!(base64_url_unpadded(b"fo"), "Zm8");
        assert_eq!(base64_url_unpadded(b"foo"), "Zm9v");
        assert_eq!(base64_url_unpadded(b"foob"), "Zm9vYg");
        assert_eq!(base64_url_unpadded(b"fooba"), "Zm9vYmE");
        assert_eq!(base64_url_unpadded(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn base64_url_unpadded_uses_the_url_safe_alphabet_not_standard() {
        // 0xFB 0xFF 0xBF forces two 6-bit groups to value 62 and two to 63 --
        // standard base64 would emit '+'/'/' here; url-safe emits '-'/'_'.
        let encoded = base64_url_unpadded(&[0xFB, 0xFF, 0xBF]);
        assert_eq!(encoded, "-_-_");
        assert!(
            !encoded.contains('/') && !encoded.contains('+'),
            "{encoded}"
        );
    }

    /// The key is <=22 chars for every input --
    /// realistic (UUIDv7-shaped) and adversarial (all-zero, all-max,
    /// arbitrary pattern) alike. This encoding is stronger than "<=22": it is
    /// ALWAYS exactly 22, the information-theoretic minimum for a lossless
    /// 128-bit encoding (see `order_confirm_id`'s own doc).
    #[test]
    fn order_confirm_id_is_always_exactly_22_characters_for_any_16_bytes() {
        let cases: [[u8; 16]; 4] = [
            [0u8; 16],
            [0xFFu8; 16],
            // Shaped like a real UUIDv7: leading 48-bit ms timestamp, version
            // nibble in the high bits of byte 6.
            [
                0x01, 0x99, 0x3a, 0x2f, 0x10, 0x00, 0x71, 0x8a, 0xab, 0xcd, 0xef, 0x01, 0x23, 0x45,
                0x67, 0x89,
            ],
            {
                let mut b = [0u8; 16];
                for (i, v) in b.iter_mut().enumerate() {
                    *v = (i * 17) as u8;
                }
                b
            },
        ];
        for bytes in cases {
            let id = order_confirm_id(bytes);
            assert_eq!(id.len(), 22, "{bytes:?} -> {id:?}");
            assert!(
                id.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
                "{id} contains a character outside the url-safe base64 alphabet"
            );
        }
    }

    /// Determinism, plus HAMMING-1 SENSITIVITY: flipping any ONE of the 128
    /// input bits changes the output, including the bits most at risk of being
    /// silently discarded by a naive scheme -- the low bits of the 16th byte,
    /// which land next to the 4 unused low bits of `base64_url_unpadded`'s
    /// final character.
    ///
    /// Sensitivity is STRICTLY WEAKER than injectivity and must not be cited
    /// as evidence for it: a map can change its output under every single-bit
    /// flip and still collide on two inputs that differ in several bits. The
    /// injectivity (bijection-onto-image) claim in `order_confirm_id`'s doc is
    /// carried by the round-trip decode test below, not by this one.
    #[test]
    fn order_confirm_id_is_deterministic_and_every_bit_survives() {
        let a = [7u8; 16];
        assert_eq!(
            order_confirm_id(a),
            order_confirm_id(a),
            "same input -> same output, every time"
        );
        for bit in 0..128u32 {
            let mut b = a;
            b[(bit / 8) as usize] ^= 1 << (bit % 8);
            assert_ne!(
                order_confirm_id(a),
                order_confirm_id(b),
                "bit {bit} did not survive the encoding"
            );
        }
    }

    /// Reconstruct the 16 bytes that produced a 22-character `base64url`
    /// string. Test-only, and DELIBERATELY not written in terms of
    /// `base64_url_unpadded`: it re-derives each character's 6-bit value from
    /// the alphabet and regroups those bits into bytes itself. Re-running the
    /// encoder and comparing outputs would only prove the encoder agrees with
    /// itself; a genuine decode is what makes the round-trip evidence.
    ///
    /// Panics (rather than returning an error) on any structural violation --
    /// this is a test helper, and each panic message names the invariant that
    /// broke.
    fn decode_base64_url_22_to_16_bytes(encoded: &str) -> [u8; 16] {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        assert_eq!(
            encoded.len(),
            22,
            "this decoder only handles the fixed 22-character case: {encoded:?}"
        );

        let mut out = [0u8; 16];
        let mut written = 0usize;
        // Bit accumulator: `pending` low bits of `acc` are carried into the
        // next character's group.
        let mut acc: u32 = 0;
        let mut pending: u32 = 0;
        for ch in encoded.bytes() {
            let six = ALPHABET.iter().position(|&a| a == ch).unwrap_or_else(|| {
                panic!("{:?} is outside the url-safe base64 alphabet", ch as char)
            });
            acc = (acc << 6) | (six as u32);
            pending += 6;
            if pending >= 8 {
                pending -= 8;
                assert!(
                    written < 16,
                    "22 characters must not decode to more than 16 bytes"
                );
                out[written] = ((acc >> pending) & 0xFF) as u8;
                acc &= (1u32 << pending) - 1;
                written += 1;
            }
        }

        assert_eq!(written, 16, "22 characters must decode to exactly 16 bytes");
        // Re-measures the figure `order_confirm_id`'s doc states: 22 * 6 = 132
        // bits carry a 128-bit input, so exactly 4 bits are spare, and they are
        // the final character's low nibble -- structurally zero.
        assert_eq!(
            pending, 4,
            "132 output bits carrying a 128-bit input must leave exactly 4 spare"
        );
        assert_eq!(
            acc, 0,
            "the 4 spare bits are the final character's low nibble and must be zero"
        );
        out
    }

    /// The collision-resistance argument in `order_confirm_id`'s doc rests on
    /// the encoding being LOSSLESS, not merely short. This is the evidence for
    /// that claim: a decoder independent of the encoder (above) reconstructs
    /// the input bytes byte-for-byte. Wherever that round-trip holds, the
    /// encode step provably discarded nothing -- the decoder is a left inverse,
    /// and a map with a left inverse is injective.
    ///
    /// Vectors are FIXED, never generated: this crate is deterministic and a
    /// seeded RNG would only obscure which inputs were actually covered. The
    /// set spans the degenerate extremes (all-zero, all-ones), the realistic
    /// shape (UUIDv7), bit patterns adversarial to 6-bit regrouping (0xAA/0x55
    /// alternation, single set bits at each end), and every one of the 256
    /// values of byte 15 -- the byte a truncating scheme drops and the only one
    /// whose bits reach the final, partly-unused character.
    #[test]
    fn order_confirm_id_round_trips_byte_for_byte_through_an_independent_decoder() {
        let mut cases: Vec<[u8; 16]> = vec![
            [0x00; 16],
            [0xFF; 16],
            [0xAA; 16],
            [0x55; 16],
            // Shaped like a real UUIDv7 (leading 48-bit ms timestamp, version
            // nibble in byte 6), matching the fixture used by the length test.
            [
                0x01, 0x99, 0x3a, 0x2f, 0x10, 0x00, 0x71, 0x8a, 0xab, 0xcd, 0xef, 0x01, 0x23, 0x45,
                0x67, 0x89,
            ],
            // Fixed pseudo-random-looking vectors, written out rather than
            // generated so the coverage is auditable from the source.
            [
                0x3f, 0x91, 0x0c, 0xd7, 0x62, 0xbe, 0x45, 0x08, 0xf1, 0x2a, 0x9b, 0x74, 0xe6, 0x53,
                0x1d, 0xc0,
            ],
            [
                0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x01,
            ],
            [
                0x00, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x7f, 0xbf, 0xdf, 0xef, 0xf7,
                0xfb, 0xfd,
            ],
        ];
        // Every value of the final byte: its high 6 bits are character 21 and
        // its low 2 bits are all that reaches character 22.
        for last in 0..=u8::MAX {
            let mut b = [0x5Au8; 16];
            b[15] = last;
            cases.push(b);
        }

        for bytes in cases {
            let id = order_confirm_id(bytes);
            let decoded = decode_base64_url_22_to_16_bytes(&id);
            assert_eq!(
                decoded, bytes,
                "round-trip lost information: {bytes:02x?} -> {id} -> {decoded:02x?}"
            );
        }
    }

    #[test]
    fn duplicate_order_id_parses_the_exact_measured_shape() {
        // Measured `RejectReason` on a duplicate-`OrderConfirmID` attempt.
        assert_eq!(
            duplicate_order_id("duplicate order [100000034]"),
            Some("100000034")
        );
    }

    #[test]
    fn duplicate_order_id_is_none_for_anything_else() {
        assert_eq!(duplicate_order_id("insufficient buying power"), None);
        assert_eq!(
            duplicate_order_id("duplicate order []"),
            None,
            "an empty id is not a real order id"
        );
        assert_eq!(
            duplicate_order_id("duplicate order [abc]"),
            None,
            "a non-numeric id was never measured"
        );
        assert_eq!(
            duplicate_order_id("duplicate order 100000034"),
            None,
            "missing brackets"
        );
        assert_eq!(
            duplicate_order_id(
                "Order failed. OrderConfirmID must be unique and no longer than 22 characters."
            ),
            None,
            "the AMBIGUOUS immediate-POST message must never be mistaken for the status-row shape"
        );
    }

    #[test]
    fn parse_orders_by_id_decodes_a_clean_single_order_response() {
        // A GetOrdersByOrderID row in the measured shape, trimmed to the fields
        // TsOrder reads; values generated.
        let body = serde_json::json!({
            "Errors": [],
            "Orders": [{
                "OrderID": "100000042",
                "Status": "ACK",
                "OpenedDateTime": "2026-06-12T15:20:05Z",
                "LimitPrice": "-2.1",
                "Legs": [{
                    "Symbol": "SPXW 260612P5790", "BuyOrSell": "Sell",
                    "ExecQuantity": "0", "QuantityOrdered": "1",
                }],
            }],
        });
        let orders = parse_orders_by_id(&body).unwrap();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0].order_id, "100000042");
    }

    /// A half-bogus batch (HTTP 200, `Orders[]` AND
    /// `Errors[]` both populated) must fail the WHOLE call, not return the
    /// row that did resolve.
    #[test]
    fn parse_orders_by_id_fails_closed_on_a_half_bogus_batch() {
        // Exact measured shape.
        let body = serde_json::json!({
            "Errors": [{"Error": "NotFound", "Message": "Order ID not found.", "OrderID": "1"}],
            "Orders": [{
                "OrderID": "100000042",
                "Status": "ACK",
                "OpenedDateTime": "2026-06-12T15:20:05Z",
                "LimitPrice": "-2.1",
                "Legs": [],
            }],
        });
        let err = parse_orders_by_id(&body).unwrap_err();
        assert!(matches!(err, TsError::UnrecognizedValue(_)), "got {err:?}");
        assert!(err.to_string().contains("Errors"), "{err}");
    }

    #[test]
    fn parse_orders_by_id_requires_the_errors_array_to_be_present() {
        let body = serde_json::json!({"Orders": []});
        assert!(parse_orders_by_id(&body).is_err());
    }

    // ---------------------------------------------------------- TsOrder --

    /// A historical-orders body shaped as the measured one, its figures and
    /// ids made up (account id `<ACCT>`).
    fn measured_orders_json() -> serde_json::Value {
        serde_json::json!({
          "Errors": [],
          "Orders": [
            {
              "AccountID": "<ACCT>", "ClosedDateTime": "2025-03-20T23:53:22Z", "CommissionFee": "1.2",
              "ConversionRate": "1", "Currency": "USD", "Duration": "DAY", "FilledPrice": "20000.75",
              "Legs": [{
                "AssetType": "FUTURE", "BuyOrSell": "Buy", "ExecQuantity": "1", "ExecutionPrice": "20000.75",
                "ExpirationDate": "2025-06-20T00:00:00Z", "QuantityOrdered": "1", "QuantityRemaining": "0",
                "Symbol": "NQM25", "Underlying": "NQ"
              }],
              "OpenedDateTime": "2025-03-20T23:53:21Z", "OrderID": "100000013", "OrderType": "Market",
              "PriceUsedForBuyingPower": "20000.5", "Status": "FLL", "StatusDescription": "Filled",
              "UnbundledRouteFee": "0"
            },
            {
              "AccountID": "<ACCT>", "ClosedDateTime": "2025-03-20T23:53:12Z", "CommissionFee": "0",
              "ConversionRate": "1", "Currency": "USD", "Duration": "DAY", "FilledPrice": "0",
              "Legs": [{
                "AssetType": "FUTURE", "BuyOrSell": "Buy", "ExecQuantity": "0",
                "ExpirationDate": "2025-06-20T00:00:00Z", "QuantityOrdered": "1", "QuantityRemaining": "0",
                "Symbol": "NQM25", "Underlying": "NQ"
              }],
              "LimitPrice": "19990.75", "OpenedDateTime": "2025-03-20T23:53:04Z", "OrderID": "100000012",
              "OrderType": "Limit", "PriceUsedForBuyingPower": "19990.75", "Status": "OUT",
              "StatusDescription": "UROut", "UnbundledRouteFee": "0"
            }
          ]
        })
    }

    #[test]
    fn orders_envelope_parses_the_measured_fixture() {
        let env = parse_env(&measured_orders_json()).unwrap();
        assert_eq!(env.orders.len(), 2);
        assert_eq!(env.orders[0].order_id, "100000013");
        assert_eq!(env.orders[0].status, "FLL");
        assert_eq!(env.orders[0].legs[0].exec_quantity, "1");
        assert_eq!(
            env.orders[0].legs[0].execution_price.as_deref(),
            Some("20000.75")
        );
        // The OUT/zero-fill leg has NO ExecutionPrice key at all -- not null.
        assert_eq!(env.orders[1].legs[0].execution_price, None);
        assert_eq!(env.orders[1].limit_price.as_deref(), Some("19990.75"));
        assert_eq!(
            env.orders[0].limit_price, None,
            "the Market order has no LimitPrice"
        );
    }

    /// A vendor-additive leg key must not halt the whole read.
    #[test]
    fn orders_envelope_tolerates_an_unknown_field_on_a_leg() {
        let mut body = measured_orders_json();
        body["Orders"][0]["Legs"][0]["VendorAdded"] = serde_json::json!("x");
        let env = parse_env(&body).unwrap();
        assert_eq!(
            env.orders[0].legs[0].symbol, "NQM25",
            "the row still decodes normally"
        );
    }

    /// A vendor-additive top-level key -- `Routing` on the DOCUMENTED equity
    /// fixture is the real instance -- must not halt the whole read.
    #[test]
    fn orders_envelope_tolerates_an_unknown_top_level_field() {
        let mut body = measured_orders_json();
        body["Orders"][0]["Routing"] = serde_json::json!("Intelligent");
        let env = parse_env(&body).unwrap();
        assert_eq!(env.orders[0].order_id, "100000013");
    }

    /// A `NextToken` says the `Orders[]` array is not the complete answer, so
    /// it must reach the caller rather than being swallowed. The decoder does
    /// NOT refuse it -- refusing is the pager's job, and only past the page
    /// bound (see `collect_pages`).
    #[test]
    fn orders_envelope_hands_the_next_token_back_to_the_caller() {
        let mut body = measured_orders_json();
        body["NextToken"] = serde_json::json!("opaque-page-cursor");
        let (env, cursor) = TsOrdersEnvelope::parse_page(&body).unwrap();
        assert_eq!(cursor.as_deref(), Some("opaque-page-cursor"));
        assert_eq!(env.orders.len(), 2, "the page's own rows still decode");
    }

    /// A `NextToken` key present but JSON `null` is the plausible reading of
    /// the vendor's "no more pages" trailing marker (UNMEASURED -- a captured
    /// last page shows the key ABSENT, never null) and
    /// must not be conflated with an actual cursor value; following it would
    /// ask the vendor for a page keyed by the literal string `null`.
    #[test]
    fn orders_envelope_reads_a_null_next_token_as_no_more_pages() {
        let mut body = measured_orders_json();
        body["NextToken"] = serde_json::Value::Null;
        assert_eq!(TsOrdersEnvelope::parse_page(&body).unwrap().1, None);
    }

    /// A cursor that is present, non-null and NOT a usable string means
    /// the pagination contract changed. Reading it as "no more pages" would
    /// silently truncate; reading it as a cursor would send garbage.
    #[test]
    fn orders_envelope_refuses_a_next_token_that_is_not_a_usable_cursor() {
        for junk in [
            serde_json::json!(17),
            serde_json::json!(""),
            serde_json::json!({"t": "x"}),
        ] {
            let mut body = measured_orders_json();
            body["NextToken"] = junk.clone();
            let err = TsOrdersEnvelope::parse_page(&body).unwrap_err();
            assert!(
                format!("{err}").contains("NextToken"),
                "the error must name the field: {err} (for {junk})"
            );
        }
    }

    // ------------------------------------------------------- pagination --

    /// A `get` that serves a fixed script of bodies and records every URL it
    /// was asked for. The paging loop's whole job is which URL it asks for
    /// next, so recording that is the test's real assertion surface.
    fn scripted_get(
        pages: Vec<serde_json::Value>,
        seen: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    ) -> impl FnMut(String) -> std::future::Ready<Result<serde_json::Value, TsError>> {
        let mut pages = pages.into_iter();
        move |url: String| {
            seen.borrow_mut().push(url);
            std::future::ready(pages.next().ok_or_else(|| {
                TsError::UnrecognizedValue(
                    "the loop asked for more pages than the script has".to_string(),
                )
            }))
        }
    }

    fn page(order_ids: &[&str], next: Option<&str>) -> serde_json::Value {
        let orders: Vec<serde_json::Value> = order_ids
            .iter()
            .map(|id| {
                serde_json::json!({
                    "Legs": [{"BuyOrSell": "Buy", "ExecQuantity": "0", "QuantityOrdered": "1", "Symbol": "NQM25"}],
                    "OpenedDateTime": "2025-03-20T23:53:04Z",
                    "OrderID": id,
                    "Status": "OUT",
                })
            })
            .collect();
        let mut body = serde_json::json!({"Errors": [], "Orders": orders});
        if let Some(t) = next {
            body["NextToken"] = serde_json::json!(t);
        }
        body
    }

    /// A multi-page list is followed to exhaustion and EVERY row comes back.
    ///
    /// Also asserts the URL the loop builds: `pageSize` must survive onto page
    /// 2 (dropping it would put the vendor back on its unpaginated path
    /// mid-walk) and the cursor must be carried as `nextToken`, the measured
    /// shape.
    #[tokio::test]
    async fn a_multi_page_order_list_is_followed_to_exhaustion() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let base = "https://sim-api.tradestation.com/v3/brokerage/accounts/X/orders?pageSize=600";
        let rows = collect_pages(
            base,
            scripted_get(
                vec![
                    page(&["1", "2"], Some("cur-A")),
                    page(&["3"], Some("cur-B")),
                    page(&["4"], None),
                ],
                std::rc::Rc::clone(&seen),
            ),
        )
        .await
        .unwrap();

        let ids: Vec<&str> = rows.iter().map(|o| o.order_id.as_str()).collect();
        assert_eq!(
            ids,
            ["1", "2", "3", "4"],
            "every row from every page, in page order"
        );

        let seen = seen.borrow();
        assert_eq!(
            seen.len(),
            3,
            "one GET per page, and no GET after the token-less page: {seen:?}"
        );
        assert_eq!(seen[0], base, "page 1 is the URL as given");
        assert_eq!(seen[1], format!("{base}&nextToken=cur-A"));
        assert_eq!(
            seen[2],
            format!("{base}&nextToken=cur-B"),
            "the cursor is REPLACED, never accumulated"
        );
    }

    /// The `since` parameter must survive paging too: a page-2 read that
    /// dropped it would widen the historical window mid-walk.
    #[tokio::test]
    async fn paging_preserves_every_query_parameter_already_on_the_url() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let base = "https://sim-api.tradestation.com/v3/brokerage/accounts/X/historicalorders?since=2024-08-05&pageSize=600";
        collect_pages(
            base,
            scripted_get(
                vec![page(&["1"], Some("c")), page(&["2"], None)],
                std::rc::Rc::clone(&seen),
            ),
        )
        .await
        .unwrap();
        assert_eq!(seen.borrow()[1], format!("{base}&nextToken=c"));
    }

    /// The token is opaque and documented as "encrypted", so it can carry `+`
    /// and `/` -- ordinary base64 alphabet characters. Raw concatenation would
    /// hand the server a `+` it decodes as a SPACE, i.e. a different cursor.
    #[test]
    fn a_cursor_containing_base64_punctuation_is_percent_encoded() {
        let url = next_page_url("https://x.test/v3/orders?pageSize=600", "ab+cd/ef=").unwrap();
        assert!(url.ends_with("&nextToken=ab%2Bcd%2Fef%3D"), "got {url}");
    }

    /// An unbounded loop against a paging endpoint is its own hazard. The bound
    /// refuses LOUDLY rather than returning the pages it managed to collect --
    /// a short list that looks whole is the failure the cursor exists to
    /// prevent, and it has no visible symptom downstream.
    ///
    /// Every cursor here is DISTINCT, which is what makes this the bound's own
    /// test: a repeating cursor is a different defect with its own guard and its
    /// own message, and it never reaches this branch (see
    /// `a_cursor_that_repeats_refuses_immediately_instead_of_grinding_out_the_bound`).
    #[tokio::test]
    async fn the_page_bound_refuses_loudly_rather_than_returning_a_short_list() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        // One more page than the bound will take, every one of them cursored,
        // no cursor repeated.
        let pages: Vec<serde_json::Value> = (0..=MAX_ORDER_PAGES)
            .map(|i| page(&[&i.to_string()], Some(&format!("cur-{i}"))))
            .collect();
        let err = collect_pages(
            "https://x.test/v3/orders?pageSize=600",
            scripted_get(pages, std::rc::Rc::clone(&seen)),
        )
        .await
        .unwrap_err();
        let msg = format!("{err}");
        assert!(
            msg.contains(&format!("after {MAX_ORDER_PAGES} pages")),
            "the refusal must name the bound: {msg}"
        );
        assert!(
            msg.contains("MAX_ORDER_PAGES"),
            "and point at its derivation: {msg}"
        );
        assert!(
            msg.contains("every cursor distinct"),
            "and say which of the two refusals this is: {msg}"
        );
        assert_eq!(
            seen.borrow().len() as u32,
            MAX_ORDER_PAGES,
            "it must stop AT the bound, not one past it"
        );
    }

    /// Requirement: a `nextToken` that repeats must `Err`, not loop.
    ///
    /// Leaving this to [`MAX_ORDER_PAGES`] was the weaker design and this test
    /// pins why: it would take 128 round trips (blowing `READ_OP_BUDGET`, whose
    /// expiry is RETRYABLE -- so a permanently stuck cursor would be retried
    /// forever rather than reported), and it would accumulate the same page's
    /// rows 128 times. Here it costs exactly TWO requests, and the message names
    /// the actual defect.
    #[tokio::test]
    async fn a_cursor_that_repeats_refuses_immediately_instead_of_grinding_out_the_bound() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        // Page 1 hands back cur-A; page 2 hands back cur-A again.
        let pages = vec![page(&["1"], Some("cur-A")), page(&["2"], Some("cur-A"))];
        let err = collect_pages(
            "https://x.test/v3/orders?pageSize=600",
            scripted_get(pages, std::rc::Rc::clone(&seen)),
        )
        .await
        .unwrap_err();

        let msg = format!("{err}");
        assert!(
            msg.contains("already followed"),
            "the refusal must name the repeat: {msg}"
        );
        assert!(
            msg.contains("not advancing"),
            "and the contract it breaks: {msg}"
        );
        assert!(
            !msg.contains(&format!("after {MAX_ORDER_PAGES} pages")),
            "this is NOT the bound's refusal: {msg}"
        );
        assert_eq!(
            seen.borrow().len(),
            2,
            "two requests, not {MAX_ORDER_PAGES}: the repeat is caught the first time it is seen, \
             not ground out against the bound"
        );
    }

    /// A longer cycle is the same defect and is caught the same way: the guard
    /// remembers every cursor followed on the read, not just the previous one.
    /// A `last_token != token` check would follow A-B-A-B forever.
    #[tokio::test]
    async fn a_cursor_that_cycles_rather_than_repeating_adjacently_is_caught_too() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let pages = vec![
            page(&["1"], Some("cur-A")),
            page(&["2"], Some("cur-B")),
            page(&["3"], Some("cur-A")),
        ];
        let err = collect_pages(
            "https://x.test/v3/orders?pageSize=600",
            scripted_get(pages, std::rc::Rc::clone(&seen)),
        )
        .await
        .unwrap_err();
        assert!(format!("{err}").contains("already followed"), "{err}");
        assert_eq!(
            seen.borrow().len(),
            3,
            "caught on the page that closed the cycle, not later"
        );
    }

    /// The guard is scoped to ONE read. Two separate `collect_pages` calls may
    /// legitimately be handed the same cursor value -- the futures broker makes
    /// exactly two order reads per `orders_since` -- and neither may poison the
    /// other. A process-global token memory would false-fire on the second call.
    #[tokio::test]
    async fn the_cursor_memory_does_not_leak_between_two_separate_reads() {
        for _ in 0..2 {
            let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let rows = collect_pages(
                "https://x.test/v3/orders?pageSize=600",
                scripted_get(
                    vec![page(&["1"], Some("cur-A")), page(&["2"], None)],
                    std::rc::Rc::clone(&seen),
                ),
            )
            .await
            .expect("the same cursor value on a fresh read is not a repeat");
            assert_eq!(rows.len(), 2);
        }
    }

    /// The ordinary case must not pay the bound: a single token-less page is
    /// one GET and no refusal.
    #[tokio::test]
    async fn a_single_unpaginated_page_is_one_request_and_no_refusal() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let rows = collect_pages(
            "https://x.test/v3/orders?pageSize=600",
            scripted_get(vec![page(&["1"], None)], std::rc::Rc::clone(&seen)),
        )
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(seen.borrow().len(), 1);
    }

    /// A TRANSPORT failure mid-walk fails the whole read, and the rows already
    /// collected are discarded rather than returned. Returning them would be
    /// indistinguishable from a complete short list -- the exact silent
    /// truncation the cursor exists to close.
    #[tokio::test]
    async fn a_failed_page_discards_the_rows_already_collected_rather_than_returning_them() {
        let calls = std::cell::Cell::new(0usize);
        let err = collect_pages("https://x.test/v3/orders?pageSize=600", |_url| {
            let n = calls.get();
            calls.set(n + 1);
            async move {
                if n == 0 {
                    Ok(page(&["1"], Some("cur-A")))
                } else {
                    Err(TsError::InvalidRequest("the venue dropped page 2".into()))
                }
            }
        })
        .await
        .expect_err("page 1's row must not come back as if it were the whole list");
        assert!(
            format!("{err}").contains("dropped page 2"),
            "the underlying failure is surfaced, not swallowed: {err}"
        );
        assert_eq!(calls.get(), 2);
    }

    /// Every page pays the same decode, including its `Errors[]` fail-closed
    /// check -- there is no looser decoder for pages 2..n.
    #[tokio::test]
    async fn a_later_page_gets_the_same_fail_closed_decode_as_the_first() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut bad = page(&["2"], None);
        bad["Errors"] = serde_json::json!([{"Message": "boom"}]);
        let err = collect_pages(
            "https://x.test/v3/orders?pageSize=600",
            scripted_get(
                vec![page(&["1"], Some("c")), bad],
                std::rc::Rc::clone(&seen),
            ),
        )
        .await
        .unwrap_err();
        assert!(format!("{err}").contains("Errors[]"), "{err}");
    }

    /// `orders_historical_futures.json` of the documented-schema probe, shaped
    /// as it with three TYH25 futures orders, their figures made up.
    /// DOCUMENTED, not measured -- see the module doc's evidence-class note.
    fn documented_orders_historical_futures_json() -> serde_json::Value {
        serde_json::json!({
          "Orders": [
            {
              "AccountID": "11111111", "CommissionFee": "1.5", "ClosedDateTime": "2025-01-24T18:59:18Z",
              "Currency": "USD", "Duration": "DAY", "FilledPrice": "100.5",
              "Legs": [{
                "ExpirationDate": "2025-03-20T00:00:00Z", "QuantityOrdered": "1", "ExecQuantity": "1",
                "QuantityRemaining": "0", "BuyOrSell": "Buy", "Symbol": "TYH25", "Underlying": "TY",
                "AssetType": "FUTURE", "ExecutionPrice": "100.5"
              }],
              "LimitPrice": "100.5", "OrderID": "1000000004", "OpenedDateTime": "2025-01-24T18:05:03Z",
              "OrderType": "Limit", "PriceUsedForBuyingPower": "100.5", "Status": "FLL",
              "StatusDescription": "Filled", "ConversionRate": "1", "UnbundledRouteFee": "0"
            },
            {
              "AccountID": "11111111", "CommissionFee": "3", "ClosedDateTime": "2025-01-24T18:05:02Z",
              "Currency": "USD", "Duration": "DAY", "FilledPrice": "100.75",
              "Legs": [{
                "ExpirationDate": "2025-03-20T00:00:00Z", "QuantityOrdered": "2", "ExecQuantity": "2",
                "QuantityRemaining": "0", "BuyOrSell": "Sell", "Symbol": "TYH25", "Underlying": "TY",
                "AssetType": "FUTURE", "ExecutionPrice": "100.75"
              }],
              "OrderID": "1000000003", "OpenedDateTime": "2025-01-24T18:05:02Z", "OrderType": "Market",
              "PriceUsedForBuyingPower": "100.8125", "Status": "FLL", "StatusDescription": "Filled",
              "ConversionRate": "1", "UnbundledRouteFee": "0"
            },
            {
              "AccountID": "11111111", "CommissionFee": "3", "ClosedDateTime": "2025-01-24T18:03:32Z",
              "Currency": "USD", "Duration": "DAY", "FilledPrice": "100.25",
              "Legs": [{
                "ExpirationDate": "2025-03-20T00:00:00Z", "QuantityOrdered": "2", "ExecQuantity": "2",
                "QuantityRemaining": "0", "BuyOrSell": "Sell", "Symbol": "TYH25", "Underlying": "TY",
                "AssetType": "FUTURE", "ExecutionPrice": "100.25"
              }],
              "LimitPrice": "100.25", "OrderID": "1000000002", "OpenedDateTime": "2025-01-24T18:03:31Z",
              "OrderType": "Limit", "PriceUsedForBuyingPower": "100.25", "Status": "FLL",
              "StatusDescription": "Filled", "ConversionRate": "1", "UnbundledRouteFee": "0"
            }
          ],
          "Errors": []
        })
    }

    /// `orders_historical_equity.json`, shaped as it with four equity orders,
    /// their figures made up, including an `EXP` (expired) row and `Routing`/`OpenOrClose` keys
    /// `TsOrder`/`TsOrderLeg` do not model. DOCUMENTED, not measured.
    fn documented_orders_historical_equity_json() -> serde_json::Value {
        serde_json::json!({
          "Orders": [
            {
              "AccountID": "11111111", "CommissionFee": "0", "ClosedDateTime": "2025-03-21T19:49:58Z",
              "Currency": "USD", "Duration": "DAY", "FilledPrice": "2.5",
              "Legs": [{
                "OpenOrClose": "Open", "QuantityOrdered": "1000", "ExecQuantity": "1000",
                "QuantityRemaining": "0", "BuyOrSell": "Buy", "Symbol": "NAT", "AssetType": "STOCK",
                "ExecutionPrice": "2.5"
              }],
              "LimitPrice": "2.5", "OrderID": "1000000008", "OpenedDateTime": "2025-03-21T19:48:50Z",
              "OrderType": "Limit", "PriceUsedForBuyingPower": "2.5", "Routing": "Intelligent",
              "Status": "FLL", "StatusDescription": "Filled", "ConversionRate": "1", "UnbundledRouteFee": "0"
            },
            {
              "AccountID": "11111111", "CommissionFee": "0", "ClosedDateTime": "2025-03-14T20:25:00Z",
              "Currency": "USD", "Duration": "DAY", "FilledPrice": "0",
              "Legs": [{
                "OpenOrClose": "Open", "QuantityOrdered": "1000", "ExecQuantity": "1000",
                "QuantityRemaining": "0", "BuyOrSell": "Buy", "Symbol": "NAT", "AssetType": "STOCK"
              }],
              "LimitPrice": "2.4", "OrderID": "1000000007", "OpenedDateTime": "2025-03-14T16:09:54Z",
              "OrderType": "Limit", "PriceUsedForBuyingPower": "2.4", "Routing": "Intelligent",
              "Status": "EXP", "StatusDescription": "Expired", "ConversionRate": "1", "UnbundledRouteFee": "0"
            },
            {
              "AccountID": "11111111", "CommissionFee": "0", "ClosedDateTime": "2025-03-14T13:41:40Z",
              "Currency": "USD", "Duration": "DAY", "FilledPrice": "8",
              "Legs": [{
                "OpenOrClose": "Open", "QuantityOrdered": "250", "ExecQuantity": "250",
                "QuantityRemaining": "0", "BuyOrSell": "Buy", "Symbol": "AMDY", "AssetType": "STOCK",
                "ExecutionPrice": "8"
              }],
              "LimitPrice": "8", "OrderID": "1000000006", "OpenedDateTime": "2025-03-14T13:41:28Z",
              "OrderType": "Limit", "PriceUsedForBuyingPower": "8", "Routing": "Intelligent",
              "Status": "FLL", "StatusDescription": "Filled", "ConversionRate": "1", "UnbundledRouteFee": "0"
            },
            {
              "AccountID": "11111111", "CommissionFee": "0", "ClosedDateTime": "2025-03-13T18:02:18Z",
              "Currency": "USD", "Duration": "DAY", "FilledPrice": "20",
              "Legs": [{
                "OpenOrClose": "Close", "QuantityOrdered": "100", "ExecQuantity": "100",
                "QuantityRemaining": "0", "BuyOrSell": "Sell", "Symbol": "S", "AssetType": "STOCK",
                "ExecutionPrice": "20"
              }],
              "OrderID": "1000000005", "OpenedDateTime": "2025-03-13T18:02:18Z", "OrderType": "Market",
              "PriceUsedForBuyingPower": "20.5", "Routing": "Intelligent", "Status": "FLL",
              "StatusDescription": "Filled", "ConversionRate": "1", "UnbundledRouteFee": "0"
            }
          ],
          "Errors": []
        })
    }

    #[test]
    fn documented_futures_orders_parse_through_the_envelope() {
        let env = parse_env(&documented_orders_historical_futures_json()).unwrap();
        assert_eq!(env.orders.len(), 3);
        assert_eq!(env.orders[0].order_id, "1000000004");
        assert_eq!(
            env.orders[1].legs[0].exec_quantity, "2",
            "a multi-contract leg, unlike this crate's own 1-or-0 measured evidence"
        );
    }

    #[test]
    fn documented_equity_orders_parse_through_the_envelope_despite_routing_and_open_or_close() {
        let env = parse_env(&documented_orders_historical_equity_json()).unwrap();
        assert_eq!(env.orders.len(), 4);
        assert_eq!(env.orders[1].order_id, "1000000007");
        assert_eq!(env.orders[1].status, "EXP");
        // NOT a zero-fill leg -- ExecQuantity is "1000" on this EXPIRED order,
        // yet it carries no ExecutionPrice key at all. That combination (a
        // nonzero-quantity leg with no price) is internally inconsistent for a
        // real order and is exactly what `build_legs`'s "filled leg without a
        // price" invariant
        // refuses when this row reaches `TsFuturesBroker::snapshot_from_order`
        // -- see `documented_equity_orders_end_to_end_through_snapshot_from_order`
        // in futures_broker.rs's tests for the traced consequence.
        assert_eq!(env.orders[1].legs[0].exec_quantity, "1000");
        assert_eq!(env.orders[1].legs[0].execution_price, None);
    }

    #[test]
    fn orders_envelope_fails_closed_on_a_populated_errors_array() {
        let mut body = measured_orders_json();
        body["Errors"] = serde_json::json!(["something went wrong"]);
        let err = parse_env(&body).unwrap_err();
        assert!(matches!(err, TsError::UnrecognizedValue(_)));
    }

    // ------------------------------------------------------- positions --

    #[test]
    fn parse_positions_returns_empty_on_the_measured_flat_shape() {
        // The measured flat positions body.
        let body = serde_json::json!({"Errors": [], "Positions": []});
        assert_eq!(parse_positions(&body).unwrap(), Vec::new());
    }

    #[test]
    fn parse_positions_fails_closed_on_a_populated_errors_array() {
        let body = serde_json::json!({"Errors": ["boom"], "Positions": []});
        assert!(parse_positions(&body).is_err());
    }

    /// Shaped as the documented populated positions example
    /// (`positions_populated_equity.json`), its figures made up, trimmed to the
    /// keys that matter for this crate's decode (the full
    /// fixture also carries `Ask`, `Bid`, `MaintenanceMargin`, etc. -- proof
    /// those are tolerated is a separate test below). All four rows are
    /// `LongShort: "Long"`.
    fn documented_populated_positions_json() -> serde_json::Value {
        serde_json::json!({
          "Positions": [
            {"AccountID": "11111111", "AssetType": "STOCK", "LongShort": "Long", "Quantity": "10", "Symbol": "AMDY"},
            {"AccountID": "11111111", "AssetType": "STOCK", "LongShort": "Long", "Quantity": "20", "Symbol": "NAT"},
            {"AccountID": "11111111", "AssetType": "STOCK", "LongShort": "Long", "Quantity": "30", "Symbol": "NEE"},
            {"AccountID": "11111111", "AssetType": "STOCK", "LongShort": "Long", "Quantity": "40", "Symbol": "PLTR"}
          ],
          "Errors": []
        })
    }

    #[test]
    fn parse_positions_decodes_the_documented_populated_fixture_pinning_every_row() {
        let positions = parse_positions(&documented_populated_positions_json()).unwrap();
        assert_eq!(
            positions,
            vec![
                InstrumentPosition {
                    instrument_id: "AMDY".to_string(),
                    side_quantity: Decimal::from(10),
                    avg_entry_price: None,
                    current_price: None,
                },
                InstrumentPosition {
                    instrument_id: "NAT".to_string(),
                    side_quantity: Decimal::from(20),
                    avg_entry_price: None,
                    current_price: None,
                },
                InstrumentPosition {
                    instrument_id: "NEE".to_string(),
                    side_quantity: Decimal::from(30),
                    avg_entry_price: None,
                    current_price: None,
                },
                InstrumentPosition {
                    instrument_id: "PLTR".to_string(),
                    side_quantity: Decimal::from(40),
                    avg_entry_price: None,
                    current_price: None,
                },
            ]
        );
    }

    /// The MEASURED populated body's shape: all 8 rows and all 23 keys of a
    /// real `GET /v3/brokerage/accounts/{id}/positions` read taken on sim with
    /// two four-leg SPXW spreads open, signs as measured. Ids, symbols, prices
    /// and times are generated.
    fn measured_populated_positions_json() -> serde_json::Value {
        serde_json::json!({
          "Errors": [],
          "Positions": [
            {"AccountID": "<ACCT>", "Ask": "1", "AssetType": "INDEXOPTION", "AveragePrice": "0.85", "Bid": "0.9", "ConversionRate": "1", "DayTradeRequirement": "0", "ExpirationDate": "2026-06-12T00:00:00Z", "InitialRequirement": "0", "Last": "0.95", "LongShort": "Short", "MaintenanceMargin": "0", "MarkToMarketPrice": "0.85", "MarketValue": "-95", "PositionID": "100000010", "Quantity": "-1", "Symbol": "SPXW 260612C5880", "Timestamp": "2026-06-12T14:12:21Z", "TodaysProfitLoss": "-10", "TotalCost": "85", "UnrealizedProfitLoss": "-10", "UnrealizedProfitLossPercent": "-11.765", "UnrealizedProfitLossQty": "-10"},
            {"AccountID": "<ACCT>", "Ask": "0.85", "AssetType": "INDEXOPTION", "AveragePrice": "0.7", "Bid": "0.75", "ConversionRate": "1", "DayTradeRequirement": "0", "ExpirationDate": "2026-06-12T00:00:00Z", "InitialRequirement": "0", "Last": "0.8", "LongShort": "Short", "MaintenanceMargin": "0", "MarkToMarketPrice": "0.7", "MarketValue": "-80", "PositionID": "100000006", "Quantity": "-1", "Symbol": "SPXW 260612C5885", "Timestamp": "2026-06-12T14:03:05Z", "TodaysProfitLoss": "-10", "TotalCost": "70", "UnrealizedProfitLoss": "-10", "UnrealizedProfitLossPercent": "-14.286", "UnrealizedProfitLossQty": "-10"},
            {"AccountID": "<ACCT>", "Ask": "0.25", "AssetType": "INDEXOPTION", "AveragePrice": "0.25", "Bid": "0.15", "ConversionRate": "1", "DayTradeRequirement": "0", "ExpirationDate": "2026-06-12T00:00:00Z", "InitialRequirement": "0", "Last": "0.2", "LongShort": "Long", "MaintenanceMargin": "0", "MarkToMarketPrice": "0.25", "MarketValue": "20", "PositionID": "100000011", "Quantity": "1", "Symbol": "SPXW 260612C5940", "Timestamp": "2026-06-12T14:12:21Z", "TodaysProfitLoss": "-5", "TotalCost": "25", "UnrealizedProfitLoss": "-5", "UnrealizedProfitLossPercent": "-20", "UnrealizedProfitLossQty": "-5"},
            {"AccountID": "<ACCT>", "Ask": "0.2", "AssetType": "INDEXOPTION", "AveragePrice": "0.2", "Bid": "0.1", "ConversionRate": "1", "DayTradeRequirement": "0", "ExpirationDate": "2026-06-12T00:00:00Z", "InitialRequirement": "0", "Last": "0.15", "LongShort": "Long", "MaintenanceMargin": "0", "MarkToMarketPrice": "0.2", "MarketValue": "15", "PositionID": "100000007", "Quantity": "1", "Symbol": "SPXW 260612C5945", "Timestamp": "2026-06-12T14:03:05Z", "TodaysProfitLoss": "-5", "TotalCost": "20", "UnrealizedProfitLoss": "-5", "UnrealizedProfitLossPercent": "-25", "UnrealizedProfitLossQty": "-5"},
            {"AccountID": "<ACCT>", "Ask": "0.8", "AssetType": "INDEXOPTION", "AveragePrice": "0.9", "Bid": "0.7", "ConversionRate": "1", "DayTradeRequirement": "0", "ExpirationDate": "2026-06-12T00:00:00Z", "InitialRequirement": "0", "Last": "0.75", "LongShort": "Long", "MaintenanceMargin": "0", "MarkToMarketPrice": "0.9", "MarketValue": "75", "PositionID": "100000009", "Quantity": "1", "Symbol": "SPXW 260612P5720", "Timestamp": "2026-06-12T14:12:20Z", "TodaysProfitLoss": "-15", "TotalCost": "90", "UnrealizedProfitLoss": "-15", "UnrealizedProfitLossPercent": "-16.667", "UnrealizedProfitLossQty": "-15"},
            {"AccountID": "<ACCT>", "Ask": "0.85", "AssetType": "INDEXOPTION", "AveragePrice": "0.95", "Bid": "0.75", "ConversionRate": "1", "DayTradeRequirement": "0", "ExpirationDate": "2026-06-12T00:00:00Z", "InitialRequirement": "0", "Last": "0.8", "LongShort": "Long", "MaintenanceMargin": "0", "MarkToMarketPrice": "0.95", "MarketValue": "80", "PositionID": "100000005", "Quantity": "1", "Symbol": "SPXW 260612P5725", "Timestamp": "2026-06-12T14:03:05Z", "TodaysProfitLoss": "-15", "TotalCost": "95", "UnrealizedProfitLoss": "-15", "UnrealizedProfitLossPercent": "-15.789", "UnrealizedProfitLossQty": "-15"},
            {"AccountID": "<ACCT>", "Ask": "2", "AssetType": "INDEXOPTION", "AveragePrice": "2.35", "Bid": "1.9", "ConversionRate": "1", "DayTradeRequirement": "5600", "ExpirationDate": "2026-06-12T00:00:00Z", "InitialRequirement": "5600", "Last": "1.95", "LongShort": "Short", "MaintenanceMargin": "0", "MarkToMarketPrice": "2.35", "MarketValue": "-195", "PositionID": "100000008", "Quantity": "-1", "Symbol": "SPXW 260612P5780", "Timestamp": "2026-06-12T14:12:20Z", "TodaysProfitLoss": "40", "TotalCost": "235", "UnrealizedProfitLoss": "40", "UnrealizedProfitLossPercent": "17.021", "UnrealizedProfitLossQty": "40"},
            {"AccountID": "<ACCT>", "Ask": "2.15", "AssetType": "INDEXOPTION", "AveragePrice": "2.5", "Bid": "2.05", "ConversionRate": "1", "DayTradeRequirement": "5550", "ExpirationDate": "2026-06-12T00:00:00Z", "InitialRequirement": "5550", "Last": "2.1", "LongShort": "Short", "MaintenanceMargin": "0", "MarkToMarketPrice": "2.5", "MarketValue": "-210", "PositionID": "100000004", "Quantity": "-1", "Symbol": "SPXW 260612P5785", "Timestamp": "2026-06-12T14:03:05Z", "TodaysProfitLoss": "40", "TotalCost": "250", "UnrealizedProfitLoss": "40", "UnrealizedProfitLossPercent": "16", "UnrealizedProfitLossQty": "40"}
          ]
        })
    }

    /// The MEASURED populated-positions evidence: `Short` rows exist, and every
    /// one of them carries a NEGATIVE `Quantity`, so the vendor's own `"NOTE:
    /// This value is negative for short positions"` is confirmed on a wire
    /// capture rather than trusted from a third party's doc comment.
    #[test]
    fn parse_positions_decodes_the_measured_populated_body_with_both_signs() {
        let positions = parse_positions(&measured_populated_positions_json()).unwrap();
        assert_eq!(
            positions,
            vec![
                InstrumentPosition {
                    instrument_id: "SPXW 260612C5880".to_string(),
                    side_quantity: Decimal::from(-1),
                    avg_entry_price: Some(Decimal::new(85, 2)),
                    current_price: None,
                },
                InstrumentPosition {
                    instrument_id: "SPXW 260612C5885".to_string(),
                    side_quantity: Decimal::from(-1),
                    avg_entry_price: Some(Decimal::new(7, 1)),
                    current_price: None,
                },
                InstrumentPosition {
                    instrument_id: "SPXW 260612C5940".to_string(),
                    side_quantity: Decimal::from(1),
                    avg_entry_price: Some(Decimal::new(25, 2)),
                    current_price: None,
                },
                InstrumentPosition {
                    instrument_id: "SPXW 260612C5945".to_string(),
                    side_quantity: Decimal::from(1),
                    avg_entry_price: Some(Decimal::new(2, 1)),
                    current_price: None,
                },
                InstrumentPosition {
                    instrument_id: "SPXW 260612P5720".to_string(),
                    side_quantity: Decimal::from(1),
                    avg_entry_price: Some(Decimal::new(9, 1)),
                    current_price: None,
                },
                InstrumentPosition {
                    instrument_id: "SPXW 260612P5725".to_string(),
                    side_quantity: Decimal::from(1),
                    avg_entry_price: Some(Decimal::new(95, 2)),
                    current_price: None,
                },
                InstrumentPosition {
                    instrument_id: "SPXW 260612P5780".to_string(),
                    side_quantity: Decimal::from(-1),
                    avg_entry_price: Some(Decimal::new(235, 2)),
                    current_price: None,
                },
                InstrumentPosition {
                    instrument_id: "SPXW 260612P5785".to_string(),
                    side_quantity: Decimal::from(-1),
                    avg_entry_price: Some(Decimal::new(25, 1)),
                    current_price: None,
                },
            ],
            "the two open spreads decode as 4 shorts and 4 longs, keyed by the vendor symbol"
        );
    }

    /// `AveragePrice` is per share on an option row (`TotalCost` 235 = 2.35 x 1 x 100),
    /// the unit Alpaca's `avg_entry_price` carries, so it is stored verbatim.
    #[test]
    fn a_position_carries_the_venue_average_price() {
        let body = measured_populated_positions_json();
        let positions = parse_positions(&body).unwrap();
        assert_eq!(positions[0].avg_entry_price, Some(Decimal::new(85, 2)));
        assert_eq!(positions[6].avg_entry_price, Some(Decimal::new(235, 2)));

        let mut row = body["Positions"][0].clone();
        row["AveragePrice"] = serde_json::json!("");
        assert_eq!(parse_position_row(&row).unwrap().avg_entry_price, None);
        row["AveragePrice"] = serde_json::json!("n/a");
        assert!(matches!(
            parse_position_row(&row),
            Err(TsError::UnrecognizedValue(_))
        ));
    }

    /// The sign-convention fact, asserted over the raw fixture rather than over
    /// the decode's output, so it pins what the VENUE sent rather than what
    /// this crate did with it. Every `"Short"` row carries `Quantity: "-1"` and
    /// every `"Long"` row `"1"` -- which is why
    /// `short_sign_observation_key`'s `"positive"` branch remains a shape this
    /// crate has still never seen.
    #[test]
    fn every_measured_short_row_carries_the_negative_quantity_the_vendor_documents() {
        let body = measured_populated_positions_json();
        let rows = body["Positions"].as_array().unwrap();
        assert_eq!(rows.len(), 8);
        let mut shorts = 0;
        let mut longs = 0;
        for row in rows {
            let qty = Decimal::from_str(row["Quantity"].as_str().unwrap()).unwrap();
            match row["LongShort"].as_str().unwrap() {
                "Short" => {
                    assert!(
                        qty.is_sign_negative(),
                        "a Short row with a non-negative Quantity: {row}"
                    );
                    assert_eq!(short_sign_observation_key("Short", qty), Some("negative"));
                    shorts += 1;
                }
                "Long" => {
                    assert!(
                        qty > Decimal::ZERO,
                        "a Long row with a non-positive Quantity: {row}"
                    );
                    longs += 1;
                }
                other => panic!("an unexpected LongShort {other:?}"),
            }
        }
        assert_eq!((shorts, longs), (4, 4));
    }

    /// The fixture's own `MaintenanceMargin` key -- present in the real body,
    /// absent from the vendor's OWN typed reference client's `Position`
    /// struct -- must not be treated as a decode failure. No
    /// `deny_unknown_fields` gate exists on this manual decode to remove; this
    /// test is the proof that omission was correct.
    #[test]
    fn parse_positions_tolerates_the_full_fixtures_unrecognized_siblings() {
        let body = serde_json::json!({
          "Positions": [{
            "AccountID": "11111111", "AveragePrice": "10", "AssetType": "STOCK", "Last": "10.5",
            "Bid": "10.4", "Ask": "10.6", "ConversionRate": "1", "DayTradeRequirement": "0",
            "InitialRequirement": "0", "MaintenanceMargin": "0", "PositionID": "222222222",
            "LongShort": "Long", "Quantity": "10", "Symbol": "AMDY", "Timestamp": "2025-03-14T13:41:40Z",
            "TodaysProfitLoss": "-10.00", "TotalCost": "100.00", "MarketValue": "105.00",
            "MarkToMarketPrice": "10.5", "UnrealizedProfitLoss": "5",
            "UnrealizedProfitLossPercent": "5", "UnrealizedProfitLossQty": "0.5"
          }],
          "Errors": []
        });
        assert_eq!(
            parse_positions(&body).unwrap(),
            vec![InstrumentPosition {
                instrument_id: "AMDY".to_string(),
                side_quantity: Decimal::from(10),
                avg_entry_price: Some(Decimal::new(10, 0)),
                current_price: None,
            }]
        );
    }

    #[test]
    fn parse_positions_decodes_a_short_row() {
        let body = serde_json::json!({"Errors": [], "Positions": [{"Symbol": "MNQU26", "Quantity": "3", "LongShort": "Short"}]});
        assert_eq!(
            parse_positions(&body).unwrap(),
            vec![InstrumentPosition {
                instrument_id: "MNQU26".to_string(),
                side_quantity: Decimal::from(-3),
                avg_entry_price: None,
                current_price: None,
            }]
        );
    }

    /// The vendor's own doc comment on `Quantity`: "NOTE: This value is
    /// negative for short positions." A short row with an already-negative
    /// `Quantity` is the convention actually documented, not a contradiction
    /// -- `.abs()` makes the magnitude reading agree either way.
    #[test]
    fn parse_positions_decodes_a_short_row_whose_quantity_is_already_negative() {
        let body = serde_json::json!({"Errors": [], "Positions": [{"Symbol": "MNQU26", "Quantity": "-3", "LongShort": "Short"}]});
        assert_eq!(
            parse_positions(&body).unwrap(),
            vec![InstrumentPosition {
                instrument_id: "MNQU26".to_string(),
                side_quantity: Decimal::from(-3),
                avg_entry_price: None,
                current_price: None,
            }]
        );
    }

    /// The contradiction case, and the entire point of decoding by agreement
    /// rather than trusting one field: `LongShort` says the sign is positive,
    /// `Quantity`'s own sign says negative. Refuse rather than pick a winner.
    #[test]
    fn parse_positions_refuses_a_long_row_with_a_negative_quantity_as_a_contradiction() {
        let body = serde_json::json!({"Errors": [], "Positions": [{"Symbol": "MNQU26", "Quantity": "-3", "LongShort": "Long"}]});
        let err = parse_positions(&body).unwrap_err();
        let msg = format!("{err}");
        assert!(matches!(err, TsError::UnrecognizedValue(_)));
        assert!(
            msg.contains("Long") && msg.contains("-3"),
            "the error must name both disagreeing values: {msg}"
        );
    }

    /// A zero-quantity row would make reconcile believe the account is flat
    /// while a row for it still exists -- worse than refusing.
    #[test]
    fn parse_positions_refuses_a_zero_quantity_row() {
        for long_short in ["Long", "Short"] {
            let body = serde_json::json!({"Errors": [], "Positions": [{"Symbol": "MNQU26", "Quantity": "0", "LongShort": long_short}]});
            let err = parse_positions(&body).unwrap_err();
            assert!(
                matches!(err, TsError::UnrecognizedValue(_)),
                "LongShort={long_short}"
            );
        }
    }

    #[test]
    fn parse_positions_refuses_an_unrecognized_long_short_value() {
        let body = serde_json::json!({"Errors": [], "Positions": [{"Symbol": "MNQU26", "Quantity": "3", "LongShort": "Sideways"}]});
        let err = parse_positions(&body).unwrap_err();
        assert!(matches!(err, TsError::UnrecognizedValue(_)));
        assert!(format!("{err}").contains("Sideways"));
    }

    #[test]
    fn parse_positions_refuses_a_row_missing_symbol() {
        let body = serde_json::json!({"Errors": [], "Positions": [{"Quantity": "3", "LongShort": "Long"}]});
        assert!(parse_positions(&body).is_err());
    }

    #[test]
    fn parse_positions_refuses_a_row_missing_quantity() {
        let body = serde_json::json!({"Errors": [], "Positions": [{"Symbol": "MNQU26", "LongShort": "Long"}]});
        assert!(parse_positions(&body).is_err());
    }

    #[test]
    fn parse_positions_refuses_a_row_missing_long_short() {
        let body =
            serde_json::json!({"Errors": [], "Positions": [{"Symbol": "MNQU26", "Quantity": "3"}]});
        assert!(parse_positions(&body).is_err());
    }

    #[test]
    fn parse_positions_refuses_an_unparseable_quantity() {
        let body = serde_json::json!({"Errors": [], "Positions": [{"Symbol": "MNQU26", "Quantity": "not-a-number", "LongShort": "Long"}]});
        assert!(parse_positions(&body).is_err());
    }

    // ------------------------------------------- Short-branch observability --

    /// The acceptance bar: a `"Long"` row -- including the
    /// one WITH a negative `Quantity`, the contradiction case
    /// [`parse_position_row`] refuses before ever calling this -- must never
    /// trigger the sign-observation warning. Direct proof against the pure
    /// decision function, independent of logging.
    #[test]
    fn short_sign_observation_key_is_none_for_a_long_row_regardless_of_sign() {
        assert_eq!(short_sign_observation_key("Long", Decimal::from(3)), None);
        assert_eq!(short_sign_observation_key("Long", Decimal::from(-3)), None);
    }

    #[test]
    fn short_sign_observation_key_is_none_for_an_unrecognized_long_short_value() {
        assert_eq!(
            short_sign_observation_key("Sideways", Decimal::from(3)),
            None
        );
    }

    /// The two sign cases that were unobservable, both now
    /// distinguishable by key: a `"Short"` row following the vendor's
    /// documented negative-`Quantity` convention, and one that does not.
    #[test]
    fn short_sign_observation_key_distinguishes_negative_and_positive_short_quantities() {
        assert_eq!(
            short_sign_observation_key("Short", Decimal::from(-3)),
            Some("negative")
        );
        assert_eq!(
            short_sign_observation_key("Short", Decimal::from(3)),
            Some("positive")
        );
    }

    /// The dedup property itself, exercised against the exact context string
    /// [`warn_once_short_sign_observation`] uses ("PositionShortSign") on a
    /// caller-local set -- mirrors [`newly_seen`]'s own tests, which prove
    /// this mechanism generically; this proves it for THIS module's actual
    /// usage. A distinct sign key (`"positive"` after `"negative"` already
    /// fired) must still warn -- the dedup is per-key, not "has this ever
    /// warned at all".
    #[test]
    fn short_sign_observation_dedup_fires_once_per_distinct_sign_key() {
        let mut seen = std::collections::BTreeSet::new();
        let first = newly_seen(&mut seen, "PositionShortSign", vec!["negative".to_string()]);
        assert_eq!(
            first,
            vec!["negative".to_string()],
            "the first observed sign must fire"
        );
        let repeat = newly_seen(&mut seen, "PositionShortSign", vec!["negative".to_string()]);
        assert!(
            repeat.is_empty(),
            "the same sign must not fire a second time"
        );
        let other_sign = newly_seen(&mut seen, "PositionShortSign", vec!["positive".to_string()]);
        assert_eq!(
            other_sign,
            vec!["positive".to_string()],
            "a DIFFERENT sign must still fire even after the other sign already has"
        );
    }

    /// The one test that touches the real process-global
    /// [`WARNED_SHORT_SIGN_OBSERVATIONS`] (via
    /// [`warn_once_short_sign_observation`]) -- mirrors
    /// `census_and_warn_once_exercises_the_real_process_global_seen_set_without_panicking`:
    /// its only job is to prove the wiring (lock acquisition, `newly_seen`,
    /// `log::warn!`) holds together, not to assert a call count against
    /// shared process state under `cargo test`'s parallel execution.
    #[test]
    fn warn_once_short_sign_observation_exercises_the_real_process_global_seen_set_without_panicking()
     {
        warn_once_short_sign_observation("MNQU26", "3", "positive");
        warn_once_short_sign_observation("MNQU26", "3", "positive");
        warn_once_short_sign_observation("MNQU26", "-3", "negative");
    }

    /// End-to-end proof that a `"Short"` row of EITHER sign still decodes
    /// correctly through [`parse_positions`] while it also triggers the
    /// observation warning -- the observability must not perturb the decode it
    /// observes.
    #[test]
    fn parse_positions_decodes_short_rows_of_both_signs_unchanged_by_the_new_observation() {
        for (quantity, expect) in [("3", -3), ("-3", -3)] {
            let body = serde_json::json!({"Errors": [], "Positions": [{"Symbol": "MNQU26", "Quantity": quantity, "LongShort": "Short"}]});
            assert_eq!(
                parse_positions(&body).unwrap(),
                vec![InstrumentPosition {
                    instrument_id: "MNQU26".to_string(),
                    side_quantity: Decimal::from(expect),
                    avg_entry_price: None,
                    current_price: None,
                }]
            );
        }
    }

    // ---------------------------------------------- unknown-key census --

    #[test]
    fn unknown_keys_returns_only_the_keys_absent_from_the_known_list() {
        let row = serde_json::json!({"A": 1, "B": 2, "C": 3});
        let mut got = unknown_keys(&row, &["A", "C"]);
        got.sort();
        assert_eq!(got, vec!["B".to_string()]);
    }

    #[test]
    fn unknown_keys_is_empty_when_every_key_is_known() {
        let row = serde_json::json!({"A": 1});
        assert!(unknown_keys(&row, &["A"]).is_empty());
    }

    /// Positions get the same drift-visibility census order rows do.
    /// `MaintenanceMargin` (and every other sibling the DOCUMENTED fixture
    /// carries) is genuinely outside [`POSITION_KNOWN_KEYS`], so the census
    /// would log it on a live populated-positions read.
    #[test]
    fn unknown_keys_finds_the_populated_fixtures_extra_position_siblings_against_position_known_keys()
     {
        let row = serde_json::json!({
            "AccountID": "11111111", "AveragePrice": "10", "AssetType": "STOCK", "Last": "10.5",
            "Bid": "10.4", "Ask": "10.6", "ConversionRate": "1", "DayTradeRequirement": "0",
            "InitialRequirement": "0", "MaintenanceMargin": "0", "PositionID": "222222222",
            "LongShort": "Long", "Quantity": "10", "Symbol": "AMDY", "Timestamp": "2025-03-14T13:41:40Z",
            "TodaysProfitLoss": "-10.00", "TotalCost": "100.00", "MarketValue": "105.00",
            "MarkToMarketPrice": "10.5", "UnrealizedProfitLoss": "5",
            "UnrealizedProfitLossPercent": "5", "UnrealizedProfitLossQty": "0.5"
        });
        let mut got = unknown_keys(&row, POSITION_KNOWN_KEYS);
        got.sort();
        assert!(got.contains(&"MaintenanceMargin".to_string()), "{got:?}");
        assert_eq!(
            got.len(),
            18,
            "every key in the fixture except Symbol/Quantity/LongShort/AveragePrice must be reported: {got:?}"
        );
    }

    /// The one test that touches the real process-global
    /// [`WARNED_UNKNOWN_KEYS`] via [`parse_position_row`]'s own
    /// `census_and_warn_once("PositionRow", ...)` call -- proves the wiring
    /// holds together end to end (a populated row with siblings decodes and
    /// does not panic), mirroring
    /// `census_and_warn_once_exercises_the_real_process_global_seen_set_without_panicking`
    /// below for the `"PositionRow"` context specifically.
    #[test]
    fn parse_position_row_census_exercises_the_real_process_global_seen_set_without_panicking() {
        let body = serde_json::json!({"Errors": [], "Positions": [
            {"Symbol": "MNQU26", "Quantity": "3", "LongShort": "Long", "MaintenanceMargin": "0"}
        ]});
        assert!(parse_positions(&body).is_ok());
    }

    /// The property under test: a distinct key
    /// warns exactly once per process. Exercises [`newly_seen`] directly
    /// against a `BTreeSet` LOCAL to this test -- not the process-global
    /// [`WARNED_UNKNOWN_KEYS`] -- so the result cannot depend on which other
    /// tests happen to run first, or in what order, under `cargo test`'s
    /// default parallel execution. See [`newly_seen`]'s own doc for why this
    /// split exists: a version of this test that called the
    /// `WARNED_UNKNOWN_KEYS`-backed wrapper directly passed in isolation but
    /// was reported flaky under the full suite.
    #[test]
    fn newly_seen_reports_a_key_only_the_first_time_it_appears_in_a_given_set() {
        let mut seen = std::collections::BTreeSet::new();
        let first = newly_seen(&mut seen, "Context", vec!["Key".to_string()]);
        assert_eq!(
            first,
            vec!["Key".to_string()],
            "the first sighting must be reported as newly seen"
        );
        let second = newly_seen(&mut seen, "Context", vec!["Key".to_string()]);
        assert!(
            second.is_empty(),
            "the second sighting of the same key must not be reported again"
        );
    }

    /// Two distinct keys under the same context are tracked independently.
    #[test]
    fn newly_seen_tracks_distinct_keys_independently() {
        let mut seen = std::collections::BTreeSet::new();
        let _ = newly_seen(&mut seen, "Context", vec!["KeyOne".to_string()]);
        let second_key = newly_seen(&mut seen, "Context", vec!["KeyTwo".to_string()]);
        assert_eq!(
            second_key,
            vec!["KeyTwo".to_string()],
            "a DIFFERENT key must still be reported even after another key in the same context already has"
        );
    }

    /// The same key text under two DIFFERENT contexts (`TsOrder` vs
    /// `TsOrderLeg`, in production) must not be conflated -- `newly_seen`
    /// namespaces on `"{context}::{key}"`, not on `key` alone.
    #[test]
    fn newly_seen_does_not_conflate_the_same_key_text_across_different_contexts() {
        let mut seen = std::collections::BTreeSet::new();
        let _ = newly_seen(&mut seen, "ContextA", vec!["SharedKey".to_string()]);
        let under_b = newly_seen(&mut seen, "ContextB", vec!["SharedKey".to_string()]);
        assert_eq!(
            under_b,
            vec!["SharedKey".to_string()],
            "context isolation must hold even for identical key text"
        );
    }

    /// The one test that touches the real process-global [`WARNED_UNKNOWN_KEYS`]
    /// (via [`census_and_warn_once`]) -- deliberately singular, and
    /// deliberately not asserting a first-call/second-call count against it
    /// (that property is [`newly_seen`]'s tests, above, against a set this
    /// test does not share with anything else in the binary). This test's
    /// only job is to prove the wiring -- lock acquisition, `newly_seen`,
    /// `log::warn!` -- holds together and does not panic when actually run.
    #[test]
    fn census_and_warn_once_exercises_the_real_process_global_seen_set_without_panicking() {
        census_and_warn_once(
            "CensusIntegrationContext",
            vec!["CensusIntegrationKey".to_string()],
        );
        census_and_warn_once(
            "CensusIntegrationContext",
            vec!["CensusIntegrationKey".to_string()],
        );
    }

    // -------------------------------------------------- normalize_state --

    /// The vendor's v3 `Status` / `HistoricalStatus` enum, transcribed from
    /// the v3 OpenAPI document
    /// -- both schemas carry byte-identical 37-entry arrays. `CSN` is absent
    /// from the enum (the description carries it struck through and marked
    /// **(Deprecated)**), so it is absent here.
    ///
    /// Grouped by the FOUR headings the vendor's own `description` field files
    /// them under, which is what `STATUS_TABLE`'s `is_terminal` column encodes.
    const V3_OPEN: &[&str] = &[
        "ACK", "ASS", "BRC", "BRF", "BRO", "CHG", "CND", "COR", "DIS", "DOA", "DON", "ECN", "EXE",
        "FPR", "LAT", "OPN", "OSO", "OTHER", "PLA", "REC", "RJC", "RPD", "RSN", "STP", "STT",
        "SUS", "UCN",
    ];
    const V3_CANCELED: &[&str] = &["CAN", "EXP", "OUT", "RJR", "SCN", "TSC", "UCH"];
    const V3_REJECTED: &[&str] = &["REJ"];
    const V3_FILLED: &[&str] = &["FLL", "FLP"];

    #[test]
    fn every_status_table_row_is_reachable_and_the_table_has_37_rows() {
        // Pins the table size the same way MAX_AUTH_ATTEMPTS is pinned in
        // http.rs -- a silently shrinking/growing table is a real regression.
        // 27 Open + 7 Canceled + 1 Rejected + 2 Filled = 37, the exact length
        // of the v3 enum.
        assert_eq!(STATUS_TABLE.len(), 37);
        assert_eq!(
            V3_OPEN.len() + V3_CANCELED.len() + V3_REJECTED.len() + V3_FILLED.len(),
            37
        );
    }

    /// EVERY code the vendor can send resolves. Asserted against the spec's own
    /// grouping, not against a hand-copied list of expected booleans.
    #[test]
    fn every_v3_status_code_resolves_and_lands_in_the_vendors_own_category() {
        for code in V3_OPEN {
            assert_eq!(
                is_terminal_status(code),
                Some(false),
                "{code} is in v3's `Open` category and must be non-terminal"
            );
        }
        for code in [V3_CANCELED, V3_REJECTED, V3_FILLED].concat() {
            assert_eq!(
                is_terminal_status(code),
                Some(true),
                "{code} is in a v3 terminal category and must be terminal"
            );
        }
        // No row exists that the spec does not name.
        let spec: Vec<&str> = [V3_OPEN, V3_CANCELED, V3_REJECTED, V3_FILLED].concat();
        for (code, _, _) in STATUS_TABLE {
            assert!(
                spec.contains(code),
                "STATUS_TABLE row {code:?} is not in the v3 enum"
            );
        }
    }

    /// `CSN - Cancel Sent` appears in the v3 DESCRIPTION struck through and
    /// tagged `**(Deprecated)**`, and is NOT in either schema's `enum` array.
    /// A row for it would claim this crate can receive a code the vendor's own
    /// machine-readable contract says it cannot send.
    #[test]
    fn the_deprecated_csn_code_is_absent_from_the_table() {
        assert_eq!(is_terminal_status("CSN"), None);
        assert!(normalize_state("CSN", Decimal::ZERO).is_err());
    }

    /// The two option-specific codes in the vendor's list; either one arriving
    /// unmapped would fail the entire `orders_since` pass ([`STATUS_TABLE`]'s
    /// own doc).
    #[test]
    fn the_option_specific_codes_exercise_and_assignment_both_resolve() {
        for code in ["EXE", "ASS"] {
            assert_eq!(is_terminal_status(code), Some(false), "{code} is v3-`Open`");
            assert_eq!(
                normalize_state(code, Decimal::ZERO).unwrap(),
                code.to_ascii_lowercase()
            );
        }
    }

    /// The three codes an unrelated order on the same account can rest in,
    /// named in `STATUS_TABLE`'s doc.
    #[test]
    fn a_foreign_order_resting_in_dis_rec_or_pla_no_longer_fails_the_whole_pass() {
        for code in ["DIS", "REC", "PLA"] {
            assert_eq!(
                normalize_state(code, Decimal::ZERO).unwrap(),
                code.to_ascii_lowercase()
            );
        }
    }

    #[test]
    fn observed_codes_are_marked_observed_and_every_other_row_is_documented_only() {
        let get = |code: &str| STATUS_TABLE.iter().find(|(c, _, _)| *c == code).unwrap();
        // The live status census: OUT x17, REJ x9, FLL x2, ACK x2 in one 35-frame
        // connect snapshot. Nothing else has ever been seen on a v3 wire.
        for code in ["ACK", "OUT", "REJ", "FLL"] {
            assert_eq!(
                get(code).2,
                "OBSERVED",
                "{code} is in the brokerage-streams census"
            );
        }
        let observed = ["ACK", "OUT", "REJ", "FLL"];
        for (code, _, provenance) in STATUS_TABLE {
            if !observed.contains(code) {
                assert_eq!(
                    *provenance, "DOCUMENTED-ONLY",
                    "{code} has no citation for OBSERVED and must not claim it"
                );
            }
        }
    }

    /// No two of the 37 codes may differ only by case, or the
    /// `eq_ignore_ascii_case` lookup `normalize_state`/`is_terminal_status` use
    /// would be ambiguous. Enforced, not assumed -- this is what makes the
    /// case-insensitive match safe.
    #[test]
    fn no_two_status_codes_collide_case_insensitively() {
        for (i, (a, _, _)) in STATUS_TABLE.iter().enumerate() {
            for (b, _, _) in STATUS_TABLE.iter().skip(i + 1) {
                assert!(
                    !a.eq_ignore_ascii_case(b),
                    "STATUS_TABLE rows {a:?} and {b:?} collide case-insensitively"
                );
            }
        }
    }

    #[test]
    fn a_terminal_code_with_a_positive_exec_qty_is_filled() {
        for code in ["FLL", "FLP", "EXP", "OUT", "CAN"] {
            assert_eq!(
                normalize_state(code, Decimal::ONE).unwrap(),
                "filled",
                "{code} + qty>0 must be filled"
            );
        }
    }

    /// The DOCUMENTED `orders_historical_equity.json` carries `"Status":"EXP"`,
    /// while the v2 swagger's `enum:` spells it `Exp` (its prose says `EXP`).
    /// Both spellings must resolve identically under the case-insensitive
    /// lookup.
    #[test]
    fn exp_with_zero_exec_qty_resolves_identically_in_both_documented_spellings() {
        assert_eq!(normalize_state("EXP", Decimal::ZERO).unwrap(), "expired");
        assert_eq!(normalize_state("Exp", Decimal::ZERO).unwrap(), "expired");
        assert_eq!(is_terminal_status("EXP"), Some(true));
        assert_eq!(is_terminal_status("Exp"), Some(true));
    }

    /// An expiry is not a withdrawal. `"cancelled"` on an order the venue aged
    /// out journals a cancellation stadium never issued -- the identical
    /// audit-fidelity argument the `REJ` case rests on, one code over.
    ///
    /// The arm this depends on: reconcile's `map_broker_terminal` reads
    /// `"expired" => Some(TerminalState::Expired)`. Emitting a terminal-intent
    /// string it does NOT carry would fall through to `None` and leave a dead
    /// order working.
    #[test]
    fn exp_is_terminal_and_maps_to_its_own_expired_state() {
        assert_eq!(is_terminal_status("EXP"), Some(true));
        assert_eq!(normalize_state("EXP", Decimal::ZERO).unwrap(), "expired");
        // The exec_qty rule still outranks the code, as for every terminal row.
        assert_eq!(normalize_state("EXP", Decimal::ONE).unwrap(), "filled");
    }

    /// `TSC` (Trade Server Canceled) was non-terminal on an evidence argument
    /// the v3 spec has since overtaken: v3 files it under `Canceled`, with
    /// `CAN`/`EXP`/`OUT`
    /// (the v3 OpenAPI document).
    /// Left non-terminal it reproduced the `REJ` defect verbatim: passthrough
    /// `"tsc"` -> reconcile's `map_broker_terminal` returns `None` -> a dead order
    /// read as working on every pass.
    #[test]
    fn tsc_is_terminal_on_the_vendors_own_v3_grouping() {
        assert_eq!(is_terminal_status("TSC"), Some(true));
        assert_eq!(normalize_state("TSC", Decimal::ZERO).unwrap(), "cancelled");
        assert_ne!(
            normalize_state("TSC", Decimal::ZERO).unwrap(),
            "tsc",
            "a lowercase passthrough reads as working forever"
        );
    }

    #[test]
    fn flp_with_zero_exec_qty_is_cancelled_never_filled() {
        // The exact motivating scenario: an IOC market order on a thin book
        // that fills nothing at all.
        assert_eq!(normalize_state("FLP", Decimal::ZERO).unwrap(), "cancelled");
    }

    #[test]
    fn out_with_zero_exec_qty_is_cancelled() {
        assert_eq!(normalize_state("OUT", Decimal::ZERO).unwrap(), "cancelled");
    }

    #[test]
    fn fll_with_zero_exec_qty_is_refused_as_a_contradiction() {
        let err = normalize_state("FLL", Decimal::ZERO).unwrap_err();
        assert!(matches!(err, TsError::UnrecognizedValue(_)));
    }

    /// The guard above was `status == "FLL"` -- an exact match sitting between
    /// two `eq_ignore_ascii_case` comparisons. The table lookup accepted
    /// `"Fll"` as terminal, the guard did not recognise it, and the row fell
    /// through to `"cancelled"`: the contradiction the guard exists to catch,
    /// silently relabeled. Mixed case is not hypothetical here -- it is
    /// precisely the v2 swagger's documented `EXP`/`Exp` defect (see
    /// `STATUS_TABLE`'s `EXP` section) applied to a different code.
    #[test]
    fn the_fll_zero_quantity_guard_is_case_insensitive_like_its_neighbours() {
        for spelling in ["FLL", "Fll", "fll", "fLL"] {
            let err = normalize_state(spelling, Decimal::ZERO).unwrap_err();
            assert!(
                matches!(err, TsError::UnrecognizedValue(_)),
                "{spelling} must be refused, not relabeled: {err:?}"
            );
            assert!(
                format!("{err}").contains("exec_qty of 0"),
                "{spelling} must hit the FLL contradiction guard, not some other refusal"
            );
        }
    }

    /// Every one of v3's 27 `Open` codes, not a hand-picked subset.
    #[test]
    fn non_terminal_codes_pass_through_lowercase_regardless_of_exec_qty() {
        for code in V3_OPEN {
            assert_eq!(
                normalize_state(code, Decimal::ZERO).unwrap(),
                code.to_ascii_lowercase()
            );
            assert_eq!(
                normalize_state(code, Decimal::from(3)).unwrap(),
                code.to_ascii_lowercase(),
                "{code} non-terminal even mid-partial-fill"
            );
        }
    }

    /// A venue refusal is terminal, and is its OWN state -- never `"cancelled"`
    /// (which would journal a withdrawal stadium never made) and never the
    /// `"rej"` passthrough (which reconcile's `map_broker_terminal` does not
    /// recognise, so the order would read as working). Measured; see
    /// STATUS_TABLE's "The `REJ` row" section.
    #[test]
    fn rej_is_terminal_and_maps_to_its_own_rejected_state() {
        assert_eq!(is_terminal_status("REJ"), Some(true));
        assert_eq!(normalize_state("REJ", Decimal::ZERO).unwrap(), "rejected");
        // Case-insensitively, like every other row.
        assert_eq!(normalize_state("Rej", Decimal::ZERO).unwrap(), "rejected");
        // A rejection that somehow carried fills is still a fill -- the
        // exec_qty rule outranks the code, as it does for every terminal row.
        assert_eq!(normalize_state("REJ", Decimal::ONE).unwrap(), "filled");
    }

    /// Does `normalize_state`'s exec_qty-before-REJ ordering reach a caller as
    /// a silent "filled" for a partially-filled-then-rejected spread? It does
    /// NOT, on either path -- `normalize_order_state` and
    /// `normalize_state_for_reconcile` both re-examine the SAME order's legs
    /// via `fill_completeness` before trusting `normalize_state`'s "filled",
    /// and a genuine partial (some legs at zero, or exec_qty < ordered_total)
    /// is caught there regardless of which terminal code produced it.
    #[test]
    fn a_rej_row_with_a_genuine_partial_fill_is_never_silently_reported_as_filled() {
        let order = condor("REJ", &[("1", "1"), ("1", "0"), ("1", "0"), ("1", "0")]);
        assert_eq!(
            normalize_state(&order.status, order_exec_qty(&order).unwrap()).unwrap(),
            "filled",
            "normalize_state ALONE does say \"filled\" here -- this is the local defect the \
             caller must guard"
        );
        // PLACEMENT/TRACKING: refused, not silently "filled".
        let err = normalize_order_state(&order).unwrap_err();
        assert!(format!("{err}").contains("legs executed NOTHING"), "{err}");
        // RECONCILE: reported as TERMINAL_PARTIAL_STATE, not silently "filled".
        assert_eq!(
            normalize_state_for_reconcile(&order).unwrap(),
            TERMINAL_PARTIAL_STATE
        );
    }

    /// The residual: a REJ row whose legs all look COMPLETE (no zero-exec leg,
    /// `exec_qty == ordered_total`) has no rule in `fill_completeness` that
    /// treats a non-`Filled`-category terminal code as a contradiction the way
    /// `FLL` with zero `exec_qty` is treated. This is the one shape that DOES
    /// reach a caller as a silent "filled" on both paths. No measured or
    /// documented row of this shape exists (the one captured REJ row has
    /// `ClosedDateTime == OpenedDateTime`, and v3 groups `Rejected` and
    /// `Filled` as mutually exclusive categories), so this test documents the
    /// gap rather than asserting what SHOULD happen.
    #[test]
    fn a_rej_row_with_a_complete_looking_fill_is_unguarded_and_reports_filled() {
        let order = condor("REJ", &[("1", "1"), ("1", "1"), ("1", "1"), ("1", "1")]);
        assert_eq!(
            normalize_order_state(&order).unwrap(),
            "filled",
            "the unguarded residual"
        );
        assert_eq!(
            normalize_state_for_reconcile(&order).unwrap(),
            "filled",
            "same gap, reconcile path"
        );
    }

    #[test]
    fn an_unrecognized_status_code_fails_loudly_rather_than_defaulting() {
        let err = normalize_state("ZZZ", Decimal::ONE).unwrap_err();
        assert!(matches!(err, TsError::UnrecognizedValue(_)));
    }

    #[test]
    fn order_exec_qty_sums_across_legs() {
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        assert_eq!(order_exec_qty(&order).unwrap(), Decimal::ONE);
        order.legs.push(order.legs[0].clone());
        assert_eq!(order_exec_qty(&order).unwrap(), Decimal::from(2));
    }

    // ------------------------------------------- fill completeness (condor) --

    /// A multi-leg SPXW iron condor in a measured resting order's layout. Leg
    /// symbols are generated; the fill quantities are the variable under test
    /// and are synthetic, because no partially-filled multi-leg order has ever
    /// been captured.
    fn condor(status: &str, legs: &[(&str, &str)]) -> TsOrder {
        let symbols = [
            "SPXW 260612P5780",
            "SPXW 260612P5720",
            "SPXW 260612C5880",
            "SPXW 260612C5940",
        ];
        let sides = ["Sell", "Buy", "Sell", "Buy"];
        let legs: Vec<serde_json::Value> = legs
            .iter()
            .enumerate()
            .map(|(i, (ordered, exec))| {
                let mut leg = serde_json::json!({
                    "BuyOrSell": sides[i % 4],
                    "ExecQuantity": exec,
                    "QuantityOrdered": ordered,
                    "Symbol": symbols[i % 4],
                });
                if *exec != "0" {
                    leg["ExecutionPrice"] = serde_json::json!("1.25");
                }
                leg
            })
            .collect();
        let body = serde_json::json!({
            "Errors": [],
            "Orders": [{
                "ClosedDateTime": "2026-06-12T15:31:40Z",
                "Legs": legs,
                "OpenedDateTime": "2026-06-12T14:12:16Z",
                "OrderID": "100000023",
                "Status": status,
            }]
        });
        parse_env(&body).unwrap().orders.remove(0)
    }

    fn held_history(rows: &[TsOrder]) -> (HistoryHeld, jiff::Timestamp, jiff::Timestamp) {
        let since = jiff::Timestamp::UNIX_EPOCH;
        let now: jiff::Timestamp = "2026-10-09T15:00:00Z".parse().unwrap();
        let held = HistoryHeld::default();
        held.remember(since, now, rows, &[]);
        (held, since, now)
    }

    #[test]
    fn history_is_remembered_on_the_same_day_for_the_same_since() {
        let rows = [condor("FLL", &[("1", "1")]), condor("OUT", &[("1", "0")])];
        let (held, since, now) = held_history(&rows);
        assert_eq!(held.remembered(since, now, &[]), Some(rows.to_vec()));
        let other: jiff::Timestamp = "2026-10-02T15:00:00Z".parse().unwrap();
        assert_eq!(held.remembered(other, now, &[]), None);
        assert_eq!(
            held.remembered(since, now + jiff::SignedDuration::from_hours(24), &[]),
            None
        );
    }

    #[test]
    fn history_with_a_working_order_is_not_remembered() {
        let (held, since, now) =
            held_history(&[condor("FLL", &[("1", "1")]), condor("OPN", &[("1", "0")])]);
        assert_eq!(held.remembered(since, now, &[]), None);
    }

    #[test]
    fn history_with_an_unknown_status_is_not_remembered() {
        let (held, since, now) = held_history(&[condor("ZZZ", &[("1", "0")])]);
        assert_eq!(held.remembered(since, now, &[]), None);
    }

    /// `order_exec_qty` sums ACROSS legs, so a condor whose put spread filled
    /// and whose call spread did not arrives at `normalize_state` as `2 > 0`
    /// and is labelled `"filled"`. Stadium would then journal a complete iron
    /// condor for what is really a naked put spread.
    #[test]
    fn a_condor_with_only_the_put_spread_filled_is_refused_never_called_filled() {
        let order = condor("OUT", &[("1", "1"), ("1", "1"), ("1", "0"), ("1", "0")]);
        // The leg-blind path still says "filled" -- it cannot see legs.
        assert_eq!(
            normalize_state(&order.status, order_exec_qty(&order).unwrap()).unwrap(),
            "filled"
        );
        // The order-aware entry point refuses.
        let err = normalize_order_state(&order).unwrap_err();
        assert!(matches!(err, TsError::UnrecognizedValue(_)), "{err:?}");
        let msg = format!("{err}");
        assert!(
            msg.contains("2 of its 4 legs executed NOTHING"),
            "the refusal must name the shortfall: {msg}"
        );
        assert!(
            msg.contains("SPXW 260612C5880"),
            "and the legs it found: {msg}"
        );
        // And so does the leg builder, which every production path already calls.
        assert!(build_legs(&order, ExecutionSynthesis::CompleteFill).is_err());
    }

    /// The WITHIN-leg case the cross-leg rule cannot see: every leg executed something, but
    /// one executed less than it ordered.
    #[test]
    fn a_partial_fill_within_a_leg_is_refused_even_though_no_leg_is_empty() {
        let order = condor("OUT", &[("2", "1")]);
        assert_eq!(
            normalize_state(&order.status, order_exec_qty(&order).unwrap()).unwrap(),
            "filled"
        );
        let err = normalize_order_state(&order).unwrap_err();
        let msg = format!("{err}");
        assert!(
            msg.contains("aggregate ExecQuantity of 1 against a total QuantityOrdered of 2"),
            "{msg}"
        );
    }

    /// Rule 3, the ambiguity refusal. `FLP` is v3's `Partial Fill (UROut)`, so
    /// an `FLP` row whose legs all look complete is either a truncated
    /// `Legs[]` (the venue omitting unfilled legs -- an UNMEASURED wire shape)
    /// or a code contradicting its own row. Refused rather than resolved by
    /// picking a reading.
    #[test]
    fn an_flp_whose_legs_all_look_complete_is_refused_as_ambiguous() {
        let order = condor("FLP", &[("1", "1"), ("1", "1"), ("1", "1"), ("1", "1")]);
        let err = normalize_order_state(&order).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("FLP's own definition"), "{msg}");
        assert!(
            msg.contains("omits unfilled legs"),
            "the refusal must name reading B, which is the one it cannot see: {msg}"
        );
        assert!(build_legs(&order, ExecutionSynthesis::CompleteFill).is_err());
    }

    /// `FLP` reporting a visible shortfall hits the cross-leg rule first -- the message
    /// should name the shortfall, not the ambiguity, because that one is
    /// actionable.
    #[test]
    fn an_flp_with_a_visible_shortfall_reports_the_shortfall_not_the_ambiguity() {
        let order = condor("FLP", &[("1", "1"), ("1", "0")]);
        let msg = format!("{}", normalize_order_state(&order).unwrap_err());
        assert!(msg.contains("legs executed NOTHING"), "{msg}");
    }

    /// The check must not fire on a genuinely complete multi-leg fill, or it
    /// would halt every multi-leg order that fills whole.
    #[test]
    fn a_complete_four_leg_fill_still_normalizes_to_filled() {
        let order = condor("FLL", &[("1", "1"), ("1", "1"), ("1", "1"), ("1", "1")]);
        assert_eq!(normalize_order_state(&order).unwrap(), "filled");
        let legs = build_legs(&order, ExecutionSynthesis::CompleteFill).unwrap();
        assert_eq!(legs.len(), 4);
        assert!(legs.iter().all(|l| l.executions.len() == 1));
    }

    /// A zero-fill terminal never reaches the completeness rules: it is
    /// `"cancelled"`/`"expired"`/`"rejected"`, and a leg that executed nothing
    /// is exactly what those states mean.
    #[test]
    fn a_zero_fill_terminal_is_unaffected_by_the_completeness_check() {
        let order = condor("OUT", &[("1", "0"), ("1", "0"), ("1", "0"), ("1", "0")]);
        assert_eq!(normalize_order_state(&order).unwrap(), "cancelled");
        assert!(refuse_incomplete_fill(&order, Decimal::ZERO).is_ok());
        // build_legs is only asked to synthesize when the order IS filled.
        assert!(build_legs(&order, ExecutionSynthesis::Working).is_ok());
    }

    /// A still-working order is EXPECTED to be partially filled and says
    /// nothing false by being so -- the check must not reach it.
    #[test]
    fn a_non_terminal_partial_fill_is_not_refused() {
        let order = condor("FPR", &[("1", "1"), ("1", "0")]);
        assert_eq!(normalize_order_state(&order).unwrap(), "fpr");
    }

    /// `normalize_order_state` is `normalize_state` plus the leg check, and
    /// must not disagree with it anywhere the leg check is silent.
    #[test]
    fn normalize_order_state_matches_normalize_state_on_every_verdict_the_leg_check_does_not_touch()
    {
        for (status, legs, expected) in [
            ("FLL", &[("1", "1")][..], "filled"),
            ("OUT", &[("1", "0")][..], "cancelled"),
            ("EXP", &[("1", "0")][..], "expired"),
            ("REJ", &[("1", "0")][..], "rejected"),
            ("ACK", &[("1", "0")][..], "ack"),
        ] {
            let order = condor(status, legs);
            let two_step = normalize_state(&order.status, order_exec_qty(&order).unwrap()).unwrap();
            assert_eq!(two_step, expected, "{status}");
            assert_eq!(normalize_order_state(&order).unwrap(), expected, "{status}");
        }
    }

    // ------------------- the two dispositions of one partial fill --

    /// An IOC market order that partially fills with the remainder cancelled
    /// is an ordinary outcome on a thin book, and that row is immutable
    /// history: refusing it would fail EVERY subsequent `orders_since` pass,
    /// forever. The reconcile view must describe it instead.
    #[test]
    fn a_within_leg_partial_is_reported_not_refused_on_the_reconcile_path() {
        let order = condor("FLP", &[("2", "1")]);
        assert_eq!(normalize_state_for_reconcile(&order).unwrap(), "cancelled");
        assert_eq!(
            normalize_state_for(&order, SnapshotPurpose::ReconcileView).unwrap(),
            "cancelled"
        );
        let expired = condor("EXP", &[("2", "1")]);
        assert_eq!(normalize_state_for_reconcile(&expired).unwrap(), "expired");
    }

    /// The half that must NOT change. The same row, asked the
    /// placement/tracking question, is still refused: journaling `Filled` for a
    /// half-executed order is the money loss the guard was built for.
    #[test]
    fn the_same_partial_is_still_refused_on_the_placement_path() {
        let order = condor("FLP", &[("2", "1")]);
        let err = normalize_order_state(&order).unwrap_err();
        assert!(
            format!("{err}").contains("placement/tracking path"),
            "{err}"
        );
        assert!(normalize_state_for(&order, SnapshotPurpose::PlacementOrTracking).is_err());
        // And the second enforcement point, which every production leg build
        // passes through.
        assert!(build_legs(&order, ExecutionSynthesis::CompleteFill).is_err());
    }

    /// The cross-leg shape gets the same two answers -- this is the condor
    /// half-fill, where "filled" would journal a complete iron condor for what
    /// is really a naked spread.
    #[test]
    fn a_cross_leg_partial_reports_on_reconcile_and_refuses_on_placement() {
        let order = condor("OUT", &[("1", "1"), ("1", "1"), ("1", "0"), ("1", "0")]);
        assert_eq!(normalize_state_for_reconcile(&order).unwrap(), "cancelled");
        assert!(normalize_order_state(&order).is_err());
    }

    /// The reconcile view of a terminal-partial order must carry the
    /// executions that DID trade, keyed per leg, because stadium terminalizes
    /// the row and its Phase B/C patch journals a `LegFilled` from exactly
    /// these, which make its fold a terminal partial. Reporting the terminal while
    /// withholding the executions would journal a zero-fill terminal for an
    /// order that traded.
    #[test]
    fn a_terminal_partial_reconcile_view_carries_the_executions_that_traded() {
        // Put spread filled, call spread did not.
        let order = condor("OUT", &[("1", "1"), ("1", "1"), ("1", "0"), ("1", "0")]);
        let state = normalize_state_for(&order, SnapshotPurpose::ReconcileView).unwrap();
        assert_eq!(state, "cancelled");

        let legs = build_legs(&order, ExecutionSynthesis::for_state(&state)).unwrap();
        assert_eq!(legs.len(), 4);
        assert_eq!(legs[0].executions.len(), 1, "leg 0 traded");
        assert_eq!(
            legs[0].executions[0].execution_id.as_deref(),
            Some("100000023:0"),
            "keyed order_id:leg_index, so the journal's (broker, execution_id) dedupe cannot \
             collapse two legs into one"
        );
        assert_eq!(legs[0].executions[0].quantity, Decimal::ONE);
        assert_eq!(
            legs[0].executions[0].price,
            Decimal::from_str("1.25").unwrap()
        );
        assert_eq!(legs[1].executions.len(), 1, "leg 1 traded");
        assert_eq!(
            legs[1].executions[0].execution_id.as_deref(),
            Some("100000023:1")
        );
        assert!(
            legs[2].executions.is_empty() && legs[3].executions.is_empty(),
            "the call spread never traded -- synthesizing for it would fabricate a fill"
        );
    }

    /// `refuse_incomplete_fill` must NOT fire on the terminal-partial verdict.
    /// It is the placement path's guard, and running it on the reconcile path
    /// would restore the whole-pass refusal that was removed -- an unbootable node.
    #[test]
    fn the_terminal_partial_verdict_does_not_run_the_completeness_guard() {
        let order = condor("FLP", &[("2", "1")]);
        assert!(
            build_legs(&order, ExecutionSynthesis::CompleteFill).is_err(),
            "the ASSERTION verdict still refuses"
        );
        let legs = build_legs(&order, ExecutionSynthesis::TerminalPartial)
            .expect("the CLASSIFICATION verdict describes the row instead of refusing it");
        assert_eq!(legs[0].executions.len(), 1);
        assert_eq!(legs[0].executions[0].quantity, Decimal::ONE);
    }

    /// One state string -> one verdict, in one place, so neither broker module
    /// re-derives it. Every state but the two terminal fills is `Working`.
    #[test]
    fn execution_synthesis_is_derived_from_the_state_string_in_one_place() {
        assert_eq!(
            ExecutionSynthesis::for_state("filled"),
            ExecutionSynthesis::CompleteFill
        );
        assert_eq!(
            ExecutionSynthesis::for_state(TERMINAL_PARTIAL_STATE),
            ExecutionSynthesis::TerminalPartial
        );
        for working in [
            "partially_filled",
            "ack",
            "cancelled",
            "expired",
            "rejected",
        ] {
            assert_eq!(
                ExecutionSynthesis::for_state(working),
                ExecutionSynthesis::Working,
                "{working}"
            );
        }
    }

    /// The state string is the contract with stadium and is asserted literally.
    /// `stadium::reconcile::map_broker_terminal` carries an arm for exactly this
    /// spelling, so a respelling here silently reverts a terminal partial to an
    /// unrecognized state that reconcile skips on every pass, forever.
    ///
    /// It must ALSO be distinct from `"partially_filled"`, which stays the
    /// still-WORKING status on both `taji-alpaca`'s REST passthrough and
    /// stadium's `SimBroker`. The respelling is the entire reason a terminal
    /// word can exist without falsely terminalizing a live working order.
    #[test]
    fn the_terminal_partial_state_string_is_the_one_stadium_terminalizes() {
        assert_eq!(TERMINAL_PARTIAL_STATE, "terminal_partial");
        for other in [
            "filled",
            "cancelled",
            "canceled",
            "rejected",
            "expired",
            "partially_filled",
        ] {
            assert_ne!(TERMINAL_PARTIAL_STATE, other);
        }
    }

    /// The reconcile path must not have gone lenient in general: an OVER-fill
    /// is a wire-shape violation this crate does not understand, not a partial,
    /// so it is refused on BOTH paths (rule 3). Reporting it as
    /// `partially_filled` would be a false label.
    #[test]
    fn an_over_fill_is_refused_on_both_paths_because_it_is_undecodable() {
        let mut order = condor("FLL", &[("1", "1")]);
        order.legs[0].exec_quantity = "2".to_string();
        assert!(matches!(
            fill_completeness(&order, Decimal::from(2)).unwrap(),
            FillCompleteness::Contradiction(_)
        ));
        let err = normalize_state_for_reconcile(&order).unwrap_err();
        assert!(format!("{err}").contains("MORE than"), "{err}");
        assert!(normalize_order_state(&order).is_err());
    }

    /// A COMPLETE fill must be unaffected by the split, or every multi-leg
    /// order that fills whole would stop terminalizing.
    #[test]
    fn a_complete_fill_is_filled_on_both_paths() {
        let order = condor("FLL", &[("1", "1"), ("1", "1"), ("1", "1"), ("1", "1")]);
        assert_eq!(normalize_state_for_reconcile(&order).unwrap(), "filled");
        assert_eq!(normalize_order_state(&order).unwrap(), "filled");
    }

    /// Non-fill verdicts must be identical on both paths -- the split touches
    /// exactly one classification and nothing else.
    #[test]
    fn every_non_partial_verdict_is_identical_on_both_paths() {
        for (status, legs) in [
            ("FLL", &[("1", "1")][..]),
            ("OUT", &[("1", "0")][..]),
            ("EXP", &[("1", "0")][..]),
            ("REJ", &[("1", "0")][..]),
            ("ACK", &[("1", "0")][..]),
            ("FPR", &[("1", "1"), ("1", "0")][..]),
        ] {
            let order = condor(status, legs);
            assert_eq!(
                normalize_state_for_reconcile(&order).unwrap(),
                normalize_order_state(&order).unwrap(),
                "{status}"
            );
        }
    }

    /// A non-numeric `QuantityOrdered` is a loud failure, never a
    /// skipped leg that would make an incomplete fill look complete.
    #[test]
    fn a_non_numeric_quantity_ordered_fails_loudly_rather_than_skipping_the_leg() {
        let mut order = condor("FLL", &[("1", "1")]);
        order.legs[0].quantity_ordered = "one".to_string();
        let err = refuse_incomplete_fill(&order, Decimal::ONE).unwrap_err();
        assert!(format!("{err}").contains("QuantityOrdered"), "{err}");
    }

    /// The predicate both `orders_since` arms skip on: TERMINAL **and** executed ZERO.
    ///
    /// Both conjuncts are load-bearing in opposite directions, so this asserts each one failing
    /// alone. Dropping "terminal" would skip a LIVE working order that can still fill; dropping
    /// "zero executed" would skip a row that opened a POSITION. Either mistake turns an undecodable
    /// row from a loud refusal into silent invisibility on the money path, which is strictly worse
    /// than the permanent brick this predicate exists to prevent.
    #[test]
    fn a_row_holds_nothing_only_when_it_is_both_terminal_and_unexecuted() {
        // REJ with nothing executed -- the measured `BuyOrSell "Unknown"` row's shape.
        // `condor`'s tuple is (QuantityOrdered, ExecQuantity) -- ordered one, executed none.
        assert!(row_holds_nothing(&condor("REJ", &[("1", "0")])));

        // Terminal but EXECUTED: this one opened a position, so an undecodable field on it is a
        // real ambiguity about real money and must still refuse.
        assert!(
            !row_holds_nothing(&condor("FLL", &[("1", "1")])),
            "a row with executions is not empty, whatever its status says"
        );

        // Executed nothing but NOT terminal: still live, can still fill.
        assert!(
            !row_holds_nothing(&condor("ACK", &[("1", "0")])),
            "a working order's future is exactly what an undecodable field makes unknowable"
        );

        // An unrecognized status is not terminal-known, so it does not qualify. `is_terminal_status`
        // answers `None` there, and `None != Some(true)`.
        assert!(
            !row_holds_nothing(&condor("WAT", &[("1", "0")])),
            "a status this crate cannot classify must not be assumed harmless"
        );
    }

    // ------------------------------------------------- skipped-row summary --

    /// The collapse, on the real shape: 25 rows, 3 statuses, 2 distinct reasons,
    /// ONE line.
    ///
    /// The property that matters is not the wording -- it is that the number of
    /// LINES stops tracking the number of ROWS.
    #[test]
    fn a_pass_full_of_skipped_rows_collapses_to_one_summary_line() {
        let mut ledger = SkipLedger::new();
        // The measured population: 15 OUT + 8 REJ refusing on the undocumented
        // direction, 2 FLL refusing on the exec-quantity contradiction.
        for i in 0..15 {
            let mut o = condor("OUT", &[("1", "0")]);
            o.order_id = format!("9652000{i:02}");
            ledger.record(
                &o,
                &format!(
                    "order {} (Status \"OUT\", 1 leg(s), OpenedDateTime \"2026-06-12T15:02:10Z\"): \
                 leg BuyOrSell \"Unknown\" is none of the four documented values",
                    o.order_id
                ),
            );
        }
        for i in 0..8 {
            let mut o = condor("REJ", &[("1", "0")]);
            o.order_id = format!("9652010{i:02}");
            ledger.record(
                &o,
                &format!(
                    "order {} (Status \"REJ\", 1 leg(s), OpenedDateTime \"2026-06-12T15:01:55Z\"): \
                 leg BuyOrSell \"Unknown\" is none of the four documented values",
                    o.order_id
                ),
            );
        }
        for id in ["100000024", "100000021"] {
            let mut o = condor("FLL", &[("1", "0")]);
            o.order_id = id.to_string();
            ledger.record(&o, &format!(
                "order {id} (Status \"FLL\", 1 leg(s), OpenedDateTime \"2026-06-12T14:12:20Z\"): \
                 Status \"FLL\" arrived with an aggregate exec_qty of 0"
            ));
        }

        let line = ledger
            .summary()
            .expect("25 skipped rows must produce a summary");
        assert_eq!(line.lines().count(), 1, "the summary is ONE line: {line}");
        assert!(line.starts_with("25 order row(s) did not decode"), "{line}");
        assert!(
            line.contains("OUT=15"),
            "the status histogram must survive: {line}"
        );
        assert!(line.contains("REJ=8"), "{line}");
        assert!(line.contains("FLL=2"), "{line}");

        // Two DISTINCT reasons out of 25 rows. Without `strip_row_context` every
        // reason carries its own order id and the set would have 25 members,
        // which is the per-row noise wearing a different hat.
        assert_eq!(
            line.matches("BuyOrSell").count(),
            1,
            "the 23 identical direction refusals dedupe to one reason: {line}"
        );
        assert_eq!(
            line.matches("aggregate exec_qty of 0").count(),
            1,
            "and the 2 identical FLL refusals to one more: {line}"
        );

        // First 5 ids, then a truthful count of what was withheld.
        assert!(
            line.contains("965200000, 965200001, 965200002, 965200003, 965200004"),
            "{line}"
        );
        assert!(line.contains("+20 more"), "{line}");

        // The rationale on THIS line, since it is the only line: why a row may
        // be dropped, that non-terminal rows still refuse, and that a skipped
        // row is not necessarily empty, so what is lost is attribution.
        assert!(line.contains("non-terminal row"), "{line}");
        assert!(line.contains("ATTRIBUTED"), "{line}");
        assert!(line.contains("still REFUSES"), "{line}");
    }

    /// Nothing skipped, nothing said: no "0 rows skipped" line every
    /// reconcile poll.
    #[test]
    fn an_empty_ledger_says_nothing_at_all() {
        let ledger = SkipLedger::new();
        assert!(ledger.is_empty());
        assert!(ledger.summary().is_none());
    }

    /// The kernel lists orders every second: the same skipped set is said once,
    /// a changed set again, and a set that clears and returns again.
    #[test]
    fn a_repeated_poll_logs_the_same_skipped_set_once() {
        let ledger = |ids: &[&str]| {
            let mut l = SkipLedger::new();
            for id in ids {
                let mut o = condor("FLL", &[("0", "0")]);
                o.order_id = (*id).to_string();
                l.record(&o, "Status \"FLL\" arrived with an aggregate exec_qty of 0");
            }
            l
        };
        let warned = SkipWarned::default();
        assert!(warned.line(&ledger(&["100000024", "100000021"])).is_some());
        assert!(warned.line(&ledger(&["100000021", "100000024"])).is_none());
        assert!(warned.line(&ledger(&["100000024"])).is_some());
        assert!(warned.line(&ledger(&[])).is_none());
        assert!(warned.line(&ledger(&["100000024"])).is_some());
    }

    /// `strip_row_context` must remove `row_err`'s decoration and NOTHING else.
    ///
    /// Both halves matter. Failing to strip makes every reason unique and the
    /// distinct-reason set useless; stripping too eagerly would silently merge
    /// two genuinely different refusals into one reported reason, which is the
    /// worse direction to be wrong in.
    #[test]
    fn strip_row_context_removes_the_row_prefix_and_leaves_everything_else() {
        // The options adapter's decorated shape. Note `leg(s)` contains a `)`
        // that must NOT be mistaken for the prefix terminator.
        assert_eq!(
            strip_row_context(
                "order 100000024 (Status \"FLL\", 1 leg(s), OpenedDateTime \"2026-06-12T14:12:20Z\"): \
                 Status \"FLL\" arrived with an aggregate exec_qty of 0"
            ),
            "Status \"FLL\" arrived with an aggregate exec_qty of 0"
        );
        // The futures adapter decorates nothing, so its message must survive
        // whole -- including one that happens to contain "): " of its own.
        let undecorated = "leg BuyOrSell \"Unknown\" is none of the four documented values";
        assert_eq!(strip_row_context(undecorated), undecorated);
        let not_a_row_prefix = "something (else): still not a row prefix";
        assert_eq!(strip_row_context(not_a_row_prefix), not_a_row_prefix);
    }

    // ---------------------------------------------------------- leg side --

    /// `to_side` is case-insensitive, like its sibling
    /// `options_broker::row_direction`, which reads the same wire field on
    /// the same rows. `build_legs` calls `to_side` for every leg of every row,
    /// and `orders_since` turns one leg's error into a whole-pass failure on a
    /// row that is immutable history: a single `"BUY"` would fail every future
    /// pass, permanently, over a string's case.
    #[test]
    fn a_leg_side_resolves_case_insensitively_but_an_unknown_value_still_refuses() {
        for spelling in ["Buy", "BUY", "buy", "bUy"] {
            assert_eq!(to_side(spelling).unwrap(), Side::Buy, "{spelling}");
        }
        for spelling in ["Sell", "SELL", "sell", "SeLl"] {
            assert_eq!(to_side(spelling).unwrap(), Side::Sell, "{spelling}");
        }
        // Only the CASE is forgiven; an unrecognized VALUE is still a refusal.
        for junk in ["", "B", "BUYTOOPEN", "Short"] {
            let err = to_side(junk).unwrap_err();
            assert!(
                format!("{err}").contains("even case-insensitively"),
                "{junk}: {err}"
            );
        }
    }

    /// The alignment must be observable end to end, not just on the helper:
    /// an uppercase leg side has to survive a whole `build_legs` call.
    #[test]
    fn an_uppercase_leg_side_no_longer_fails_the_row() {
        let mut order = condor("OUT", &[("1", "0")]);
        order.legs[0].buy_or_sell = "SELL".to_string();
        assert_eq!(
            build_legs(&order, ExecutionSynthesis::Working).unwrap()[0].side,
            Side::Sell
        );
    }

    /// The table is transcribed from a `description` string, not from an
    /// `enum` array, so nothing but this test stands between it and a silent
    /// drift away from the four values the vendor names. Also asserts the
    /// property that makes `to_side`'s case-insensitive lookup safe: no two
    /// entries collide when compared that way.
    #[test]
    fn the_buy_or_sell_table_is_the_vendors_four_documented_values() {
        assert_eq!(
            BUY_OR_SELL_TABLE
                .iter()
                .map(|(v, _, _)| *v)
                .collect::<Vec<_>>(),
            ["Buy", "Sell", "SellShort", "BuyToCover"],
            "components.schemas.OrderLeg.BuyOrSell"
        );
        for (i, (a, _, _)) in BUY_OR_SELL_TABLE.iter().enumerate() {
            for (b, _, _) in BUY_OR_SELL_TABLE.iter().skip(i + 1) {
                assert!(
                    !a.eq_ignore_ascii_case(b),
                    "{a} and {b} collide case-insensitively"
                );
            }
        }
        // Only the two values this crate has actually seen on a wire may claim
        // OBSERVED; the other two are argued, not measured.
        let observed: Vec<_> = BUY_OR_SELL_TABLE
            .iter()
            .filter(|(_, _, p)| *p == "OBSERVED")
            .map(|(v, _, _)| *v)
            .collect();
        assert_eq!(observed, ["Buy", "Sell"], "order stream: Buy x57, Sell x54");
    }

    /// The two predicates draw the same line through the status space today,
    /// for the same underlying reason (the vendor gave no application-level
    /// verdict) -- but they license OPPOSITE actions, so the coupling is a
    /// drift alarm rather than a delegation. If a future change moves one, this
    /// fails and the other must be re-examined deliberately.
    ///
    /// **Exhaustive, not a curated sample.** Both [`placement_outcome_unknown`]
    /// and `TsError::is_recoverable`'s
    /// `Api` arm are the IDENTICAL total-function expression over the whole
    /// `u16` domain, so an exhaustive loop is neither slow nor a change in what
    /// is being asserted.
    #[test]
    fn placement_outcome_unknown_partitions_exactly_as_the_recoverable_api_statuses_do() {
        for status in 0..=u16::MAX {
            let recoverable = TsError::Api {
                status,
                message: String::new(),
            }
            .is_recoverable();
            assert_eq!(
                placement_outcome_unknown(status),
                recoverable,
                "HTTP {status}: the placement-unknown class and error.rs's recoverable Api class \
                 have drifted apart"
            );
        }
    }

    /// The half that must never move: a 4xx but 408 and 429 is the venue ANSWERING, and the
    /// answer was no. Reading it as "may have landed" would send the read-back
    /// hunting for an order that does not exist, on an adapter whose read-back
    /// matches by ATTRIBUTE -- which is how an order Taji did not place gets adopted.
    #[test]
    fn a_four_xx_placement_is_a_definite_non_placement() {
        for status in [400u16, 401, 403, 404, 409, 422, 428, 430, 499] {
            assert!(
                !placement_outcome_unknown(status),
                "HTTP {status} must stay definite"
            );
        }
        for status in [500u16, 502, 503, 504, 429, 408] {
            assert!(
                placement_outcome_unknown(status),
                "HTTP {status} must stay UNKNOWN"
            );
        }
    }

    /// `to_side` accepted 2 of the vendor's 4
    /// documented `BuyOrSell` values. The other two are `SellShort` and
    /// `BuyToCover` -- `components.schemas.OrderLeg.BuyOrSell`, the v3 OpenAPI document
    /// lines 10840-10842 (and `OrderLeg1`, :12477-12479): "Identifies whether
    /// the order is a buy or sell. Valid values are `Buy`, `Sell`, `SellShort`,
    /// or `BuyToCover`."
    #[test]
    fn to_side_accepts_every_documented_buy_or_sell_value() {
        for spelling in ["SellShort", "SELLSHORT", "sellshort", "SellSHORT"] {
            assert_eq!(to_side(spelling).unwrap(), Side::Sell, "{spelling}");
        }
        for spelling in ["BuyToCover", "BUYTOCOVER", "buytocover", "BuytoCover"] {
            assert_eq!(to_side(spelling).unwrap(), Side::Buy, "{spelling}");
        }
    }

    /// The end-to-end half, on the row family that makes this reachable: an
    /// equity leg Taji did not place. The row shape is MEASURED (one `STOCK`
    /// leg, `Symbol: "SPY"`, `Status: "REJ"`, `Duration: "CLO"`, among 110
    /// `INDEXOPTION` legs) while the `SellShort` VALUE on it is
    /// DOCUMENTED-ONLY.
    #[test]
    fn build_legs_maps_a_foreign_short_sale_leg_rather_than_refusing_the_row() {
        let mut order = condor("REJ", &[("2", "0")]);
        order.legs[0].symbol = "SPY".to_string();
        order.legs[0].buy_or_sell = "SellShort".to_string();
        let legs = build_legs(&order, ExecutionSynthesis::Working)
            .expect("a short sale Taji did not place must not fail the row");
        assert_eq!(legs[0].side, Side::Sell);
        order.legs[0].buy_or_sell = "BuyToCover".to_string();
        assert_eq!(
            build_legs(&order, ExecutionSynthesis::Working).unwrap()[0].side,
            Side::Buy
        );
    }

    // ------------------------------------------------------------ build_legs --

    #[test]
    fn build_legs_synthesizes_an_execution_only_on_a_synthesizing_verdict() {
        let filled_order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        let legs = build_legs(&filled_order, ExecutionSynthesis::CompleteFill).unwrap();
        assert_eq!(legs.len(), 1);
        assert_eq!(legs[0].executions.len(), 1);
        assert_eq!(
            legs[0].executions[0].execution_id.as_deref(),
            Some("100000013:0")
        );
        assert_eq!(
            legs[0].executions[0].price,
            Decimal::from_str("20000.75").unwrap()
        );
        assert_eq!(legs[0].executions[0].quantity, Decimal::ONE);
    }

    /// A working order's partial is reported as it grows: one execution per leg
    /// under the stable `{order_id}:{leg}` id carrying the cumulative, which
    /// stadium books as `:0` 1, `:0@2` 1, `:0@3` 1
    /// (`stadium::halt::cumulative_increments`). The frame is the measured
    /// `100000013` row reshaped to a resting 3-lot: `FPR` is DOCUMENTED-ONLY, and
    /// whether an open row carries `ClosedDateTime` is unmeasured, so it has none.
    #[test]
    fn a_working_partial_reports_its_cumulative_under_a_stable_id() {
        let frame = |status: &str, exec: &str| {
            let mut row = measured_orders_json()["Orders"][0].clone();
            row["Status"] = serde_json::json!(status);
            row["Legs"][0]["QuantityOrdered"] = serde_json::json!("3");
            row["Legs"][0]["ExecQuantity"] = serde_json::json!(exec);
            if status != "FLL" {
                row.as_object_mut().unwrap().remove("ClosedDateTime");
            }
            parse_env(&serde_json::json!({ "Errors": [], "Orders": [row] }))
                .unwrap()
                .orders
                .remove(0)
        };
        let reported: Vec<(String, String, Decimal)> = [("FPR", "1"), ("FPR", "2"), ("FLL", "3")]
            .into_iter()
            .map(|(status, exec)| {
                let order = frame(status, exec);
                let state = normalize_state_for(&order, SnapshotPurpose::ReconcileView).unwrap();
                let legs = build_legs(&order, ExecutionSynthesis::for_state(&state)).unwrap();
                let ex = &legs[0].executions[0];
                (state, ex.execution_id.clone().unwrap(), ex.quantity)
            })
            .collect();
        assert_eq!(
            reported,
            vec![
                ("fpr".into(), "100000013:0".into(), Decimal::ONE),
                ("fpr".into(), "100000013:0".into(), Decimal::new(2, 0)),
                ("filled".into(), "100000013:0".into(), Decimal::new(3, 0)),
            ]
        );
    }

    /// A leg states its `ExecQuantity` as the venue's cumulative, at 0 too.
    #[test]
    fn a_leg_states_its_exec_quantity_as_its_cumulative() {
        let leg = |status: &str, exec: &str| {
            let mut row = measured_orders_json()["Orders"][0].clone();
            row["Status"] = serde_json::json!(status);
            row["Legs"][0]["QuantityOrdered"] = serde_json::json!("3");
            row["Legs"][0]["ExecQuantity"] = serde_json::json!(exec);
            row.as_object_mut().unwrap().remove("ClosedDateTime");
            let order = parse_env(&serde_json::json!({ "Errors": [], "Orders": [row] }))
                .unwrap()
                .orders
                .remove(0);
            let state = normalize_state_for(&order, SnapshotPurpose::ReconcileView).unwrap();
            build_legs(&order, ExecutionSynthesis::for_state(&state))
                .unwrap()
                .remove(0)
        };
        let none = leg("ACK", "0");
        assert_eq!(none.filled, Some(Decimal::ZERO));
        assert!(none.executions.is_empty());
        let one = leg("FPR", "1");
        assert_eq!(one.filled, Some(Decimal::ONE));
        assert_eq!(one.executions.len(), 1);
    }

    #[test]
    fn build_legs_keys_a_two_leg_order_by_order_id_and_leg_index() {
        // Synthetic fixture. Multi-leg IS observed on this account -- 25 orders
        // arrive with 4 legs each on the brokerage order stream
        // (the order stream) -- but never on the
        // ORDER-LIST endpoints this function is fed from, which collapse a
        // spread to one synthetic leg. So the two-leg shape
        // still has to be constructed here, and the keying scheme still has to
        // be proven not to collapse legs against the day the endpoints agree.
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        let mut leg2 = order.legs[0].clone();
        leg2.symbol = "NQZ25".to_string();
        leg2.execution_price = Some("20010.00".to_string());
        order.legs.push(leg2);
        let legs = build_legs(&order, ExecutionSynthesis::CompleteFill).unwrap();
        assert_eq!(legs.len(), 2);
        assert_eq!(
            legs[0].executions[0].execution_id.as_deref(),
            Some("100000013:0")
        );
        assert_eq!(
            legs[1].executions[0].execution_id.as_deref(),
            Some("100000013:1")
        );
    }

    #[test]
    fn build_legs_refuses_a_positive_qty_leg_with_no_execution_price() {
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        order.legs[0].execution_price = None;
        let err = build_legs(&order, ExecutionSynthesis::CompleteFill).unwrap_err();
        assert!(matches!(err, TsError::UnrecognizedValue(_)));
    }

    /// A filled order with no `ClosedDateTime` is refused rather than stamped
    /// with an empty string.
    #[test]
    fn build_legs_refuses_a_filled_order_with_no_closed_date_time_rather_than_stamping_an_empty_string()
     {
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        order.closed_date_time = None;
        let err = build_legs(&order, ExecutionSynthesis::CompleteFill).unwrap_err();
        assert!(matches!(err, TsError::UnrecognizedValue(_)), "got {err:?}");
        assert!(format!("{err}").contains("ClosedDateTime"));
    }

    /// The same order with NO synthesized execution (nothing executed) still
    /// parses -- the refusal is scoped to the fill it would have stamped.
    #[test]
    fn build_legs_tolerates_a_missing_closed_date_time_when_no_execution_is_synthesized() {
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        order.closed_date_time = None;
        order.legs[0].exec_quantity = "0".to_string();
        let legs = build_legs(&order, ExecutionSynthesis::Working).unwrap();
        assert!(legs[0].executions.is_empty());
    }

    // ---------------------------------------------- placement-response probing --

    #[test]
    fn find_order_id_locates_the_array_wrapped_shape() {
        let resp =
            serde_json::json!({"Orders": [{"OrderID": "100000013", "Route": "Intelligent"}]});
        assert_eq!(find_order_id(&resp), Some("100000013"));
        assert_eq!(
            echoed_routes(&resp),
            vec![("Orders[0].Route", "Intelligent")]
        );
    }

    #[test]
    fn find_order_id_locates_the_bare_shape() {
        let resp = serde_json::json!({"OrderID": "100000013", "Route": "Intelligent"});
        assert_eq!(find_order_id(&resp), Some("100000013"));
        assert_eq!(echoed_routes(&resp), vec![("Route", "Intelligent")]);
    }

    #[test]
    fn find_order_id_returns_none_when_neither_shape_matches() {
        let resp = serde_json::json!({"SomethingElse": true});
        assert_eq!(find_order_id(&resp), None);
        assert!(echoed_routes(&resp).is_empty());
    }

    /// The DOCUMENTED placement success body (`place_order_response.json`),
    /// shaped as `{"Orders":[{"Message":"Sent order: Buy 100 PLTR @ 100.00
    /// Limit","OrderID":"1000000009"}]}`, its figures made up. `find_order_id` handles this shape
    /// (`Orders[0].OrderID`); the body carries NO `Route` key anywhere, which
    /// is why an ABSENT route echo is a warning, not a refusal -- see
    /// `route_echo`'s doc.
    #[test]
    fn route_echo_on_the_documented_placement_body_is_absent() {
        let resp = serde_json::json!({"Orders": [{"Message": "Sent order: Buy 100 PLTR @ 100.00 Limit", "OrderID": "1000000009"}]});
        assert_eq!(find_order_id(&resp), Some("1000000009"));
        assert_eq!(route_echo(&resp, ROUTE), RouteEcho::Absent);
    }

    /// `Confirmations[0].Route` is where `orderconfirm` echoes the route
    /// (MEASURED, 12/12 cells). Fixture below is the measured Market/IOC/BUY
    /// cell's response, trimmed to the keys this search touches.
    #[test]
    fn a_confirmations_shaped_response_is_where_the_route_echo_has_actually_been_observed() {
        let resp = serde_json::json!({"Confirmations": [{
            "OrderConfirmID": "Tq7mZ2kWn4Lp/Rx9Ya3vBd",
            "Route": "Intelligent",
            "SummaryMessage": "Buy 1 MNQU26 @ Market",
        }]});
        assert_eq!(
            echoed_routes(&resp),
            vec![("Confirmations[0].Route", "Intelligent")]
        );
        assert_eq!(route_echo(&resp, ROUTE), RouteEcho::Matches);
    }

    #[test]
    fn route_echo_matches_the_exact_sent_value_at_every_searched_location() {
        for resp in [
            serde_json::json!({"OrderID": "1", "Route": "Intelligent"}),
            serde_json::json!({"Orders": [{"OrderID": "1", "Route": "Intelligent"}]}),
            serde_json::json!({"Confirmations": [{"Route": "Intelligent"}]}),
            serde_json::json!({"OrderID": "1", "Routing": "Intelligent"}),
            serde_json::json!({"Orders": [{"OrderID": "1", "Routing": "Intelligent"}]}),
        ] {
            assert_eq!(route_echo(&resp, ROUTE), RouteEcho::Matches, "{resp}");
        }
    }

    /// The success-path echo is spelled `Routing`, not `Route` (the request
    /// field is `Route` and the read-back field is `Routing`, so searching for
    /// the request spelling would find nothing). Fixture below is a measured
    /// resting 4-leg SPXW order object, trimmed to the keys this search
    /// touches.
    #[test]
    fn the_success_path_echo_is_spelled_routing_and_is_no_longer_a_silent_no_op() {
        let resting_order = serde_json::json!({
            "OrderID": "100000023",
            "Routing": "Intelligent",
            "Spread": "IronCondor",
            "Status": "ACK",
        });
        assert_eq!(
            echoed_routes(&resting_order),
            vec![("Routing", "Intelligent")]
        );
        assert_eq!(route_echo(&resting_order, ROUTE), RouteEcho::Matches);

        // The same object where a placement response would nest it.
        let nested = serde_json::json!({"Orders": [resting_order]});
        assert_eq!(
            echoed_routes(&nested),
            vec![("Orders[0].Routing", "Intelligent")]
        );
        assert_eq!(route_echo(&nested, ROUTE), RouteEcho::Matches);
    }

    /// A MISMATCH at the read-back spelling is fatal. `Route: "CME"` is
    /// silently coerced server-side, so an echo that is not what was sent is
    /// the one thing this machinery exists to catch.
    #[test]
    fn a_mismatched_routing_echo_is_fatal() {
        let resp = serde_json::json!({"Orders": [{"OrderID": "1", "Routing": "SomewhereElse"}]});
        assert_eq!(
            route_echo(&resp, ROUTE),
            RouteEcho::Mismatch {
                location: "Orders[0].Routing",
                got: "SomewhereElse"
            }
        );
    }

    /// Both spellings on one body that disagree with each other is a mismatch,
    /// not a coin flip -- the same property already asserted across the two
    /// `Route` locations.
    #[test]
    fn route_and_routing_disagreeing_on_one_body_is_a_mismatch() {
        let resp =
            serde_json::json!({"Orders": [{"Routing": "Intelligent", "Route": "SomewhereElse"}]});
        assert_eq!(
            route_echo(&resp, ROUTE),
            RouteEcho::Mismatch {
                location: "Orders[0].Route",
                got: "SomewhereElse"
            }
        );
    }

    /// `Confirmations[0].Routing` is deliberately NOT searched: every measured
    /// confirmation object (12 of them) spells it `Route`, and adding the other
    /// spelling there would invent a shape rather than record one.
    #[test]
    fn the_confirmation_shape_is_searched_only_at_the_spelling_it_was_measured_with() {
        let resp = serde_json::json!({"Confirmations": [{"Routing": "SomewhereElse"}]});
        assert!(echoed_routes(&resp).is_empty());
        assert_eq!(route_echo(&resp, ROUTE), RouteEcho::Absent);
    }

    #[test]
    fn route_echo_reports_a_mismatch_with_the_location_it_was_found_at() {
        let resp = serde_json::json!({"Confirmations": [{"Route": "SomethingElse"}]});
        assert_eq!(
            route_echo(&resp, ROUTE),
            RouteEcho::Mismatch {
                location: "Confirmations[0].Route",
                got: "SomethingElse"
            }
        );
    }

    /// A response carrying routes in two places that DISAGREE is a mismatch,
    /// not a coin flip decided by search order.
    #[test]
    fn route_echo_reports_a_mismatch_even_when_another_location_agrees() {
        let resp = serde_json::json!({"Confirmations": [{"Route": "Intelligent"}], "Route": "SomethingElse"});
        assert_eq!(
            route_echo(&resp, ROUTE),
            RouteEcho::Mismatch {
                location: "Route",
                got: "SomethingElse"
            }
        );
    }

    /// Absent is NOT an error: the caller must still capture the OrderID.
    #[test]
    fn route_echo_reports_a_missing_route_as_absent_never_as_a_mismatch() {
        let resp = serde_json::json!({"OrderID": "1"});
        assert_eq!(route_echo(&resp, ROUTE), RouteEcho::Absent);
    }

    #[test]
    fn peg_show_only_and_non_display_are_advanced_options() {
        let c = taji_plugin::vendor::brokerage::Constraints {
            peg: Some(taji_plugin::vendor::brokerage::Peg::Mid),
            show_only: Some(Decimal::from(100)),
            non_display: true,
            ..Default::default()
        };
        assert_eq!(
            advanced_options(&c, noon()).unwrap(),
            serde_json::json!({"PegValue": "MID", "ShowOnlyQuantity": "100", "NonDisplay": true})
        );
        let best = taji_plugin::vendor::brokerage::Constraints {
            peg: Some(taji_plugin::vendor::brokerage::Peg::Best),
            ..Default::default()
        };
        assert_eq!(
            advanced_options(&best, noon()).unwrap(),
            serde_json::json!({"PegValue": "BEST"})
        );
    }

    /// A peg TradeStation has no `PegValue` for is refused naming it.
    #[test]
    fn an_ib_only_peg_is_unsent_naming_it() {
        for (peg, word) in [
            (taji_plugin::vendor::brokerage::Peg::Market, "peg market"),
            (
                taji_plugin::vendor::brokerage::Peg::BestPassive,
                "peg best_passive",
            ),
            (
                taji_plugin::vendor::brokerage::Peg::Bench {
                    symbol: "SPY".into(),
                    start: Decimal::ONE,
                    reference: Decimal::ONE,
                    change: Decimal::ONE,
                    reference_change: Decimal::ONE,
                    decrease: false,
                },
                "peg bench",
            ),
        ] {
            let c = taji_plugin::vendor::brokerage::Constraints {
                peg: Some(peg),
                ..Default::default()
            };
            let err = advanced_options(&c, noon()).unwrap_err();
            assert!(err.to_string().ends_with(word), "{err}");
        }
    }

    /// Every word but `route` (the order's `Route`) and `trigger` (a rule's
    /// `TriggerKey`) is one `AdvancedOptions` key, and
    /// `ts_equity_capabilities` declares every word sent.
    #[test]
    fn advanced_options_sends_every_word_but_route() {
        let c = taji_plugin::vendor::brokerage::Constraints {
            all_or_none: true,
            activate: vec![taji_plugin::vendor::brokerage::intent::Rule::Price(
                taji_plugin::vendor::brokerage::PriceRule {
                    symbol: "SPY".into(),
                    predicate: taji_plugin::vendor::brokerage::Predicate::Gte,
                    price: Decimal::from(600),
                    join: taji_plugin::vendor::brokerage::Join::And,
                    trigger: None,
                    judge: None,
                },
            )],
            activate_at: Some("2026-10-01T14:00:00Z".parse().unwrap()),
            route: Some("ARCX".into()),
            peg: Some(taji_plugin::vendor::brokerage::Peg::Mid),
            show_only: Some(Decimal::from(100)),
            non_display: true,
            add_liquidity: true,
            book_only: true,
            discretionary_price: Some(Decimal::new(5, 2)),
            ..Default::default()
        };
        let options = advanced_options(&c, noon()).unwrap();
        let keys: Vec<&String> = options.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 9, "{keys:?}");
        assert!(options.get("Route").is_none());
        assert_eq!(
            crate::equity_broker::ts_equity_capabilities()
                .equity
                .orders
                .constraints,
            CONSTRAINTS
        );
    }

    /// A price rule's trigger is its `TriggerKey`, a bid/ask one the same on
    /// either side (the venue reads it per side); the triggers and words
    /// TradeStation has no key for are refused by name.
    #[test]
    fn advanced_options_sends_a_rule_trigger_as_its_trigger_key() {
        use taji_plugin::vendor::brokerage::intent::{Rule, Trigger};
        let rule = |trigger| taji_plugin::vendor::brokerage::Constraints {
            activate: vec![Rule::Price(taji_plugin::vendor::brokerage::PriceRule {
                symbol: "SPY".into(),
                predicate: taji_plugin::vendor::brokerage::Predicate::Gte,
                price: Decimal::from(600),
                join: taji_plugin::vendor::brokerage::Join::And,
                trigger,
                judge: None,
            })],
            ..Default::default()
        };
        let key = |trigger| {
            advanced_options(&rule(trigger), noon()).unwrap()["MarketActivationRules"][0]["TriggerKey"]
                .clone()
        };
        for (trigger, want) in [
            (None, "STT"),
            (Some(Trigger::Last), "STT"),
            (Some(Trigger::DoubleLast), "DTT"),
            (Some(Trigger::BidAsk), "SBA"),
            (Some(Trigger::DoubleBidAsk), "DBA"),
        ] {
            assert_eq!(key(trigger), want, "{trigger:?}");
        }
        let refused = |c: &taji_plugin::vendor::brokerage::Constraints| {
            advanced_options(c, noon()).unwrap_err().to_string()
        };
        for (trigger, word) in [
            (Trigger::LastOrBidAsk, "last_or_bid_ask"),
            (Trigger::Midpoint, "midpoint"),
        ] {
            assert!(refused(&rule(Some(trigger))).contains(word));
        }
        let own = taji_plugin::vendor::brokerage::Constraints {
            trigger: Some(Trigger::Last),
            ..Default::default()
        };
        assert!(refused(&own).contains("trigger on the order's own stop"));
        let flags = taji_plugin::vendor::brokerage::Constraints {
            not_held: true,
            min_qty: Some(1),
            activate: serde_json::from_value(serde_json::json!(
                [{"symbol": "SPY", "predicate": "Gte", "volume": 1}]
            ))
            .unwrap(),
            ..Default::default()
        };
        assert!(refused(&flags).contains("activate_volume, min_qty, not_held"));
    }

    /// `LogicOperator` is a rule's relation to the one before it, ignored on the
    /// first (OpenAPI `MarketActivationRules`); `join` is to the one after.
    #[test]
    fn a_rules_join_is_the_next_rules_logic_operator() {
        use taji_plugin::vendor::brokerage::Join::{And, Or};
        let c = taji_plugin::vendor::brokerage::Constraints {
            activate: [Or, And, Or]
                .into_iter()
                .map(|join| {
                    taji_plugin::vendor::brokerage::intent::Rule::Price(
                        taji_plugin::vendor::brokerage::PriceRule {
                            symbol: "SPY".into(),
                            predicate: taji_plugin::vendor::brokerage::Predicate::Gte,
                            price: Decimal::from(600),
                            join,
                            trigger: None,
                            judge: None,
                        },
                    )
                })
                .collect(),
            ..Default::default()
        };
        let options = advanced_options(&c, noon()).unwrap();
        let operators: Vec<&serde_json::Value> = options["MarketActivationRules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|rule| &rule["LogicOperator"])
            .collect();
        assert_eq!(operators, ["And", "Or", "And"]);
    }

    /// The venue reads `TimeUtc`'s time of day alone (OpenAPI
    /// `TimeActivationRules`), so another day's instant would activate today.
    #[test]
    fn an_activation_on_another_utc_day_is_refused() {
        let at = |at: &str| {
            advanced_options(
                &taji_plugin::vendor::brokerage::Constraints {
                    activate_at: Some(at.parse().unwrap()),
                    ..Default::default()
                },
                noon(),
            )
        };
        for today in ["2026-10-01T23:59:59Z", "2026-10-01T09:00:00Z"] {
            assert_eq!(
                at(today).unwrap()["TimeActivationRules"],
                serde_json::json!([{"TimeUtc": today}])
            );
        }
        for other in [
            "2026-10-02T00:30:00Z",
            "2026-10-02T14:00:00Z",
            "2026-09-30T20:00:00Z",
        ] {
            let err = at(other).unwrap_err().to_string();
            assert!(err.contains("activate_at on another UTC day"), "{err}");
        }
    }

    /// `AdvancedOptions` types per the OpenAPI: two booleans and a string.
    #[test]
    fn book_only_add_liquidity_and_discretion_are_advanced_options() {
        let c = taji_plugin::vendor::brokerage::Constraints {
            add_liquidity: true,
            book_only: true,
            discretionary_price: Some(Decimal::new(50, 3)),
            ..Default::default()
        };
        assert_eq!(
            advanced_options(&c, noon()).unwrap(),
            serde_json::json!({"AddLiquidity": true, "BookOnly": true, "DiscretionaryPrice": "0.05"})
        );
    }

    /// Shaped as the OpenAPI's `routes` example, its ids made up.
    #[test]
    fn routes_parse_the_openapi_example() {
        let body = serde_json::json!({"Routes": [
            {"Id": "ROUTE1", "AssetTypes": ["STOCK"], "Name": "Route 1"},
            {"Id": "ROUTE2", "AssetTypes": ["STOCK"], "Name": "Route 2"}]});
        let routes = parse_routes(&body).unwrap();
        assert_eq!(routes.len(), 2);
        assert_eq!(
            routes[1],
            taji_plugin::vendor::brokerage::VenueRoute {
                id: "ROUTE2".into(),
                name: "Route 2".into(),
                asset_types: vec!["STOCK".into()],
            }
        );
        assert!(parse_routes(&serde_json::json!({})).is_err());
    }

    #[test]
    fn a_named_route_echoed_is_a_match_and_the_default_is_a_mismatch() {
        let resp = serde_json::json!({"Routing": "ARCX"});
        assert_eq!(route_echo(&resp, "ARCX"), RouteEcho::Matches);
        assert!(matches!(
            route_echo(&resp, ROUTE),
            RouteEcho::Mismatch { .. }
        ));
    }

    // ---------------------------------------------------- quantity/side --

    #[test]
    fn whole_contract_quantity_formats_a_clean_integer() {
        assert_eq!(whole_contract_quantity(Decimal::from(3)).unwrap(), "3");
    }

    #[test]
    fn whole_contract_quantity_refuses_a_fractional_contract_count() {
        assert!(whole_contract_quantity(Decimal::from_str("1.5").unwrap()).is_err());
    }

    #[test]
    fn trade_action_matches_the_measured_request_side_casing() {
        assert_eq!(trade_action(Side::Buy), "BUY");
        assert_eq!(trade_action(Side::Sell), "SELL");
    }

    // ------------------------------------------------------- read-back --

    #[test]
    fn matches_readback_requires_opened_at_or_after_the_floor_and_the_exact_triple() {
        let order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        let floor: jiff::Timestamp = "2025-03-20T23:53:00Z".parse().unwrap();
        assert!(matches_readback(&order, "NQM25", "Buy", "1", None, None, floor).unwrap());
        assert!(
            !matches_readback(&order, "NQM25", "Sell", "1", None, None, floor).unwrap(),
            "wrong side must not match"
        );
        assert!(
            !matches_readback(&order, "NQZ99", "Buy", "1", None, None, floor).unwrap(),
            "wrong symbol must not match"
        );
        assert!(
            !matches_readback(&order, "NQM25", "Buy", "2", None, None, floor).unwrap(),
            "wrong quantity must not match"
        );
        let too_late: jiff::Timestamp = "2025-03-21T00:00:00Z".parse().unwrap();
        assert!(
            !matches_readback(&order, "NQM25", "Buy", "1", None, None, too_late).unwrap(),
            "opened before the floor must not match"
        );
    }

    /// The whole point of [`readback_floor`]. The vendor stamps
    /// `OpenedDateTime` to whole seconds; `t_pre` is the wall clock, i.e.
    /// nanoseconds. An order accepted in the SAME SECOND the POST left the
    /// process is stamped strictly before `t_pre`, so comparing against the
    /// raw `t_pre` filters out the one candidate the read-back exists to find.
    #[test]
    fn readback_floor_lets_an_order_stamped_in_the_same_second_as_t_pre_still_match() {
        let order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        // The order is stamped 23:53:21Z; the POST left at 23:53:21.750000000Z.
        let t_pre: jiff::Timestamp = "2025-03-20T23:53:21.75Z".parse().unwrap();
        assert!(
            !matches_readback(&order, "NQM25", "Buy", "1", None, None, t_pre).unwrap(),
            "the raw t_pre misses the same-second order"
        );
        assert!(
            matches_readback(
                &order,
                "NQM25",
                "Buy",
                "1",
                None,
                None,
                readback_floor(t_pre)
            )
            .unwrap()
        );
    }

    #[test]
    fn readback_floor_truncates_to_whole_seconds_then_backs_off_by_the_skew_tolerance() {
        let t_pre: jiff::Timestamp = "2026-04-03T12:00:00.999999999Z".parse().unwrap();
        assert_eq!(readback_floor(t_pre).to_string(), "2026-04-03T11:59:55Z");
        assert_eq!(READBACK_SKEW_TOLERANCE, jiff::SignedDuration::from_secs(5));
    }

    /// An order older than the tolerance is still excluded -- the floor widens
    /// the window by exactly 5s, it does not disable it.
    #[test]
    fn readback_floor_still_excludes_an_order_older_than_the_tolerance() {
        let order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        let t_pre: jiff::Timestamp = "2025-03-20T23:53:30Z".parse().unwrap();
        assert!(
            !matches_readback(
                &order,
                "NQM25",
                "Buy",
                "1",
                None,
                None,
                readback_floor(t_pre)
            )
            .unwrap()
        );
    }

    /// An unreadable open stamp refuses rather than silently skipping the
    /// candidate. The stamp is the LAST check: this row is the
    /// "NQM25"/"Buy"/"1" shape every other test in this module confirms is a
    /// full match on contract, direction and quantity, so it reaches the
    /// stamp check and refuses loudly there.
    #[test]
    fn an_unparseable_opened_date_time_is_an_error_once_every_other_field_matches() {
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        order.opened_date_time = "not a timestamp".to_string();
        assert!(parse_opened_at(&order).is_err());
        let floor: jiff::Timestamp = "2025-03-20T23:53:00Z".parse().unwrap();
        let err = matches_readback(&order, "NQM25", "Buy", "1", None, None, floor).unwrap_err();
        assert!(matches!(err, TsError::UnrecognizedValue(_)), "got {err:?}");
    }

    // ---------------------------------- the futures matcher's key --

    /// The futures twin: the `Err` fires here only because this row matches
    /// contract, direction AND quantity -- see `matches_readback`'s doc.
    #[test]
    fn the_futures_matcher_keeps_its_loud_refusal_on_an_unreadable_stamp() {
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        order.opened_date_time = "not a timestamp".to_string();
        let floor: jiff::Timestamp = "2025-03-20T23:53:00Z".parse().unwrap();
        assert!(matches_readback(&order, "NQM25", "Buy", "1", None, None, floor).is_err());
    }

    /// The complement: a row that does NOT match this placement's contract
    /// (proven foreign on a definitive field) is silently excluded even when
    /// its stamp is ALSO unreadable -- the stamp check is never reached,
    /// because the contract check runs first and already returns `Ok(false)`.
    /// This is the ordering fix itself: pre-reorder, `parse_opened_at` ran
    /// FIRST and this exact row would have `Err`'d instead.
    #[test]
    fn a_foreign_contract_with_an_unreadable_stamp_is_a_silent_non_match() {
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        order.opened_date_time = "not a timestamp".to_string();
        let floor: jiff::Timestamp = "2025-03-20T23:53:00Z".parse().unwrap();
        assert!(
            !matches_readback(&order, "ESM25", "Buy", "1", None, None, floor).unwrap(),
            "a foreign contract must be excluded before the unreadable stamp is ever reached"
        );
    }

    /// A price the placement did not ask for is a DIFFERENT submission. Two
    /// orders for the same contract, side and size inside the 5-second floor
    /// are separated by nothing else. A Market placement also must not adopt a
    /// Limit row Taji did not place.
    #[test]
    fn the_futures_matcher_separates_two_submissions_by_limit_price() {
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        let floor: jiff::Timestamp = "2025-03-20T23:53:00Z".parse().unwrap();
        order.limit_price = Some("19990.75".to_string());
        assert!(
            matches_readback(&order, "NQM25", "Buy", "1", Some("19990.75"), None, floor).unwrap()
        );
        assert!(
            !matches_readback(&order, "NQM25", "Buy", "1", Some("19990.50"), None, floor).unwrap(),
            "a row at a price this placement never asked for is a different submission"
        );
        assert!(
            !matches_readback(&order, "NQM25", "Buy", "1", None, None, floor).unwrap(),
            "a Market placement must not adopt a Limit row"
        );
        order.limit_price = None;
        assert!(
            !matches_readback(&order, "NQM25", "Buy", "1", Some("19990.75"), None, floor).unwrap(),
            "a Limit placement must not adopt a row carrying no LimitPrice"
        );
        assert!(
            matches_readback(&order, "NQM25", "Buy", "1", None, None, floor).unwrap(),
            "Market against Market"
        );
    }

    /// A lost-ack stop carries no `LimitPrice`, so the stop price is what
    /// separates it from a Market or another stop on the same contract.
    #[test]
    fn the_futures_matcher_separates_stops_by_stop_price() {
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        let floor: jiff::Timestamp = "2025-03-20T23:53:00Z".parse().unwrap();
        let stop = |o: &TsOrder, px| matches_readback(o, "NQM25", "Buy", "1", None, px, floor);
        order.stop_price = None;
        assert!(
            !stop(&order, Some("20100")).unwrap(),
            "a row with no StopPrice"
        );
        order.stop_price = Some("20200".to_string());
        assert!(!stop(&order, Some("20100")).unwrap(), "another stop");
        assert!(
            !stop(&order, None).unwrap(),
            "a Market must not adopt a stop row"
        );
        order.stop_price = Some("20100".to_string());
        assert!(stop(&order, Some("20100")).unwrap());
        order.stop_price = Some("not a price".to_string());
        assert!(!stop(&order, Some("20100")).unwrap());
    }

    /// The `any(leg)` looseness: this adapter's request carries exactly one
    /// `Symbol`, so a MULTI-leg row is not the placement being hunted no
    /// matter which of its legs collides.
    #[test]
    fn the_futures_matcher_refuses_a_multi_leg_row_whose_leg_collides() {
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        let floor: jiff::Timestamp = "2025-03-20T23:53:00Z".parse().unwrap();
        assert!(matches_readback(&order, "NQM25", "Buy", "1", None, None, floor).unwrap());
        let mut extra = order.legs[0].clone();
        extra.symbol = "ESM25".to_string();
        order.legs.push(extra);
        assert!(
            !matches_readback(&order, "NQM25", "Buy", "1", None, None, floor).unwrap(),
            "a 2-leg row is not a single-leg futures placement even though one leg matches"
        );
    }

    /// The matcher and [`to_side`] read the SAME field on the SAME row. An
    /// exact-case `==` disagreeing with a case-insensitive decoder is a false
    /// `NoMatch` on this adapter's OWN order -- and `NoMatch` asks a person
    /// to reconcile something the crate could have resolved.
    #[test]
    fn the_futures_matcher_reads_direction_case_insensitively() {
        let mut order = parse_env(&measured_orders_json()).unwrap().orders.remove(0);
        let floor: jiff::Timestamp = "2025-03-20T23:53:00Z".parse().unwrap();
        order.legs[0].buy_or_sell = "BUY".to_string();
        assert!(
            matches_readback(&order, "NQM25", "Buy", "1", None, None, floor).unwrap(),
            "a casing-only difference must not be a non-match"
        );
        assert!(
            !matches_readback(&order, "NQM25", "Sell", "1", None, None, floor).unwrap(),
            "the direction itself is still binding"
        );
    }

    /// [`readback_direction`] decodes all four values `to_side` does, and
    /// `None` is still a NON-MATCH rather than a refusal for whatever is left
    /// outside all four. Both halves pinned.
    #[test]
    fn readback_direction_decodes_all_four_documented_values() {
        for spelling in ["Buy", "BUY", "buy", "bUy"] {
            assert_eq!(readback_direction(spelling), Some("BUY"), "{spelling}");
        }
        for spelling in ["Sell", "SELL", "sell"] {
            assert_eq!(readback_direction(spelling), Some("SELL"), "{spelling}");
        }
        for spelling in ["SellShort", "SELLSHORT", "sellshort"] {
            assert_eq!(
                readback_direction(spelling),
                Some("SELL"),
                "{spelling}: a short sale IS a sell"
            );
        }
        for spelling in ["BuyToCover", "BUYTOCOVER", "buytocover"] {
            assert_eq!(
                readback_direction(spelling),
                Some("BUY"),
                "{spelling}: covering a short IS a buy"
            );
        }
        for other in ["", "Buyer", "SellLong", "Short"] {
            assert_eq!(
                readback_direction(other),
                None,
                "{other} must be a non-match, not a direction"
            );
        }
    }

    /// The comparison is NUMERIC, not string. Both measured rows echo the
    /// request string character-identically (`"-40"`, `"-0.05"`), but nothing
    /// pins the vendor to a canonical rendering and a re-formatted echo
    /// denotes the SAME price. The sign is binding -- credit and debit are
    /// opposite economics ([`net_limit_price`]).
    #[test]
    fn price_matches_compares_value_not_spelling_and_the_sign_is_binding() {
        assert!(
            price_matches(Some("-1.3"), Some("-1.30")),
            "trailing zeros are the same price"
        );
        assert!(price_matches(Some("-40"), Some("-40.00")));
        assert!(
            price_matches(Some("-0.05"), Some("-0.05")),
            "the measured echo"
        );
        assert!(
            !price_matches(Some("-1.3"), Some("1.3")),
            "a credit is not a debit"
        );
        assert!(
            !price_matches(Some("-1.3"), Some("-1.4")),
            "one walk rung apart"
        );
        assert!(
            price_matches(None, None),
            "a Market placement against a row with no limit"
        );
        assert!(!price_matches(None, Some("-1.3")));
        assert!(!price_matches(Some("-1.3"), None));
        assert!(
            !price_matches(Some("-1.3"), Some("not a price")),
            "an unparseable row price is a non-match, never a match"
        );
    }

    /// Pins [`Decimal::from_str_exact`] specifically, not `from_str`, in
    /// [`price_matches`]: every price this crate has ever measured (`"-40"`,
    /// `"-0.05"`, ...) round-trips identically under either function, so
    /// nothing short of an adversarial input distinguishes them.
    ///
    /// `Decimal`'s scale caps at 28 fractional digits (measured against
    /// `rust_decimal` 1.42.1, `Cargo.lock`): `from_str_exact` on a
    /// 29-fractional-digit input returns `Err(Error::Underflow)`;
    /// `Decimal::from_str` on the SAME input returns `Ok`, silently rounding
    /// the 29th digit away. `"1.00000000000000000000000000001"` (29 digits
    /// after the point, true value `1 + 1e-29`) rounds under `from_str` to
    /// exactly `Decimal::from_str("1")` -- a DIFFERENT, coarser price reported
    /// as identical.
    #[test]
    fn price_matches_would_wrongly_equate_two_distinct_prices_under_from_str_rounding() {
        let over_precise = "1.00000000000000000000000000001";
        assert!(
            Decimal::from_str_exact(over_precise).is_err(),
            "more than 28 fractional digits must be refused, not silently rounded"
        );
        assert_eq!(
            Decimal::from_str(over_precise).unwrap(),
            Decimal::from_str("1").unwrap(),
            "the mutation this test pins against: from_str rounds the 29th digit away and \
             reports a price that is actually 1 + 1e-29 as though it were bare 1"
        );
        assert!(
            !price_matches(Some(over_precise), Some("1")),
            "from_str_exact must refuse to silently round a 29th-digit price into matching a \
             distinct one"
        );
    }

    #[test]
    fn resolve_readback_distinguishes_zero_one_and_many() {
        let orders = parse_env(&measured_orders_json()).unwrap().orders;
        assert!(matches!(resolve_readback(&[]), ReadbackOutcome::NoMatch));
        assert!(matches!(
            resolve_readback(&orders[..1]),
            ReadbackOutcome::One(_)
        ));
        assert!(matches!(
            resolve_readback(&orders),
            ReadbackOutcome::Ambiguous(_)
        ));
    }
}
