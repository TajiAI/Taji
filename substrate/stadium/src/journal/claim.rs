//! Global ownership: one seat owns a claim key across every account of a venue. The
//! journal runs these two functions inside `append_money_reporting` for every `Seat`
//! `IntentReceived`, under the journal mutex.

use crate::event::{Event, EventKind, index_keys};
use crate::projection::Projections;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Proceed,
    Takeover,
    Conflict {
        owner: Option<String>,
    },
    Contradiction {
        row_owner: String,
        fold_owner: String,
    },
}

/// The rows the claim fold reads for `claim_key`: every row whose `ref_intent_id` is an
/// `IntentReceived` carrying the key (that row included), plus every `PositionAdjusted` in a
/// stream holding such an intent. `PositionAdjusted` is selected by stream
/// because an option leg's claim key is fill-time attribution, not on the row.
pub fn select(rows: &[Event], claim_key: &str) -> Vec<Event> {
    let mut intents = BTreeSet::new();
    let mut streams = BTreeSet::new();
    for e in rows {
        if let EventKind::IntentReceived { intent } = &e.kind
            && index_keys(&e.kind)
                .claim_keys
                .iter()
                .any(|k| k == claim_key)
        {
            intents.insert(intent.intent_id);
            streams.insert(e.stream_id.as_str());
        }
    }
    rows.iter()
        .filter(|e| match &e.kind {
            EventKind::PositionAdjusted { .. } => streams.contains(e.stream_id.as_str()),
            k => index_keys(k)
                .ref_intent_id
                .is_some_and(|iid| intents.contains(&iid)),
        })
        .cloned()
        .collect()
}

/// Pure. `row_owner` is `None` when this transaction inserted the row (no prior claim).
/// Rules, first match wins, `fold = Projections::from_events(slice)`, streams = sorted distinct
/// `stream_id`s of `slice`:
///  1. row_owner == Some(me)                                            -> Proceed
///  2. row_owner == Some(other) && fold.owner_of(account, key) == Some(me) -> Contradiction
///  3. any stream s: fold.owner_of(s, key) == Some(o), o != me          -> Conflict { Some(o) }
///  4. any stream s: owner None && fold.any_nonzero_on_claim_key(s, key) -> Conflict { None }
///  5. row_owner None -> Proceed; Some(_) -> Takeover
pub fn decide(
    me: &str,
    account: &str,
    claim_key: &str,
    row_owner: Option<&str>,
    slice: &[Event],
) -> Decision {
    if row_owner == Some(me) {
        return Decision::Proceed;
    }
    let fold = Projections::from_events(slice);
    if let Some(row) = row_owner
        && fold.owner_of(account, claim_key) == Some(me)
    {
        return Decision::Contradiction {
            row_owner: row.to_string(),
            fold_owner: me.to_string(),
        };
    }
    let streams: BTreeSet<&str> = slice.iter().map(|e| e.stream_id.as_str()).collect();
    for s in &streams {
        if let Some(o) = fold.owner_of(s, claim_key)
            && o != me
        {
            return Decision::Conflict {
                owner: Some(o.to_string()),
            };
        }
    }
    for s in &streams {
        if fold.owner_of(s, claim_key).is_none() && fold.any_nonzero_on_claim_key(s, claim_key) {
            return Decision::Conflict { owner: None };
        }
    }
    match row_owner {
        None => Decision::Proceed,
        Some(_) => Decision::Takeover,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{AdjustmentBody, EventId, TerminalSource};
    use rust_decimal::Decimal;
    use taji_brokerage::EquitySession;
    use taji_brokerage::FillSource;
    use taji_brokerage::intent::{
        Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif,
    };
    use uuid::Uuid;

    const ALPHA: &str = "seat:alpha";
    const BETA: &str = "seat:beta";

    fn ev(id: i64, stream: &str, kind: EventKind) -> Event {
        Event {
            id: EventId(id),
            stream_id: stream.into(),
            ts: "2026-07-06T14:30:00Z".parse().unwrap(),
            committed_at: "2026-07-06T14:30:00Z".parse().unwrap(),
            kind,
        }
    }

    fn intent(source: OrderSource, account: &str, symbol: &str) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: account.into(),
            source,
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.into(),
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
            },
        }
    }

    fn seat(id: &str) -> OrderSource {
        OrderSource::Seat(id.into())
    }

    fn fill(iid: Uuid, symbol: &str, exec: &str) -> EventKind {
        EventKind::LegFilled {
            intent_id: iid,
            broker: "sim".into(),
            order_id: "o".into(),
            instrument_id: symbol.into(),
            side: Side::Buy,
            price: Decimal::new(500, 0),
            quantity: Decimal::ONE,
            fee: None,
            fee_in_kind: None,
            execution_id: exec.into(),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        }
    }

    /// An intent on `symbol` in `account`, filled 1 and left live (never terminated).
    fn holding(id0: i64, source: OrderSource, account: &str, symbol: &str) -> Vec<Event> {
        let i = intent(source, account, symbol);
        let iid = i.intent_id;
        vec![
            ev(id0, account, EventKind::IntentReceived { intent: i }),
            ev(id0 + 1, account, fill(iid, symbol, &format!("x{id0}"))),
        ]
    }

    #[test]
    fn rule_1_the_row_owner_proceeds_without_folding() {
        let slice = holding(1, seat("beta"), "B", "MNQ");
        assert_eq!(
            decide(ALPHA, "A", "MNQ", Some(ALPHA), &slice),
            Decision::Proceed
        );
    }

    #[test]
    fn rule_2_a_row_naming_another_while_my_fold_names_me_is_a_contradiction() {
        let slice = holding(1, seat("alpha"), "A", "MNQ");
        assert_eq!(
            decide(ALPHA, "A", "MNQ", Some(BETA), &slice),
            Decision::Contradiction {
                row_owner: BETA.into(),
                fold_owner: ALPHA.into(),
            }
        );
    }

    #[test]
    fn rule_3_another_seat_owning_it_in_any_account_conflicts() {
        let slice = holding(1, seat("beta"), "B", "MNQ");
        assert_eq!(
            decide(ALPHA, "A", "MNQ", None, &slice),
            Decision::Conflict {
                owner: Some(BETA.into())
            }
        );
    }

    #[test]
    fn rule_4_an_unowned_position_in_any_account_conflicts() {
        let slice = holding(1, OrderSource::Human, "B", "MNQ");
        assert_eq!(
            decide(ALPHA, "A", "MNQ", None, &slice),
            Decision::Conflict { owner: None }
        );
    }

    #[test]
    fn rule_5_a_released_key_is_taken_over_and_a_fresh_one_proceeds() {
        let i = intent(seat("beta"), "B", "MNQ");
        let iid = i.intent_id;
        let released = vec![
            ev(1, "B", EventKind::IntentReceived { intent: i }),
            ev(
                2,
                "B",
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "o".into(),
                    state: crate::event::TerminalState::Canceled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ),
        ];
        assert_eq!(
            decide(ALPHA, "A", "MNQ", Some(BETA), &released),
            Decision::Takeover
        );
        assert_eq!(decide(ALPHA, "A", "MNQ", None, &[]), Decision::Proceed);
    }

    #[test]
    fn rule_5_me_owning_it_in_another_account_proceeds() {
        let slice = holding(1, seat("alpha"), "A", "MNQ");
        assert_eq!(decide(ALPHA, "B", "MNQ", None, &slice), Decision::Proceed);
    }

    #[test]
    fn select_takes_the_key_s_intent_rows_and_its_streams_adjustments_only() {
        let mine = intent(seat("alpha"), "A", "MNQ");
        let other = intent(seat("beta"), "B", "NQ");
        let (m, o) = (mine.intent_id, other.intent_id);
        let adjusted = |id: &str| EventKind::PositionAdjusted {
            source: TerminalSource::HumanReported,
            reason: "t".into(),
            adjustment_id: format!("adopt:{id}:0"),
            body: AdjustmentBody::LegOffset {
                instrument_id: "MNQ".into(),
                instrument: taji_brokerage::intent::Instrument::of_symbol("MNQ").unwrap(),
                quantity_delta: Decimal::ONE,
            },
        };
        let rows = vec![
            ev(1, "A", EventKind::IntentReceived { intent: mine }),
            ev(2, "B", EventKind::IntentReceived { intent: other }),
            ev(
                3,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: m,
                    broker: "sim".into(),
                    order_id: "o".into(),
                },
            ),
            ev(4, "A", fill(m, "MNQ", "x1")),
            ev(5, "B", fill(o, "NQ", "x2")),
            ev(
                6,
                "A",
                EventKind::OrderTerminated {
                    intent_id: m,
                    order_id: "o".into(),
                    state: crate::event::TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ),
            ev(7, "A", adjusted("a")),
            ev(8, "B", adjusted("b")),
        ];
        let ids: Vec<i64> = select(&rows, "MNQ").iter().map(|e| e.id.0).collect();
        assert_eq!(ids, vec![1, 3, 4, 6, 7]);
    }
}
