//! Neutral, asset-class-agnostic execution domain types — the read/return
//! shapes `ExecutionOps` (and the per-class `FuturesOps`/options adapters)
//! speak. A futures order is a 1-leg `OrderSnapshot`; a multi-leg option order
//! is an N-leg one. All money is `rust_decimal::Decimal`, all broker-opaque
//! identifiers are plain `String`. Every type derives Serialize + Deserialize
//! with `#[serde(deny_unknown_fields)]` (owned, journal-bound types: no silent
//! defaults) and is round-trip tested below.

use rust_decimal::Decimal;
use uuid::Uuid;

use crate::intent::{Instrument, Leg, NetPrice, PositionIntentEffect, Side, Tif};

/// Order-lifecycle snapshot for a (possibly multi-leg) order. Neutral over
/// asset class: options report N legs, a future reports exactly one.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderSnapshot {
    pub order_id: String,
    /// The venue's own id for the order (IB's perm id; elsewhere equal to
    /// `order_id`); `None` only until the venue has named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_id: Option<String>,
    /// The venue dedupe key the broker echoed back for this order — the
    /// ADAPTER-DECLARED value, whatever `ExecutionOps::expected_ref` stakes for
    /// the placing intent. It is NOT universally `intent_id`: one broker echoes
    /// `intent_id.to_string()`, another a prefixed form. Stadium's forgery guards and
    /// reconcile Phase A compare this against `expected_ref(intent)`, never against
    /// `intent_id` directly. `None` = the broker echoed no ref (not forgeable).
    pub ref_id: Option<String>,
    /// Broker-opaque lifecycle string (no premature neutral enum in the
    /// adapter — stadium owns the neutral state machine and maps there).
    ///
    /// **`stadium::reconcile::map_broker_terminal` is the SOLE legal parse site
    /// for this field.** One shared function serves every deployment, so a vendor wording
    /// drift is repaired in one place and every consumer sees the repair. A
    /// second parse anywhere -- an adapter, a UI, a supervisor -- is a second
    /// vocabulary that will disagree with the first under drift. Consumers
    /// wanting a typed state read [`crate::OrderState`], which the fold
    /// derives; they do not re-parse this string.
    ///
    /// The type stays `String` (not `OrderState`): venue adapters implement
    /// `ExecutionOps` against this shape, and retyping it would break them.
    pub state: String,
    /// Derived: `cancel_url` presence on RH.
    pub cancelable: bool,
    pub legs: Vec<LegState>,
    /// What was asked of the venue, as the venue reports it; `None` where the
    /// adapter cannot say (an mleg parent, a notional order).
    #[serde(default)]
    pub asked: Option<Asked>,
    /// The venue's words on a refusal, or the sim's on a fill, naming its
    /// price's source; `None` where it gave none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl OrderSnapshot {
    /// Itself, its [`why`](Self::why) [`crate::number::masked`].
    #[must_use]
    pub fn masked(mut self) -> Self {
        self.why = (self.why).map(|words| crate::number::masked(&words).into_owned());
        self
    }
}

/// The terms an order was placed on, as the VENUE reports them -- not as any
/// intent of ours stated them. Carried so a listed order this root never placed
/// can still be shown and reasoned about.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    pub symbol: String,
    pub side: Side,
    pub qty: Decimal,
    pub limit: Option<Decimal>,
    pub stop: Option<Decimal>,
    pub tif: Option<Tif>,
    /// The other orders of its venue group; empty on a plain order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group: Vec<GroupLink>,
    /// The algo working it, its strategy as [`crate::Algo::strategy`] spells
    /// it, where Taji has a word for the venue's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub algo: Option<String>,
    /// A vol order's volatility, a fraction, where the venue priced it so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volatility: Option<Decimal>,
    /// Whether an option order opens or closes, where the venue says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<PositionIntentEffect>,
    /// A multi-leg order's legs, where the venue states them; empty on a single instrument.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legs: Vec<Leg>,
    /// A multi-leg order's net, where the venue states it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<NetPrice>,
    /// The venue's reason it takes no modify of this order from this connection; `None` where it takes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<String>,
}

/// One link from an order to another of its group, in the venue's words:
/// `OSO` names a child, `OSP` the parent, `BRK`/`OCO` a sibling.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct GroupLink {
    /// The venue's word: `OSO` the linked order is a child, `OSP` the parent, `BRK` or `OCO` a sibling.
    pub relationship: String,
    /// The linked order's venue id.
    pub order_id: String,
}

/// A leg's part in its venue group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LegRole {
    Entry,
    Take,
    Stop,
}

/// A group's parent snapshot carries one leg per member, children included,
/// each with `role`, `order_id` and `state`, executions or none; a member with
/// no executions is an inert leg to every reader.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegState {
    /// Broker-opaque instrument identity: an options leg's `option_id`, or a
    /// futures contract symbol.
    pub instrument_id: String,
    pub side: Side,
    pub executions: Vec<Execution>,
    /// The member's part in its group; `None` off a group (a multi-leg option's leg).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<LegRole>,
    /// The venue id of the member order this leg is; `None` = the snapshot's own order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    /// That member's venue lifecycle string, `OrderSnapshot::state`'s words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// The index into the intent's declared `tranches` in a one-group-N-pairs shape;
    /// a listed group fills it on every member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tranche: Option<u32>,
    /// The price the member rests at: its stop, else its limit; `None` for a
    /// market member or a venue that does not say. A listed group fills it on
    /// every member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<Decimal>,
    /// A stop-limit member's limit; `None` for every other member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<Decimal>,
    /// The venue's cumulative executed quantity on the leg (FIX CumQty), where its
    /// order record states one, whether it lists the leg's fills as one running
    /// total or one execution each; `None` where it states none. Fills
    /// booked against the leg that no execution of the order carries may book
    /// only what it leaves after `executions`; the rest has been busted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filled: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Execution {
    pub price: Decimal,
    pub quantity: Decimal,
    /// Broker-opaque ISO string.
    pub timestamp: String,
    /// Journal dedupe key when present.
    pub execution_id: Option<String>,
    /// The venue's commission and fees on this execution, when it reports
    /// them per fill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fee: Option<Decimal>,
    /// Base units the venue withheld from the units this execution received
    /// (a crypto buy's fee taken in the asset). `quantity` stays gross; the
    /// position moves by `quantity - fee_in_kind`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fee_in_kind: Option<Decimal>,
    /// The first execution of the chain this one corrects (IB: the same id
    /// stem at a lower suffix); it stands in that execution's place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrects: Option<String>,
}

/// Per-instrument position (RH reports options positions leg-by-leg; futures
/// per contract). Signed magnitude; neutral over asset class.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstrumentPosition {
    /// Broker-opaque instrument identity (option leg `option_id` or futures
    /// contract).
    pub instrument_id: String,
    /// Signed: + long, - short.
    pub side_quantity: Decimal,
    /// The venue's average entry price, when the broker reports one.
    #[serde(default)]
    pub avg_entry_price: Option<Decimal>,
    /// The venue's current price on the instrument, when the broker reports one.
    #[serde(default)]
    pub current_price: Option<Decimal>,
}

/// One execution: the journal fold's row, the wire's, the protocol's, a
/// seat's pipe and a simulated `fill_list` row.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    /// The intent's.
    pub id: Uuid,
    pub instrument: Instrument,
    /// The composite member that executed; `None` off a composite (a plain
    /// order, a spread's leg, which `instrument` names).
    pub leg: Option<LegRef>,
    pub side: Side,
    pub qty: Decimal,
    pub price: Decimal,
    /// UTC seconds.
    pub at: i64,
    /// The venue's member order; `None` on a simulated fill.
    pub order_id: Option<String>,
    /// The venue's execution id; an execution is listed once per id. `null`
    /// on a simulated fill.
    pub execution_id: Option<String>,
    pub fee: Option<Decimal>,
    /// Base units the venue withheld from the units this execution received
    /// (a crypto buy's fee taken in the asset). `qty` stays gross; the position
    /// moves by `qty - fee_in_kind`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fee_in_kind: Option<Decimal>,
    /// What it booked against the average cost it met; `None` on a fill that
    /// opens or adds, or where the multiplier is not known.
    pub realized: Option<Decimal>,
    pub source: FillSource,
}

/// A composite member: its part and its tranche (`null` on a one-tranche
/// composite).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LegRef {
    pub role: LegRole,
    /// The index into the intent's declared tranches; `null` on a one-tranche composite.
    pub tranche: Option<u32>,
}

/// Who observed a fill: kept apart from the broker, which names the venue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum FillSource {
    /// The venue's own answer carried the execution.
    BrokerWire,
    /// Reconcile discovered it in the venue's order history (filled while down).
    ReconcilerDiscovery,
    /// A simulated fill.
    Replay,
}

/// A position: signed quantity, long positive.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub instrument: Instrument,
    pub qty: Decimal,
    /// What the open position cost, where known.
    pub basis: Option<Decimal>,
    /// The last price observed, where known.
    pub mark: Option<Decimal>,
}

/// A composite placed as one venue group per tranche, named and read back as
/// one order. The parent id is never sent
/// to the venue: it is the members' venue ids in tranche order, so `status`,
/// `cancel` and a tranche's `replace` reach every member without a lookup.
pub mod fan_out {
    use super::OrderSnapshot;

    const PREFIX: &str = "fan:";

    /// The parent's order id over its members' venue ids, in tranche order.
    #[must_use]
    pub fn parent_id(members: &[String]) -> String {
        format!("{PREFIX}{}", members.join(","))
    }

    /// The members' venue ids a parent id names; `None` for any other id.
    #[must_use]
    pub fn members(order_id: &str) -> Option<Vec<&str>> {
        order_id
            .strip_prefix(PREFIX)
            .map(|ids| ids.split(',').collect())
    }

    /// The dedupe key member `tranche` stakes: the composite's own, suffixed.
    #[must_use]
    pub fn member_ref(base: &str, tranche: usize) -> String {
        format!("{base}-{tranche}")
    }

    /// The composite's key and the tranche a member's key names. Three digits
    /// at most, so a UUID's last group (twelve) never reads as a tranche.
    #[must_use]
    pub fn member_of(member_ref: &str) -> Option<(&str, u32)> {
        let (base, tail) = member_ref.rsplit_once('-')?;
        (!tail.is_empty() && tail.len() <= 3 && tail.bytes().all(|b| b.is_ascii_digit()))
            .then(|| tail.parse().ok().map(|i| (base, i)))
            .flatten()
    }

    /// What a cancel of several orders answers, every one tried: `Ok` where each
    /// is, else the first failure. One that never left (`RateLimited`, `NotSent`)
    /// is unconfirmed beside one the venue was asked: alone it says nothing was.
    ///
    /// # Errors
    /// The first of `answers`' own.
    pub fn cancelled(
        answers: Vec<Result<(), crate::BrokerageError>>,
    ) -> Result<(), crate::BrokerageError> {
        use crate::BrokerageError as E;
        let unsent = |e: &E| matches!(e, E::RateLimited { .. } | E::NotSent(_));
        let asked = (answers.iter()).any(|a| a.as_ref().map_or_else(|e| !unsent(e), |()| true));
        let first = answers.into_iter().find_map(Result::err);
        Err(match first {
            None => return Ok(()),
            Some(e) if asked && unsent(&e) => E::AckedUnconfirmed(format!(
                "some of its orders were asked cancelled, not all: {e}"
            )),
            Some(e) => e,
        })
    }

    /// A terminal word of the shared vocabulary `stadium::reconcile::map_broker_terminal` reads.
    fn done(state: &str) -> bool {
        matches!(
            state,
            "filled" | "canceled" | "cancelled" | "rejected" | "expired" | "terminal_partial"
        )
    }

    /// The parent over its members, in tranche order: member `i`'s legs carry
    /// `tranche: Some(i)` and its own leg its `order_id` and `state`, so
    /// `terminal_of` waits on every member. The parent's state is derived from
    /// the members' words, never stored: every one `filled` reads `filled`;
    /// every one done reads their word, `terminal_partial` when they differ
    /// and one executed; else the first working member's word.
    #[must_use]
    pub fn fan_in(
        order_id: String,
        ref_id: Option<String>,
        members: Vec<OrderSnapshot>,
    ) -> OrderSnapshot {
        let state = if members.iter().all(|m| m.state == "filled") {
            "filled".to_string()
        } else if members.iter().all(|m| done(&m.state)) {
            let first = &members[0].state;
            if members.iter().all(|m| &m.state == first) {
                first.clone()
            } else if members
                .iter()
                .any(|m| matches!(m.state.as_str(), "filled" | "terminal_partial"))
            {
                "terminal_partial".to_string()
            } else {
                first.clone()
            }
        } else {
            members
                .iter()
                .find(|m| !done(&m.state))
                .map(|m| m.state.clone())
                .unwrap_or_default()
        };
        let asked = members.first().and_then(|m| m.asked.clone()).map(|mut a| {
            a.qty = members
                .iter()
                .filter_map(|m| m.asked.as_ref())
                .map(|a| a.qty)
                .sum();
            a
        });
        let cancelable = members.iter().any(|m| m.cancelable);
        let legs = members
            .into_iter()
            .enumerate()
            .flat_map(|(i, m)| {
                let (id, word) = (m.order_id, m.state);
                m.legs.into_iter().map(move |mut leg| {
                    if leg.order_id.is_none() {
                        leg.order_id = Some(id.clone());
                        leg.state = Some(word.clone());
                    }
                    leg.tranche = Some(i as u32);
                    leg
                })
            })
            .collect();
        OrderSnapshot {
            native_id: Some(order_id.clone()),
            order_id,
            ref_id,
            state,
            cancelable,
            legs,
            asked,
            why: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn round_trip_assert_eq<T>(value_owner: &T)
    where
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let value = serde_json::to_value(value_owner).unwrap();
        let back: T = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(&back, value_owner);
        assert_eq!(serde_json::to_value(&back).unwrap(), value);
    }

    #[test]
    fn round_trips_instrument_position() {
        let pos = InstrumentPosition {
            instrument_id: "opt-1".to_string(),
            side_quantity: Decimal::new(-1, 0),
            avg_entry_price: None,
            current_price: None,
        };
        round_trip_assert_eq(&pos);
    }

    #[test]
    fn a_fill_and_a_position_round_trip() {
        let fill = |leg| Fill {
            id: Uuid::from_u128(1),
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            leg,
            side: Side::Sell,
            qty: Decimal::ONE,
            price: Decimal::from_str("101.25").unwrap(),
            at: 1_788_465_300,
            order_id: Some("o-1".into()),
            execution_id: Some("x-1".into()),
            fee: None,
            fee_in_kind: None,
            realized: Some(Decimal::from(4)),
            source: FillSource::BrokerWire,
        };
        let plain = fill(None);
        round_trip_assert_eq(&plain);
        assert_eq!(
            serde_json::to_value(&plain).unwrap()["leg"],
            serde_json::Value::Null
        );
        let take = fill(Some(LegRef {
            role: LegRole::Take,
            tranche: Some(1),
        }));
        round_trip_assert_eq(&take);
        let json = serde_json::to_value(&take).unwrap();
        assert_eq!(
            json["leg"],
            serde_json::json!({"role": "take", "tranche": 1})
        );
        assert_eq!(
            (json["qty"].clone(), json["realized"].clone()),
            ("1".into(), "4".into())
        );
        round_trip_assert_eq(&Position {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            qty: Decimal::from(-3),
            basis: Some(Decimal::from_str("99.5").unwrap()),
            mark: None,
        });
    }

    #[test]
    fn round_trips_single_leg_future_snapshot() {
        let snap = OrderSnapshot {
            native_id: None,
            order_id: "sim-ord-1".to_string(),
            ref_id: Some("ref-1".to_string()),
            state: "filled".to_string(),
            cancelable: false,
            legs: vec![LegState {
                instrument_id: "MNQZ6".to_string(),
                side: Side::Buy,
                executions: vec![Execution {
                    corrects: None,
                    price: Decimal::from_str("21000.25").unwrap(),
                    quantity: Decimal::ONE,
                    timestamp: "2026-07-06T14:31:00Z".to_string(),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: Some("exec-fut-1".to_string()),
                }],
                role: None,
                order_id: None,
                state: None,
                tranche: None,
                price: None,
                filled: None,
                limit: None,
            }],
            asked: None,
            why: None,
        };
        round_trip_assert_eq(&snap);
    }

    #[test]
    fn deny_unknown_fields_rejects_extra_field_on_instrument_position() {
        let mut value = serde_json::to_value(InstrumentPosition {
            instrument_id: "opt-1".to_string(),
            side_quantity: Decimal::ONE,
            avg_entry_price: None,
            current_price: None,
        })
        .unwrap();
        value["bogus_extra_field"] = serde_json::json!(true);
        let err = serde_json::from_value::<InstrumentPosition>(value).unwrap_err();
        assert!(
            err.to_string().contains("bogus_extra_field")
                || err.to_string().contains("unknown field")
        );
    }

    /// A hand-built 4-leg condor `OrderSnapshot` (1 execution per leg)
    /// serializes to a stable, inline "golden" shape — a diff here is a
    /// breaking change to the journal/adapter contract.
    #[test]
    fn order_snapshot_condor_serializes_stably() {
        let leg =
            |instrument_id: &str, side: Side, price: &str, qty: &str, exec_id: &str| LegState {
                instrument_id: instrument_id.to_string(),
                side,
                executions: vec![Execution {
                    corrects: None,
                    price: Decimal::from_str(price).unwrap(),
                    quantity: Decimal::from_str(qty).unwrap(),
                    timestamp: "2026-07-06T14:31:00Z".to_string(),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: Some(exec_id.to_string()),
                }],
                role: None,
                order_id: None,
                state: None,
                tranche: None,
                price: None,
                filled: None,
                limit: None,
            };
        let snap = OrderSnapshot {
            native_id: None,
            order_id: "ord-1".to_string(),
            ref_id: Some("ref-1".to_string()),
            state: "confirmed".to_string(),
            cancelable: true,
            legs: vec![
                leg("opt-p2", Side::Sell, "0.20", "1", "exec-p2"),
                leg("opt-p1", Side::Buy, "0.05", "1", "exec-p1"),
                leg("opt-c1", Side::Sell, "0.15", "1", "exec-c1"),
                leg("opt-c2", Side::Buy, "0.03", "1", "exec-c2"),
            ],
            asked: None,
            why: None,
        };

        let value = serde_json::to_value(&snap).unwrap();
        let leg_json = |instrument_id: &str, side: &str, price: &str, exec_id: &str| {
            serde_json::json!({
                "instrument_id": instrument_id,
                "side": side,
                "executions": [{
                    "price": price,
                    "quantity": "1",
                    "timestamp": "2026-07-06T14:31:00Z",
                    "execution_id": exec_id,
                }],
            })
        };
        let golden = serde_json::json!({
            "order_id": "ord-1",
            "ref_id": "ref-1",
            "state": "confirmed",
            "cancelable": true,
            "legs": [
                leg_json("opt-p2", "Sell", "0.20", "exec-p2"),
                leg_json("opt-p1", "Buy", "0.05", "exec-p1"),
                leg_json("opt-c1", "Sell", "0.15", "exec-c1"),
                leg_json("opt-c2", "Buy", "0.03", "exec-c2"),
            ],
            // An option combo has no single asked shape, so it writes null.
            "asked": serde_json::Value::Null,
        });
        assert_eq!(value, golden, "wire shape must stay stable");

        let round: OrderSnapshot = serde_json::from_value(value).unwrap();
        assert_eq!(round, snap);
    }

    /// The equity shape the venue-held row is built from round-trips whole.
    #[test]
    fn round_trips_a_snapshot_carrying_what_was_asked() {
        let snap = OrderSnapshot {
            native_id: None,
            order_id: "order-a1".to_string(),
            ref_id: None,
            state: "accepted".to_string(),
            cancelable: true,
            legs: vec![LegState {
                instrument_id: "AAPL".to_string(),
                side: Side::Buy,
                executions: vec![],
                role: None,
                order_id: None,
                state: None,
                tranche: None,
                price: None,
                filled: None,
                limit: None,
            }],
            asked: Some(Asked {
                symbol: "AAPL".to_string(),
                side: Side::Buy,
                qty: Decimal::ONE,
                limit: Some(Decimal::from_str("100").unwrap()),
                stop: None,
                tif: Some(Tif::Gtc),
                group: Vec::new(),
                algo: None,
                volatility: None,
                effect: None,
                legs: Vec::new(),
                net: None,
                fixed: None,
            }),
            why: None,
        };
        round_trip_assert_eq(&snap);
    }

    /// Every snapshot written before `asked` existed -- journal rows, captured
    /// fixtures -- must still read.
    #[test]
    fn a_snapshot_written_before_asked_still_reads() {
        let before = serde_json::json!({
            "order_id": "ord-1",
            "ref_id": "ref-1",
            "state": "confirmed",
            "cancelable": true,
            "legs": [],
        });
        let snap: OrderSnapshot = serde_json::from_value(before).unwrap();
        assert_eq!(snap.asked, None);
    }

    fn member(id: &str, state: &str, child: &str) -> OrderSnapshot {
        let leg = |role, order_id: Option<&str>, state: Option<&str>| LegState {
            instrument_id: "AAPL".to_string(),
            side: Side::Buy,
            executions: Vec::new(),
            role: Some(role),
            order_id: order_id.map(str::to_string),
            state: state.map(str::to_string),
            tranche: None,
            price: None,
            filled: None,
            limit: None,
        };
        OrderSnapshot {
            order_id: id.to_string(),
            native_id: Some(id.to_string()),
            ref_id: None,
            state: state.to_string(),
            cancelable: true,
            legs: vec![
                leg(LegRole::Entry, None, None),
                leg(LegRole::Take, Some(&format!("{id}-tp")), Some(child)),
            ],
            asked: None,
            why: None,
        }
    }

    #[test]
    fn a_member_ref_names_its_tranche_and_a_uuid_does_not() {
        assert_eq!(
            fan_out::member_of(&fan_out::member_ref("taji-abc", 2)),
            Some(("taji-abc", 2))
        );
        assert_eq!(
            fan_out::member_of("taji-0198f6c1-1111-7abc-8def-012345678901"),
            None
        );
        let id = fan_out::parent_id(&["a".to_string(), "b".to_string()]);
        assert_eq!(fan_out::members(&id), Some(vec!["a", "b"]));
        assert_eq!(fan_out::members("a"), None);
    }

    #[test]
    fn a_groups_cancel_is_unsent_only_where_no_order_of_it_was_asked() {
        use crate::BrokerageError as E;
        let limited = || E::RateLimited { retry_after_ms: 1 };
        assert!(fan_out::cancelled(vec![Ok(()), Ok(())]).is_ok());
        let none = fan_out::cancelled(vec![Err(limited()), Err(limited())]);
        assert!(matches!(none, Err(E::RateLimited { .. })), "{none:?}");
        let part = fan_out::cancelled(vec![Ok(()), Err(limited())]);
        assert!(matches!(part, Err(E::AckedUnconfirmed(_))), "{part:?}");
        let lost = || E::Network("timed out".into());
        for beside in [Ok(()), Err(lost())] {
            let half = fan_out::cancelled(vec![Err(E::NotSent("refused".into())), beside]);
            assert!(matches!(half, Err(E::AckedUnconfirmed(_))), "{half:?}");
        }
        let refused = fan_out::cancelled(vec![Err(E::NotFound("a".into())), Ok(())]);
        assert!(matches!(refused, Err(E::NotFound(_))), "{refused:?}");
    }

    #[test]
    fn a_fanned_out_parent_reads_its_members() {
        let parent = |states: &[&str]| {
            let members = states
                .iter()
                .enumerate()
                .map(|(i, s)| member(&format!("m{i}"), s, "new"))
                .collect();
            fan_out::fan_in("fan:m0,m1".into(), None, members)
        };
        assert_eq!(parent(&["filled", "filled"]).state, "filled");
        assert_eq!(parent(&["canceled", "canceled"]).state, "canceled");
        assert_eq!(parent(&["filled", "canceled"]).state, "terminal_partial");
        assert_eq!(parent(&["filled", "new"]).state, "new");
        let p = parent(&["filled", "new"]);
        let tranches: Vec<_> = p
            .legs
            .iter()
            .map(|l| (l.tranche, l.order_id.clone()))
            .collect();
        assert_eq!(
            tranches,
            [
                (Some(0), Some("m0".to_string())),
                (Some(0), Some("m0-tp".to_string())),
                (Some(1), Some("m1".to_string())),
                (Some(1), Some("m1-tp".to_string())),
            ]
        );
        assert_eq!(p.legs[0].state.as_deref(), Some("filled"));
    }
}
