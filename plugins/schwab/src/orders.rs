//! Orders: Taji's `OrderIntent` as the body `POST /accounts/{hash}/orders`,
//! `PUT …/orders/{id}` and `POST …/previewOrder` take, off the PORTAL's
//! order examples, its order request schema (and schwab-rs's Trader API
//! OpenAPI), and
//! schwab-py's `orders/` builders with its fork schwaby's (`set_price_offset`,
//! `set_cancel_time`, `quantity_type`). Order entry is equities and options
//! alone (the PORTAL): every other class is refused before any HTTP.
//!
//! [`MAPPED`] and [`DEFERRED`] account for every member of schwab-py's
//! `orders/common.py` enums;
//! [`FIELDS`] and [`FIELDS_DEFERRED`] for every request field and enum beyond
//! them. A deferral is something no source documents a body for, or a class
//! Taji does not have.

use rust_decimal::Decimal;
use serde_json::{Map, Value, json};
use taji_plugin::vendor::brokerage::capabilities::EquitySession;
use taji_plugin::vendor::brokerage::intent::{
    Constraints, Exec, GoodTill, Instrument, Leg, LinkBasis, LinkUnit, NetPrice, OptionRight,
    OrderIntent, OrderKind, OrderWord, PositionIntentEffect, PriceLink, Side, Stop, TaxLot, Tif,
    Trail, Trigger,
};
use taji_plugin::vendor::brokerage::{BrokerageError, InstrumentClass};

use crate::symbol;

/// The broker id an unsent shape names.
const SCHWAB: &str = "schwab";

/// Each pinned Schwab order member Taji sends, and the Taji word it is sent for.
pub const MAPPED: &[(&str, &str)] = &[
    ("ComplexOrderStrategyType:NONE", "a single-leg option"),
    (
        "ComplexOrderStrategyType:VERTICAL",
        "multi_leg: one right and expiry, two strikes, opposite sides, equal ratios",
    ),
    (
        "ComplexOrderStrategyType:BACK_RATIO",
        "multi_leg: a vertical's shape at unequal ratios",
    ),
    (
        "ComplexOrderStrategyType:CALENDAR",
        "multi_leg: one right and strike, two expiries, opposite sides",
    ),
    (
        "ComplexOrderStrategyType:DIAGONAL",
        "multi_leg: one right, two strikes and expiries, opposite sides",
    ),
    (
        "ComplexOrderStrategyType:STRADDLE",
        "multi_leg: a call and a put, one strike and expiry, one side",
    ),
    (
        "ComplexOrderStrategyType:STRANGLE",
        "multi_leg: a call and a put, one expiry, two strikes, one side",
    ),
    (
        "ComplexOrderStrategyType:COLLAR_SYNTHETIC",
        "multi_leg: a call and a put, one expiry, two strikes, opposite sides",
    ),
    (
        "ComplexOrderStrategyType:BUTTERFLY",
        "multi_leg: three strikes of one right and expiry, wings 1, body 2",
    ),
    (
        "ComplexOrderStrategyType:UNBALANCED_BUTTERFLY",
        "multi_leg: a butterfly whose wings differ, the body their sum",
    ),
    (
        "ComplexOrderStrategyType:CONDOR",
        "multi_leg: four strikes of one right and expiry, equal ratios",
    ),
    (
        "ComplexOrderStrategyType:UNBALANCED_CONDOR",
        "multi_leg: a condor's shape at unequal ratios",
    ),
    (
        "ComplexOrderStrategyType:IRON_CONDOR",
        "multi_leg: a put spread below a call spread, one expiry",
    ),
    (
        "ComplexOrderStrategyType:UNBALANCED_IRON_CONDOR",
        "multi_leg: an iron condor whose two spreads' ratios differ",
    ),
    (
        "ComplexOrderStrategyType:DOUBLE_DIAGONAL",
        "multi_leg: a put diagonal and a call diagonal, the short legs on one expiry",
    ),
    (
        "ComplexOrderStrategyType:VERTICAL_ROLL",
        "multi_leg: a vertical closed, another opened on a second expiry",
    ),
    (
        "ComplexOrderStrategyType:UNBALANCED_VERTICAL_ROLL",
        "multi_leg: a vertical roll whose two verticals' ratios differ",
    ),
    (
        "ComplexOrderStrategyType:CUSTOM",
        "multi_leg: any other shape",
    ),
    ("Destination:AMEX", "constraints.route AMEX"),
    ("Destination:AUTO", "constraints.route AUTO"),
    ("Destination:BATS", "constraints.route BATS"),
    ("Destination:BOX", "constraints.route BOX"),
    ("Destination:C2", "constraints.route C2"),
    ("Destination:CBOE", "constraints.route CBOE"),
    ("Destination:ECN_ARCA", "constraints.route ECN_ARCA"),
    ("Destination:INET", "constraints.route INET"),
    ("Destination:ISE", "constraints.route ISE"),
    ("Destination:NASDAQ", "constraints.route NASDAQ"),
    ("Destination:NYSE", "constraints.route NYSE"),
    ("Destination:PHLX", "constraints.route PHLX"),
    ("Duration:DAY", "tif day"),
    (
        "Duration:GOOD_TILL_CANCEL",
        "tif gtc; gtd, with its cancelTime",
    ),
    ("Duration:FILL_OR_KILL", "tif fok"),
    ("Duration:IMMEDIATE_OR_CANCEL", "tif ioc"),
    ("Duration:END_OF_WEEK", "tif end_of_week"),
    ("Duration:END_OF_MONTH", "tif end_of_month"),
    ("Duration:NEXT_END_OF_MONTH", "tif next_end_of_month"),
    ("EquityInstruction:BUY", "buy"),
    ("EquityInstruction:SELL", "sell"),
    ("EquityInstruction:SELL_SHORT", "sell, effect open (short)"),
    ("EquityInstruction:BUY_TO_COVER", "buy, effect close"),
    ("OptionInstruction:BUY_TO_OPEN", "a leg's buy, effect open"),
    (
        "OptionInstruction:BUY_TO_CLOSE",
        "a leg's buy, effect close",
    ),
    (
        "OptionInstruction:SELL_TO_OPEN",
        "a leg's sell, effect open",
    ),
    (
        "OptionInstruction:SELL_TO_CLOSE",
        "a leg's sell, effect close",
    ),
    ("OrderStrategyType:SINGLE", "a plain order"),
    ("OrderStrategyType:OCO", "oco; a bracket's exit pair"),
    ("OrderStrategyType:TRIGGER", "oto; bracket (TRIGGER → OCO)"),
    ("OrderType:MARKET", "market"),
    ("OrderType:LIMIT", "limit"),
    ("OrderType:STOP", "stop"),
    ("OrderType:STOP_LIMIT", "stop_limit"),
    ("OrderType:TRAILING_STOP", "trailing_stop"),
    ("OrderType:TRAILING_STOP_LIMIT", "trailing_stop_limit"),
    ("OrderType:MARKET_ON_CLOSE", "moc"),
    ("OrderType:LIMIT_ON_CLOSE", "loc"),
    ("OrderType:NET_DEBIT", "multi_leg, net debit"),
    ("OrderType:NET_CREDIT", "multi_leg, net credit"),
    ("OrderType:NET_ZERO", "multi_leg, net even"),
    ("PriceLinkBasis:MANUAL", "limit_link.basis manual"),
    ("PriceLinkBasis:BASE", "limit_link.basis base"),
    (
        "PriceLinkBasis:TRIGGER",
        "limit_link.basis trigger; a trailing stop limit's default",
    ),
    ("PriceLinkBasis:LAST", "limit_link.basis last"),
    ("PriceLinkBasis:BID", "limit_link.basis bid"),
    ("PriceLinkBasis:ASK", "limit_link.basis ask"),
    ("PriceLinkBasis:ASK_BID", "limit_link.basis ask_bid"),
    ("PriceLinkBasis:MARK", "limit_link.basis mark"),
    ("PriceLinkBasis:AVERAGE", "limit_link.basis average"),
    (
        "PriceLinkType:VALUE",
        "limit_link.unit value; a trailing stop limit's default",
    ),
    ("PriceLinkType:PERCENT", "limit_link.unit percent"),
    ("PriceLinkType:TICK", "limit_link.unit tick"),
    ("Session:NORMAL", "session regular"),
    (
        "Session:SEAMLESS",
        "session extended (pre, regular and post)",
    ),
    ("Session:AM", "session pre"),
    ("Session:PM", "session post"),
    ("SpecialInstruction:ALL_OR_NONE", "all_or_none"),
    ("SpecialInstruction:DO_NOT_REDUCE", "do_not_reduce"),
    (
        "SpecialInstruction:ALL_OR_NONE_DO_NOT_REDUCE",
        "all_or_none and do_not_reduce",
    ),
    ("StopPriceLinkBasis:MANUAL", "stop_link manual"),
    ("StopPriceLinkBasis:BASE", "stop_link base"),
    ("StopPriceLinkBasis:TRIGGER", "stop_link trigger"),
    (
        "StopPriceLinkBasis:LAST",
        "stop_link last; a trail's trigger last",
    ),
    (
        "StopPriceLinkBasis:BID",
        "stop_link bid; a sell trail's default",
    ),
    (
        "StopPriceLinkBasis:ASK",
        "stop_link ask; a buy trail's default",
    ),
    ("StopPriceLinkBasis:ASK_BID", "stop_link ask_bid"),
    (
        "StopPriceLinkBasis:MARK",
        "stop_link mark; a trail's trigger midpoint",
    ),
    ("StopPriceLinkBasis:AVERAGE", "stop_link average"),
    ("StopPriceLinkType:VALUE", "trail amount"),
    ("StopPriceLinkType:PERCENT", "trail percent"),
    ("StopPriceLinkType:TICK", "trail ticks"),
    ("StopType:STANDARD", "a stop with no trigger"),
    ("StopType:BID", "a sell stop's trigger bid_ask"),
    ("StopType:ASK", "a buy stop's trigger bid_ask"),
    ("StopType:LAST", "a stop's trigger last"),
    ("StopType:MARK", "a stop's trigger midpoint"),
    ("TaxLotMethod:FIFO", "tax_lot fifo"),
    ("TaxLotMethod:LIFO", "tax_lot lifo"),
    ("TaxLotMethod:HIGH_COST", "tax_lot high_cost"),
    ("TaxLotMethod:LOW_COST", "tax_lot low_cost"),
    ("TaxLotMethod:AVERAGE_COST", "tax_lot average_cost"),
    ("TaxLotMethod:SPECIFIC_LOT", "tax_lot specific_lot"),
    ("TaxLotMethod:LOSS_HARVESTER", "tax_lot loss_harvester"),
];

/// What a member's sources hold: these members appear only in enum listings
/// (schwab-py `orders/common.py`, schwab-rs's copy of Schwab's Trader API
/// OpenAPI), with no description, example or request body anywhere.
const STRATEGY_LISTED: &str = "enum listing alone: schwab-py orders/common.py:349-354, \
     trader_api.openapi.json:2534-2544; no body, child shape or meaning in any source";
const TYPE_LISTED: &str = "enum listing alone: schwab-py orders/common.py:103-112, \
     trader_api.openapi.json:2568-2583 (orderTypeRequest); no body or meaning in any source";
const STOCK_LEG: &str = "a stock leg beside the option legs (z-Wind tests/model/Trader/\
     Order_real2.json:5-47, an EQUITY BUY 100 + OPTION SELL_TO_OPEN under NET_DEBIT): \
     a Taji option spread's legs are options alone (taji-brokerage intent.rs, OrderKind::Spread)";

/// Each pinned Schwab order member Taji does not send, and why.
pub const DEFERRED: &[(&str, &str)] = &[
    ("ComplexOrderStrategyType:COVERED", STOCK_LEG),
    ("ComplexOrderStrategyType:COLLAR_WITH_STOCK", STOCK_LEG),
    (
        "ComplexOrderStrategyType:MUTUAL_FUND_SWAP",
        "a fund-to-fund exchange (instruction EXCHANGE, trader_api.openapi.json:2529; \
         leg toSymbol :1343): Taji has no mutual-fund class",
    ),
    ("OrderStrategyType:BLAST_ALL", STRATEGY_LISTED),
    ("OrderStrategyType:CANCEL", STRATEGY_LISTED),
    ("OrderStrategyType:FLATTEN", STRATEGY_LISTED),
    ("OrderStrategyType:PAIR", STRATEGY_LISTED),
    ("OrderStrategyType:RECALL", STRATEGY_LISTED),
    ("OrderStrategyType:TWO_DAY_SWAP", STRATEGY_LISTED),
    (
        "OrderType:EXERCISE",
        "enum listing alone: schwab-py orders/common.py:112, trader_api.openapi.json:2579; \
         no exercise body (contract, quantity) in any source, so ExecutionOps::exercise refuses",
    ),
    ("OrderType:CABINET", TYPE_LISTED),
    ("OrderType:NON_MARKETABLE", TYPE_LISTED),
];

/// Each request field or enum the pin does not name, and the Taji word it is
/// sent for (the order request schema; schwaby's builders).
pub const FIELDS: &[(&str, &str)] = &[
    (
        "destinationLinkName",
        "constraints.route, one of `Destination` (schwab-py's `set_destination_link_name`)",
    ),
    (
        "cancelTime",
        "tif gtd: the instant, or the date's 16:00 New York",
    ),
    ("releaseTime", "constraints.activate_at"),
    ("activationPrice", "constraints.activation_price"),
    ("taxLotMethod", "constraints.tax_lot"),
    ("priceLinkBasis", "constraints.limit_link.basis"),
    ("priceLinkType", "constraints.limit_link.unit"),
    (
        "priceOffset",
        "a trailing stop limit's limit_offset (schwaby's `set_price_offset`)",
    ),
    (
        "stopPriceLinkBasis",
        "constraints.stop_link, else the trigger",
    ),
    ("stopPriceLinkType", "the trail's unit"),
    ("stopPriceOffset", "the trail's offset"),
    ("stopType", "constraints.trigger on a stop"),
    ("specialInstruction", "all_or_none, do_not_reduce"),
    (
        "QuantityType:SHARES",
        "qty, on a notional-capable leg left unsaid",
    ),
    ("QuantityType:DOLLARS", "notional"),
    ("QuantityType:ALL_SHARES", "constraints.all_shares"),
];

/// Each request field the pin does not name that Taji does not send, and why.
pub const FIELDS_DEFERRED: &[(&str, &str)] = &[
    (
        "requestedDestination",
        "the order request schema has no requestedDestination (it is the order Schwab reports); \
         schwab-py sends a `Destination` as destinationLinkName, which Taji does",
    ),
    (
        "divCapGains",
        "a mutual-fund leg's REINVEST or PAYOUT (trader_api.openapi.json:1293-1299): Taji has no \
         fund class; schwab-rs refuses it (order_builder/convert.rs:327)",
    ),
    (
        "toSymbol",
        "a fund exchange's target (trader_api.openapi.json:1343): Taji has no fund class; \
         schwab-rs refuses it (order_builder/convert.rs:328)",
    ),
    (
        "Instruction:EXCHANGE",
        "a fund exchange (trader_api.openapi.json:2529): Taji has no fund class",
    ),
    (
        "Instruction:SELL_SHORT_EXEMPT",
        "listed alone (trader_api.openapi.json:2530; absent from schwab-py's EquityInstruction); \
         Taji has no short-sale-exempt word",
    ),
];

/// Every `Destination` a route may name.
pub const DESTINATIONS: [&str; 12] = [
    "INET", "ECN_ARCA", "CBOE", "AMEX", "PHLX", "ISE", "BOX", "NYSE", "NASDAQ", "BATS", "C2",
    "AUTO",
];

fn unsent(shape: &str) -> BrokerageError {
    BrokerageError::unsent(SCHWAB, shape)
}

/// A price as the PORTAL's examples send it: a decimal string.
fn price(d: Decimal) -> Value {
    Value::String(d.normalize().to_string())
}

/// A JSON number spelled as the decimal reads.
fn number(d: Decimal) -> Value {
    serde_json::from_str(&d.normalize().to_string()).unwrap_or(Value::Null)
}

/// Whole shares or contracts; Schwab states no fractional order entry.
fn quantity(qty: Decimal) -> Result<Value, BrokerageError> {
    if qty <= Decimal::ZERO || !qty.fract().is_zero() {
        return Err(unsent(&format!("qty {qty}")));
    }
    Ok(number(qty))
}

/// An instant as schwaby sends `cancelTime`: UTC, to the second.
fn instant(at: jiff::Timestamp) -> Value {
    json!(at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// `Duration`, and `cancelTime` beside a GOOD_TILL_CANCEL for a `gtd`: the
/// instant, or the date's 16:00 New York (the regular close).
fn timed(fields: &mut Map<String, Value>, tif: Tif) -> Result<(), BrokerageError> {
    let duration = match tif {
        Tif::Day => "DAY",
        Tif::Gtc => "GOOD_TILL_CANCEL",
        Tif::Fok => "FILL_OR_KILL",
        Tif::Ioc => "IMMEDIATE_OR_CANCEL",
        Tif::EndOfWeek => "END_OF_WEEK",
        Tif::EndOfMonth => "END_OF_MONTH",
        Tif::NextEndOfMonth => "NEXT_END_OF_MONTH",
        Tif::Gtd(till) => {
            let at = match till {
                GoodTill::At(at) => at,
                GoodTill::Date(date) => date
                    .at(16, 0, 0, 0)
                    .in_tz("America/New_York")
                    .map_err(|_| unsent("gtd: New York's zone is not known here"))?
                    .timestamp(),
            };
            fields.insert("cancelTime".into(), instant(at));
            "GOOD_TILL_CANCEL"
        }
        Tif::Dtc | Tif::Gtx | Tif::Minutes => return Err(unsent(&format!("tif {}", tif.word()))),
    };
    fields.insert("duration".into(), json!(duration));
    Ok(())
}

/// `Session`: off regular, a limit alone.
fn session(session: EquitySession, limit: bool) -> Result<&'static str, BrokerageError> {
    match (session, limit) {
        (EquitySession::Regular, _) => Ok("NORMAL"),
        (EquitySession::Extended, true) => Ok("SEAMLESS"),
        (EquitySession::Pre, true) => Ok("AM"),
        (EquitySession::Post, true) => Ok("PM"),
        (session, _) => Err(unsent(&format!("session {} on this order", session.wire()))),
    }
}

const fn equity_instruction(side: Side, effect: Option<PositionIntentEffect>) -> &'static str {
    match (side, effect) {
        (Side::Buy, Some(PositionIntentEffect::Close)) => "BUY_TO_COVER",
        (Side::Buy, _) => "BUY",
        (Side::Sell, Some(PositionIntentEffect::Open)) => "SELL_SHORT",
        (Side::Sell, _) => "SELL",
    }
}

const fn option_instruction(side: Side, effect: PositionIntentEffect) -> &'static str {
    match (side, effect) {
        (Side::Buy, PositionIntentEffect::Open) => "BUY_TO_OPEN",
        (Side::Buy, PositionIntentEffect::Close) => "BUY_TO_CLOSE",
        (Side::Sell, PositionIntentEffect::Open) => "SELL_TO_OPEN",
        (Side::Sell, PositionIntentEffect::Close) => "SELL_TO_CLOSE",
    }
}

const fn flip(side: Side) -> Side {
    match side {
        Side::Buy => Side::Sell,
        Side::Sell => Side::Buy,
    }
}

const fn basis(link: LinkBasis) -> &'static str {
    match link {
        LinkBasis::Manual => "MANUAL",
        LinkBasis::Base => "BASE",
        LinkBasis::Trigger => "TRIGGER",
        LinkBasis::Last => "LAST",
        LinkBasis::Bid => "BID",
        LinkBasis::Ask => "ASK",
        LinkBasis::AskBid => "ASK_BID",
        LinkBasis::Mark => "MARK",
        LinkBasis::Average => "AVERAGE",
    }
}

const fn unit(unit: LinkUnit) -> &'static str {
    match unit {
        LinkUnit::Value => "VALUE",
        LinkUnit::Percent => "PERCENT",
        LinkUnit::Tick => "TICK",
    }
}

const fn tax_lot(lot: TaxLot) -> &'static str {
    match lot {
        TaxLot::Fifo => "FIFO",
        TaxLot::Lifo => "LIFO",
        TaxLot::HighCost => "HIGH_COST",
        TaxLot::LowCost => "LOW_COST",
        TaxLot::AverageCost => "AVERAGE_COST",
        TaxLot::SpecificLot => "SPECIFIC_LOT",
        TaxLot::LossHarvester => "LOSS_HARVESTER",
    }
}

/// What prices a stop (`StopType`): the side's own quote for `bid_ask`,
/// `MARK` for the midpoint, `STANDARD` for none.
fn stop_type(trigger: Option<Trigger>, side: Side) -> Result<&'static str, BrokerageError> {
    Ok(match (trigger, side) {
        (None, _) => "STANDARD",
        (Some(Trigger::BidAsk), Side::Sell) => "BID",
        (Some(Trigger::BidAsk), Side::Buy) => "ASK",
        (Some(Trigger::Last), _) => "LAST",
        (Some(Trigger::Midpoint), _) => "MARK",
        (Some(other), _) => return Err(unsent(&format!("trigger {other:?}"))),
    })
}

/// What a trail is offset from: `stop_link`, else the trigger's word, else
/// the side's own quote, as the PORTAL's sell trail links to `BID`.
fn trail_basis(c: &Asked, side: Side) -> Result<&'static str, BrokerageError> {
    if let Some(link) = c.stop_link {
        return Ok(basis(link));
    }
    Ok(match (c.trigger, side) {
        (None | Some(Trigger::BidAsk), Side::Sell) => "BID",
        (None | Some(Trigger::BidAsk), Side::Buy) => "ASK",
        (Some(Trigger::Last), _) => "LAST",
        (Some(Trigger::Midpoint), _) => "MARK",
        (Some(other), _) => return Err(unsent(&format!("trigger {other:?}"))),
    })
}

/// The trail: its basis, unit and offset.
fn trailing(
    fields: &mut Map<String, Value>,
    trail: Trail,
    c: &Asked,
    side: Side,
) -> Result<(), BrokerageError> {
    let (kind, offset) = match trail {
        Trail::Amount(amount) => ("VALUE", amount),
        Trail::Percent(percent) => ("PERCENT", percent),
        Trail::Ticks(ticks) => ("TICK", ticks),
    };
    fields.insert("stopPriceLinkBasis".into(), json!(trail_basis(c, side)?));
    fields.insert("stopPriceLinkType".into(), json!(kind));
    fields.insert("stopPriceOffset".into(), number(offset));
    Ok(())
}

fn stopped(
    fields: &mut Map<String, Value>,
    kind: &str,
    stop: Decimal,
    limit: Option<Decimal>,
    trigger: Option<Trigger>,
    side: Side,
) -> Result<(), BrokerageError> {
    fields.insert("orderType".into(), json!(kind));
    fields.insert("stopPrice".into(), price(stop));
    if let Some(limit) = limit {
        fields.insert("price".into(), price(limit));
    }
    fields.insert("stopType".into(), json!(stop_type(trigger, side)?));
    Ok(())
}

/// The constraint words this adapter sends, read once.
#[derive(Default)]
struct Asked {
    trigger: Option<Trigger>,
    stop_link: Option<LinkBasis>,
    limit_link: Option<PriceLink>,
    all_shares: bool,
}

/// An equity exec's `orderType` and prices; whether it is a limit.
fn equity_exec(
    exec: &Exec,
    side: Side,
    c: &Asked,
) -> Result<(Map<String, Value>, bool), BrokerageError> {
    let mut fields = Map::new();
    let trailed = matches!(exec, Exec::TrailingStop(_) | Exec::TrailingStopLimit { .. });
    let limit = match exec {
        Exec::Market => {
            fields.insert("orderType".into(), json!("MARKET"));
            false
        }
        Exec::Limit(limit) => {
            fields.insert("orderType".into(), json!("LIMIT"));
            fields.insert("price".into(), price(*limit));
            true
        }
        Exec::Stop(stop) => {
            stopped(&mut fields, "STOP", *stop, None, c.trigger, side)?;
            false
        }
        Exec::StopLimit { stop, limit } => {
            stopped(
                &mut fields,
                "STOP_LIMIT",
                *stop,
                Some(*limit),
                c.trigger,
                side,
            )?;
            true
        }
        Exec::TrailingStop(trail) => {
            fields.insert("orderType".into(), json!("TRAILING_STOP"));
            trailing(&mut fields, *trail, c, side)?;
            false
        }
        // U: the limit is offset from the stop as it trails (priceLinkBasis
        // TRIGGER), its offset `priceOffset` (schwaby's `set_price_offset`).
        Exec::TrailingStopLimit {
            trail,
            limit_offset,
        } => {
            fields.insert("orderType".into(), json!("TRAILING_STOP_LIMIT"));
            trailing(&mut fields, *trail, c, side)?;
            let link = c.limit_link.unwrap_or(PriceLink {
                basis: LinkBasis::Trigger,
                unit: LinkUnit::Value,
            });
            fields.insert("priceLinkBasis".into(), json!(basis(link.basis)));
            fields.insert("priceLinkType".into(), json!(unit(link.unit)));
            fields.insert("priceOffset".into(), number(*limit_offset));
            true
        }
        Exec::Moc => {
            fields.insert("orderType".into(), json!("MARKET_ON_CLOSE"));
            false
        }
        Exec::Loc(limit) => {
            fields.insert("orderType".into(), json!("LIMIT_ON_CLOSE"));
            fields.insert("price".into(), price(*limit));
            false
        }
        other => return Err(unsent(&format!("equity {}", other.order_word().wire()))),
    };
    if c.trigger.is_some() && !matches!(exec, Exec::Stop(_) | Exec::StopLimit { .. }) && !trailed {
        return Err(unsent("a trigger on an order with no stop"));
    }
    if c.stop_link.is_some() && !trailed {
        return Err(unsent("stop_link on an order that does not trail"));
    }
    if c.limit_link.is_some() && !matches!(exec, Exec::TrailingStopLimit { .. }) {
        return Err(unsent(
            "limit_link on an order other than a trailing stop limit",
        ));
    }
    Ok((fields, limit))
}

/// A single option's exec: market, limit, stop, stop limit or trailing stop.
fn plain_exec(exec: &Exec, side: Side, c: &Asked) -> Result<Map<String, Value>, BrokerageError> {
    let equity = match exec {
        Exec::Market => Exec::Market,
        Exec::Limit(limit) => Exec::Limit(*limit),
        Exec::Stop(stop) => Exec::Stop(*stop),
        Exec::StopLimit { stop, limit } => Exec::StopLimit {
            stop: *stop,
            limit: *limit,
        },
        Exec::TrailingStop(trail) => Exec::TrailingStop(*trail),
        other => return Err(unsent(&format!("option {}", other.order_word().wire()))),
    };
    Ok(equity_exec(&equity, side, c)?.0)
}

/// The constraint words onto `fields`; the ones that ride the exec or the
/// legs come back. Any other word is refused.
fn constrained(
    fields: &mut Map<String, Value>,
    constraints: Option<&Constraints>,
) -> Result<Asked, BrokerageError> {
    let Some(c) = constraints else {
        return Ok(Asked::default());
    };
    let refused: Vec<&str> = c
        .words()
        .into_iter()
        .filter(|word| !SENT.contains(word))
        .map(taji_plugin::vendor::brokerage::ConstraintWord::wire)
        .collect();
    if !refused.is_empty() {
        return Err(unsent(&format!("constraint {}", refused.join(", "))));
    }
    let special = match (c.all_or_none, c.do_not_reduce) {
        (true, true) => Some("ALL_OR_NONE_DO_NOT_REDUCE"),
        (true, false) => Some("ALL_OR_NONE"),
        (false, true) => Some("DO_NOT_REDUCE"),
        (false, false) => None,
    };
    if let Some(special) = special {
        fields.insert("specialInstruction".into(), json!(special));
    }
    if let Some(route) = &c.route {
        let route = route.trim().to_ascii_uppercase();
        if !DESTINATIONS.contains(&route.as_str()) {
            return Err(unsent(&format!(
                "route {route}: one of {}",
                DESTINATIONS.join(", ")
            )));
        }
        fields.insert("destinationLinkName".into(), json!(route));
    }
    if let Some(at) = c.activate_at {
        fields.insert("releaseTime".into(), instant(at));
    }
    if let Some(lot) = c.tax_lot {
        fields.insert("taxLotMethod".into(), json!(tax_lot(lot)));
    }
    if let Some(px) = c.activation_price {
        if px <= Decimal::ZERO {
            return Err(unsent("an activation_price not above zero"));
        }
        fields.insert("activationPrice".into(), number(px));
    }
    Ok(Asked {
        trigger: c.trigger,
        stop_link: c.stop_link,
        limit_link: c.limit_link,
        all_shares: c.all_shares,
    })
}

/// A bracket, OTO or OCO writes no constraint word, so any asked is refused.
fn unconstrained(constraints: Option<&Constraints>) -> Result<(), BrokerageError> {
    let words: Vec<&str> = constraints
        .map(Constraints::words)
        .unwrap_or_default()
        .into_iter()
        .map(taji_plugin::vendor::brokerage::ConstraintWord::wire)
        .collect();
    if words.is_empty() {
        return Ok(());
    }
    Err(unsent(&format!(
        "constraint {} on a bracket, OTO or OCO",
        words.join(", ")
    )))
}

/// The constraint words [`constrained`] sends.
pub const SENT: [taji_plugin::vendor::brokerage::ConstraintWord; 10] = [
    taji_plugin::vendor::brokerage::ConstraintWord::AllOrNone,
    taji_plugin::vendor::brokerage::ConstraintWord::DoNotReduce,
    taji_plugin::vendor::brokerage::ConstraintWord::Trigger,
    taji_plugin::vendor::brokerage::ConstraintWord::Route,
    taji_plugin::vendor::brokerage::ConstraintWord::ActivateAt,
    taji_plugin::vendor::brokerage::ConstraintWord::TaxLot,
    taji_plugin::vendor::brokerage::ConstraintWord::ActivationPrice,
    taji_plugin::vendor::brokerage::ConstraintWord::StopLink,
    taji_plugin::vendor::brokerage::ConstraintWord::LimitLink,
    taji_plugin::vendor::brokerage::ConstraintWord::AllShares,
];

fn leg(instruction: &str, qty: Value, symbol: &str, asset: &str) -> Value {
    json!({
        "instruction": instruction,
        "quantity": qty,
        "instrument": {"symbol": symbol, "assetType": asset},
    })
}

/// `all_shares` on a closing leg: `quantityType: ALL_SHARES`.
fn all_shares(mut leg: Value, closing: bool, asked: &Asked) -> Result<Value, BrokerageError> {
    if asked.all_shares {
        if !closing {
            return Err(unsent("all_shares on an order that does not close"));
        }
        leg["quantityType"] = json!("ALL_SHARES");
    }
    Ok(leg)
}

fn equity_symbol(instrument: &Instrument) -> Result<String, BrokerageError> {
    match instrument {
        Instrument::Equity { symbol } => Ok(symbol.clone()),
        other => Err(unsent(&format!("equity {}", other.id()))),
    }
}

fn option_symbol(option: &Instrument) -> Result<String, BrokerageError> {
    let Instrument::Option {
        root: underlying, ..
    } = option
    else {
        return Err(unsent(&format!("{} as an option", option.id())));
    };
    symbol::spell(&taji_plugin::vendor::brokerage::Subject::Instrument(
        option.clone(),
    ))
    .ok_or_else(|| unsent(&format!("option on {underlying}")))
}

/// One SINGLE order: its exec fields, its session and duration, its legs.
fn single(
    mut fields: Map<String, Value>,
    session: &str,
    tif: Tif,
    legs: Vec<Value>,
) -> Result<Value, BrokerageError> {
    fields.insert("session".into(), json!(session));
    timed(&mut fields, tif)?;
    fields.insert("orderStrategyType".into(), json!("SINGLE"));
    fields.insert("orderLegCollection".into(), json!(legs));
    Ok(Value::Object(fields))
}

/// A protective exit: the take-profit's limit, or the stop (limit).
fn exit(
    stop: Option<&Stop>,
    take_profit: Option<Decimal>,
    side: Side,
) -> Result<Map<String, Value>, BrokerageError> {
    let mut fields = Map::new();
    match (stop, take_profit) {
        (_, Some(limit)) => {
            fields.insert("orderType".into(), json!("LIMIT"));
            fields.insert("price".into(), price(limit));
        }
        (Some(stop), None) => {
            if stop.adjust.is_some() {
                return Err(unsent("an adjusting stop"));
            }
            let kind = if stop.limit.is_some() {
                "STOP_LIMIT"
            } else {
                "STOP"
            };
            stopped(&mut fields, kind, stop.price, stop.limit, None, side)?;
        }
        (None, None) => return Err(unsent("an exit with no price")),
    }
    Ok(fields)
}

/// The OCO pair of a bracket or an OCO order.
fn pair(
    take: Decimal,
    stop: &Stop,
    oca_default: bool,
    side: Side,
    session: &str,
    tif: Tif,
    leg: &Value,
) -> Result<Value, BrokerageError> {
    if !oca_default {
        return Err(unsent("an oca mode other than cancel_with_block"));
    }
    Ok(json!({
        "orderStrategyType": "OCO",
        "childOrderStrategies": [
            single(exit(None, Some(take), side)?, session, tif, vec![leg.clone()])?,
            single(exit(Some(stop), None, side)?, session, tif, vec![leg.clone()])?,
        ],
    }))
}

/// A TRIGGER: `entry` first, then `child` once it fills.
fn trigger(mut entry: Value, child: Value) -> Value {
    entry["orderStrategyType"] = json!("TRIGGER");
    entry["childOrderStrategies"] = json!([child]);
    entry
}

/// A spread leg's option terms.
struct Opt {
    expiry: jiff::civil::Date,
    strike: Decimal,
    right: OptionRight,
    side: Side,
    ratio: u32,
    effect: Option<PositionIntentEffect>,
}

/// The legs ordered by strike.
fn by_strike(legs: &[Opt]) -> Vec<&Opt> {
    let mut by: Vec<&Opt> = legs.iter().collect();
    by.sort_by_key(|l| l.strike);
    by
}

fn count<T: Ord>(legs: &[Opt], f: impl Fn(&Opt) -> T) -> usize {
    legs.iter()
        .map(f)
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

/// Schwab's name for a net-priced group's shape (Schwab's spread
/// names, which no source defines leg by leg: U); `CUSTOM` for any other.
#[must_use]
pub fn complex(legs: &[Leg]) -> &'static str {
    let opts: Vec<Opt> = legs
        .iter()
        .filter_map(|l| match l.instrument {
            Instrument::Option {
                expiry,
                strike,
                right,
                ..
            } => Some(Opt {
                expiry,
                strike,
                right,
                side: l.side,
                ratio: l.ratio,
                effect: l.effect,
            }),
            _ => None,
        })
        .collect();
    if opts.len() != legs.len() {
        return "CUSTOM";
    }
    named(&opts)
}

fn named(legs: &[Opt]) -> &'static str {
    let rights = count(legs, |l| l.right == OptionRight::Call);
    let expiries = count(legs, |l| l.expiry);
    let strikes = count(legs, |l| l.strike);
    let ratios = count(legs, |l| l.ratio);
    match legs {
        [_] => "NONE",
        [a, b] => {
            let opposite = a.side != b.side;
            match (rights, expiries) {
                (1, 1) if opposite && strikes == 2 => {
                    if ratios == 1 {
                        "VERTICAL"
                    } else {
                        "BACK_RATIO"
                    }
                }
                (1, 2) if opposite && ratios == 1 => {
                    if strikes == 1 {
                        "CALENDAR"
                    } else {
                        "DIAGONAL"
                    }
                }
                (2, 1) if ratios == 1 && !opposite => {
                    if strikes == 1 {
                        "STRADDLE"
                    } else {
                        "STRANGLE"
                    }
                }
                (2, 1) if ratios == 1 && opposite && strikes == 2 => "COLLAR_SYNTHETIC",
                _ => "CUSTOM",
            }
        }
        [_, _, _] if rights == 1 && expiries == 1 && strikes == 3 => {
            let by = by_strike(legs);
            let (low, body, high) = (by[0], by[1], by[2]);
            let shaped = low.side == high.side
                && body.side != low.side
                && body.ratio == low.ratio + high.ratio;
            match (shaped, low.ratio == high.ratio) {
                (true, true) => "BUTTERFLY",
                (true, false) => "UNBALANCED_BUTTERFLY",
                _ => "CUSTOM",
            }
        }
        [_, _, _, _] => four(legs, rights, expiries, strikes, ratios),
        _ => "CUSTOM",
    }
}

/// A four-leg group's name.
fn four(
    legs: &[Opt],
    rights: usize,
    expiries: usize,
    strikes: usize,
    ratios: usize,
) -> &'static str {
    let by = by_strike(legs);
    if expiries == 1 && strikes == 4 {
        let wings =
            by[0].side == by[3].side && by[1].side == by[2].side && by[0].side != by[1].side;
        let outer = by[0].ratio + by[3].ratio;
        let inner = by[1].ratio + by[2].ratio;
        if rights == 1 && wings && outer == inner {
            return if ratios == 1 {
                "CONDOR"
            } else {
                "UNBALANCED_CONDOR"
            };
        }
        let iron = by[0].right == OptionRight::Put
            && by[1].right == OptionRight::Put
            && by[2].right == OptionRight::Call
            && by[3].right == OptionRight::Call
            && wings
            && by[0].ratio == by[1].ratio
            && by[2].ratio == by[3].ratio;
        if iron {
            return if ratios == 1 {
                "IRON_CONDOR"
            } else {
                "UNBALANCED_IRON_CONDOR"
            };
        }
        return "CUSTOM";
    }
    if expiries != 2 {
        return "CUSTOM";
    }
    // Two pairs, one per expiry for a roll, one per right for a double
    // diagonal.
    let pairs_by =
        |f: &dyn Fn(&Opt) -> bool| -> (Vec<&Opt>, Vec<&Opt>) { legs.iter().partition(|l| f(l)) };
    let near = legs.iter().map(|l| l.expiry).min();
    let (first, second) = pairs_by(&|l| Some(l.expiry) == near);
    let vertical = |pair: &[&Opt]| matches!(pair, [a, b] if a.right == b.right && a.strike != b.strike && a.side != b.side && a.ratio == b.ratio && a.effect == b.effect);
    if vertical(&first) && vertical(&second) && first[0].effect != second[0].effect {
        return if first[0].ratio == second[0].ratio {
            "VERTICAL_ROLL"
        } else {
            "UNBALANCED_VERTICAL_ROLL"
        };
    }
    let (puts, calls) = pairs_by(&|l| l.right == OptionRight::Put);
    let diagonal = |pair: &[&Opt]| matches!(pair, [a, b] if a.expiry != b.expiry && a.strike != b.strike && a.side != b.side);
    let short_near = |pair: &[&Opt]| {
        pair.iter()
            .all(|l| (l.side == Side::Sell) == (Some(l.expiry) == near))
    };
    if rights == 2
        && ratios == 1
        && diagonal(&puts)
        && diagonal(&calls)
        && short_near(&puts)
        && short_near(&calls)
    {
        return "DOUBLE_DIAGONAL";
    }
    "CUSTOM"
}

/// The body that places `intent`. Futures, future options and crypto are
/// refused here, before any HTTP: Schwab's order entry is equities and
/// options alone (the PORTAL).
///
/// # Errors
/// `Unsupported` naming the shape Schwab does not take.
pub fn order_body(intent: &OrderIntent) -> Result<Value, BrokerageError> {
    let class = intent.kind.class();
    match class {
        InstrumentClass::Future | InstrumentClass::FutureOption => {
            return Err(unsent(
                "futures or future options: order entry is equities and options alone",
            ));
        }
        InstrumentClass::Crypto => {
            return Err(unsent("crypto: order entry is equities and options alone"));
        }
        InstrumentClass::Forex | InstrumentClass::Index => return Err(unsent(class.wire())),
        InstrumentClass::Equity | InstrumentClass::Option => {}
    }
    match &intent.kind {
        OrderKind::Spread {
            legs,
            qty,
            net,
            tif,
            session: asked,
            constraints,
            chase: _,
            exits: _,
        } => {
            let mut fields = Map::new();
            let words = constrained(&mut fields, constraints.as_ref())?;
            if words.trigger.is_some()
                || words.stop_link.is_some()
                || words.limit_link.is_some()
                || words.all_shares
            {
                return Err(unsent("a stop or quantity word on a net-priced group"));
            }
            match net {
                NetPrice::Debit(p) => {
                    fields.insert("orderType".into(), json!("NET_DEBIT"));
                    fields.insert("price".into(), price(*p));
                }
                NetPrice::Credit(p) => {
                    fields.insert("orderType".into(), json!("NET_CREDIT"));
                    fields.insert("price".into(), price(*p));
                }
                NetPrice::Even => {
                    fields.insert("orderType".into(), json!("NET_ZERO"));
                }
            }
            fields.insert("complexOrderStrategyType".into(), json!(complex(legs)));
            fields.insert("quantity".into(), quantity(*qty)?);
            let legs = legs
                .iter()
                .map(|l| {
                    Ok(leg(
                        option_instruction(l.side, l.effect.unwrap_or(PositionIntentEffect::Open)),
                        quantity(*qty * Decimal::from(l.ratio))?,
                        &option_symbol(&l.instrument)?,
                        "OPTION",
                    ))
                })
                .collect::<Result<Vec<_>, BrokerageError>>()?;
            single(fields, session(*asked, true)?, *tif, legs)
        }
        OrderKind::Order { exits, .. } if exits.len() > 1 => {
            Err(unsent(OrderWord::MultiBracket.wire()))
        }
        OrderKind::Order {
            instrument: instrument @ Instrument::Option { .. },
            side,
            qty,
            entry,
            exits,
            tif,
            session: asked,
            constraints,
            ..
        } => {
            let effect = intent.kind.option_effect();
            if !exits.is_empty() {
                unconstrained(constraints.as_ref())?;
            }
            match (entry, exits.first()) {
                (Some(exec), None) => {
                    let mut extra = Map::new();
                    let words = constrained(&mut extra, constraints.as_ref())?;
                    let mut fields = plain_exec(exec, *side, &words)?;
                    fields.extend(extra);
                    fields.insert("complexOrderStrategyType".into(), json!("NONE"));
                    let one = leg(
                        option_instruction(*side, effect),
                        quantity(*qty)?,
                        &option_symbol(instrument)?,
                        "OPTION",
                    );
                    let one = all_shares(one, effect == PositionIntentEffect::Close, &words)?;
                    single(fields, session(*asked, false)?, *tif, vec![one])
                }
                (Some(entry), Some(exit_)) => {
                    if effect != PositionIntentEffect::Open {
                        return Err(unsent("an option group entry that does not open, ratio 1"));
                    }
                    let session = session(*asked, false)?;
                    let (open, close, fields) = option_group(instrument, *side, *qty, entry)?;
                    let entry = single(fields, session, *tif, vec![open])?;
                    let child = match exit_.take {
                        Some(take) => pair(
                            take,
                            &exit_.stop,
                            exit_.oca.is_cancel(),
                            flip(*side),
                            session,
                            *tif,
                            &close,
                        )?,
                        None => single(
                            exit(Some(&exit_.stop), None, flip(*side))?,
                            session,
                            *tif,
                            vec![close],
                        )?,
                    };
                    Ok(trigger(entry, child))
                }
                (None, Some(exit_)) => {
                    if effect != PositionIntentEffect::Close {
                        return Err(unsent("an option OCO leg that does not close, ratio 1"));
                    }
                    let Some(take) = exit_.take else {
                        return Err(unsent("an OCO without a take"));
                    };
                    let close = leg(
                        option_instruction(*side, PositionIntentEffect::Close),
                        quantity(*qty)?,
                        &option_symbol(instrument)?,
                        "OPTION",
                    );
                    pair(
                        take,
                        &exit_.stop,
                        exit_.oca.is_cancel(),
                        *side,
                        session(*asked, false)?,
                        *tif,
                        &close,
                    )
                }
                (None, None) => Err(unsent("an order with no entry")),
            }
        }
        OrderKind::Order {
            instrument,
            side,
            qty,
            entry,
            exits,
            tif,
            session: asked,
            notional,
            effect,
            constraints,
            chase: _,
        } => {
            let symbol = equity_symbol(instrument)?;
            if !exits.is_empty() {
                unconstrained(constraints.as_ref())?;
            }
            match (entry, exits.first()) {
                (Some(exec), None) => {
                    let mut extra = Map::new();
                    let words = constrained(&mut extra, constraints.as_ref())?;
                    let (mut fields, limit) = equity_exec(exec, *side, &words)?;
                    fields.extend(extra);
                    let instruction = equity_instruction(*side, *effect);
                    // U: a dollar-sized leg is `quantityType: DOLLARS`, its
                    // quantity the dollars (schwaby's `quantity_type`; unmeasured).
                    let leg = match notional {
                        Some(dollars) if *dollars > Decimal::ZERO => {
                            let mut leg = leg(instruction, number(*dollars), &symbol, "EQUITY");
                            leg["quantityType"] = json!("DOLLARS");
                            leg
                        }
                        Some(_) => return Err(unsent("a notional not above zero")),
                        None => leg(instruction, quantity(*qty)?, &symbol, "EQUITY"),
                    };
                    let closing = matches!(
                        (side, effect),
                        (Side::Sell, None | Some(PositionIntentEffect::Close))
                            | (Side::Buy, Some(PositionIntentEffect::Close))
                    );
                    let leg = all_shares(leg, closing, &words)?;
                    single(fields, session(*asked, limit)?, *tif, vec![leg])
                }
                (Some(entry), Some(exit_)) => {
                    if *effect == Some(PositionIntentEffect::Close) {
                        return Err(unsent("a group entry that closes"));
                    }
                    let fields = bracket_entry(entry, *side)?;
                    let session = session(*asked, false)?;
                    let qty = quantity(*qty)?;
                    let open = leg(
                        equity_instruction(*side, opening(*side)),
                        qty.clone(),
                        &symbol,
                        "EQUITY",
                    );
                    let close = leg(exit_instruction(*side), qty, &symbol, "EQUITY");
                    let entry = single(fields, session, *tif, vec![open])?;
                    let child = match exit_.take {
                        Some(take) => pair(
                            take,
                            &exit_.stop,
                            exit_.oca.is_cancel(),
                            flip(*side),
                            session,
                            *tif,
                            &close,
                        )?,
                        None => single(
                            exit(Some(&exit_.stop), None, flip(*side))?,
                            session,
                            *tif,
                            vec![close],
                        )?,
                    };
                    Ok(trigger(entry, child))
                }
                (None, Some(exit_)) => {
                    if *effect == Some(PositionIntentEffect::Open) {
                        return Err(unsent("an OCO that opens"));
                    }
                    let Some(take) = exit_.take else {
                        return Err(unsent("an OCO without a take"));
                    };
                    let instruction = match side {
                        Side::Sell => "SELL",
                        Side::Buy => "BUY_TO_COVER",
                    };
                    let close = leg(instruction, quantity(*qty)?, &symbol, "EQUITY");
                    pair(
                        take,
                        &exit_.stop,
                        exit_.oca.is_cancel(),
                        *side,
                        session(*asked, false)?,
                        *tif,
                        &close,
                    )
                }
                (None, None) => Err(unsent("an order with no entry")),
            }
        }
    }
}

/// A group's entry: a market or a limit.
fn bracket_entry(entry: &Exec, side: Side) -> Result<Map<String, Value>, BrokerageError> {
    match entry {
        Exec::Market | Exec::Limit(_) => Ok(equity_exec(entry, side, &Asked::default())?.0),
        other => Err(unsent(&format!(
            "a group entry of {}",
            other.order_word().wire()
        ))),
    }
}

/// A group's entry opens: a sell entry is a short.
const fn opening(side: Side) -> Option<PositionIntentEffect> {
    match side {
        Side::Buy => None,
        Side::Sell => Some(PositionIntentEffect::Open),
    }
}

/// The instruction that closes an entry of `entry`.
const fn exit_instruction(entry: Side) -> &'static str {
    match entry {
        Side::Buy => "SELL",
        Side::Sell => "BUY_TO_COVER",
    }
}

/// A one-contract group's opening leg, its closing leg, and the entry's
/// fields: the leg opens, ratio 1, on a market or a limit.
fn option_group(
    contract: &Instrument,
    side: Side,
    qty: Decimal,
    entry: &Exec,
) -> Result<(Value, Value, Map<String, Value>), BrokerageError> {
    let symbol = option_symbol(contract)?;
    let qty = quantity(qty)?;
    let open = leg(
        option_instruction(side, PositionIntentEffect::Open),
        qty.clone(),
        &symbol,
        "OPTION",
    );
    let close = leg(
        option_instruction(flip(side), PositionIntentEffect::Close),
        qty,
        &symbol,
        "OPTION",
    );
    let mut fields = match entry {
        exec @ (Exec::Market | Exec::Limit(_)) => plain_exec(exec, side, &Asked::default())?,
        other => {
            return Err(unsent(&format!(
                "a group entry of {}",
                other.order_word().wire()
            )));
        }
    };
    fields.insert("complexOrderStrategyType".into(), json!("NONE"));
    Ok((open, close, fields))
}

#[cfg(test)]
mod tests;
