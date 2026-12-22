//! Options on the Agentic credential: a contract named by its terms resolved to the
//! venue's instrument UUID, the 1–4-leg order, its review, its rows, and exercise.
//!
//! Every answer here but exercise's has its keys measured (2026-09-25); exercise is
//! decoded off the tool's own `outputSchema`.

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde_json::Value;
use taji_plugin::vendor::brokerage::intent::{Instrument, occ_root};
use taji_plugin::vendor::brokerage::{
    Asked, BrokerageError, EquitySession, Exec, Execution, InstrumentPosition, LegState, NetPrice,
    OptionRight, OrderIntent, OrderKind, OrderPreview, OrderSnapshot, PositionIntentEffect, Side,
    Tif,
};

use super::{
    BROKER_ID, RhAgenticBroker, WORKING_STATES, alerts, book_word, decimal, equity_side, field,
    order_failure, place_failure, read_failure, side_of, stated, venue_tif,
};
use crate::mcp::DataCall;
use crate::mcp::calls::options::{
    ComboLeg, OptionDirection, OptionExercise, OptionHours, OptionInstruments, OptionKind,
    OptionOrder,
};
use crate::mcp::calls::{data_of, maybe_text, next_of, rows_of, tool_payload};

/// One option leg as the order asks it, `chain` the venue's chain its root names.
struct Wanted {
    chain: String,
    expiry: jiff::civil::Date,
    strike: Decimal,
    right: OptionRight,
    side: Side,
    ratio: u32,
    effect: PositionIntentEffect,
}

/// `instrument`'s option terms.
fn wanted(
    instrument: &Instrument,
    side: Side,
    ratio: u32,
    effect: PositionIntentEffect,
) -> Result<Wanted, BrokerageError> {
    let Instrument::Option {
        root,
        expiry,
        strike,
        right,
    } = instrument
    else {
        return Err(BrokerageError::Unsupported(format!(
            "robinhood-agentic: {} is not an option",
            instrument.id()
        )));
    };
    Ok(Wanted {
        chain: chain_symbol(root),
        expiry: *expiry,
        strike: *strike,
        right: *right,
        side,
        ratio,
        effect,
    })
}

/// The venue's chain for an OCC root: its own ([`occ_root`]), so `SPX` is the
/// AM-settled chain and `SPXW` the PM one (likewise `NDX`/`NDXP`, `RUT`/`RUTW`);
/// `get_option_instruments` filters by it one chain each
/// (plugins/robinhood-agentic/README.md, 2026-09-29).
fn chain_symbol(root: &str) -> String {
    let root = root.trim().to_uppercase();
    occ_root(&root).unwrap_or(&root).to_string()
}

const fn right_word(right: OptionRight) -> &'static str {
    match right {
        OptionRight::Call => "call",
        OptionRight::Put => "put",
    }
}

/// The unpadded OCC spelling the fold reads a leg's right and strike off
/// (`stadium::projection::occ_right_strike`): root, `YYMMDD`, `C|P`, strike × 1000
/// in 8 digits.
fn occ(root: &str, expiry: jiff::civil::Date, right: OptionRight, strike: Decimal) -> String {
    let right = match right {
        OptionRight::Call => 'C',
        OptionRight::Put => 'P',
    };
    let strike = (strike * Decimal::from(1000))
        .trunc()
        .normalize()
        .to_string();
    format!("{root}{}{right}{strike:0>8}", expiry.strftime("%y%m%d"))
}

/// An OCC contract symbol, padded or not, -> root, expiry, right and strike. The
/// rule is `occ_right_strike`'s: the LAST `C`/`P` preceded by six digits; an
/// 8-digit tail is thousandths, anything else face value.
fn parse_occ(symbol: &str) -> Option<(String, jiff::civil::Date, OptionRight, Decimal)> {
    let s: String = symbol.chars().filter(|c| !c.is_whitespace()).collect();
    let b = s.as_bytes();
    let at = (6..b.len().saturating_sub(1))
        .rfind(|&i| matches!(b[i], b'C' | b'P') && b[i - 6..i].iter().all(u8::is_ascii_digit))?;
    let root = &s[..at - 6];
    if root.is_empty() || !root.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let date = &s[at - 6..at];
    let expiry = jiff::civil::Date::new(
        2000 + date[0..2].parse::<i16>().ok()?,
        date[2..4].parse().ok()?,
        date[4..6].parse().ok()?,
    )
    .ok()?;
    let right = if b[at] == b'C' {
        OptionRight::Call
    } else {
        OptionRight::Put
    };
    let tail = &s[at + 1..];
    let strike = if tail.len() == 8 && tail.bytes().all(|c| c.is_ascii_digit()) {
        Decimal::new(tail.parse::<i64>().ok()?, 3)
    } else {
        tail.parse::<Decimal>().ok()?
    };
    Some((root.to_uppercase(), expiry, right, strike.normalize()))
}

fn right_of(tool: &str, word: &str) -> Result<OptionRight, BrokerageError> {
    match word {
        "call" => Ok(OptionRight::Call),
        "put" => Ok(OptionRight::Put),
        other => Err(BrokerageError::Provider(format!(
            "{tool}: option_type {other:?}"
        ))),
    }
}

/// Contracts are whole.
fn whole(qty: Decimal) -> Result<u32, BrokerageError> {
    if qty.fract().is_zero()
        && let Some(n) = qty.to_u32()
        && n > 0
    {
        return Ok(n);
    }
    Err(BrokerageError::Unsupported(format!(
        "robinhood-agentic trades whole contracts, not {qty}"
    )))
}

/// The one `get_option_instruments` row that is this contract, active and
/// tradable. None, or more than one, is a refusal naming the terms.
fn contract_of(
    value: &Value,
    chain: &str,
    expiry: jiff::civil::Date,
    right: OptionRight,
    strike: Decimal,
) -> Result<String, BrokerageError> {
    const TOOL: &str = "get_option_instruments";
    let data = data_of(TOOL, value).map_err(read_failure)?;
    let rows = rows_of(TOOL, &data, "instruments").map_err(read_failure)?;
    let mut found = Vec::new();
    for row in &rows {
        let same = field(TOOL, row, "chain_symbol")?.eq_ignore_ascii_case(chain)
            && field(TOOL, row, "expiration_date")? == expiry.to_string()
            && field(TOOL, row, "type")? == right_word(right)
            && decimal(&field(TOOL, row, "strike_price")?, "strike_price")? == strike
            && field(TOOL, row, "state")? == "active"
            && field(TOOL, row, "tradability")? == "tradable";
        if same {
            found.push(field(TOOL, row, "id")?);
        }
    }
    let terms = format!("{chain} {expiry} {} {strike}", right_word(right));
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(BrokerageError::NotFound(format!(
            "robinhood-agentic lists no active, tradable contract {terms}"
        ))),
        n => Err(BrokerageError::Provider(format!(
            "robinhood-agentic lists {n} contracts for {terms}; refusing to pick one"
        ))),
    }
}

async fn resolve(
    broker: &RhAgenticBroker,
    chain: &str,
    expiry: jiff::civil::Date,
    right: OptionRight,
    strike: Decimal,
) -> Result<String, BrokerageError> {
    let req = OptionInstruments {
        chain_symbol: Some(chain.to_string()),
        expiration_dates: Some(expiry.to_string()),
        strike_price: Some(format!("{:.4}", strike.round_dp(4))),
        kind: Some(right_word(right).to_string()),
        ..OptionInstruments::default()
    };
    let value = broker
        .session
        .read(DataCall::OptionInstruments(Box::new(req)))
        .await
        .map_err(read_failure)?;
    contract_of(&value, chain, expiry, right, strike)
}

/// The venue's option sessions are the regular one and the overnight CURB one.
fn hours_of(session: EquitySession) -> Result<OptionHours, BrokerageError> {
    match session {
        EquitySession::Regular => Ok(OptionHours::Regular),
        EquitySession::H24 => Ok(OptionHours::RegularCurbOvernight),
        EquitySession::Extended | EquitySession::Pre | EquitySession::Post => Err(
            BrokerageError::unsent(BROKER_ID, &format!("session {}", session.wire())),
        ),
    }
}

/// An option intent -> the venue's order and the snapshot of what it asks.
pub(super) async fn order(
    broker: &RhAgenticBroker,
    intent: &OrderIntent,
) -> Result<(OptionOrder, OrderSnapshot), BrokerageError> {
    let (legs, qty, kind, direction, tif, session): (
        Vec<Wanted>,
        Decimal,
        OptionKind,
        Option<OptionDirection>,
        Tif,
        EquitySession,
    ) = match &intent.kind {
        OrderKind::Order {
            instrument,
            side,
            qty,
            entry: Some(exec),
            tif,
            session,
            ..
        } => {
            let kind = match exec {
                Exec::Market => OptionKind::Market,
                Exec::Limit(px) => OptionKind::Limit(*px),
                Exec::Stop(px) => OptionKind::StopMarket(*px),
                Exec::StopLimit { stop, limit } => OptionKind::StopLimit {
                    stop: *stop,
                    limit: *limit,
                },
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
                | Exec::Vol { .. } => {
                    return Err(BrokerageError::unsent(BROKER_ID, exec.order_word().wire()));
                }
            };
            let leg = wanted(instrument, *side, 1, intent.kind.option_effect())?;
            (vec![leg], *qty, kind, None, *tif, *session)
        }
        OrderKind::Spread {
            legs,
            qty,
            net,
            tif,
            session,
            ..
        } => {
            let (px, direction) = match net {
                NetPrice::Credit(px) => (*px, OptionDirection::Credit),
                NetPrice::Debit(px) => (*px, OptionDirection::Debit),
                NetPrice::Even => return Err(BrokerageError::unsent(BROKER_ID, "an even net")),
            };
            // The venue derives a single leg's direction from its side.
            let direction = (legs.len() > 1).then_some(direction);
            let wants = legs
                .iter()
                .map(|leg| {
                    wanted(
                        &leg.instrument,
                        leg.side,
                        leg.ratio,
                        leg.effect.unwrap_or(PositionIntentEffect::Open),
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            (
                wants,
                *qty,
                OptionKind::Limit(px),
                direction,
                *tif,
                *session,
            )
        }
        OrderKind::Order { entry: None, .. } => {
            return Err(BrokerageError::unsent(BROKER_ID, "an option OCO"));
        }
    };
    let venue_tif = venue_tif(tif)?;
    let hours = hours_of(session)?;
    let quantity = whole(qty)?;
    let mut venue_legs = Vec::with_capacity(legs.len());
    let mut asked_legs = Vec::with_capacity(legs.len());
    for leg in &legs {
        let contract = resolve(broker, &leg.chain, leg.expiry, leg.right, leg.strike).await?;
        let mut venue_leg = ComboLeg::new(&contract, equity_side(leg.side), leg.effect);
        venue_leg.ratio_quantity = leg.ratio;
        venue_legs.push(venue_leg);
        asked_legs.push(LegState {
            instrument_id: occ(&leg.chain, leg.expiry, leg.right, leg.strike),
            side: leg.side,
            executions: Vec::new(),
            role: None,
            order_id: None,
            state: None,
            tranche: None,
            price: None,
            filled: None,
            limit: None,
        });
    }
    let order = OptionOrder::new(
        broker.venue_account.clone(),
        intent.intent_id,
        venue_legs,
        quantity,
        kind,
        direction,
    )
    .and_then(|order| order.with_tif(venue_tif))
    .and_then(|order| order.with_hours(hours))
    .map_err(BrokerageError::OrderRejected)?;
    // A spread's parent asks a net, not one instrument's terms.
    let asked = (legs.len() == 1).then(|| Asked {
        symbol: asked_legs[0].instrument_id.clone(),
        side: legs[0].side,
        qty,
        limit: match kind {
            OptionKind::Limit(px) | OptionKind::StopLimit { limit: px, .. } => Some(px),
            _ => None,
        },
        stop: match kind {
            OptionKind::StopMarket(px) | OptionKind::StopLimit { stop: px, .. } => Some(px),
            _ => None,
        },
        tif: Some(tif),
        group: Vec::new(),
        algo: None,
        volatility: None,
        effect: None,
        legs: Vec::new(),
        net: None,
        fixed: None,
    });
    let snapshot = OrderSnapshot {
        order_id: String::new(),
        native_id: None,
        ref_id: None,
        state: String::new(),
        cancelable: false,
        legs: asked_legs,
        asked,
        why: None,
    };
    Ok((order, snapshot))
}

/// One `get_option_orders` page -> its rows and the cursor after it.
pub(super) fn snapshots(
    value: &Value,
) -> Result<(Vec<OrderSnapshot>, Option<String>), BrokerageError> {
    const TOOL: &str = "get_option_orders";
    let data = data_of(TOOL, value).map_err(read_failure)?;
    let rows = rows_of(TOOL, &data, "orders")
        .map_err(read_failure)?
        .iter()
        .map(snapshot)
        .collect::<Result<Vec<_>, _>>()?;
    Ok((rows, next_of(&data)))
}

/// One option order row -> the neutral snapshot, a leg per contract spelled OCC
/// off the row's own terms. A leg's fills are its own `executions[]`, the only
/// per-contract fill the row states: the order's `processed_quantity` counts
/// strategies at a net, so it is a leg's cumulative only on a one-leg order.
fn snapshot(row: &Value) -> Result<OrderSnapshot, BrokerageError> {
    const TOOL: &str = "get_option_orders";
    let order_id = field(TOOL, row, "id")?;
    let state = field(TOOL, row, "state")?;
    let chain = field(TOOL, row, "chain_symbol")?.to_uppercase();
    let rows = row
        .get("legs")
        .and_then(Value::as_array)
        .ok_or_else(|| BrokerageError::Provider(format!("{TOOL}: no legs")))?;
    let cumulative = match rows.len() {
        1 => stated(row, "processed_quantity")?,
        _ => None,
    };
    let mut legs = Vec::with_capacity(rows.len());
    for leg in rows {
        let expiry: jiff::civil::Date = field(TOOL, leg, "expiration_date")?
            .parse()
            .map_err(|e| BrokerageError::Provider(format!("{TOOL}: expiration_date: {e}")))?;
        let right = right_of(TOOL, &field(TOOL, leg, "option_type")?)?;
        let strike = decimal(&field(TOOL, leg, "strike_price")?, "strike_price")?;
        let executions = leg
            .get("executions")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .map(|fill| {
                Ok(Execution {
                    corrects: None,
                    price: decimal(&field(TOOL, fill, "price")?, "price")?,
                    quantity: decimal(&field(TOOL, fill, "quantity")?, "quantity")?,
                    timestamp: field(TOOL, fill, "timestamp")?,
                    execution_id: Some(field(TOOL, fill, "id")?),
                    fee: None,
                    fee_in_kind: None,
                })
            })
            .collect::<Result<Vec<_>, BrokerageError>>()?;
        legs.push(LegState {
            instrument_id: occ(&chain, expiry, right, strike),
            side: side_of(&order_id, &field(TOOL, leg, "side")?)?,
            executions,
            role: None,
            order_id: None,
            state: None,
            tranche: None,
            price: None,
            filled: cumulative,
            limit: None,
        });
    }
    let asked = match legs.as_slice() {
        [leg] => Some(Asked {
            symbol: leg.instrument_id.clone(),
            side: leg.side,
            qty: decimal(&field(TOOL, row, "quantity")?, "quantity")?,
            limit: stated(row, "price")?,
            stop: stated(row, "stop_price")?,
            tif: None,
            group: Vec::new(),
            algo: None,
            volatility: None,
            effect: None,
            legs: Vec::new(),
            net: None,
            fixed: None,
        }),
        _ => None,
    };
    let filled = legs.iter().any(|leg| !leg.executions.is_empty());
    Ok(OrderSnapshot {
        cancelable: WORKING_STATES.contains(&state.as_str()),
        native_id: Some(order_id.clone()),
        order_id,
        ref_id: None,
        state: book_word(&state, filled).to_string(),
        legs,
        asked,
        why: None,
    })
}

/// One held contract off `get_option_positions`, before its right and strike are
/// looked up: the row names only `option_id`.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct HeldRow {
    option_id: String,
    chain: String,
    expiry: jiff::civil::Date,
    /// Signed: + long, - short.
    quantity: Decimal,
    /// Per share: the row's per-contract basis over its multiplier, unsigned.
    average: Decimal,
}

/// One `get_option_positions` page -> its held rows and the cursor after it; a
/// zero row is closed.
pub(super) fn position_rows(
    value: &Value,
) -> Result<(Vec<HeldRow>, Option<String>), BrokerageError> {
    const TOOL: &str = "get_option_positions";
    let data = data_of(TOOL, value).map_err(read_failure)?;
    let mut out = Vec::new();
    for row in rows_of(TOOL, &data, "positions").map_err(read_failure)? {
        let quantity = decimal(&field(TOOL, &row, "quantity")?, "quantity")?.abs();
        if quantity.is_zero() {
            continue;
        }
        let quantity = match field(TOOL, &row, "type")?.as_str() {
            "long" => quantity,
            "short" => -quantity,
            other => {
                return Err(BrokerageError::Provider(format!("{TOOL}: type {other:?}")));
            }
        };
        let multiplier = decimal(
            &field(TOOL, &row, "trade_value_multiplier")?,
            "trade_value_multiplier",
        )?;
        if multiplier.is_zero() {
            return Err(BrokerageError::Provider(format!(
                "{TOOL}: trade_value_multiplier 0"
            )));
        }
        out.push(HeldRow {
            option_id: field(TOOL, &row, "option_id")?,
            chain: field(TOOL, &row, "chain_symbol")?.to_uppercase(),
            expiry: field(TOOL, &row, "expiration_date")?
                .parse()
                .map_err(|e| BrokerageError::Provider(format!("{TOOL}: expiration_date: {e}")))?,
            quantity,
            average: (decimal(&field(TOOL, &row, "average_price")?, "average_price")? / multiplier)
                .abs()
                .normalize(),
        });
    }
    Ok((out, next_of(&data)))
}

/// Each id's right and strike, and the cursor.
type Terms = (Vec<(String, OptionRight, Decimal)>, Option<String>);

/// `get_option_instruments` by `ids` -> each id's right and strike, and the cursor.
fn terms(value: &Value) -> Result<Terms, BrokerageError> {
    const TOOL: &str = "get_option_instruments";
    let data = data_of(TOOL, value).map_err(read_failure)?;
    let mut out = Vec::new();
    for row in rows_of(TOOL, &data, "instruments").map_err(read_failure)? {
        out.push((
            field(TOOL, &row, "id")?,
            right_of(TOOL, &field(TOOL, &row, "type")?)?,
            decimal(&field(TOOL, &row, "strike_price")?, "strike_price")?,
        ));
    }
    Ok((out, next_of(&data)))
}

/// Held rows plus their instruments' terms -> positions keyed OCC off the
/// position's own chain and expiry, as an option order's legs are. A held id the
/// instruments do not name is a failed read, never a dropped position.
fn held(
    rows: &[HeldRow],
    terms: &[(String, OptionRight, Decimal)],
) -> Result<Vec<InstrumentPosition>, BrokerageError> {
    rows.iter()
        .map(|row| {
            let (_, right, strike) = terms
                .iter()
                .find(|(id, _, _)| *id == row.option_id)
                .ok_or_else(|| {
                    BrokerageError::Provider(format!(
                        "get_option_instruments names no held contract {}",
                        row.option_id
                    ))
                })?;
            Ok(InstrumentPosition {
                instrument_id: occ(&row.chain, row.expiry, *right, *strike),
                side_quantity: row.quantity,
                avg_entry_price: Some(row.average),
                current_price: None,
            })
        })
        .collect()
}

/// Every held row -> its position. The instruments tool answers `active` unless
/// told otherwise, so an id it leaves out (a contract past expiry, still being
/// processed) is asked again as `expired`, then `inactive`.
pub(super) async fn positions(
    broker: &RhAgenticBroker,
    rows: &[HeldRow],
) -> Result<Vec<InstrumentPosition>, BrokerageError> {
    let mut found: Vec<(String, OptionRight, Decimal)> = Vec::new();
    for state in [None, Some("expired"), Some("inactive")] {
        let mut missing: Vec<&str> = Vec::new();
        for row in rows {
            let id = row.option_id.as_str();
            if !found.iter().any(|(f, _, _)| f == id) && !missing.contains(&id) {
                missing.push(id);
            }
        }
        if missing.is_empty() {
            break;
        }
        found.extend(listing(broker, &missing.join(","), state).await?);
    }
    held(rows, &found)
}

/// One `get_option_instruments` listing of `ids` in `state`, following the cursor.
async fn listing(
    broker: &RhAgenticBroker,
    ids: &str,
    state: Option<&str>,
) -> Result<Vec<(String, OptionRight, Decimal)>, BrokerageError> {
    let mut found = Vec::new();
    let mut cursor = None;
    for _ in 0..super::MAX_PAGES {
        let req = OptionInstruments {
            ids: Some(ids.to_string()),
            state: state.map(str::to_string),
            cursor,
            ..OptionInstruments::default()
        };
        let value = broker
            .session
            .read(DataCall::OptionInstruments(Box::new(req)))
            .await
            .map_err(read_failure)?;
        let (page, next) = terms(&value)?;
        found.extend(page);
        match next {
            None => return Ok(found),
            next => cursor = next,
        }
    }
    Err(BrokerageError::Provider(format!(
        "get_option_instruments kept answering a cursor past {} pages",
        super::MAX_PAGES
    )))
}

/// `review_option_order` -> the preview: the one leg's `mark_price` (a spread
/// states no net), the collateral's cash change as the cost (a debit positive, a
/// credit negative), and `fees.total_fee`.
pub(super) fn review(value: &Value) -> Result<OrderPreview, BrokerageError> {
    const TOOL: &str = "review_option_order";
    let data = data_of(TOOL, value).map_err(order_failure)?;
    let quotes = data
        .get("option_quotes")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let estimated_price = match quotes {
        [quote] => stated(quote, "mark_price")?,
        _ => None,
    };
    let cash = data.pointer("/collateral/cash").filter(|c| !c.is_null());
    let estimated_cost = match cash {
        Some(cash) => match (
            stated(cash, "amount")?,
            maybe_text(cash, "direction").as_deref(),
        ) {
            (Some(amount), Some("credit")) => Some(-amount),
            (amount, _) => amount,
        },
        None => None,
    };
    let commission = match data.get("fees").filter(|f| !f.is_null()) {
        Some(fees) => stated(fees, "total_fee")?,
        None => None,
    };
    Ok(OrderPreview {
        estimated_price,
        estimated_cost,
        commission,
        warnings: alerts(data.get("order_checks")),
        raw: tool_payload(value),
    })
}

/// A held contract, named by its OCC symbol, -> the exercise of `qty` of it.
pub(super) async fn exercise(
    broker: &RhAgenticBroker,
    contract: &str,
    qty: Decimal,
) -> Result<OptionExercise, BrokerageError> {
    let (chain, expiry, right, strike) = parse_occ(contract).ok_or_else(|| {
        BrokerageError::Unsupported(format!(
            "robinhood-agentic: {contract:?} is not an OCC contract symbol"
        ))
    })?;
    let quantity = whole(qty)?;
    let found = resolve(broker, &chain, expiry, right, strike).await?;
    OptionExercise::new(
        broker.venue_account.clone(),
        taji_plugin::ids::mint("ref"),
        &found,
        quantity,
    )
    .map_err(BrokerageError::Unsupported)
}

/// `exercise_option` -> taken: `data.event` names the submitted exercise.
pub(super) fn exercise_ack(value: &Value) -> Result<(), BrokerageError> {
    const TOOL: &str = "exercise_option";
    let data = data_of(TOOL, value).map_err(place_failure)?;
    let event = data
        .get("event")
        .filter(|e| !e.is_null())
        .ok_or_else(|| BrokerageError::Provider(format!("{TOOL}: no event")))?;
    let state = field(TOOL, event, "state")?;
    log::info!(
        "robinhood-agentic exercise {} is {state}",
        field(TOOL, event, "id")?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> jiff::civil::Date {
        text.parse().expect("a date")
    }

    /// A one-leg row's leg states its `processed_quantity`; a spread's, counted
    /// in strategies, states none. A `failed` row reads as finished.
    #[test]
    fn a_one_leg_rows_leg_states_its_cumulative() {
        let leg = |strike: &str| {
            serde_json::json!({"expiration_date": "2026-12-18", "option_type": "call",
                "strike_price": strike, "side": "buy", "executions": [{"id": format!("X{strike}"),
                    "price": "1.10", "quantity": "1", "timestamp": "2026-11-19T15:00:00Z"}]})
        };
        let row = |legs: Vec<serde_json::Value>| {
            serde_json::json!({"id": "O", "state": "filled", "chain_symbol": "aapl",
                "quantity": "1", "processed_quantity": "1", "price": "1.10", "legs": legs})
        };
        assert_eq!(
            snapshot(&row(vec![leg("200.0")])).expect("decodes").legs[0].filled,
            Some(Decimal::ONE)
        );
        let spread = snapshot(&row(vec![leg("200.0"), leg("205.0")])).expect("decodes");
        assert!(spread.legs.iter().all(|l| l.filled.is_none()));
        let mut failed = row(vec![leg("200.0")]);
        failed["state"] = "failed".into();
        assert_eq!(snapshot(&failed).expect("decodes").state, "cancelled");
        failed["legs"][0]["executions"] = serde_json::json!([]);
        failed["processed_quantity"] = "0".into();
        assert_eq!(snapshot(&failed).expect("decodes").state, "rejected");
    }

    /// The spelling the fold reads back, both ways round.
    #[test]
    fn an_occ_symbol_round_trips_and_reads_padded() {
        let symbol = occ(
            "AAPL",
            date("2026-12-18"),
            OptionRight::Call,
            Decimal::from(150),
        );
        assert_eq!(symbol, "AAPL261218C00150000");
        assert_eq!(
            parse_occ(&symbol),
            Some((
                "AAPL".to_string(),
                date("2026-12-18"),
                OptionRight::Call,
                Decimal::from(150)
            ))
        );
        assert_eq!(
            parse_occ("SPXW  260918P05800500"),
            Some((
                "SPXW".to_string(),
                date("2026-09-18"),
                OptionRight::Put,
                Decimal::new(58005, 1)
            ))
        );
        assert_eq!(parse_occ("AAPL"), None);
        assert_eq!(chain_symbol("spx"), "SPX");
        assert_eq!(chain_symbol("spxw"), "SPXW");
        assert_eq!(chain_symbol("aapl"), "AAPL");
    }

    #[test]
    fn option_orders_reach_only_the_regular_and_overnight_sessions() {
        assert_eq!(
            hours_of(EquitySession::Regular).expect("regular"),
            OptionHours::Regular
        );
        assert_eq!(
            hours_of(EquitySession::H24).expect("24h"),
            OptionHours::RegularCurbOvernight
        );
        for session in [
            EquitySession::Extended,
            EquitySession::Pre,
            EquitySession::Post,
        ] {
            assert!(hours_of(session).is_err(), "{}", session.wire());
        }
    }

    #[test]
    fn contracts_are_whole() {
        assert_eq!(whole(Decimal::from(3)).expect("three"), 3);
        assert!(whole(Decimal::new(15, 1)).is_err());
        assert!(whole(Decimal::ZERO).is_err());
    }
}
