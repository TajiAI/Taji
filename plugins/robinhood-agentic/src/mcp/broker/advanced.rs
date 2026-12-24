//! Equity OCO pairs (`place_advanced_order`): a take-profit limit and a
//! stop-market stop-loss over a held position, a fill of one cancelling the
//! other, regular hours only. The venue attaches no pair to an entry, so the
//! intent placed here is exit-only: an OCO over shares held, or a bracket's
//! pair, which the kernel seats once its entry is done
//! ([`super::robinhood_agentic_protection`]).
//!
//! `get_advanced_orders` answers `data.advanced_orders[]`: a group's `id`,
//! `state` (`new`, `confirmed`, `cancelled` measured), `ref_id` (the venue's own,
//! not the one sent) and `advanced_order_links[]`, each `{order_id, is_primary,
//! order}` with `order` the leg's equity row (measured 2026-11-20).

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::intent::Instrument;
use taji_plugin::vendor::brokerage::{
    Asked, BrokerageError, EquitySession, LegRole, LegState, OrderIntent, OrderKind, OrderSnapshot,
};

use super::{
    BROKER_ID, WORKING_STATES, book_word, check_equity_effect, decimal, equity_side, field,
    filled_of, read_failure, terminal_word, venue_tif,
};
use crate::mcp::calls::{
    AccountRef, OcoOrder, RawOrder, data_of, maybe_text, next_of, order_row, rows_of,
};

const TOOL: &str = "get_advanced_orders";

/// The exit-only intent -> the venue's OCO and the snapshot of what it asks.
/// Every refusal is one of the tool's own rules, checked before anything leaves.
pub(super) fn order(
    account: &AccountRef,
    intent: &OrderIntent,
) -> Result<(OcoOrder, OrderSnapshot), BrokerageError> {
    let OrderKind::Order {
        instrument: Instrument::Equity { symbol },
        side,
        qty,
        entry: None,
        exits,
        tif,
        session,
        effect,
        ..
    } = &intent.kind
    else {
        return Err(BrokerageError::Unsupported(format!(
            "robinhood-agentic: {:?} is not an equity OCO",
            intent.kind
        )));
    };
    check_equity_effect(*side, *effect)?;
    let [exit] = exits.as_slice() else {
        return Err(BrokerageError::unsent(
            BROKER_ID,
            "more than one OCO per order",
        ));
    };
    let Some(take) = exit.take else {
        return Err(BrokerageError::unsent(
            BROKER_ID,
            "an OCO without take_profit_limit_price",
        ));
    };
    if exit.stop.limit.is_some() || exit.stop.adjust.is_some() {
        return Err(BrokerageError::unsent(
            BROKER_ID,
            "a stop-loss other than stop-market (stop_loss_stop_price)",
        ));
    }
    if !exit.oca.is_cancel() {
        return Err(BrokerageError::unsent(
            BROKER_ID,
            &format!("oca {}", exit.oca.wire()),
        ));
    }
    if *session != EquitySession::Regular {
        return Err(BrokerageError::unsent(
            BROKER_ID,
            &format!(
                "an OCO in {} (market_hours regular_hours only)",
                session.wire()
            ),
        ));
    }
    let order = OcoOrder::new(
        account.clone(),
        intent.intent_id,
        symbol,
        equity_side(*side),
        *qty,
        take,
        exit.stop.price,
        venue_tif(*tif)?,
    )
    .map_err(|e| BrokerageError::Unsupported(format!("robinhood-agentic: {e}")))?;
    let symbol = symbol.trim().to_uppercase();
    let leg = |role, price| LegState {
        instrument_id: symbol.clone(),
        side: *side,
        executions: Vec::new(),
        role: Some(role),
        order_id: None,
        state: None,
        tranche: None,
        price: Some(price),
        filled: None,
        limit: None,
    };
    let snapshot = OrderSnapshot {
        order_id: String::new(),
        native_id: None,
        ref_id: None,
        asked: Some(Asked {
            symbol: symbol.clone(),
            side: *side,
            qty: *qty,
            limit: Some(take),
            stop: Some(exit.stop.price),
            tif: Some(*tif),
            group: Vec::new(),
            algo: None,
            volatility: None,
            effect: None,
            legs: Vec::new(),
            net: None,
            fixed: None,
        }),
        cancelable: false,
        state: String::new(),
        legs: vec![
            leg(LegRole::Take, take),
            leg(LegRole::Stop, exit.stop.price),
        ],
        why: None,
    };
    Ok((order, snapshot))
}

/// One contingency group off `get_advanced_orders`, its legs not yet joined.
#[derive(Debug)]
pub(super) struct Group {
    id: String,
    state: Option<String>,
    links: Vec<Link>,
}

/// An `advanced_order_links[]` entry: its equity order hydrated, or its id alone
/// (the tool's guide: "when only order_id is present, fetch it via
/// get_equity_orders").
#[derive(Debug)]
enum Link {
    Order(Box<RawOrder>),
    Id(String),
}

impl Group {
    /// Every leg's equity order id, hydrated or not.
    pub(super) fn leg_ids(&self) -> impl Iterator<Item = &str> {
        self.links.iter().map(|link| match link {
            Link::Order(row) => row.order_id.as_str(),
            Link::Id(id) => id.as_str(),
        })
    }

    /// The legs the group names by id alone.
    pub(super) fn unhydrated(&self) -> impl Iterator<Item = &str> {
        self.links.iter().filter_map(|link| match link {
            Link::Id(id) => Some(id.as_str()),
            Link::Order(_) => None,
        })
    }

    /// The snapshot under the group's own id: a leg per equity order, each
    /// with its fills, an id-only leg taken from `equity` by its id.
    pub(super) fn snapshot(&self, equity: &[RawOrder]) -> Result<OrderSnapshot, BrokerageError> {
        let mut legs = Vec::with_capacity(self.links.len());
        let mut asked: Option<Asked> = None;
        let mut filled = Decimal::ZERO;
        for link in &self.links {
            let raw = match link {
                Link::Order(row) => row,
                Link::Id(id) => equity
                    .iter()
                    .find(|row| row.order_id == *id)
                    .ok_or_else(|| {
                        BrokerageError::Provider(format!(
                            "{TOOL}: group {} names leg {id}, which get_equity_orders did not list",
                            self.id
                        ))
                    })?,
            };
            // The stop-loss is the leg stating a stop; the take-profit, a limit.
            let stop = raw
                .stop_price
                .as_deref()
                .map(|px| decimal(px, "stop_price"))
                .transpose()?;
            let limit = raw
                .price
                .as_deref()
                .map(|px| decimal(px, "price"))
                .transpose()?;
            let one = super::snapshot(raw)?;
            let leg_filled = filled_of(raw)?.unwrap_or_default();
            filled += leg_filled;
            if let Some(leg_asked) = one.asked {
                let asked = asked.get_or_insert(leg_asked);
                match stop {
                    Some(px) => asked.stop = Some(px),
                    None => asked.limit = limit,
                }
            }
            legs.extend(one.legs.into_iter().map(|leg| LegState {
                role: Some(if stop.is_some() {
                    LegRole::Stop
                } else {
                    LegRole::Take
                }),
                order_id: Some(raw.order_id.clone()),
                state: Some(book_word(&raw.state, leg_filled > Decimal::ZERO).to_string()),
                price: stop.or(limit),
                ..leg
            }));
        }
        // The group's own word where it is one the books use; the legs decide
        // the fills either way, since the group row states no quantity filled.
        let state = match self.state.as_deref() {
            Some(word) if WORKING_STATES.contains(&word) || TERMINAL_STATES.contains(&word) => {
                book_word(word, filled > Decimal::ZERO).to_string()
            }
            _ => state_of(&legs),
        };
        let listed = legs.iter().any(|leg| !leg.executions.is_empty());
        let state = terminal_word(
            &self.id,
            &state,
            filled,
            asked.as_ref().map(|a| a.qty),
            listed,
        )?;
        let working = |word: &str| WORKING_STATES.contains(&word);
        Ok(OrderSnapshot {
            native_id: Some(self.id.clone()),
            order_id: self.id.clone(),
            // The group row echoes the venue's own `ref_id`, never the one sent.
            ref_id: None,
            asked,
            cancelable: working(&state)
                || legs
                    .iter()
                    .any(|leg| leg.state.as_deref().is_some_and(working)),
            state,
            legs,
            why: None,
        })
    }
}

/// The venue's words for an order it is done with, on the equity book.
const TERMINAL_STATES: &[&str] = &["filled", "cancelled", "rejected", "failed", "expired"];

/// One `get_advanced_orders` page -> its groups and the cursor after it
/// (`data.advanced_orders`, `data.next`, measured 2026-11-19).
pub(super) fn groups(value: &Value) -> Result<(Vec<Group>, Option<String>), BrokerageError> {
    let data = data_of(TOOL, value).map_err(read_failure)?;
    let groups = rows_of(TOOL, &data, "advanced_orders")
        .map_err(read_failure)?
        .iter()
        .map(group)
        .collect::<Result<Vec<_>, _>>()?;
    Ok((groups, next_of(&data)))
}

fn group(row: &Value) -> Result<Group, BrokerageError> {
    let links = row
        .get("advanced_order_links")
        .and_then(Value::as_array)
        .ok_or_else(|| BrokerageError::Provider(format!("{TOOL}: no advanced_order_links")))?
        .iter()
        .map(
            |link| match link.get("order").filter(|order| !order.is_null()) {
                Some(order) => Ok(Link::Order(Box::new(
                    order_row(TOOL, order).map_err(read_failure)?,
                ))),
                None => Ok(Link::Id(field(TOOL, link, "order_id")?)),
            },
        )
        .collect::<Result<Vec<_>, BrokerageError>>()?;
    Ok(Group {
        id: field(TOOL, row, "id")?,
        state: maybe_text(row, "state"),
        links,
    })
}

/// The pair's state off its legs', where the group states none the books use:
/// a filled leg fills the pair (its sibling is the venue's to cancel); else a
/// working leg's word, one that has printed first; else `cancelled` when every
/// leg is, or the first other leg's word.
fn state_of(legs: &[LegState]) -> String {
    let word = |leg: &LegState| leg.state.clone().unwrap_or_default();
    if legs.iter().any(|leg| word(leg) == "filled") {
        return "filled".to_string();
    }
    let working = legs
        .iter()
        .filter(|leg| WORKING_STATES.contains(&word(leg).as_str()));
    if let Some(leg) = working.max_by_key(|leg| {
        leg.executions
            .iter()
            .map(|fill| fill.quantity)
            .sum::<Decimal>()
    }) {
        return word(leg);
    }
    legs.iter()
        .map(word)
        .find(|state| state != "cancelled")
        .unwrap_or_else(|| "cancelled".to_string())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;
    use taji_plugin::vendor::brokerage::intent::{OcaMode, Stop, Tranche};
    use taji_plugin::vendor::brokerage::{OrderSource, Side, Tif};

    fn account() -> AccountRef {
        AccountRef::new("RH1EXAMPLE01").expect("a fake number")
    }

    fn px(text: &str) -> Decimal {
        text.parse().expect("a decimal")
    }

    /// A 10-share AAPL sell OCO over a long: take 120, stop 90, gtc, regular.
    pub(in crate::mcp::broker) fn sell_oco() -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "robinhood_live_999000008".to_string(),
            source: OrderSource::Agent("claude".to_string()),
            ref_price: px("100"),
            ref_price_asof: "2026-09-22T14:30:00Z".parse().expect("an instant"),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AAPL".to_string(),
                },
                side: Side::Sell,
                qty: px("10"),
                entry: None,
                exits: vec![Tranche {
                    qty: px("10"),
                    take: Some(px("120")),
                    stop: Stop {
                        price: px("90"),
                        limit: None,
                        adjust: None,
                    },
                    oca: OcaMode::CancelWithBlock,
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

    /// `sell_oco` with `edit` applied to its order.
    fn edited(edit: impl FnOnce(&mut OrderKind)) -> OrderIntent {
        let mut intent = sell_oco();
        edit(&mut intent.kind);
        intent
    }

    fn exit_of(kind: &mut OrderKind) -> &mut Tranche {
        let OrderKind::Order { exits, .. } = kind else {
            unreachable!("an order")
        };
        &mut exits[0]
    }

    /// The seat the kernel places once an entry is done
    /// ([`OrderKind::protected_exit`], GTC over the filled shares) is the
    /// venue's OCO as it stands, argument for argument.
    #[test]
    fn the_kernels_seat_shape_is_the_venues_oco() {
        let mut intent = sell_oco();
        intent.intent_id = "01900000-0000-7000-8000-000000000001"
            .parse()
            .expect("an id");
        intent.kind = OrderKind::protected_exit(
            "AAPL",
            Side::Sell,
            Tif::Gtc,
            Tranche {
                qty: px("10"),
                take: Some(px("120")),
                stop: Stop {
                    price: px("90"),
                    limit: None,
                    adjust: None,
                },
                oca: OcaMode::default(),
            },
        )
        .expect("an equity seat");
        let (oco, _) = order(&account(), &intent).expect("the venue's OCO");
        let call = crate::mcp::calls::OrderCall::PlaceAdvanced(Box::new(oco));
        assert_eq!(call.tool_name(), "place_advanced_order");
        assert_eq!(call.arguments().to_string(), SEAT_ARGUMENTS);
    }

    /// [`the_kernels_seat_shape_is_the_venues_oco`]'s `place_advanced_order`
    /// arguments, byte for byte.
    const SEAT_ARGUMENTS: &str = r#"{"account_number":"RH1EXAMPLE01","market_hours":"regular_hours","quantity":"10","ref_id":"01900000-0000-7000-8000-000000000001","side":"sell","stop_loss_stop_price":"90","symbol":"AAPL","take_profit_limit_price":"120","time_in_force":"gtc"}"#;

    /// Each of the tool's rules refuses locally, naming what it refused. Long
    /// only: a buy closing or a sell opening is a short's OCO.
    #[test]
    fn an_oco_outside_the_tools_rules_is_refused_before_it_is_a_request() {
        use taji_plugin::vendor::brokerage::PositionIntentEffect;
        let refusals = [
            (
                "a part share",
                edited(|kind| {
                    if let OrderKind::Order { qty, .. } = kind {
                        *qty = px("1.5");
                    }
                    exit_of(kind).qty = px("1.5");
                }),
                "whole positive share count",
            ),
            (
                "a stop-limit stop-loss",
                edited(|kind| exit_of(kind).stop.limit = Some(px("89"))),
                "stop-market",
            ),
            (
                "a sell's stop above its take",
                edited(|kind| {
                    let exit = exit_of(kind);
                    (exit.take, exit.stop.price) = (Some(px("90")), px("120"));
                }),
                "take-profit is above its stop-loss",
            ),
            (
                "the extended session",
                edited(|kind| {
                    if let OrderKind::Order { session, .. } = kind {
                        *session = EquitySession::Extended;
                    }
                }),
                "regular_hours only",
            ),
            (
                "an ioc",
                edited(|kind| {
                    if let OrderKind::Order { tif, .. } = kind {
                        *tif = Tif::Ioc;
                    }
                }),
                "tif ioc",
            ),
            (
                "no take-profit",
                edited(|kind| exit_of(kind).take = None),
                "take_profit_limit_price",
            ),
            (
                "a buy closing a short",
                edited(|kind| {
                    if let OrderKind::Order { side, effect, .. } = kind {
                        (*side, *effect) = (Side::Buy, Some(PositionIntentEffect::Close));
                    }
                    let exit = exit_of(kind);
                    (exit.take, exit.stop.price) = (Some(px("90")), px("120"));
                }),
                "does not send",
            ),
            (
                "a sell opening a short",
                edited(|kind| {
                    if let OrderKind::Order { side, effect, .. } = kind {
                        (*side, *effect) = (Side::Sell, Some(PositionIntentEffect::Open));
                    }
                }),
                "does not send",
            ),
        ];
        for (case, intent, words) in refusals {
            let err = order(&account(), &intent).expect_err(case);
            assert!(
                matches!(&err, BrokerageError::Unsupported(text) if text.contains(words)),
                "{case}: {err:?}"
            );
        }
        let buy = edited(|kind| {
            if let OrderKind::Order { side, .. } = kind {
                *side = Side::Buy;
            }
            let exit = exit_of(kind);
            (exit.take, exit.stop.price) = (Some(px("90")), px("120"));
        });
        assert!(
            order(&account(), &buy).is_ok(),
            "a buy's stop is above its take"
        );
    }

    /// Day is `gfd`; the pair is asked as its take limit and its stop.
    #[test]
    fn a_day_oco_is_gfd_and_asks_its_two_prices() {
        let day = edited(|kind| {
            if let OrderKind::Order { tif, .. } = kind {
                *tif = Tif::Day;
            }
        });
        let (oco, snapshot) = order(&account(), &day).expect("a day OCO");
        assert_eq!(
            oco,
            OcoOrder::new(
                account(),
                day.intent_id,
                "AAPL",
                crate::mcp::calls::EquitySide::Sell,
                px("10"),
                px("120"),
                px("90"),
                crate::mcp::calls::EquityTif::Gfd,
            )
            .expect("the OCO")
        );
        let asked = snapshot.asked.expect("asked");
        assert_eq!((asked.limit, asked.stop), (Some(px("120")), Some(px("90"))));
    }

    /// One leg as `get_equity_orders` spells a row; `stop` makes it the
    /// stop-loss, `filled` its cumulative fill.
    pub(in crate::mcp::broker) fn leg(id: &str, state: &str, stop: bool, filled: &str) -> Value {
        json!({
            "id": id,
            "state": state,
            "symbol": "AAPL",
            "side": "sell",
            "quantity": "10.00000000",
            "type": if stop { "market" } else { "limit" },
            "trigger": if stop { "stop" } else { "immediate" },
            "price": if stop { Value::Null } else { json!("120.00") },
            "stop_price": if stop { json!("90.00") } else { Value::Null },
            "cumulative_quantity": filled,
            "average_price": if filled == "0.00000000" { Value::Null } else { json!("120.00") },
            "last_transaction_at": "2026-09-22T15:00:00Z",
            "created_at": "2026-09-22T14:30:00Z",
        })
    }

    /// A link carrying its equity order.
    pub(in crate::mcp::broker) fn linked(row: Value) -> Value {
        json!({"order_id": row["id"], "is_primary": false, "order": row})
    }

    /// A link carrying its equity order's id alone.
    pub(in crate::mcp::broker) fn by_id(id: &str) -> Value {
        json!({"order_id": id, "is_primary": false})
    }

    /// One contingency group as `get_advanced_orders` lists it.
    pub(in crate::mcp::broker) fn pair(id: &str, state: Option<&str>, links: [Value; 2]) -> Value {
        json!({
            "id": id,
            "state": state,
            "contingency_type": "oco",
            "ref_id": "00000000-0000-0000-0000-000000000000",
            "advanced_order_links": links,
        })
    }

    fn read(row: Value, equity: &[Value]) -> Result<OrderSnapshot, BrokerageError> {
        let (groups, next) =
            groups(&json!({"advanced_orders": [row], "next": null})).expect("a page");
        assert_eq!(next, None);
        let equity: Vec<RawOrder> = equity
            .iter()
            .map(|row| order_row("get_equity_orders", row).expect("an equity row"))
            .collect();
        groups[0].snapshot(&equity)
    }

    /// The group's word where the books use it, `failed` as the `rejected`
    /// stadium knows; an unknown one, or none, leaves the legs to decide. The
    /// fills are the filled leg's either way.
    #[test]
    fn a_finished_pairs_state_is_its_groups_word_or_its_legs() {
        const NONE: &str = "0.00000000";
        const ALL: &str = "10.00000000";
        const PART: &str = "2.00000000";
        let failed = [("failed", NONE), ("failed", NONE)];
        let take_filled = [("filled", ALL), ("cancelled", NONE)];
        let cancelled = [("cancelled", NONE), ("cancelled", NONE)];
        let part_filled = [("cancelled", PART), ("cancelled", NONE)];
        for (case, group, [take, stop], state, leg_states, filled) in [
            (
                "both failed",
                Some("failed"),
                failed,
                "rejected",
                ["rejected", "rejected"],
                None,
            ),
            (
                "the take filled",
                Some("filled"),
                take_filled,
                "filled",
                ["filled", "cancelled"],
                Some("10"),
            ),
            (
                "the take filled, the group's word unknown",
                Some("triggered"),
                take_filled,
                "filled",
                ["filled", "cancelled"],
                Some("10"),
            ),
            (
                "the take filled, no group word",
                None,
                take_filled,
                "filled",
                ["filled", "cancelled"],
                Some("10"),
            ),
            (
                "both cancelled",
                Some("cancelled"),
                cancelled,
                "cancelled",
                ["cancelled", "cancelled"],
                None,
            ),
            (
                "both cancelled, no group word",
                None,
                cancelled,
                "cancelled",
                ["cancelled", "cancelled"],
                None,
            ),
            (
                "one cancelled and one rejected, no group word",
                None,
                [("cancelled", NONE), ("rejected", NONE)],
                "rejected",
                ["cancelled", "rejected"],
                None,
            ),
            (
                "cancelled after its take filled 2 of 10",
                Some("cancelled"),
                part_filled,
                "cancelled",
                ["cancelled", "cancelled"],
                Some("2"),
            ),
            (
                "cancelled after its take filled 2 of 10, no group word",
                None,
                part_filled,
                "cancelled",
                ["cancelled", "cancelled"],
                Some("2"),
            ),
        ] {
            let links = [
                linked(leg("leg-take", take.0, false, take.1)),
                linked(leg("leg-stop", stop.0, true, stop.1)),
            ];
            let snap = read(pair("adv-1", group, links), &[]).expect(case);
            assert_eq!(snap.state, state, "{case}");
            assert!(!snap.cancelable, "{case}");
            let said: Vec<_> = snap.legs.iter().map(|leg| leg.state.as_deref()).collect();
            assert_eq!(said, leg_states.map(Some), "{case}");
            let fills: Vec<_> = snap
                .legs
                .iter()
                .flat_map(|leg| &leg.executions)
                .map(|fill| (fill.quantity, fill.price, fill.execution_id.clone()))
                .collect();
            let want: Vec<_> = filled
                .map(|qty| (px(qty), px("120"), Some("leg-take".to_string())))
                .into_iter()
                .collect();
            assert_eq!(fills, want, "{case}");
        }
    }

    /// A link naming its order by id alone takes its leg from the equity rows.
    #[test]
    fn a_working_pair_is_cancelable_under_its_own_id_its_legs_off_its_links_or_the_equity_rows() {
        let stop = || leg("leg-stop", "confirmed", true, "0.00000000");
        for (case, group, stop_link, equity) in [
            (
                "both legs hydrated, no group state: the legs'",
                None,
                linked(stop()),
                Vec::new(),
            ),
            (
                "the stop by its id alone",
                Some("confirmed"),
                by_id("leg-stop"),
                vec![stop()],
            ),
        ] {
            let take_link = linked(leg("leg-take", "confirmed", false, "0.00000000"));
            let snap = read(pair("adv-1", group, [take_link, stop_link]), &equity).expect(case);
            assert_eq!(snap.order_id, "adv-1", "{case}");
            assert_eq!(snap.state, "confirmed", "{case}");
            assert!(snap.cancelable, "{case}");
            let asked = snap.asked.expect("asked");
            assert_eq!(
                (asked.qty, asked.limit, asked.stop),
                (px("10"), Some(px("120")), Some(px("90"))),
                "{case}"
            );
            let legs: Vec<_> = snap
                .legs
                .iter()
                .map(|leg| (leg.role, leg.order_id.as_deref(), leg.price))
                .collect();
            assert_eq!(
                legs,
                [
                    (Some(LegRole::Take), Some("leg-take"), Some(px("120"))),
                    (Some(LegRole::Stop), Some("leg-stop"), Some(px("90"))),
                ],
                "{case}"
            );
        }
    }

    /// Loud rather than one-legged.
    #[test]
    fn a_pair_with_no_links_or_a_leg_no_equity_row_lists_is_loud() {
        let unlisted = pair(
            "adv-1",
            Some("confirmed"),
            [
                linked(leg("leg-take", "confirmed", false, "0.00000000")),
                by_id("leg-stop"),
            ],
        );
        for (case, got, words) in [
            (
                "no links",
                groups(&json!({"advanced_orders": [{"id": "adv-1"}]})).map(drop),
                "no advanced_order_links",
            ),
            (
                "a leg no equity row lists",
                read(unlisted, &[]).map(drop),
                "leg-stop",
            ),
        ] {
            assert!(
                matches!(&got, Err(BrokerageError::Provider(text)) if text.contains(words)),
                "{case}: {got:?}"
            );
        }
    }
}
