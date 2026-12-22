//! The accounts a sign-in reaches, by hash: `accountNumbers` maps each number
//! to the `hashValue` every path takes (numbers never appear in a path),
//! `/accounts/{hash}?fields=positions` answers the money and the positions,
//! and `/accounts/{hash}/orders` the orders since an instant (shapes off
//! schwab-rs's Trader API OpenAPI), and the order path:
//! the body off [`crate::orders`], placed, replaced, cancelled and previewed.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::capabilities::CapabilityMatrix;
use taji_plugin::vendor::brokerage::execution::fan_out;
use taji_plugin::vendor::brokerage::intent::{PositionIntentEffect, Side, Tif};
use taji_plugin::vendor::brokerage::number;
use taji_plugin::vendor::brokerage::traits::{ExecutionOps, Margin, Money, VenueClock, VenueReads};
use taji_plugin::vendor::brokerage::{
    Asked, BrokerageError, Execution, InstrumentPosition, LegRole, LegState, OrderIntent,
    OrderSnapshot, VENUE_CALL_WAIT,
};

use crate::{SchwabClient, SchwabError, now_unix, symbol};

const ACCOUNTS: &str = "/trader/v1/accounts";

/// The orders read reaches back 364 days at most (`fromEnteredTime`): Schwab
/// refuses a window over a year with 400 `Invalid date range` (measured
/// 2026-10-08), and a day's margin keeps a leap year or its clock off the edge.
const ORDERS_REACH_SECS: i64 = 364 * 86_400;

/// The most rows one `/orders` answers: Schwab cuts there without saying so.
const ORDERS_PAGE: usize = 3000;

/// A lost ack's read-back waits this long for the order to list. It and the
/// read before the POST both ask what was entered since this much before it
/// (the venue's clock may trail ours), so their difference is what the POST
/// added.
const READBACK_PAUSE: std::time::Duration = std::time::Duration::from_secs(1);

/// How long one place, cancel or replace may run, every request inside it included: stadium
/// stops waiting on a venue call at [`VENUE_CALL_WAIT`] and books it unconfirmed, which this
/// answers sooner. A place's unanswered POST, its pause and its read-back fit inside it.
const CALL_BUDGET: std::time::Duration = std::time::Duration::from_secs(8);
const _: () = assert!(
    CALL_BUDGET.as_millis() < VENUE_CALL_WAIT.as_millis()
        && crate::http::WRITE_TIMEOUT.as_millis() + READBACK_PAUSE.as_millis()
            < CALL_BUDGET.as_millis()
);
const READBACK_REACH: jiff::SignedDuration = jiff::SignedDuration::from_secs(60);

/// Every `(number, hashValue)` the sign-in reaches.
///
/// # Errors
/// The client's; `Decode` for a listing that is not one.
pub async fn account_numbers(client: &SchwabClient) -> Result<Vec<(String, String)>, SchwabError> {
    let body = client
        .get(&format!("{ACCOUNTS}/accountNumbers"), &[])
        .await?;
    body.as_array()
        .ok_or_else(|| SchwabError::Decode("accountNumbers is not a list".into()))?
        .iter()
        .map(|row| {
            // A path carries the hash as others carry the number, so an error or a log line may name it.
            let hash = row["hashValue"].as_str()?;
            number::know(hash);
            Some((row["accountNumber"].as_str()?.to_string(), hash.to_string()))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| SchwabError::Decode("an accountNumbers row lacks a field".into()))
}

/// One account, addressed by the hash its number maps to now.
#[derive(Debug)]
pub struct SchwabAccount {
    client: SchwabClient,
    number: String,
    hash: Mutex<String>,
}

impl SchwabAccount {
    /// The account whose number `wanted` accepts, off the listing; `None`
    /// when none is listed.
    ///
    /// # Errors
    /// The listing's.
    pub async fn bind(
        client: SchwabClient,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<Option<Self>, SchwabError> {
        Ok(account_numbers(&client)
            .await?
            .into_iter()
            .find(|(number, _)| wanted(number))
            .map(|(number, hash)| Self {
                client,
                number,
                hash: Mutex::new(hash),
            }))
    }

    fn hash(&self) -> String {
        self.hash
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// A GET under `/accounts/{hash}`. A 400 or 404 may name a hash that
    /// moved: the listing is read again, and a changed hash retried once.
    async fn get(&self, tail: &str, query: &[(&str, String)]) -> Result<Value, SchwabError> {
        let hash = self.hash();
        let first = self
            .client
            .get(&format!("{ACCOUNTS}/{hash}{tail}"), query)
            .await;
        let Err(SchwabError::Status {
            status: 400 | 404, ..
        }) = &first
        else {
            return first;
        };
        let moved = account_numbers(&self.client)
            .await?
            .into_iter()
            .find(|(number, _)| *number == self.number)
            .map(|(_, hash)| hash)
            .filter(|now| *now != hash);
        let Some(moved) = moved else {
            return first;
        };
        log::info!("schwab: an account's hash moved; re-read it");
        moved.clone_into(
            &mut self
                .hash
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        self.client
            .get(&format!("{ACCOUNTS}/{moved}{tail}"), query)
            .await
    }

    /// The account with its positions: `{securitiesAccount, aggregatedBalance}`.
    ///
    /// # Errors
    /// As the client's.
    pub async fn read(&self) -> Result<Value, SchwabError> {
        self.get("", &[("fields", "positions".into())]).await
    }

    /// Orders entered in `[from, now)`, `from` at most 364 days back. A window
    /// that fills [`ORDERS_PAGE`] is asked again as its two halves, the later first.
    ///
    /// # Errors
    /// As the client's; `Decode` where one instant fills a page.
    pub async fn orders(&self, from: jiff::Timestamp) -> Result<Vec<Value>, SchwabError> {
        let now = taji_plugin::clock::now();
        // Off `now` itself, milliseconds and all: a floor off the whole second
        // put the window past ORDERS_REACH_SECS by the milliseconds.
        let floor = now
            .checked_sub(jiff::SignedDuration::from_secs(ORDERS_REACH_SECS))
            .unwrap_or(jiff::Timestamp::UNIX_EPOCH);
        let mut windows = vec![(from.max(floor), now)];
        let (mut rows, mut seen) = (Vec::new(), HashSet::new());
        while let Some((start, end)) = windows.pop() {
            let body = self
                .get(
                    "/orders",
                    &[
                        ("fromEnteredTime", stamp(start)),
                        ("toEnteredTime", stamp(end)),
                        ("maxResults", ORDERS_PAGE.to_string()),
                    ],
                )
                .await?;
            let Value::Array(page) = body else {
                return Err(SchwabError::Decode("orders is not a list".into()));
            };
            if page.len() >= ORDERS_PAGE {
                let half = i64::midpoint(start.as_millisecond(), end.as_millisecond());
                let half = jiff::Timestamp::from_millisecond(half)
                    .ok()
                    .filter(|half| start < *half && *half < end)
                    .ok_or_else(|| {
                        SchwabError::Decode(format!("{ORDERS_PAGE} orders entered at {start}"))
                    })?;
                windows.extend([(start, half), (half, end)]);
                continue;
            }
            rows.extend((page.into_iter()).filter(|row| seen.insert(row["orderId"].to_string())));
        }
        Ok(rows)
    }

    /// One order by its id.
    ///
    /// # Errors
    /// As the client's.
    pub async fn order(&self, id: &str) -> Result<Value, SchwabError> {
        self.get(&format!("/orders/{id}"), &[]).await
    }

    /// `POST /orders`: the new order's id, off `Location`. Sent once.
    ///
    /// # Errors
    /// As the client's; `Decode` for an answer with no order id.
    pub async fn place(&self, body: &Value) -> Result<String, SchwabError> {
        let written = self
            .client
            .write(
                reqwest::Method::POST,
                &format!("{ACCOUNTS}/{}/orders", self.hash()),
                Some(body),
            )
            .await?;
        order_id(&written)
    }

    /// `PUT /orders/{id}`: the replacement's id, off `Location`.
    ///
    /// # Errors
    /// As [`Self::place`].
    pub async fn replace(&self, id: &str, body: &Value) -> Result<String, SchwabError> {
        let written = self
            .client
            .write(
                reqwest::Method::PUT,
                &format!("{ACCOUNTS}/{}/orders/{id}", self.hash()),
                Some(body),
            )
            .await?;
        order_id(&written)
    }

    /// `DELETE /orders/{id}`.
    ///
    /// # Errors
    /// As the client's.
    pub async fn cancel(&self, id: &str) -> Result<(), SchwabError> {
        self.client
            .write(
                reqwest::Method::DELETE,
                &format!("{ACCOUNTS}/{}/orders/{id}", self.hash()),
                None,
            )
            .await
            .map(|_| ())
    }

    /// `POST /previewOrder`: Schwab's `PreviewOrder`, nothing placed.
    ///
    /// # Errors
    /// As the client's.
    pub async fn preview(&self, body: &Value) -> Result<Value, SchwabError> {
        Ok(self
            .client
            .write(
                reqwest::Method::POST,
                &format!("{ACCOUNTS}/{}/previewOrder", self.hash()),
                Some(body),
            )
            .await?
            .body)
    }

    /// The account's number, which a body that echoes it is masked of.
    #[must_use]
    pub fn number(&self) -> &str {
        &self.number
    }
}

/// The id a write's `Location` ends with (`…/orders/{id}`).
fn order_id(written: &crate::http::Written) -> Result<String, SchwabError> {
    written
        .location
        .as_deref()
        .and_then(|at| at.trim_end_matches('/').rsplit('/').next())
        .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_string)
        .ok_or_else(|| SchwabError::Decode("the order's Location names no id".into()))
}

/// `yyyy-MM-dd'T'HH:mm:ss.SSSZ` in UTC, the one form the orders read takes.
fn stamp(at: jiff::Timestamp) -> String {
    at.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// A number field as the text it was sent as.
fn text(value: &Value) -> Option<String> {
    value.as_number().map(ToString::to_string)
}

fn decimal(value: &Value) -> Option<Decimal> {
    Decimal::from_str(&text(value)?).ok()
}

/// The account's money, verbatim: equity is the aggregated liquidation value,
/// else the current balances' own.
///
/// # Errors
/// `Decode` for a body with no equity.
pub fn money(body: &Value) -> Result<Money, SchwabError> {
    let current = &body["securitiesAccount"]["currentBalances"];
    let first = |keys: &[&Value]| keys.iter().find_map(|value| text(value));
    Ok(Money {
        equity: first(&[
            &body["aggregatedBalance"]["currentLiquidationValue"],
            &current["liquidationValue"],
            &current["equity"],
        ])
        .ok_or_else(|| SchwabError::Decode("the account has no liquidation value".into()))?,
        cash: first(&[&current["cashBalance"], &current["totalCash"]]),
        buying_power: first(&[&current["buyingPower"], &current["cashAvailableForTrading"]]),
        regt_buying_power: None,
        options_buying_power: text(&current["optionBuyingPower"]),
        non_marginable_buying_power: text(&current["buyingPowerNonMarginableTrade"]),
        maintenance_margin: text(&current["maintenanceRequirement"]),
        options_level: None,
        shorting_enabled: None,
        asof_utc: now_unix(),
    })
}

/// The account's margin state: the maintenance requirement and the margin
/// balance (a margin account's), and whether it may only close
/// (`isClosingOnlyRestricted`, any account's); `None` where neither is sent.
/// Schwab states no initial requirement or liquidation level.
#[must_use]
pub fn margin(body: &Value) -> Option<Margin> {
    let account = &body["securitiesAccount"];
    let current = &account["currentBalances"];
    let margin = Margin {
        initial: None,
        maintenance: text(&current["maintenanceRequirement"]),
        used: text(&current["marginBalance"]),
        position: None,
        auto_liq_level: None,
        liq_only_level: None,
        liquidation_only: account["isClosingOnlyRestricted"].as_bool(),
        admin_action: None,
        limits: None,
        asof_utc: now_unix(),
    };
    (margin.maintenance.is_some() || margin.used.is_some() || margin.liquidation_only.is_some())
        .then_some(margin)
}

/// The `currentBalances` fields that state what an account's holdings are
/// worth.
const HELD_VALUES: [&str; 4] = [
    "longMarketValue",
    "shortMarketValue",
    "longOptionMarketValue",
    "shortOptionMarketValue",
];

/// Every position, signed long minus short, marked per unit as its basis is:
/// an option's market value is per contract, so its mark divides by the
/// stated `optionMultiplier`, else 100. A body with no `positions` is flat
/// only where its balances state every one of [`HELD_VALUES`] as zero.
///
/// # Errors
/// `Decode` for a body that says neither what is held nor that nothing is,
/// and for a position the answer does not spell, a quantity included.
pub fn positions(body: &Value) -> Result<Vec<InstrumentPosition>, SchwabError> {
    let account = &body["securitiesAccount"];
    let Some(rows) = account["positions"].as_array() else {
        let holds_none = account["positions"].is_null()
            && HELD_VALUES.iter().all(|field| {
                decimal(&account["currentBalances"][*field]).is_some_and(|value| value.is_zero())
            });
        return if holds_none {
            Ok(Vec::new())
        } else {
            Err(SchwabError::Decode(
                "the account lists no positions and its balances do not say it holds none".into(),
            ))
        };
    };
    rows.iter()
        .map(|row| {
            let instrument = &row["instrument"];
            let symbol = instrument["symbol"]
                .as_str()
                .ok_or_else(|| SchwabError::Decode("a position has no symbol".into()))?;
            let quantity = |field: &str| {
                decimal(&row[field])
                    .ok_or_else(|| SchwabError::Decode(format!("a position has no {field}")))
            };
            let (long, short) = (quantity("longQuantity")?, quantity("shortQuantity")?);
            let multiplier = if instrument["assetType"] == "OPTION" {
                decimal(&instrument["optionMultiplier"]).unwrap_or(Decimal::ONE_HUNDRED)
            } else {
                Decimal::ONE
            };
            let units = (long - short).abs() * multiplier;
            Ok(InstrumentPosition {
                instrument_id: symbol::from_schwab(symbol),
                side_quantity: long - short,
                avg_entry_price: decimal(&row["averagePrice"]),
                current_price: decimal(&row["marketValue"])
                    .filter(|_| !units.is_zero())
                    .map(|value| (value / units).abs()),
            })
        })
        .collect()
}

fn side(instruction: &str) -> Option<Side> {
    if instruction.starts_with("BUY") {
        Some(Side::Buy)
    } else if instruction.starts_with("SELL") {
        Some(Side::Sell)
    } else {
        None
    }
}

/// An `OptionInstruction`'s effect; an equity's instruction names none.
fn option_effect(instruction: &str) -> Option<PositionIntentEffect> {
    match instruction {
        "BUY_TO_OPEN" | "SELL_TO_OPEN" => Some(PositionIntentEffect::Open),
        "BUY_TO_CLOSE" | "SELL_TO_CLOSE" => Some(PositionIntentEffect::Close),
        _ => None,
    }
}

fn tif(duration: &str) -> Option<Tif> {
    match duration {
        "DAY" => Some(Tif::Day),
        "GOOD_TILL_CANCEL" => Some(Tif::Gtc),
        "FILL_OR_KILL" => Some(Tif::Fok),
        "IMMEDIATE_OR_CANCEL" => Some(Tif::Ioc),
        _ => None,
    }
}

/// The word for an order the venue is done with after filling part of it, where
/// the snapshot lists none of that fill's executions: `stadium::reconcile`
/// reads it as `TerminalState::PartiallyFilled` and pins this declaration, so
/// a respelling fails its test.
pub const TERMINAL_PARTIAL_STATE: &str = "terminal_partial";

/// Schwab's status for an order a replacement has ended.
const REPLACED: &str = "REPLACED";

/// One listed order in the neutral shape: the status lowercased (the
/// tracker's words: `filled`, `canceled`, `rejected`, `expired`), a
/// `REPLACED` one `canceled` (the work goes on under another id), a canceled
/// or expired one that filled part of `quantity` by its own word over its
/// executions (by [`TERMINAL_PARTIAL_STATE`] where it lists none) and one
/// claiming all of it unread, each leg's fills off its executions, and what
/// was asked where it is one leg.
#[must_use]
pub fn snapshot(order: &Value) -> Option<OrderSnapshot> {
    let order_id = order["orderId"].as_number()?.to_string();
    let executions = |leg_id: &Value| -> Vec<Execution> {
        order["orderActivityCollection"]
            .as_array()
            .into_iter()
            .flatten()
            // A cancel is an `EXECUTION` of type `CANCELED` at price 0.
            .filter(|activity| {
                activity["activityType"] == "EXECUTION" && activity["executionType"] == "FILL"
            })
            .flat_map(|activity| {
                activity["executionLegs"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|fill| fill["legId"] == *leg_id)
                    .filter_map(|fill| {
                        Some(Execution {
                            price: decimal(&fill["price"])?,
                            quantity: decimal(&fill["quantity"])?,
                            timestamp: fill["time"].as_str()?.to_string(),
                            execution_id: activity["activityId"]
                                .as_number()
                                .map(|id| format!("{id}-{}", fill["legId"])),
                            fee: None,
                            fee_in_kind: None,
                            corrects: None,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let legs: Vec<_> = order["orderLegCollection"]
        .as_array()?
        .iter()
        .filter_map(|leg| {
            let instruction = leg["instruction"].as_str()?;
            Some((
                symbol::from_schwab(leg["instrument"]["symbol"].as_str()?),
                side(instruction)?,
                decimal(&leg["quantity"]),
                executions(&leg["legId"]),
                instruction,
            ))
        })
        .collect();
    let status = match order["status"].as_str()? {
        REPLACED => "canceled".to_string(),
        status => status.to_ascii_lowercase(),
    };
    // `Order.filledQuantity`; a leg states none (github.com/major/schwab-rs
    // docs/trader_api.openapi.json, fetched 2026-12-01). It counts the order's
    // units, so it is a leg's own cumulative only on a one-leg order.
    let cumulative = (legs.len() == 1)
        .then(|| decimal(&order["filledQuantity"]))
        .flatten();
    let filled = decimal(&order["filledQuantity"]).unwrap_or_default();
    let state = match status.as_str() {
        "canceled" | "expired" if filled > Decimal::ZERO => {
            let qty = decimal(&order["quantity"])?;
            if filled >= qty {
                log::warn!(
                    "schwab: order {order_id} is {status} with {filled} of {qty} filled: unread"
                );
                return None;
            }
            // The fold reads a fill under a cancel only from its executions.
            if legs.iter().all(|leg| leg.3.is_empty()) {
                TERMINAL_PARTIAL_STATE.to_string()
            } else {
                status.clone()
            }
        }
        _ => status.clone(),
    };
    let asked = match legs.as_slice() {
        [(symbol, side, qty, _, instruction)] => Some(Asked {
            symbol: symbol.clone(),
            side: *side,
            qty: decimal(&order["quantity"]).or(*qty)?,
            limit: decimal(&order["price"]),
            stop: decimal(&order["stopPrice"]),
            tif: order["duration"].as_str().and_then(tif),
            group: Vec::new(),
            algo: None,
            volatility: None,
            effect: option_effect(instruction),
            legs: Vec::new(),
            net: None,
            fixed: None,
        }),
        _ => None,
    };
    Some(OrderSnapshot {
        native_id: Some(order_id.clone()),
        order_id,
        ref_id: None,
        why: (status == "rejected")
            .then(|| order["statusDescription"].as_str().map(str::to_string))
            .flatten(),
        state,
        cancelable: order["cancelable"].as_bool().unwrap_or(false),
        legs: legs
            .into_iter()
            .map(|(instrument_id, side, _, executions, _)| LegState {
                instrument_id,
                side,
                executions,
                role: None,
                order_id: None,
                state: None,
                tranche: None,
                price: None,
                filled: cumulative,
                limit: None,
            })
            .collect(),
        asked,
    })
}

/// Why Taji does not move a group's member or a spread: the listing says what
/// the PUT would re-create, and nothing measured says the links survive.
const GROUP_UNPROVEN: &str = "schwab: a replace of a group member or a spread is unproven: nothing documents whether a group keeps its links or which order id a replacement gets";

/// Whether `order` is a group or a spread, which [`GROUP_UNPROVEN`] keeps in place.
fn grouped(order: &Value) -> bool {
    let over = |field: &str, most| {
        order[field]
            .as_array()
            .is_some_and(|rows| rows.len() > most)
    };
    over("childOrderStrategies", 0) || over("orderLegCollection", 1)
}

/// The ids of `order`'s members still working, its own included.
fn still_working(order: &Value) -> Vec<String> {
    let mut members = Vec::new();
    collect(order, "head", None, &mut members);
    (members.iter())
        .filter(|(_, member, _)| member["cancelable"] == true)
        .filter_map(|(_, member, _)| Some(member["orderId"].as_number()?.to_string()))
        .collect()
}

/// Why Taji does not move `id`: the venue marks it `editable: false`.
fn not_editable(id: &str) -> String {
    format!("schwab: the venue marks order {id} not editable")
}

/// The first member of `order`, its own included, that the venue marks
/// `editable: false`, as the reason it takes no modify.
fn locked(order: &Value) -> Option<String> {
    let mut members = Vec::new();
    collect(order, "head", None, &mut members);
    members
        .iter()
        .find(|(_, member, _)| member["editable"] == false)
        .map(|(_, member, _)| not_editable(&member["orderId"].to_string()))
}

/// What a member rests at: its price (stop else limit), its limit when it is a
/// stop-limit, and its exit tranche.
type Rests = (Option<Decimal>, Option<Decimal>, Option<u32>);

fn priced(member: &Value, tranche: Option<u32>) -> Rests {
    let (stop, limit) = (decimal(&member["stopPrice"]), decimal(&member["price"]));
    (stop.or(limit), stop.and(limit), tranche)
}

/// An order as listed: a single order's snapshot, or a group's (TRIGGER's
/// entry, or an OCO's first member) with its other members' ids on
/// `asked.group` (`child`, `oco`) and each member a named leg, priced at its
/// stop else its limit, an exit in its pair's `tranche`. The state is the
/// first member that filled, else the first that is working. A group, or an
/// order the venue marks not editable, states why `asked.fixed` takes no
/// modify.
#[must_use]
pub fn view(order: &Value) -> Option<OrderSnapshot> {
    let mut members = Vec::new();
    collect(order, "head", None, &mut members);
    let (head, others) = members.split_first()?;
    let mut snap = snapshot(head.1)?;
    if let Some(id) = order["orderId"].as_number() {
        snap.order_id = id.to_string();
    }
    let others: Vec<Member> = others
        .iter()
        .filter_map(|(role, member, tranche)| {
            Some((
                *role,
                member["orderId"].as_number()?.to_string(),
                snapshot(member)?,
                role_of(member),
                priced(member, *tranche),
            ))
        })
        .collect();
    if others.is_empty() {
        if let Some(asked) = &mut snap.asked {
            asked.fixed = locked(order);
        }
        return Some(snap);
    }
    let all = || std::iter::once(&snap).chain(others.iter().map(|(_, _, s, _, _)| s));
    let filled = |s: &&OrderSnapshot| s.legs.iter().any(|l| !l.executions.is_empty());
    let state = all()
        .find(filled)
        .or_else(|| all().find(|s| s.cancelable))
        .map_or_else(|| snap.state.clone(), |s| s.state.clone());
    let cancelable = all().any(|s| s.cancelable);
    if let Some(asked) = &mut snap.asked {
        asked.group = others
            .iter()
            .map(
                |(role, id, _, _, _)| taji_plugin::vendor::brokerage::GroupLink {
                    relationship: (*role).to_string(),
                    order_id: id.clone(),
                },
            )
            .collect();
        asked.fixed = Some(GROUP_UNPROVEN.to_string());
    }
    // A TRIGGER's head is its entry; an OCO container's is a member like the rest.
    let mut legs = if std::ptr::eq(head.1, order) {
        name(&snap, Some(LegRole::Entry), None, priced(head.1, None))
    } else {
        let id = snap.native_id.clone().unwrap_or_default();
        name(&snap, role_of(head.1), Some(id), priced(head.1, head.2))
    };
    for (_, id, s, role, at) in &others {
        legs.extend(name(s, *role, Some(id.clone()), *at));
    }
    snap.legs = legs;
    Some(OrderSnapshot {
        state,
        cancelable,
        ..snap
    })
}

/// A listed group's other member: its listing word, id, snapshot, role, and
/// what it rests at.
type Member<'a> = (&'a str, String, OrderSnapshot, Option<LegRole>, Rests);

/// `s`'s legs as one member's: `role`, `price`, `limit` and `tranche`, and for a member
/// other than the snapshot's own order its `order_id` and state. A multi-leg
/// spread's legs stay unroled and unpriced: its price is the net's.
fn name(
    s: &OrderSnapshot,
    role: Option<LegRole>,
    order_id: Option<String>,
    (price, limit, tranche): Rests,
) -> Vec<LegState> {
    let single = s.legs.len() == 1;
    s.legs
        .iter()
        .map(|leg| LegState {
            role: role.filter(|_| single),
            price: price.filter(|_| single),
            limit: limit.filter(|_| single),
            tranche,
            state: order_id.as_ref().map(|_| s.state.clone()),
            order_id: order_id.clone(),
            ..leg.clone()
        })
        .collect()
}

/// An exit's part by its type: a `LIMIT` takes profit, a stop-family order stops.
fn role_of(member: &Value) -> Option<LegRole> {
    match member["orderType"].as_str()? {
        "LIMIT" => Some(LegRole::Take),
        t if t.starts_with("STOP") || t.starts_with("TRAILING_STOP") => Some(LegRole::Stop),
        _ => None,
    }
}

/// Every member of `order` that carries legs, in order, with its exit tranche:
/// a TRIGGER's children are `child`, an OCO's members `oco`. A TRIGGER's entry
/// is in no tranche, each of its children is its own, and an OCO's members
/// share one.
fn collect<'a>(
    order: &'a Value,
    role: &'static str,
    tranche: Option<u32>,
    into: &mut Vec<(&'static str, &'a Value, Option<u32>)>,
) {
    if order["orderLegCollection"]
        .as_array()
        .is_some_and(|legs| !legs.is_empty())
    {
        into.push((role, order, tranche));
    }
    let carries_legs = order["orderLegCollection"]
        .as_array()
        .is_some_and(|legs| !legs.is_empty());
    let child_role = match order["orderStrategyType"].as_str() {
        Some("OCO") => "oco",
        _ => "child",
    };
    for (i, child) in order["childOrderStrategies"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let role = if into.is_empty() { "head" } else { child_role };
        let own = if carries_legs { i as u32 } else { 0 };
        collect(child, role, tranche.or(Some(own)), into);
    }
}

/// The fields of a listed order a `PUT` takes back as read.
const REQUEST_FIELDS: [&str; 21] = [
    "session",
    "duration",
    "cancelTime",
    "releaseTime",
    "orderType",
    "complexOrderStrategyType",
    "quantity",
    "price",
    "stopPrice",
    "stopPriceLinkBasis",
    "stopPriceLinkType",
    "stopPriceOffset",
    "stopType",
    "priceLinkBasis",
    "priceLinkType",
    "priceOffset",
    "activationPrice",
    "specialInstruction",
    "taxLotMethod",
    "orderStrategyType",
    "orderLegCollection",
];

/// A listed order as the body that replaces it: the request's own fields, the
/// route it asked (`requestedDestination`, never the `destinationLinkName` it
/// was routed to), a leg its instruction, quantity, quantity type and
/// instrument. Schwab creates the replacement from the body alone, so an
/// order whose read cannot say what was placed is `NotInPlace`: a trailing
/// stop limit with no `priceOffset` (Schwab's order schema has none), a route
/// that is no `Destination`.
fn request_of(order: &Value) -> Result<Value, BrokerageError> {
    let mut body = serde_json::Map::new();
    for field in REQUEST_FIELDS {
        let value = &order[field];
        if value.is_null() {
            continue;
        }
        let value = match field {
            "orderLegCollection" => Value::Array(
                value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|leg| {
                        let mut sent = serde_json::json!({
                            "instruction": leg["instruction"],
                            "quantity": leg["quantity"],
                            "instrument": {
                                "symbol": leg["instrument"]["symbol"],
                                "assetType": leg["instrument"]["assetType"],
                            },
                        });
                        if !leg["quantityType"].is_null() {
                            sent["quantityType"] = leg["quantityType"].clone();
                        }
                        sent
                    })
                    .collect(),
            ),
            _ => value.clone(),
        };
        body.insert(field.to_string(), value);
    }
    if let Some(route) = order["requestedDestination"].as_str() {
        if !crate::orders::DESTINATIONS.contains(&route) {
            return Err(BrokerageError::NotInPlace(format!(
                "schwab: the order asked route {route}, which a replace cannot send"
            )));
        }
        body.insert("destinationLinkName".into(), Value::from(route));
    }
    if order["orderType"] == "TRAILING_STOP_LIMIT" && order["priceOffset"].is_null() {
        return Err(BrokerageError::NotInPlace(
            "schwab: the trailing stop limit reads no priceOffset; a replace would drop its limit"
                .into(),
        ));
    }
    Ok(Value::Object(body))
}

/// Whether `order` has filled part of its quantity.
fn filled_in_part(order: &Value) -> bool {
    decimal(&order["filledQuantity"]).is_some_and(|filled| filled > Decimal::ZERO)
}

/// A price or quantity, sent as a string or listed as a number.
fn amount(value: &Value) -> Option<Decimal> {
    match value {
        Value::String(s) => Decimal::from_str(s).ok(),
        other => decimal(other),
    }
}

/// Whether listed `row` is the order `body` asks: the same strategy, order
/// type and complex strategy, prices, legs as a multiset of symbol,
/// instruction and quantity, and children pairwise the same.
fn shaped(row: &Value, body: &Value) -> bool {
    fn children(v: &Value) -> &[Value] {
        v["childOrderStrategies"]
            .as_array()
            .map_or(&[], Vec::as_slice)
    }
    let complex = |v: &Value| {
        v["complexOrderStrategyType"]
            .as_str()
            .unwrap_or("NONE")
            .to_string()
    };
    let legs = |v: &Value| {
        let mut legs: Vec<_> = v["orderLegCollection"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|leg| {
                (
                    leg["instrument"]["symbol"].as_str().map(str::to_string),
                    leg["instruction"].as_str().map(str::to_string),
                    amount(&leg["quantity"]),
                )
            })
            .collect();
        legs.sort();
        legs
    };
    let (row_children, body_children) = (children(row), children(body));
    row["orderStrategyType"] == body["orderStrategyType"]
        && row["orderType"] == body["orderType"]
        && complex(row) == complex(body)
        && amount(&row["price"]) == amount(&body["price"])
        && amount(&row["stopPrice"]) == amount(&body["stopPrice"])
        && legs(row) == legs(body)
        && row_children.len() == body_children.len()
        && row_children
            .iter()
            .zip(body_children)
            .all(|(r, b)| shaped(r, b))
}

/// The first leg's symbol anywhere in `body`.
fn first_symbol(body: &Value) -> Option<&str> {
    body["orderLegCollection"][0]["instrument"]["symbol"]
        .as_str()
        .or_else(|| {
            body["childOrderStrategies"]
                .as_array()?
                .iter()
                .find_map(first_symbol)
        })
}

/// What a write's error says when it does not prove Schwab did nothing (a
/// transport failure, a 429, a 5xx, a 2xx naming no id, as an instant fill's
/// may); any other error is the write's answer.
fn unconfirmed(e: SchwabError) -> Result<String, BrokerageError> {
    match e {
        SchwabError::Transport(cause) => Ok(cause),
        e @ (SchwabError::Decode(_)
        | SchwabError::Status {
            status: 429 | 500..=599,
            ..
        }) => Ok(e.to_string()),
        e => Err(e.into()),
    }
}

/// Where a write's read-back and the read before it ask from.
fn readback_from() -> jiff::Timestamp {
    taji_plugin::clock::now()
        .saturating_sub(READBACK_REACH)
        .expect("60 seconds is not SignedDuration::MIN")
}

/// `req`'s prices on `body`: each must name a price the order has.
fn repriced(
    mut body: Value,
    req: &taji_plugin::vendor::brokerage::ReplaceRequest,
) -> Result<Value, BrokerageError> {
    for (field, to) in [("price", req.limit_price), ("stopPrice", req.stop_price)] {
        let Some(to) = to else { continue };
        if body[field].is_null() {
            return Err(BrokerageError::unsent(
                "schwab",
                &format!("a {field} on an order that has none"),
            ));
        }
        body[field] = Value::String(to.normalize().to_string());
    }
    Ok(body)
}

/// Schwab's `PreviewOrder` as Taji's preview: the order's value, the summed
/// commission, and every validation message, a reject's first.
fn previewed(body: Value) -> taji_plugin::vendor::brokerage::OrderPreview {
    let sum = |legs: &Value, key: &str| -> Option<Decimal> {
        let values: Vec<Decimal> = legs
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|leg| leg[key].as_array().into_iter().flatten())
            .filter_map(|v| decimal(&v["value"]))
            .collect();
        (!values.is_empty()).then(|| values.into_iter().sum())
    };
    let fees = &body["commissionAndFee"];
    let commission = match (
        sum(&fees["commission"]["commissionLegs"], "commissionValues"),
        sum(&fees["fee"]["feeLegs"], "feeValues"),
    ) {
        (None, None) => None,
        (c, f) => Some(c.unwrap_or_default() + f.unwrap_or_default()),
    };
    let results = &body["orderValidationResult"];
    let warnings = ["rejects", "reviews", "warns", "alerts"]
        .into_iter()
        .flat_map(|kind| {
            results[kind]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(move |r| {
                    let words = r["message"]
                        .as_str()
                        .or_else(|| r["activityMessage"].as_str())?;
                    Some(format!("{}: {words}", kind.trim_end_matches('s')))
                })
        })
        .collect();
    taji_plugin::vendor::brokerage::OrderPreview {
        estimated_price: decimal(&body["orderStrategy"]["price"]),
        estimated_cost: decimal(&body["orderStrategy"]["orderValue"]),
        commission,
        warnings,
        raw: body,
    }
}

type Boxed<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

/// The account's reads: its money, margin and start-of-day balances off the
/// account read. Schwab publishes no clock here (`/markets` is the data
/// plane's).
pub struct SchwabReads(Arc<SchwabAccount>);

impl SchwabReads {
    #[must_use]
    pub fn new(account: Arc<SchwabAccount>) -> Self {
        Self(account)
    }
}

impl VenueReads for SchwabReads {
    fn money(&self, _account: &str) -> Boxed<'_, Money> {
        Box::pin(async move { Ok(money(&self.0.read().await?)?) })
    }

    fn clock(&self) -> Boxed<'_, Option<VenueClock>> {
        Box::pin(async { Ok(None) })
    }

    fn margin(&self, _account: &str) -> Boxed<'_, Option<Margin>> {
        Box::pin(async move { Ok(margin(&self.0.read().await?)) })
    }

    /// Schwab's `Destination` words, the routes `constraints.route` names
    /// (sent as `destinationLinkName`); Schwab lists none per account.
    fn routes(&self) -> Boxed<'_, Option<Vec<taji_plugin::vendor::brokerage::VenueRoute>>> {
        Box::pin(async {
            Ok(Some(
                crate::orders::DESTINATIONS
                    .iter()
                    .map(|id| taji_plugin::vendor::brokerage::VenueRoute {
                        id: (*id).to_string(),
                        name: (*id).to_string(),
                        asset_types: vec!["EQUITY".into(), "OPTION".into()],
                    })
                    .collect(),
            ))
        })
    }
}

/// What this adapter sends (`orders.rs`): equities and options, alone and in
/// TRIGGER and OCO groups, whole shares and contracts, dollars on an equity.
/// Order entry is equities and options alone (the PORTAL), so no other class
/// trades. An equity takes DAY, GOOD_TILL_CANCEL and FILL_OR_KILL alone
/// (schwaby's `Duration` note: the rest answer 400), a `gtd` its cancel time.
#[must_use]
pub fn schwab_capabilities() -> CapabilityMatrix {
    use taji_plugin::vendor::brokerage::capabilities::{AssetCapability, OrderCoverage};
    use taji_plugin::vendor::brokerage::{OrderWord, SessionSet, TifWord, Tri};
    let constraints = crate::orders::SENT.to_vec();
    CapabilityMatrix {
        equity: AssetCapability {
            trade: true,
            data: false,
            multi_leg: false,
            index_underlyings: false,
            orders: OrderCoverage {
                kinds: vec![
                    OrderWord::Market,
                    OrderWord::Limit,
                    OrderWord::Stop,
                    OrderWord::StopLimit,
                    OrderWord::TrailingStop,
                    OrderWord::TrailingStopLimit,
                    OrderWord::Moc,
                    OrderWord::Loc,
                    OrderWord::Bracket,
                    OrderWord::Oto,
                    OrderWord::Oco,
                ],
                tifs: vec![TifWord::Day, TifWord::Gtc, TifWord::Gtd, TifWord::Fok],
                sessions: SessionSet {
                    extended: true,
                    pre: true,
                    post: true,
                    ..SessionSet::regular_only()
                },
                notional: true,
                short: Tri::Yes,
                constraints: constraints.clone(),
                ..OrderCoverage::default()
            },
        },
        option: AssetCapability {
            trade: true,
            data: false,
            multi_leg: true,
            index_underlyings: false,
            orders: OrderCoverage {
                kinds: vec![
                    OrderWord::Market,
                    OrderWord::Limit,
                    OrderWord::Stop,
                    OrderWord::StopLimit,
                    OrderWord::TrailingStop,
                    OrderWord::Bracket,
                    OrderWord::Oto,
                    OrderWord::Oco,
                    OrderWord::MultiLeg,
                ],
                tifs: vec![
                    TifWord::Day,
                    TifWord::Gtc,
                    TifWord::Gtd,
                    TifWord::Fok,
                    TifWord::Ioc,
                    TifWord::EndOfWeek,
                    TifWord::EndOfMonth,
                    TifWord::NextEndOfMonth,
                ],
                sessions: SessionSet::regular_only(),
                short: Tri::Yes,
                constraints: constraints
                    .into_iter()
                    .filter(|word| {
                        *word != taji_plugin::vendor::brokerage::ConstraintWord::LimitLink
                    })
                    .collect(),
                ..OrderCoverage::default()
            },
        },
        ..CapabilityMatrix::default()
    }
}

/// The account's order path: the body off `orders::order_body`, a write's
/// answer the id off `Location`.
pub struct SchwabBroker {
    account: Arc<SchwabAccount>,
    /// Every order id a write here was answered or adopted: a read-back
    /// never adopts one again.
    acked: Mutex<HashSet<String>>,
    /// Every order id a `PUT` here was sent for and not refused ([`Self::read`]).
    replaced: Mutex<HashSet<String>>,
    /// Held across a place's or a replace's read before, write and
    /// read-back: a read-back never adopts what a concurrent twin placed.
    writing: tokio::sync::Mutex<()>,
    /// [`CALL_BUDGET`] but in a test that crosses it.
    call_budget: std::time::Duration,
}

impl SchwabBroker {
    #[must_use]
    pub fn new(account: Arc<SchwabAccount>) -> Self {
        Self {
            account,
            acked: Mutex::default(),
            replaced: Mutex::default(),
            writing: tokio::sync::Mutex::new(()),
            call_budget: CALL_BUDGET,
        }
    }

    /// `call`, or past its call budget an unconfirmed outcome for reconcile to settle.
    async fn within_call<T>(
        &self,
        what: &str,
        call: impl Future<Output = Result<T, BrokerageError>>,
    ) -> Result<T, BrokerageError> {
        tokio::time::timeout(self.call_budget, call)
            .await
            .unwrap_or_else(|_| {
                Err(BrokerageError::AckedUnconfirmed(format!(
                    "schwab {what} did not finish in {} s; reconcile will settle it",
                    self.call_budget.as_secs()
                )))
            })
    }

    fn acked(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.acked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn replaced(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.replaced
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// [`view`], but an order this broker's own `PUT` replaced stays `replaced`,
    /// which no pass takes as an end: one that lists it before the replace is
    /// booked would close an intent whose replacement works.
    fn read(&self, order: &Value) -> Option<OrderSnapshot> {
        let mut snap = view(order)?;
        if order["status"] == REPLACED && self.replaced().contains(&snap.order_id) {
            snap.state = REPLACED.to_ascii_lowercase();
        }
        Some(snap)
    }

    async fn status(&self, order_id: &str) -> Result<OrderSnapshot, BrokerageError> {
        let order = self.account.order(order_id).await?;
        self.read(&order)
            .ok_or_else(|| BrokerageError::Provider(format!("schwab: order {order_id} unread")))
    }

    /// A write's answer: the id `Location` named, `accepted`; Stadium's
    /// pass reads the order.
    fn accepted(&self, order_id: String) -> OrderSnapshot {
        self.acked().insert(order_id.clone());
        OrderSnapshot {
            native_id: Some(order_id.clone()),
            order_id,
            ref_id: None,
            state: "accepted".into(),
            cancelable: true,
            legs: Vec::new(),
            asked: None,
            why: None,
        }
    }

    /// `POST /orders`, never re-POSTed. Schwab takes no client id, so the
    /// account's order ids are listed first: an answer that does not prove
    /// the order absent ([`unconfirmed`]) reads the orders back against them.
    async fn place(&self, intent: &OrderIntent) -> Result<OrderSnapshot, BrokerageError> {
        let body = crate::orders::order_body(intent)?;
        let _writing = self.writing.lock().await;
        let from = readback_from();
        let before = self.account.orders(from).await;
        let cause = match self.account.place(&body).await {
            Ok(id) => return Ok(self.accepted(id)),
            Err(e) => unconfirmed(e)?,
        };
        let before = before.map_err(|e| {
            BrokerageError::AckedUnconfirmed(format!(
                "schwab: {cause}; AND the read before the POST failed ({e})"
            ))
        })?;
        tokio::time::sleep(READBACK_PAUSE).await;
        let id = self.readback(&body, from, &before, &cause).await?;
        log::warn!(
            "schwab: intent {} placed without a readable answer ({cause}); adopted {id} off the \
             read-back",
            intent.intent_id
        );
        Ok(self.accepted(id))
    }

    /// After a write whose answer does not say what it made: the one order
    /// listed now and not `before`, never one already acked, of `body`'s
    /// [`shaped`], in any status; none or several is `AckedUnconfirmed`.
    async fn readback(
        &self,
        body: &Value,
        from: jiff::Timestamp,
        before: &[Value],
        cause: &str,
    ) -> Result<String, BrokerageError> {
        let rows = self.account.orders(from).await.map_err(|e| {
            BrokerageError::AckedUnconfirmed(format!(
                "schwab: {cause}; AND the read-back failed ({e})"
            ))
        })?;
        let id = |row: &Value| row["orderId"].as_number().map(ToString::to_string);
        let mut old: HashSet<String> = before.iter().filter_map(id).collect();
        old.extend(self.acked().iter().cloned());
        let matches: Vec<String> = rows
            .iter()
            .filter(|row| shaped(row, body))
            .filter_map(id)
            .filter(|id| !old.contains(id))
            .collect();
        match <[String; 1]>::try_from(matches) {
            Ok([id]) => Ok(id),
            Err(many) => Err(BrokerageError::AckedUnconfirmed(format!(
                "schwab: {cause}; read-back since {from} lists {} matching {} orders",
                many.len(),
                first_symbol(body).unwrap_or("?")
            ))),
        }
    }

    /// `PUT /orders/{id}`: Schwab cancels the order and creates its
    /// replacement from the body. A group, a spread or an order the venue marks
    /// not editable is `NotInPlace`, and so is one filled in part, since the
    /// replacement could send its whole quantity again. An answer
    /// that does not name the replacement ([`unconfirmed`]) adopts the one
    /// the old order's `replacingOrderCollection` names, else reads the
    /// orders back as a place does.
    async fn replace(
        &self,
        order_id: &str,
        req: &taji_plugin::vendor::brokerage::ReplaceRequest,
    ) -> Result<taji_plugin::vendor::brokerage::ReplaceAck, BrokerageError> {
        if req.leg.is_some() {
            return Err(BrokerageError::NotInPlace(GROUP_UNPROVEN.into()));
        }
        let _writing = self.writing.lock().await;
        let order = self.account.order(order_id).await?;
        if grouped(&order) {
            return Err(BrokerageError::NotInPlace(GROUP_UNPROVEN.into()));
        }
        if let Some(why) = locked(&order) {
            return Err(BrokerageError::NotInPlace(why));
        }
        if filled_in_part(&order) {
            return Err(BrokerageError::NotInPlace(
                "schwab: order has filled in part; a cancel-and-create replace would re-send its \
                 full quantity"
                    .into(),
            ));
        }
        let body = repriced(request_of(&order)?, req)?;
        let from = readback_from();
        let before = self.account.orders(from).await;
        self.replaced().insert(order_id.to_string());
        let new_order_id = match self.account.replace(order_id, &body).await {
            Ok(id) => id,
            Err(e) => {
                let cause = unconfirmed(e).inspect_err(|_| {
                    self.replaced().remove(order_id);
                })?;
                tokio::time::sleep(READBACK_PAUSE).await;
                let id = self
                    .replacement(order_id, &body, from, before, cause)
                    .await?;
                log::warn!(
                    "schwab: order {order_id} replaced without a readable answer; adopted {id}"
                );
                id
            }
        };
        self.acked().insert(new_order_id.clone());
        Ok(taji_plugin::vendor::brokerage::ReplaceAck {
            replaced_order_id: order_id.to_string(),
            new_order_id,
            new_ref: None,
            state: "accepted".into(),
        })
    }

    /// `DELETE` on the order, or on each exit still working of a group whose
    /// entry filled: nothing documents a filled entry's `DELETE` reaching them.
    /// One may take its sibling down with it, so a refused `DELETE` is an error
    /// only while the group, read again, still has a member working.
    async fn cancel(&self, order_id: &str) -> Result<(), BrokerageError> {
        let exits = match self.account.order(order_id).await {
            Ok(order) if order["status"] == "FILLED" => still_working(&order),
            _ => Vec::new(),
        };
        if exits.is_empty() {
            return Ok(self.account.cancel(order_id).await?);
        }
        let mut answers = Vec::with_capacity(exits.len());
        for id in &exits {
            answers.push(self.account.cancel(id).await.map_err(Into::into));
        }
        let Err(e) = fan_out::cancelled(answers) else {
            return Ok(());
        };
        match self.account.order(order_id).await {
            Ok(order) if still_working(&order).is_empty() => Ok(()),
            _ => Err(e),
        }
    }

    /// The replacement of `order_id` after a PUT answered `cause`: the one
    /// its `replacingOrderCollection` names, else [`Self::readback`]'s.
    async fn replacement(
        &self,
        order_id: &str,
        body: &Value,
        from: jiff::Timestamp,
        before: Result<Vec<Value>, SchwabError>,
        mut cause: String,
    ) -> Result<String, BrokerageError> {
        match self.account.order(order_id).await {
            Ok(old) => {
                if let Some([new]) = old["replacingOrderCollection"]
                    .as_array()
                    .map(Vec::as_slice)
                    && let Some(id) = new["orderId"].as_number()
                {
                    return Ok(id.to_string());
                }
            }
            Err(e) => cause = format!("{cause}; AND the old order's read failed ({e})"),
        }
        let before = before.map_err(|e| {
            BrokerageError::AckedUnconfirmed(format!(
                "schwab: {cause}; AND the read before the PUT failed ({e})"
            ))
        })?;
        self.readback(body, from, &before, &cause).await
    }
}

impl ExecutionOps for SchwabBroker {
    fn broker_id(&self) -> &'static str {
        "schwab"
    }

    fn capabilities(&self) -> CapabilityMatrix {
        schwab_capabilities()
    }

    /// Schwab's order request takes no client ref; a lost ack is read back
    /// by attributes.
    fn expected_ref(&self, _intent: &OrderIntent) -> Option<String> {
        None
    }

    fn place_order(&self, _token: &str, intent: &OrderIntent) -> Boxed<'_, OrderSnapshot> {
        let intent = intent.clone();
        Box::pin(async move { self.within_call("place_order", self.place(&intent)).await })
    }

    fn order_status(&self, _token: &str, order_id: &str) -> Boxed<'_, OrderSnapshot> {
        let order_id = order_id.to_string();
        Box::pin(async move { self.status(&order_id).await })
    }

    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        since: jiff::Timestamp,
    ) -> Boxed<'_, Vec<OrderSnapshot>> {
        Box::pin(async move {
            let rows = self.account.orders(since).await?;
            rows.iter()
                .map(|row| {
                    self.read(row)
                        .ok_or_else(|| BrokerageError::Provider("schwab: an order unread".into()))
                })
                .collect()
        })
    }

    /// Fail-closed: a failed read is `Err`, never a flat book.
    fn positions(&self, _token: &str, _account: &str) -> Boxed<'_, Vec<InstrumentPosition>> {
        Box::pin(async move { Ok(positions(&self.account.read().await?)?) })
    }

    fn cancel_order(&self, _token: &str, order_id: &str) -> Boxed<'_, ()> {
        let order_id = order_id.to_string();
        Box::pin(async move {
            self.within_call("cancel_order", self.cancel(&order_id))
                .await
        })
    }

    /// `PUT /orders/{id}` replaces an equity or option order (schwab-py's
    /// `replace_order`), declared, not measured.
    fn supports_replace(
        &self,
        class: taji_plugin::vendor::brokerage::InstrumentClass,
    ) -> taji_plugin::vendor::brokerage::Tri {
        if matches!(
            class,
            taji_plugin::vendor::brokerage::InstrumentClass::Equity
                | taji_plugin::vendor::brokerage::InstrumentClass::Option
        ) {
            taji_plugin::vendor::brokerage::Tri::Yes
        } else {
            taji_plugin::vendor::brokerage::Tri::No
        }
    }

    fn replace_order(
        &self,
        _token: &str,
        order_id: &str,
        req: &taji_plugin::vendor::brokerage::ReplaceRequest,
    ) -> Boxed<'_, taji_plugin::vendor::brokerage::ReplaceAck> {
        let (order_id, req) = (order_id.to_string(), req.clone());
        Box::pin(async move {
            self.within_call("replace_order", self.replace(&order_id, &req))
                .await
        })
    }

    fn preview_order(
        &self,
        _token: &str,
        intent: &OrderIntent,
    ) -> Boxed<'_, taji_plugin::vendor::brokerage::OrderPreview> {
        let body = crate::orders::order_body(intent);
        Box::pin(async move { Ok(previewed(self.account.preview(&body?).await?)) })
    }

    fn exercise(
        &self,
        _token: &str,
        _req: &taji_plugin::vendor::brokerage::ExerciseRequest,
    ) -> Boxed<'_, ()> {
        Box::pin(async {
            Err(BrokerageError::unsent(
                "schwab",
                "an exercise: no source shows its body",
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::http::tests::client;
    use taji_plugin::vendor::brokerage::EquitySession;
    use taji_plugin::vendor::brokerage::intent::{Instrument, OcaMode, Stop, Tranche};

    async fn listing(server: &MockServer, hash: &str, times: u64) {
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/accountNumbers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"accountNumber": "00001234", "hashValue": hash},
                {"accountNumber": "00005678", "hashValue": "HASH-B"},
            ])))
            .expect(times)
            .mount(server)
            .await;
    }

    async fn account(server: &MockServer) -> Arc<SchwabAccount> {
        Arc::new(
            SchwabAccount::bind(client(server), |number| number == "00001234")
                .await
                .expect("listed")
                .expect("bound"),
        )
    }

    fn margin_account() -> Value {
        json!({
            "securitiesAccount": {
                "type": "MARGIN",
                "accountNumber": "00001234",
                "positions": [
                    {"longQuantity": 10.0, "shortQuantity": 0.0, "averagePrice": 187.25,
                     "marketValue": 1900.5,
                     "instrument": {"assetType": "EQUITY", "symbol": "AAPL"}},
                    {"longQuantity": 0.0, "shortQuantity": 2.0, "averagePrice": 3.1,
                     "marketValue": -640.0,
                     "instrument": {"assetType": "OPTION", "symbol": "AAPL  251219C00200000"}},
                ],
                "currentBalances": {
                    "buyingPower": 20000.5, "equity": 15000.0, "optionBuyingPower": 9000.25,
                    "maintenanceRequirement": 1200.0, "buyingPowerNonMarginableTrade": 4000.0,
                    "cashBalance": 5000.75,
                },
            },
            "aggregatedBalance": {"currentLiquidationValue": 15100.25, "liquidationValue": 15100.25},
        })
    }

    /// Margin: the maintenance requirement, the margin balance and the
    /// closing-only restriction; a cash account the restriction alone.
    #[tokio::test]
    async fn margin_reads_off_the_account() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        let mut body = margin_account();
        body["securitiesAccount"]["currentBalances"]["marginBalance"] = json!(-250.5);
        body["securitiesAccount"]["isClosingOnlyRestricted"] = json!(false);
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
        let reads = SchwabReads::new(account(&server).await);
        let margin = reads.margin("").await.unwrap().expect("a margin account's");
        assert_eq!(margin.maintenance.as_deref(), Some("1200.0"));
        assert_eq!(margin.used.as_deref(), Some("-250.5"));
        assert_eq!(margin.liquidation_only, Some(false));
        assert_eq!(margin.initial, None);
        let cash = json!({"securitiesAccount": {"type": "CASH", "isClosingOnlyRestricted": true,
            "currentBalances": {"cashAvailableForTrading": 10.0}}});
        let margin = super::margin(&cash).expect("the restriction");
        assert_eq!(
            (margin.maintenance, margin.liquidation_only),
            (None, Some(true))
        );
        assert!(super::margin(&json!({"securitiesAccount": {}})).is_none());
    }

    #[tokio::test]
    async fn the_listing_maps_each_number_to_its_hash() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        assert_eq!(
            account_numbers(&client(&server)).await.unwrap(),
            [
                ("00001234".to_string(), "HASH-A".to_string()),
                ("00005678".to_string(), "HASH-B".to_string()),
            ]
        );
    }

    #[tokio::test]
    async fn money_and_positions_read_off_the_account_by_its_hash() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A"))
            .and(query_param("fields", "positions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(margin_account()))
            .expect(2)
            .mount(&server)
            .await;
        let account = account(&server).await;
        let money = SchwabReads::new(account.clone()).money("").await.unwrap();
        assert_eq!(money.equity, "15100.25");
        assert_eq!(money.cash.as_deref(), Some("5000.75"));
        assert_eq!(money.buying_power.as_deref(), Some("20000.5"));
        assert_eq!(money.options_buying_power.as_deref(), Some("9000.25"));
        assert_eq!(money.maintenance_margin.as_deref(), Some("1200.0"));
        let held = SchwabBroker::new(account).positions("", "").await.unwrap();
        assert_eq!(held.len(), 2);
        assert_eq!(held[0].instrument_id, "AAPL");
        assert_eq!(held[0].side_quantity, Decimal::from(10));
        assert_eq!(
            held[0].avg_entry_price,
            Some(Decimal::from_str("187.25").unwrap())
        );
        assert_eq!(
            held[0].current_price,
            Some(Decimal::from_str("190.05").unwrap())
        );
        assert_eq!(held[1].instrument_id, "AAPL  251219C00200000");
        assert_eq!(held[1].side_quantity, Decimal::from(-2));
        assert_eq!(
            held[1].current_price,
            Some(Decimal::from_str("3.20").unwrap())
        );
    }

    #[test]
    fn a_cash_account_reads_its_own_liquidation_value() {
        let money = money(
            &json!({"securitiesAccount": {"type": "CASH", "currentBalances": {
                "liquidationValue": 12.34, "cashAvailableForTrading": 10.5, "totalCash": 12.34,
            }}}),
        )
        .unwrap();
        assert_eq!(money.equity, "12.34");
        assert_eq!(money.buying_power.as_deref(), Some("10.5"));
        assert_eq!(money.cash.as_deref(), Some("12.34"));
        assert!(super::money(&json!({})).is_err());
    }

    /// The fail-closed contract: a failed positions read is `Err`, never flat.
    #[tokio::test]
    async fn a_failed_positions_read_is_an_error() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let broker = SchwabBroker::new(account(&server).await);
        assert!(broker.positions("", "").await.is_err());
    }

    /// What the account read answered `body` holds.
    async fn held(body: Value) -> Result<Vec<InstrumentPosition>, BrokerageError> {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
        SchwabBroker::new(account(&server).await)
            .positions("", "")
            .await
    }

    /// An answer with no positions list is flat only where its own balances
    /// state every held value, and each is zero; any other is an error.
    #[tokio::test]
    async fn no_positions_list_is_flat_only_where_the_balances_hold_nothing() {
        let lists_none = |balances: Value| json!({"securitiesAccount": {"type": "CASH", "currentBalances": balances}});
        let nothing = json!({"longMarketValue": 0.0, "shortMarketValue": 0.0,
            "longOptionMarketValue": 0.0, "shortOptionMarketValue": 0.0, "cashBalance": 12.34});
        assert_eq!(held(lists_none(nothing.clone())).await.unwrap(), []);
        let mut empty = lists_none(json!({}));
        empty["securitiesAccount"]["positions"] = json!([]);
        assert_eq!(held(empty).await.unwrap(), []);

        let mut unread = vec![
            json!({}),
            lists_none(json!({})),
            lists_none(json!({"liquidationValue": 12.34, "cashAvailableForTrading": 12.34})),
        ];
        for field in [
            "longMarketValue",
            "shortMarketValue",
            "longOptionMarketValue",
            "shortOptionMarketValue",
        ] {
            let mut holding = nothing.clone();
            holding[field] = json!(-640.0);
            unread.push(lists_none(holding));
            let mut unstated = nothing.clone();
            unstated.as_object_mut().unwrap().remove(field);
            unread.push(lists_none(unstated));
        }
        let mut not_a_list = lists_none(nothing);
        not_a_list["securitiesAccount"]["positions"] = json!({});
        unread.push(not_a_list);
        for body in unread {
            let read = held(body.clone()).await;
            assert!(read.is_err(), "{body}: {read:?}");
        }
    }

    /// A position whose long or short quantity is missing is an error, never
    /// a zero on that side.
    #[tokio::test]
    async fn a_position_missing_a_quantity_is_an_error() {
        for field in ["longQuantity", "shortQuantity"] {
            let mut body = margin_account();
            body["securitiesAccount"]["positions"][0]
                .as_object_mut()
                .unwrap()
                .remove(field);
            let read = held(body).await;
            assert!(read.is_err(), "no {field}: {read:?}");
        }
    }

    #[tokio::test]
    async fn a_moved_hash_is_read_again_and_retried_once() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/accountNumbers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"accountNumber": "00001234", "hashValue": "HASH-A"},
            ])))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/accountNumbers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"accountNumber": "00001234", "hashValue": "HASH-NEW"},
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(json!({"message": "Invalid account hash"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-NEW"))
            .respond_with(ResponseTemplate::new(200).set_body_json(margin_account()))
            .expect(1)
            .mount(&server)
            .await;
        let account = account(&server).await;
        assert!(account.read().await.is_ok());
        assert_eq!(account.hash(), "HASH-NEW");
    }

    #[tokio::test]
    async fn orders_since_read_the_window_in_milliseconds_utc() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A/orders"))
            .and(query_param("fromEnteredTime", "2026-09-30T13:30:00.000Z"))
            .and(query_param("maxResults", "3000"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
                "session": "NORMAL", "duration": "DAY", "orderType": "LIMIT",
                "quantity": 10.0, "filledQuantity": 10.0, "price": 50,
                "orderLegCollection": [{"legId": 1, "instruction": "BUY", "quantity": 10.0,
                    "instrument": {"assetType": "EQUITY", "symbol": "BNDX"}}],
                "orderId": 999_000_006, "cancelable": false, "status": "FILLED",
                "orderActivityCollection": [{"activityType": "EXECUTION", "executionType": "FILL", "activityId": 42,
                    "executionLegs": [{"legId": 1, "quantity": 10.0, "price": 50,
                        "time": "2026-09-30T13:46:03+0000"}]}],
            }])))
            .expect(1)
            .mount(&server)
            .await;
        let broker = SchwabBroker::new(account(&server).await);
        let since: jiff::Timestamp = "2026-09-30T13:30:00Z".parse().unwrap();
        let orders = broker.orders_since("", "", since).await.unwrap();
        let [order] = orders.as_slice() else {
            panic!("{orders:?}")
        };
        assert_eq!(order.order_id, "999000006");
        assert_eq!(order.state, "filled");
        assert_eq!(order.legs[0].instrument_id, "BNDX");
        assert_eq!(order.legs[0].side, Side::Buy);
        assert_eq!(
            order.legs[0].executions[0].price,
            Decimal::from_str("50").unwrap()
        );
        assert_eq!(
            order.legs[0].executions[0].execution_id.as_deref(),
            Some("42-1")
        );
        let asked = order.asked.as_ref().expect("one leg");
        assert_eq!(asked.limit, Some(Decimal::from_str("50").unwrap()));
        assert_eq!(asked.tif, Some(Tif::Day));
    }

    /// A read from long ago is floored under a year: Schwab answered a
    /// 365-day window whose end carried milliseconds 400 `Invalid date range`
    /// (2026-10-08).
    #[tokio::test]
    async fn an_orders_read_from_long_ago_asks_less_than_a_year() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .expect(1)
            .mount(&server)
            .await;
        let account = account(&server).await;
        account.orders(jiff::Timestamp::UNIX_EPOCH).await.unwrap();
        let requests = server.received_requests().await.unwrap();
        let asked = requests
            .iter()
            .find(|r| r.url.path().ends_with("/orders"))
            .expect("the orders read");
        let word = |name: &str| -> jiff::Timestamp {
            let (_, value) = asked
                .url
                .query_pairs()
                .find(|(k, _)| k == name)
                .expect(name);
            value.parse().unwrap()
        };
        let span = word("toEnteredTime").duration_since(word("fromEnteredTime"));
        assert!(
            span < jiff::SignedDuration::from_hours(365 * 24),
            "{span:?}"
        );
    }

    #[test]
    fn the_orders_stamp_is_milliseconds_utc() {
        let at: jiff::Timestamp = "2024-03-29T00:00:00.5Z".parse().unwrap();
        assert_eq!(stamp(at), "2024-03-29T00:00:00.500Z");
    }

    fn limit_buy(symbol: &str, qty: i64, limit: Decimal) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "schwab_live_999000002".into(),
            source: taji_plugin::vendor::brokerage::OrderSource::Human,
            ref_price: limit,
            ref_price_asof: taji_plugin::clock::now(),
            kind: taji_plugin::vendor::brokerage::OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.into(),
                },
                side: Side::Buy,
                qty: Decimal::from(qty),
                entry: Some(taji_plugin::vendor::brokerage::Exec::Limit(limit)),
                exits: vec![],
                tif: Tif::Day,
                session: taji_plugin::vendor::brokerage::EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    fn working(id: u64, price: f64) -> Value {
        json!({
            "session": "NORMAL", "duration": "DAY", "orderType": "LIMIT",
            "complexOrderStrategyType": "NONE", "quantity": 1.0, "filledQuantity": 0.0,
            "price": price, "orderStrategyType": "SINGLE", "orderId": id,
            "cancelable": true, "editable": true, "status": "WORKING",
            "enteredTime": "2026-10-01T14:00:00+0000", "accountNumber": 999000002,
            "orderLegCollection": [{"orderLegType": "EQUITY", "legId": 1,
                "instrument": {"assetType": "EQUITY", "cusip": "037833100", "symbol": "AAPL"},
                "instruction": "BUY", "positionEffect": "OPENING", "quantity": 1.0}],
        })
    }

    /// A working order's fills are reported as it fills: each `FILL`
    /// activity one execution under its own id and its own quantity, so a
    /// later read adds a new id and never regrows an old one.
    #[test]
    fn a_working_partial_reports_each_fill_under_its_own_id() {
        let fill = |id: u64, qty: f64, price: f64| {
            json!({"activityType": "EXECUTION", "activityId": id, "executionType": "FILL",
                "quantity": qty, "orderRemainingQuantity": 0.0,
                "executionLegs": [{"legId": 1, "quantity": qty, "mismarkedQuantity": 0.0,
                    "price": price, "time": "2026-10-01T14:01:00+0000", "instrumentId": 1}]})
        };
        let read = |activities: Vec<Value>| {
            let mut order = working(1001, 120.0);
            order["quantity"] = json!(3.0);
            order["orderActivityCollection"] = Value::Array(activities);
            let snap = snapshot(&order).expect("a snapshot");
            let fills: Vec<(String, Decimal)> = snap.legs[0]
                .executions
                .iter()
                .map(|e| (e.execution_id.clone().expect("an id"), e.quantity))
                .collect();
            (snap.state, fills)
        };
        assert_eq!(
            read(vec![fill(7, 1.0, 120.0)]),
            (
                "working".to_string(),
                vec![("7-1".to_string(), Decimal::ONE)]
            )
        );
        assert_eq!(
            read(vec![fill(7, 1.0, 120.0), fill(8, 1.0, 119.5)]).1,
            [
                ("7-1".to_string(), Decimal::ONE),
                ("8-1".to_string(), Decimal::ONE)
            ]
        );
    }

    /// A one-leg order's leg states the order's `filledQuantity`; a multi-leg
    /// order's, counted in the order's units, states none.
    #[test]
    fn a_one_leg_order_states_its_cumulative() {
        let mut order = working(1002, 120.0);
        order["quantity"] = json!(3.0);
        order["filledQuantity"] = json!(2.0);
        assert_eq!(
            snapshot(&order).expect("a snapshot").legs[0].filled,
            Some(Decimal::TWO)
        );
        let mut second = order["orderLegCollection"][0].clone();
        second["legId"] = json!(2);
        second["instrument"]["symbol"] = json!("MSFT");
        order["orderLegCollection"]
            .as_array_mut()
            .expect("legs")
            .push(second);
        let snap = snapshot(&order).expect("a snapshot");
        assert_eq!(snap.legs.len(), 2);
        assert!(snap.legs.iter().all(|leg| leg.filled.is_none()));
    }

    /// Every member of a TRIGGER bracket is a named leg of its entry: the
    /// canceled target, the filled stop with its execution; while the stop
    /// works it reads a word no terminal maps.
    #[test]
    fn a_triggers_entry_names_its_take_and_stop() {
        let filled = |mut order: Value, activity: u64, price: f64| {
            order["status"] = json!("FILLED");
            order["cancelable"] = json!(false);
            order["orderActivityCollection"] = json!([{"activityType": "EXECUTION",
                "activityId": activity, "executionType": "FILL", "quantity": 1.0,
                "orderRemainingQuantity": 0.0, "executionLegs": [{"legId": 1, "quantity": 1.0,
                    "mismarkedQuantity": 0.0, "price": price,
                    "time": "2026-10-01T15:00:00+0000", "instrumentId": 1}]}]);
            order
        };
        let sell = |mut order: Value| {
            order["orderLegCollection"][0]["instruction"] = json!("SELL");
            order
        };
        let mut stop = sell(working(2003, 0.0));
        stop["orderType"] = json!("STOP");
        stop["stopPrice"] = json!(11.27);
        let group = |target: Value, stop: Value| {
            let mut entry = filled(working(999000014, 14.97), 7, 14.97);
            entry["orderStrategyType"] = json!("TRIGGER");
            entry["childOrderStrategies"] = json!([{
                "orderStrategyType": "OCO", "status": "WORKING",
                "childOrderStrategies": [target, stop],
            }]);
            view(&entry).expect("a view")
        };
        let named = |snap: &OrderSnapshot| -> Vec<_> {
            snap.legs
                .iter()
                .map(|l| {
                    (
                        l.role,
                        l.order_id.clone(),
                        l.state.clone(),
                        l.executions.len(),
                    )
                })
                .collect()
        };
        let working_stop = group(sell(working(2002, 15.27)), stop.clone());
        assert_eq!(
            named(&working_stop)[2],
            (
                Some(LegRole::Stop),
                Some("2003".into()),
                Some("working".into()),
                0
            )
        );
        let mut target = sell(working(2002, 15.27));
        target["status"] = json!("CANCELED");
        target["cancelable"] = json!(false);
        let done = group(target, filled(stop, 9, 11.2));
        assert_eq!(
            named(&done),
            [
                (Some(LegRole::Entry), None, None, 1),
                (
                    Some(LegRole::Take),
                    Some("2002".into()),
                    Some("canceled".into()),
                    0
                ),
                (
                    Some(LegRole::Stop),
                    Some("2003".into()),
                    Some("filled".into()),
                    1
                ),
            ]
        );
        assert_eq!(
            done.legs[2].executions[0].execution_id.as_deref(),
            Some("9-1")
        );
    }

    /// A cancel is listed as an `EXECUTION` activity of type `CANCELED`
    /// whose leg names the cancelled quantity at price 0: never a fill.
    #[test]
    fn a_canceled_activity_is_no_fill() {
        let mut order = working(1001, 120.0);
        order["status"] = json!("CANCELED");
        order["orderActivityCollection"] = json!([{"activityType": "EXECUTION",
            "activityId": 9, "executionType": "CANCELED", "quantity": 1.0,
            "orderRemainingQuantity": 0.0, "executionLegs": [{"legId": 1, "quantity": 1.0,
                "mismarkedQuantity": 0.0, "price": 0.0, "time": "2026-10-01T15:00:00+0000",
                "instrumentId": 1}]}]);
        let snap = snapshot(&order).expect("a snapshot");
        assert_eq!(snap.state, "canceled");
        assert!(snap.legs[0].executions.is_empty(), "{:?}", snap.legs);
    }

    /// A canceled or expired order that filled 2 of 5 keeps its own word and
    /// its fill, a terminal partial where it lists no execution; one that
    /// claims all 5 filled contradicts itself and is unread.
    #[test]
    fn a_canceled_order_with_part_filled_keeps_its_word() {
        let ended = |status: &str, filled: f64| {
            let mut order = working(1001, 120.0);
            order["status"] = json!(status);
            order["cancelable"] = json!(false);
            order["quantity"] = json!(5.0);
            order["filledQuantity"] = json!(filled);
            order["orderActivityCollection"] = json!([{"activityType": "EXECUTION",
                "activityId": 7, "executionType": "FILL", "quantity": filled,
                "orderRemainingQuantity": 5.0 - filled, "executionLegs": [{"legId": 1,
                    "quantity": filled, "mismarkedQuantity": 0.0, "price": 120.0,
                    "time": "2026-10-01T14:01:00+0000", "instrumentId": 1}]}]);
            order
        };
        for status in ["CANCELED", "EXPIRED"] {
            let snap = snapshot(&ended(status, 2.0)).expect("a snapshot");
            assert_eq!(snap.state, status.to_ascii_lowercase());
            assert_eq!(snap.legs[0].executions[0].quantity, Decimal::TWO);
            assert!(snapshot(&ended(status, 5.0)).is_none(), "{status}");
            let mut unlisted = ended(status, 2.0);
            unlisted["orderActivityCollection"] = json!([]);
            let snap = snapshot(&unlisted).expect("a snapshot");
            assert_eq!(snap.state, TERMINAL_PARTIAL_STATE, "{status}");
        }
        assert_eq!(
            snapshot(&ended("FILLED", 5.0)).expect("a snapshot").state,
            "filled"
        );
    }

    /// A one-leg option order's `OptionInstruction` is its effect; an
    /// equity's instruction names none, and a spread asks nothing.
    #[test]
    fn an_option_instruction_reads_as_its_effect() {
        let option = |instruction: &str| {
            let mut order = working(1001, 1.25);
            order["orderLegCollection"] = json!([{"orderLegType": "OPTION", "legId": 1,
                "instrument": {"assetType": "OPTION", "symbol": "AAPL  261218C00200000"},
                "instruction": instruction, "quantity": 1.0}]);
            order
        };
        for (instruction, effect) in [
            ("BUY_TO_OPEN", PositionIntentEffect::Open),
            ("SELL_TO_OPEN", PositionIntentEffect::Open),
            ("BUY_TO_CLOSE", PositionIntentEffect::Close),
            ("SELL_TO_CLOSE", PositionIntentEffect::Close),
        ] {
            let snap = snapshot(&option(instruction)).expect("a snapshot");
            assert_eq!(
                snap.asked.expect("one leg").effect,
                Some(effect),
                "{instruction}"
            );
        }
        for instruction in ["BUY", "SELL", "SELL_SHORT", "BUY_TO_COVER"] {
            let mut order = working(1001, 120.0);
            order["orderLegCollection"][0]["instruction"] = json!(instruction);
            let snap = snapshot(&order).expect("a snapshot");
            assert_eq!(snap.asked.expect("one leg").effect, None, "{instruction}");
        }
        let mut spread = option("BUY_TO_OPEN");
        let mut short = spread["orderLegCollection"][0].clone();
        short["legId"] = json!(2);
        short["instruction"] = json!("SELL_TO_OPEN");
        short["instrument"]["symbol"] = json!("AAPL  261218C00210000");
        spread["orderLegCollection"]
            .as_array_mut()
            .expect("legs")
            .push(short);
        assert_eq!(snapshot(&spread).expect("a snapshot").asked, None);
    }

    #[tokio::test]
    async fn place_does_not_follow_a_redirect() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(307).insert_header("Location", "/elsewhere"))
            .mount(&server)
            .await;
        let err = account(&server)
            .await
            .place(&json!({"orderType": "MARKET"}))
            .await
            .unwrap_err();
        let posts = server.received_requests().await.unwrap();
        assert_eq!(
            posts.iter().filter(|r| r.method.as_str() == "POST").count(),
            1
        );
        assert!(
            matches!(err, SchwabError::Status { status: 307, .. }),
            "{err}"
        );
    }

    /// Place posts the body and answers the id off `Location`; replace PUTs
    /// the order's own request fields at the new price and answers the new
    /// id; cancel DELETEs; preview reads the commission and
    /// the warnings. All on wiremock.
    #[tokio::test]
    async fn place_read_replace_cancel_and_preview_off_wiremock() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        listed(&server, vec![json!([])]).await;
        let orders = "/trader/v1/accounts/HASH-A/orders";
        Mock::given(method("POST"))
            .and(path(orders))
            .and(wiremock::matchers::body_json(json!({
                "orderType": "LIMIT", "price": "120", "session": "NORMAL", "duration": "DAY",
                "orderStrategyType": "SINGLE",
                "orderLegCollection": [{"instruction": "BUY", "quantity": 1,
                    "instrument": {"symbol": "AAPL", "assetType": "EQUITY"}}],
            })))
            .respond_with(ResponseTemplate::new(201).insert_header(
                "Location",
                format!("{}{orders}/1001", server.uri()).as_str(),
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{orders}/1001")))
            .respond_with(ResponseTemplate::new(200).set_body_json(working(1001, 120.0)))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path(format!("{orders}/1001")))
            .and(wiremock::matchers::body_json(json!({
                "session": "NORMAL", "duration": "DAY", "orderType": "LIMIT",
                "complexOrderStrategyType": "NONE", "quantity": 1.0, "price": "121",
                "orderStrategyType": "SINGLE",
                "orderLegCollection": [{"instruction": "BUY", "quantity": 1.0,
                    "instrument": {"symbol": "AAPL", "assetType": "EQUITY"}}],
            })))
            .respond_with(
                ResponseTemplate::new(201)
                    .insert_header("Location", format!("{orders}/999000015").as_str()),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{orders}/999000015")))
            .respond_with(ResponseTemplate::new(200).set_body_json(working(999000015, 121.0)))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path(format!("{orders}/999000015")))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/trader/v1/accounts/HASH-A/previewOrder"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "orderStrategy": {"price": 120.0, "orderValue": 120.0},
                "orderValidationResult": {"warns": [{"message": "outside the day's range"}]},
                "commissionAndFee": {
                    "commission": {"commissionLegs": [{"commissionValues": [{"value": 0.0, "type": "COMMISSION"}]}]},
                    "fee": {"feeLegs": [{"feeValues": [{"value": 0.01, "type": "SEC_FEE"}]}]}},
            })))
            .expect(1)
            .mount(&server)
            .await;
        let broker = SchwabBroker::new(account(&server).await);
        let intent = limit_buy("AAPL", 1, Decimal::new(120, 0));

        let placed = broker.place_order("", &intent).await.unwrap();
        assert_eq!(
            (placed.order_id.as_str(), placed.state.as_str()),
            ("1001", "accepted")
        );
        assert!(placed.cancelable);
        // The id `Location` named is the venue's own, in the journal's ack.
        assert_eq!(placed.native_id.as_deref(), Some("1001"));
        let req = taji_plugin::vendor::brokerage::ReplaceRequest::new(
            None,
            Some(Decimal::new(121, 0)),
            None,
        )
        .unwrap();
        let ack = broker.replace_order("", "1001", &req).await.unwrap();
        assert_eq!(
            (
                ack.replaced_order_id.as_str(),
                ack.new_order_id.as_str(),
                ack.state.as_str()
            ),
            ("1001", "999000015", "accepted")
        );
        // A replace mints a new venue id; its row names it.
        let replaced = broker.order_status("", "999000015").await.unwrap();
        assert_eq!(replaced.native_id.as_deref(), Some("999000015"));
        broker.cancel_order("", "999000015").await.unwrap();
        let preview = broker.preview_order("", &intent).await.unwrap();
        assert_eq!(preview.estimated_cost, Some(Decimal::new(120, 0)));
        assert_eq!(preview.commission, Some(Decimal::new(1, 2)));
        assert_eq!(preview.warnings, ["warn: outside the day's range"]);
    }

    /// A place answers off the POST's `Location`, `accepted` under the
    /// venue's own id, and reads nothing back: Stadium's pass reads it.
    #[tokio::test]
    async fn a_place_answers_off_the_post_with_no_read_back() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        listed(&server, vec![json!([])]).await;
        let orders = "/trader/v1/accounts/HASH-A/orders";
        Mock::given(method("POST"))
            .and(path(orders))
            .respond_with(
                ResponseTemplate::new(201)
                    .insert_header("Location", format!("{orders}/1003").as_str()),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{orders}/1003")))
            .respond_with(ResponseTemplate::new(200).set_body_json(working(1003, 120.0)))
            .expect(0)
            .mount(&server)
            .await;
        let broker = SchwabBroker::new(account(&server).await);
        let placed = broker
            .place_order("", &limit_buy("AAPL", 1, Decimal::new(120, 0)))
            .await
            .unwrap();
        assert_eq!(
            (placed.state.as_str(), placed.native_id.as_deref()),
            ("accepted", Some("1003"))
        );
    }

    /// Whether an orders read asks the window a place reads around its POST:
    /// entered since a minute before it, up to now, 3000 rows.
    fn the_window(request: &wiremock::Request) -> bool {
        let query: std::collections::HashMap<_, _> = request.url.query_pairs().collect();
        let from = query
            .get("fromEnteredTime")
            .and_then(|from| from.parse::<jiff::Timestamp>().ok());
        from.is_some_and(|from| {
            (59..=65).contains(&taji_plugin::clock::now().duration_since(from).as_secs())
        }) && query.contains_key("toEnteredTime")
            && query.get("maxResults").is_some_and(|max| max == "3000")
    }

    /// The account's orders listing, `reads[i]` the i-th read's answer and
    /// the last every read after; each read must ask [`the_window`]. Each
    /// closes its connection, so a POST after it opens its own.
    async fn listed(server: &MockServer, reads: Vec<Value>) {
        let last = reads.len() - 1;
        for (i, rows) in reads.into_iter().enumerate() {
            let mock = Mock::given(method("GET"))
                .and(path("/trader/v1/accounts/HASH-A/orders"))
                .and(the_window)
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("Connection", "close")
                        .set_body_json(rows),
                );
            let mock = if i == last {
                mock
            } else {
                mock.up_to_n_times(1)
            };
            mock.mount(server).await;
        }
    }

    /// How many `fromEnteredTime`s the orders reads `server` received
    /// asked; never more than one.
    async fn one_window(server: &MockServer) -> usize {
        let froms: std::collections::HashSet<String> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "GET" && r.url.path().ends_with("/orders"))
            .filter_map(|r| {
                r.url
                    .query_pairs()
                    .find(|(k, _)| k == "fromEnteredTime")
                    .map(|(_, v)| v.into_owned())
            })
            .collect();
        assert!(froms.len() <= 1, "{froms:?}");
        froms.len()
    }

    /// The account at `HASH-A` over `base`, bound without a listing so the
    /// POST opens the first connection.
    fn account_at(server: &MockServer, base: &str) -> Arc<SchwabAccount> {
        Arc::new(SchwabAccount {
            client: crate::http::tests::client_at(server, base),
            number: "00001234".into(),
            hash: Mutex::new("HASH-A".into()),
        })
    }

    /// A lost ack on `intent`, `before` listed ahead of the POST and `after`
    /// on the read-back.
    async fn lost_ack(
        intent: &OrderIntent,
        before: Value,
        after: Value,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let server = MockServer::start().await;
        listed(&server, vec![before, after]).await;
        let base = crate::http::tests::dropping_posts(&server).await;
        SchwabBroker::new(account_at(&server, &base))
            .place_order("", intent)
            .await
    }

    /// A POST the venue never answers ends at the write bound and is read back.
    #[tokio::test]
    async fn a_place_the_venue_never_answers_is_read_back() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        Mock::given(method("POST"))
            .and(path("/trader/v1/accounts/HASH-A/orders"))
            .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(60)))
            .mount(&server)
            .await;
        listed(&server, vec![json!([]), json!([working(1003, 120.0)])]).await;
        let mut client = client(&server);
        client.write_timeout = std::time::Duration::from_millis(100);
        let account = SchwabAccount::bind(client, |number| number == "00001234")
            .await
            .expect("listed")
            .expect("bound");
        let placed = SchwabBroker::new(Arc::new(account))
            .place_order("", &limit_buy("AAPL", 1, Decimal::new(120, 0)))
            .await;
        assert_eq!(placed.unwrap().order_id, "1003");
    }

    /// A broker over `server` whose calls end at 200 ms.
    async fn hurried(server: &MockServer) -> SchwabBroker {
        let mut broker = SchwabBroker::new(account(server).await);
        broker.call_budget = std::time::Duration::from_millis(200);
        broker
    }

    /// The read ahead of the POST never answers: the whole place, not the POST alone, ends
    /// at the call's budget.
    #[tokio::test]
    async fn a_place_whose_pre_read_never_answers_ends_at_the_call_budget() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A/orders"))
            .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(60)))
            .mount(&server)
            .await;
        let err = hurried(&server)
            .await
            .place_order("", &limit_buy("AAPL", 1, Decimal::new(120, 0)))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains("place_order did not finish")),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn a_cancel_the_venue_never_answers_ends_at_the_call_budget() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A/orders/1003"))
            .respond_with(ResponseTemplate::new(200).set_body_json(working(1003, 120.0)))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(60)))
            .mount(&server)
            .await;
        let err = hurried(&server)
            .await
            .cancel_order("", "1003")
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains("cancel_order did not finish")),
            "{err:?}"
        );
    }

    /// A 429 on an order POST does not say the order did not land: the
    /// orders are read back, as after a lost answer, never re-POSTed, over
    /// the window the read before the POST asked.
    #[tokio::test]
    async fn a_429_on_a_place_is_read_back() {
        for (rows, adopted) in [(json!([working(1003, 120.0)]), true), (json!([]), false)] {
            let server = MockServer::start().await;
            listing(&server, "HASH-A", 1).await;
            Mock::given(method("POST"))
                .and(path("/trader/v1/accounts/HASH-A/orders"))
                .respond_with(ResponseTemplate::new(429))
                .expect(1)
                .mount(&server)
                .await;
            listed(&server, vec![json!([]), rows]).await;
            let placed = SchwabBroker::new(account(&server).await)
                .place_order("", &limit_buy("AAPL", 1, Decimal::new(120, 0)))
                .await;
            assert_eq!(one_window(&server).await, 1);
            match (placed, adopted) {
                (Ok(placed), true) => assert_eq!(placed.order_id, "1003"),
                (Err(BrokerageError::AckedUnconfirmed(_)), false) => {}
                (other, _) => panic!("{other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn a_4xx_is_a_determinate_refusal() {
        for (status, refused) in [(422, true), (500, false)] {
            let server = MockServer::start().await;
            listing(&server, "HASH-A", 1).await;
            listed(&server, vec![json!([])]).await;
            Mock::given(method("POST"))
                .and(path("/trader/v1/accounts/HASH-A/orders"))
                .respond_with(ResponseTemplate::new(status).set_body_json(json!({"message": "no"})))
                .mount(&server)
                .await;
            let err = SchwabBroker::new(account(&server).await)
                .place_order("", &limit_buy("AAPL", 1, Decimal::new(120, 0)))
                .await
                .unwrap_err();
            if refused {
                assert!(
                    matches!(err, BrokerageError::Refused { status: 422, .. }),
                    "{err:?}"
                );
            } else {
                assert!(
                    matches!(err, BrokerageError::AckedUnconfirmed(_)),
                    "{err:?}"
                );
            }
        }
    }

    /// The POST's connection closes unanswered: the one new working AAPL buy
    /// at 120 is adopted, a twin listed before the POST and a 121 neighbour
    /// are not.
    #[tokio::test]
    async fn a_transport_error_after_the_post_reads_the_order_back() {
        let placed = lost_ack(
            &limit_buy("AAPL", 1, Decimal::new(120, 0)),
            json!([working(1001, 120.0)]),
            json!([
                working(1001, 120.0),
                working(999000015, 121.0),
                working(1003, 120.0)
            ]),
        )
        .await
        .unwrap();
        assert_eq!(
            (placed.order_id.as_str(), placed.state.as_str()),
            ("1003", "accepted")
        );
    }

    #[tokio::test]
    async fn a_read_back_with_two_candidates_is_acked_unconfirmed() {
        let err = lost_ack(
            &limit_buy("AAPL", 1, Decimal::new(120, 0)),
            json!([]),
            json!([working(1003, 120.0), working(1004, 120.0)]),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains("lists 2 matching AAPL")),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn a_read_back_with_no_candidates_is_acked_unconfirmed() {
        let err = lost_ack(
            &limit_buy("AAPL", 1, Decimal::new(120, 0)),
            json!([]),
            json!([working(999000015, 121.0)]),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains("lists 0 matching AAPL")),
            "{err:?}"
        );
    }

    /// A read-back never adopts an order Taji was already answered: an
    /// identical 1 AAPL limit acked a moment ago, whether the read before
    /// the second POST lists it yet or not.
    #[tokio::test]
    async fn an_identical_order_already_acked_is_not_adopted() {
        for reads in [
            vec![json!([working(1003, 120.0)])],
            vec![json!([]), json!([]), json!([working(1003, 120.0)])],
        ] {
            let server = MockServer::start().await;
            listing(&server, "HASH-A", 1).await;
            listed(&server, reads).await;
            let orders = "/trader/v1/accounts/HASH-A/orders";
            Mock::given(method("POST"))
                .and(path(orders))
                .respond_with(
                    ResponseTemplate::new(201)
                        .insert_header("Location", format!("{orders}/1003").as_str()),
                )
                .up_to_n_times(1)
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path(orders))
                .respond_with(ResponseTemplate::new(429))
                .mount(&server)
                .await;
            let broker = SchwabBroker::new(account(&server).await);
            let intent = || limit_buy("AAPL", 1, Decimal::new(120, 0));
            let first = broker.place_order("", &intent()).await.unwrap();
            assert_eq!(first.order_id, "1003");
            let err = broker.place_order("", &intent()).await.unwrap_err();
            assert!(
                matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains("lists 0 matching AAPL")),
                "{err:?}"
            );
        }
    }

    /// A 2xx naming no order (Schwab omits `Location` on an instant fill)
    /// and a 5xx do not say the order is absent: each is read back, and the
    /// one new match, filled, is adopted.
    #[tokio::test]
    async fn a_2xx_without_location_or_a_5xx_reads_the_order_back() {
        let mut filled = working(1005, 120.0);
        filled["status"] = json!("FILLED");
        for answer in [ResponseTemplate::new(201), ResponseTemplate::new(503)] {
            let server = MockServer::start().await;
            listing(&server, "HASH-A", 1).await;
            listed(&server, vec![json!([]), json!([filled.clone()])]).await;
            Mock::given(method("POST"))
                .and(path("/trader/v1/accounts/HASH-A/orders"))
                .respond_with(answer)
                .expect(1)
                .mount(&server)
                .await;
            let placed = SchwabBroker::new(account(&server).await)
                .place_order("", &limit_buy("AAPL", 1, Decimal::new(120, 0)))
                .await
                .unwrap();
            assert_eq!(placed.order_id, "1005");
        }
    }

    /// A vertical put spread: buy the 45, sell the 43, two of each.
    fn spread() -> OrderIntent {
        use taji_plugin::vendor::brokerage::intent::{
            Leg, NetPrice, OptionRight, PositionIntentEffect,
        };
        let put = |strike: i64, side| Leg {
            instrument: Instrument::Option {
                root: "XYZ".into(),
                expiry: jiff::civil::date(2024, 3, 15),
                strike: Decimal::from(strike),
                right: OptionRight::Put,
            },
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        let mut intent = limit_buy("XYZ", 1, Decimal::ONE);
        intent.kind = taji_plugin::vendor::brokerage::OrderKind::Spread {
            legs: vec![put(45, Side::Buy), put(43, Side::Sell)],
            qty: Decimal::TWO,
            net: NetPrice::Debit(Decimal::new(10, 2)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        intent
    }

    /// An OCO exit on 1 AAPL held: take at 15.27, stop at 11.27.
    fn oco_exit() -> OrderIntent {
        let mut intent = limit_buy("AAPL", 1, Decimal::ONE);
        intent.kind = taji_plugin::vendor::brokerage::OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: None,
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: Some(Decimal::new(1527, 2)),
                stop: Stop {
                    price: Decimal::new(1127, 2),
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
        intent
    }

    /// `body` as Schwab lists it: under `id`, working, its prices numbers, and
    /// each member's legs in reverse order.
    fn listed_as(body: &Value, id: u64) -> Value {
        fn list(member: &mut Value) {
            for key in ["price", "stopPrice"] {
                if let Some(px) = member[key].as_str() {
                    member[key] = json!(px.parse::<f64>().unwrap());
                }
            }
            if let Some(legs) = member["orderLegCollection"].as_array_mut() {
                legs.reverse();
            }
            member["status"] = json!("WORKING");
            for child in member["childOrderStrategies"]
                .as_array_mut()
                .into_iter()
                .flatten()
            {
                list(child);
            }
        }
        let mut row = body.clone();
        list(&mut row);
        row["orderId"] = json!(id);
        row
    }

    /// A lost ack on a spread or an OCO exit reads its shape back: the one
    /// new order with the same strategy, types, prices, legs in any order and
    /// children is adopted; one whose legs differ is not.
    #[tokio::test]
    async fn a_lost_ack_on_a_spread_or_an_oco_reads_its_shape_back() {
        for (intent, symbol) in [(spread(), "XYZ   240315P00045000"), (oco_exit(), "AAPL")] {
            let body = crate::orders::order_body(&intent).unwrap();
            let row = listed_as(&body, 1003);
            let placed = lost_ack(&intent, json!([]), json!([row.clone()]))
                .await
                .unwrap();
            assert_eq!(placed.order_id, "1003", "{symbol}");
            let mut other = row;
            let leg = if other["orderLegCollection"].is_array() {
                &mut other["orderLegCollection"][0]
            } else {
                &mut other["childOrderStrategies"][1]["orderLegCollection"][0]
            };
            leg["quantity"] = json!(3.0);
            let err = lost_ack(&intent, json!([]), json!([other]))
                .await
                .unwrap_err();
            assert!(
                matches!(&err, BrokerageError::AckedUnconfirmed(why)
                    if why.contains(&format!("lists 0 matching {symbol} "))),
                "{err:?}"
            );
        }
    }

    /// Two identical orders placed at once: the first answered 503 without
    /// landing, the second landing at once but answered late. The first's
    /// read-back must not adopt the second's order, so no two intents claim
    /// one order.
    #[tokio::test]
    async fn a_read_back_never_adopts_a_concurrent_twins_order() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        listed(
            &server,
            vec![json!([]), json!([]), json!([working(1004, 120.0)])],
        )
        .await;
        let orders = "/trader/v1/accounts/HASH-A/orders";
        Mock::given(method("POST"))
            .and(path(orders))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(orders))
            .respond_with(
                ResponseTemplate::new(201)
                    .insert_header("Location", format!("{orders}/1004").as_str())
                    .set_delay(std::time::Duration::from_secs(2)),
            )
            .mount(&server)
            .await;
        let broker = SchwabBroker::new(account(&server).await);
        let (a, b) = (
            limit_buy("AAPL", 1, Decimal::new(120, 0)),
            limit_buy("AAPL", 1, Decimal::new(120, 0)),
        );
        let (a, b) = tokio::join!(broker.place_order("", &a), broker.place_order("", &b));
        let claimed: Vec<String> = [&a, &b]
            .into_iter()
            .filter_map(|placed| placed.as_ref().ok().map(|s| s.order_id.clone()))
            .collect();
        assert_eq!(claimed, ["1004"], "{a:?} {b:?}");
    }

    /// The account's order 1001 as two reads: `first` before the PUT, `then`
    /// every read after.
    async fn read_twice(server: &MockServer, first: Value, then: Value) {
        let at = "/trader/v1/accounts/HASH-A/orders/1001";
        Mock::given(method("GET"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(first))
            .up_to_n_times(1)
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(then))
            .mount(server)
            .await;
    }

    /// Order 1001 repriced to a 121 limit, the PUT answered `answer`.
    async fn reprice(
        server: &MockServer,
        answer: ResponseTemplate,
    ) -> Result<String, BrokerageError> {
        Mock::given(method("PUT"))
            .and(path("/trader/v1/accounts/HASH-A/orders/1001"))
            .respond_with(answer)
            .expect(1)
            .mount(server)
            .await;
        let req = taji_plugin::vendor::brokerage::ReplaceRequest::new(
            None,
            Some(Decimal::new(121, 0)),
            None,
        )
        .unwrap();
        SchwabBroker::new(account(server).await)
            .replace_order("", "1001", &req)
            .await
            .map(|ack| ack.new_order_id)
    }

    /// A replace answered 2xx with no `Location` names its replacement on the
    /// old order's `replacingOrderCollection`: that one is adopted.
    #[tokio::test]
    async fn a_replace_answered_without_its_id_adopts_the_old_orders_replacement() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        listed(&server, vec![json!([working(1001, 120.0)])]).await;
        let mut replaced = working(1001, 120.0);
        replaced["status"] = json!("REPLACED");
        replaced["cancelable"] = json!(false);
        replaced["replacingOrderCollection"] = json!([working(2002, 121.0)]);
        read_twice(&server, working(1001, 120.0), replaced).await;
        assert_eq!(
            reprice(&server, ResponseTemplate::new(201)).await.unwrap(),
            "2002"
        );
    }

    /// Order 1001 as Schwab lists it once replaced, `filled` of its 10 done.
    fn retired(filled: i64) -> Value {
        let mut order = working(1001, 120.0);
        order["status"] = json!("REPLACED");
        order["cancelable"] = json!(false);
        order["quantity"] = json!(10.0);
        order["filledQuantity"] = json!(filled);
        order
    }

    /// An order replaced outside Taji is over: it reads `canceled`, over a
    /// part filled with no execution listed its partial word.
    #[tokio::test]
    async fn an_order_replaced_elsewhere_reads_canceled() {
        for (filled, state) in [(0, "canceled"), (4, TERMINAL_PARTIAL_STATE)] {
            let server = MockServer::start().await;
            listing(&server, "HASH-A", 1).await;
            listed(&server, vec![json!([retired(filled)])]).await;
            let broker = SchwabBroker::new(account(&server).await);
            let orders = broker.orders_since("", "", readback_from()).await.unwrap();
            assert_eq!(orders[0].state, state, "{filled} filled");
        }
    }

    /// An order this broker's own `PUT` replaced stays unfinished to a pass
    /// that lists it before the replace is booked, answered or not: a
    /// `canceled` there would close an intent whose replacement works. One
    /// whose `PUT` was refused was not replaced here.
    #[tokio::test]
    async fn an_order_replaced_here_reads_replaced() {
        for (answer, state) in [
            (
                ResponseTemplate::new(201)
                    .insert_header("Location", "/trader/v1/accounts/HASH-A/orders/2002"),
                "replaced",
            ),
            (ResponseTemplate::new(503), "replaced"),
            (ResponseTemplate::new(400), "canceled"),
        ] {
            let server = MockServer::start().await;
            listing(&server, "HASH-A", 1).await;
            listed(&server, vec![json!([]), json!([retired(0)])]).await;
            read_twice(&server, working(1001, 120.0), retired(0)).await;
            Mock::given(method("PUT"))
                .and(path("/trader/v1/accounts/HASH-A/orders/1001"))
                .respond_with(answer)
                .expect(1)
                .mount(&server)
                .await;
            let req = taji_plugin::vendor::brokerage::ReplaceRequest::new(
                None,
                Some(Decimal::new(121, 0)),
                None,
            )
            .unwrap();
            let broker = SchwabBroker::new(account(&server).await);
            let _ = broker.replace_order("", "1001", &req).await;
            let orders = broker.orders_since("", "", readback_from()).await.unwrap();
            assert_eq!(orders[0].state, state);
            assert_eq!(broker.order_status("", "1001").await.unwrap().state, state);
        }
    }

    /// A replace answered 503 whose old order names no replacement reads the
    /// orders back: the one new order at the new terms is adopted, a 120
    /// neighbour is not; with none listed the answer is `AckedUnconfirmed`.
    #[tokio::test]
    async fn a_replace_answered_503_reads_the_orders_back() {
        let mut canceled = working(1001, 120.0);
        canceled["status"] = json!("CANCELED");
        canceled["cancelable"] = json!(false);
        for (after, adopted) in [
            (
                json!([canceled.clone(), working(2002, 121.0), working(2003, 120.0)]),
                true,
            ),
            (json!([canceled.clone(), working(2003, 120.0)]), false),
        ] {
            let server = MockServer::start().await;
            listing(&server, "HASH-A", 1).await;
            listed(&server, vec![json!([working(1001, 120.0)]), after]).await;
            read_twice(&server, working(1001, 120.0), canceled.clone()).await;
            let answer = reprice(&server, ResponseTemplate::new(503)).await;
            assert_eq!(one_window(&server).await, 1);
            match (answer, adopted) {
                (Ok(id), true) => assert_eq!(id, "2002"),
                (Err(BrokerageError::AckedUnconfirmed(why)), false) => {
                    assert!(why.contains("lists 0 matching AAPL"), "{why}");
                }
                (other, _) => panic!("{other:?}"),
            }
        }
    }

    /// An order that has filled 4 of 10 is never replaced: Schwab's
    /// cancel-and-create could send all 10 again. Nothing is PUT.
    #[tokio::test]
    async fn a_replace_of_an_order_filled_in_part_is_not_in_place() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        let mut part = working(1001, 120.0);
        part["quantity"] = json!(10.0);
        part["filledQuantity"] = json!(4.0);
        part["remainingQuantity"] = json!(6.0);
        part["orderLegCollection"][0]["quantity"] = json!(10.0);
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A/orders/1001"))
            .respond_with(ResponseTemplate::new(200).set_body_json(part))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .respond_with(ResponseTemplate::new(201))
            .expect(0)
            .mount(&server)
            .await;
        let req = taji_plugin::vendor::brokerage::ReplaceRequest::new(
            None,
            Some(Decimal::new(121, 0)),
            None,
        )
        .unwrap();
        let err = SchwabBroker::new(account(&server).await)
            .replace_order("", "1001", &req)
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::NotInPlace(why) if why.contains("filled in part")),
            "{err:?}"
        );
    }

    /// What a reprice of `order` (id 1001) to `to` answers, and whether it PUT anything.
    async fn reprice_of(order: Value, to: Decimal) -> (BrokerageError, usize) {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        listed(&server, vec![json!([])]).await;
        let orders = "/trader/v1/accounts/HASH-A/orders";
        Mock::given(method("GET"))
            .and(path(format!("{orders}/1001")))
            .respond_with(ResponseTemplate::new(200).set_body_json(order))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .respond_with(
                ResponseTemplate::new(201)
                    .insert_header("Location", format!("{orders}/1002").as_str()),
            )
            .mount(&server)
            .await;
        let req =
            taji_plugin::vendor::brokerage::ReplaceRequest::new(None, Some(to), None).unwrap();
        let err = SchwabBroker::new(account(&server).await)
            .replace_order("", "1001", &req)
            .await
            .expect_err("not replaced");
        let puts = (server.received_requests().await.unwrap().iter())
            .filter(|r| r.method.as_str() == "PUT")
            .count();
        (err, puts)
    }

    /// A credit spread is not replaced: `replace_request` signs a 1.15 credit -1.15, which is
    /// no `NET_CREDIT` price.
    #[tokio::test]
    async fn a_credit_spreads_reprice_is_not_in_place() {
        let mut spread = working(1001, 1.20);
        spread["orderType"] = json!("NET_CREDIT");
        spread["complexOrderStrategyType"] = json!("VERTICAL");
        let leg = |symbol: &str, instruction: &str, id: i64| {
            json!({"orderLegType": "OPTION", "legId": id, "instruction": instruction,
                "positionEffect": "OPENING", "quantity": 1.0,
                "instrument": {"assetType": "OPTION", "symbol": symbol}})
        };
        spread["orderLegCollection"] = json!([
            leg("SPY   270115P00500000", "SELL_TO_OPEN", 1),
            leg("SPY   270115P00495000", "BUY_TO_OPEN", 2),
        ]);
        let (err, puts) = reprice_of(spread, Decimal::new(-115, 2)).await;
        assert_eq!(
            err.to_string(),
            BrokerageError::NotInPlace(GROUP_UNPROVEN.into()).to_string()
        );
        assert_eq!(puts, 0);
    }

    /// A bracket's entry is not replaced: the PUT would re-create its exits too.
    #[tokio::test]
    async fn a_brackets_entry_reprice_is_not_in_place() {
        let mut entry = working(1001, 14.97);
        entry["orderStrategyType"] = json!("TRIGGER");
        entry["childOrderStrategies"] = json!([working(1003, 20.0)]);
        let (err, puts) = reprice_of(entry, Decimal::new(1490, 2)).await;
        assert_eq!(
            err.to_string(),
            BrokerageError::NotInPlace(GROUP_UNPROVEN.into()).to_string()
        );
        assert_eq!(puts, 0);
    }

    /// A PUT answered 429 proves nothing, as a POST's does: the orders are read back.
    #[tokio::test]
    async fn a_429_on_a_replace_is_read_back() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        listed(&server, vec![json!([working(1001, 120.0)])]).await;
        let mut replaced = working(1001, 120.0);
        replaced["status"] = json!("REPLACED");
        replaced["cancelable"] = json!(false);
        replaced["replacingOrderCollection"] = json!([working(2002, 121.0)]);
        read_twice(&server, working(1001, 120.0), replaced).await;
        assert_eq!(
            reprice(&server, ResponseTemplate::new(429)).await.unwrap(),
            "2002"
        );
    }

    /// A bracket whose entry filled, its exits as `take` and `stop` stand.
    fn filled_bracket(take: &str, stop: &str) -> Value {
        let exit = |id: u64, price: f64, status: &str| {
            let mut order = working(id, price);
            order["status"] = json!(status);
            order["cancelable"] = json!(status == "WORKING");
            order["orderLegCollection"][0]["instruction"] = json!("SELL");
            order
        };
        let mut stop = exit(1004, 11.0, stop);
        stop["orderType"] = json!("STOP");
        stop["stopPrice"] = stop["price"].take();
        let mut entry = working(1001, 14.97);
        entry["status"] = json!("FILLED");
        entry["cancelable"] = json!(false);
        entry["filledQuantity"] = json!(1.0);
        entry["orderStrategyType"] = json!("TRIGGER");
        entry["childOrderStrategies"] = json!([{
            "orderStrategyType": "OCO", "orderId": 1002,
            "childOrderStrategies": [exit(1003, 20.0, take), stop],
        }]);
        entry
    }

    /// What a cancel of [`filled_bracket`] 1001 answers and the ids it DELETEs, 1004's
    /// answered `second` and the bracket read `after` them.
    async fn cancel_filled(second: u16, after: Value) -> (Result<(), BrokerageError>, Vec<String>) {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        read_twice(&server, filled_bracket("WORKING", "WORKING"), after).await;
        for (id, status) in [(1003, 200), (1004, second)] {
            Mock::given(method("DELETE"))
                .and(path(format!("/trader/v1/accounts/HASH-A/orders/{id}")))
                .respond_with(ResponseTemplate::new(status))
                .mount(&server)
                .await;
        }
        let answer = SchwabBroker::new(account(&server).await)
            .cancel_order("", "1001")
            .await;
        let deleted = (server.received_requests().await.unwrap().iter())
            .filter(|r| r.method.as_str() == "DELETE")
            .filter_map(|r| r.url.path().rsplit('/').next().map(str::to_string))
            .collect();
        (answer, deleted)
    }

    /// A filled bracket has only its exits left to cancel, each by its own id.
    #[tokio::test]
    async fn a_cancel_of_a_filled_bracket_cancels_its_working_exits() {
        let (answer, deleted) = cancel_filled(200, filled_bracket("CANCELED", "CANCELED")).await;
        answer.expect("both exits are down");
        assert_eq!(deleted, ["1003", "1004"]);
    }

    /// The first exit's cancel may take its sibling down before the second's DELETE, which is
    /// then refused: the bracket read again says which.
    #[tokio::test]
    async fn a_refused_exit_cancel_is_done_only_when_the_exit_is_down() {
        let (answer, _) = cancel_filled(400, filled_bracket("CANCELED", "CANCELED")).await;
        answer.expect("the sibling went down with the first");
        let (answer, _) = cancel_filled(400, filled_bracket("CANCELED", "WORKING")).await;
        assert!(answer.is_err(), "the stop still works");
    }

    /// Schwab cuts a listing at `maxResults` without a word: a full page is asked again in
    /// halves, and an order both halves list is one.
    #[tokio::test]
    async fn a_full_orders_listing_is_read_in_halves() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        let orders = "/trader/v1/accounts/HASH-A/orders";
        let page = |ids: std::ops::Range<u64>| {
            ResponseTemplate::new(200)
                .set_body_json(ids.map(|id| json!({"orderId": id})).collect::<Vec<_>>())
        };
        for ids in [0..ORDERS_PAGE as u64, 2000..3500, 0..2001] {
            Mock::given(method("GET"))
                .and(path(orders))
                .respond_with(page(ids))
                .up_to_n_times(1)
                .mount(&server)
                .await;
        }
        let from = taji_plugin::clock::now() - jiff::SignedDuration::from_hours(48);
        let rows = account(&server).await.orders(from).await.unwrap();
        let mut ids: Vec<u64> = rows.iter().filter_map(|o| o["orderId"].as_u64()).collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..3500).collect::<Vec<_>>());
    }

    /// A replace PUTs every field the order was placed with, as Schwab reads
    /// it back: the times, the activation price, the lots, the limit's link
    /// and offset, the leg's quantity type, and the route asked
    /// (`requestedDestination`), never the link it was routed to. A trailing
    /// stop limit read with no `priceOffset`, or a route that is no
    /// destination, is refused, nothing PUT.
    #[tokio::test]
    async fn a_replace_carries_every_placed_field_or_refuses() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        listed(&server, vec![json!([])]).await;
        let orders = "/trader/v1/accounts/HASH-A/orders";
        let read = json!({
            "session": "AM", "duration": "GOOD_TILL_CANCEL",
            "cancelTime": "2027-06-18T20:00:00+0000", "releaseTime": "2027-06-18T13:00:00+0000",
            "orderType": "TRAILING_STOP_LIMIT", "complexOrderStrategyType": "NONE",
            "quantity": 1.0, "filledQuantity": 0.0, "remainingQuantity": 1.0,
            "requestedDestination": "NASDAQ", "destinationLinkName": "CDRG",
            "price": 49.5, "stopPrice": 50.0,
            "stopPriceLinkBasis": "MARK", "stopPriceLinkType": "TICK", "stopPriceOffset": 4,
            "stopType": "STANDARD", "priceLinkBasis": "LAST", "priceLinkType": "PERCENT",
            "priceOffset": 0.5, "activationPrice": 54.03,
            "specialInstruction": "ALL_OR_NONE_DO_NOT_REDUCE", "taxLotMethod": "LOSS_HARVESTER",
            "orderStrategyType": "SINGLE", "orderId": 999000301, "cancelable": true,
            "editable": true, "status": "WORKING", "enteredTime": "2026-10-01T14:00:00+0000",
            "accountNumber": 999000002, "tag": "TA_x",
            "orderLegCollection": [{"orderLegType": "EQUITY", "legId": 1,
                "instrument": {"assetType": "EQUITY", "cusip": "037833100", "symbol": "AAPL"},
                "instruction": "SELL", "positionEffect": "CLOSING", "quantity": 1.0,
                "quantityType": "ALL_SHARES"}],
        });
        let mut no_offset = read.clone();
        no_offset.as_object_mut().unwrap().remove("priceOffset");
        let mut elsewhere = read.clone();
        elsewhere["requestedDestination"] = json!("CDRG");
        for (id, order) in [
            (999000301, read),
            (999000303, no_offset),
            (999000304, elsewhere),
        ] {
            Mock::given(method("GET"))
                .and(path(format!("{orders}/{id}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(order))
                .mount(&server)
                .await;
        }
        Mock::given(method("PUT"))
            .and(path(format!("{orders}/999000301")))
            .and(wiremock::matchers::body_json(json!({
                "session": "AM", "duration": "GOOD_TILL_CANCEL",
                "cancelTime": "2027-06-18T20:00:00+0000",
                "releaseTime": "2027-06-18T13:00:00+0000",
                "orderType": "TRAILING_STOP_LIMIT", "complexOrderStrategyType": "NONE",
                "quantity": 1.0, "price": 49.5, "stopPrice": "51",
                "stopPriceLinkBasis": "MARK", "stopPriceLinkType": "TICK", "stopPriceOffset": 4,
                "stopType": "STANDARD", "priceLinkBasis": "LAST", "priceLinkType": "PERCENT",
                "priceOffset": 0.5, "activationPrice": 54.03,
                "specialInstruction": "ALL_OR_NONE_DO_NOT_REDUCE",
                "taxLotMethod": "LOSS_HARVESTER", "orderStrategyType": "SINGLE",
                "destinationLinkName": "NASDAQ",
                "orderLegCollection": [{"instruction": "SELL", "quantity": 1.0,
                    "quantityType": "ALL_SHARES",
                    "instrument": {"symbol": "AAPL", "assetType": "EQUITY"}}],
            })))
            .respond_with(
                ResponseTemplate::new(201)
                    .insert_header("Location", format!("{orders}/999000302").as_str()),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .respond_with(ResponseTemplate::new(201))
            .expect(0)
            .mount(&server)
            .await;
        let broker = SchwabBroker::new(account(&server).await);
        let req = taji_plugin::vendor::brokerage::ReplaceRequest::new(
            None,
            None,
            Some(Decimal::new(51, 0)),
        )
        .unwrap();
        let ack = broker.replace_order("", "999000301", &req).await.unwrap();
        assert_eq!(ack.new_order_id, "999000302");
        for id in ["999000303", "999000304"] {
            let err = broker.replace_order("", id, &req).await.unwrap_err();
            assert!(
                matches!(err, BrokerageError::NotInPlace(_)),
                "{id}: {err:?}"
            );
        }
    }

    /// A bracket lists as one TRIGGER: the entry's snapshot, its OCO
    /// members' ids on the group, a stop member's fill among the legs, and a
    /// replace of the stop leg is refused as not in place, nothing PUT.
    #[tokio::test]
    async fn a_trigger_group_reads_as_one_order_and_its_stop_is_not_moved_alone() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        let orders = "/trader/v1/accounts/HASH-A/orders";
        let mut entry = working(999000014, 14.97);
        entry["orderStrategyType"] = json!("TRIGGER");
        entry["status"] = json!("FILLED");
        entry["cancelable"] = json!(false);
        let mut target = working(2002, 15.27);
        target["orderLegCollection"][0]["instruction"] = json!("SELL");
        let mut stop = working(2003, 0.0);
        stop["orderType"] = json!("STOP");
        stop["stopPrice"] = json!(11.27);
        stop.as_object_mut().unwrap().remove("price");
        stop["orderLegCollection"][0]["instruction"] = json!("SELL");
        entry["childOrderStrategies"] = json!([{
            "orderStrategyType": "OCO", "status": "WORKING",
            "childOrderStrategies": [target, stop],
        }]);
        Mock::given(method("GET"))
            .and(path(format!("{orders}/999000014")))
            .respond_with(ResponseTemplate::new(200).set_body_json(entry))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .respond_with(ResponseTemplate::new(201))
            .expect(0)
            .mount(&server)
            .await;
        let broker = SchwabBroker::new(account(&server).await);
        let group = broker.order_status("", "999000014").await.unwrap();
        assert_eq!(group.order_id, "999000014");
        assert_eq!(group.state, "working", "an exit still works");
        let links: Vec<_> = group
            .asked
            .unwrap()
            .group
            .into_iter()
            .map(|l| (l.relationship, l.order_id))
            .collect();
        assert_eq!(
            links,
            [("oco".into(), "2002".into()), ("oco".into(), "2003".into())]
        );
        let req = taji_plugin::vendor::brokerage::ReplaceRequest::new(
            Some(taji_plugin::vendor::brokerage::Leg::Stop),
            None,
            Some(Decimal::new(12, 0)),
        )
        .unwrap();
        assert!(matches!(
            broker.replace_order("", "999000014", &req).await,
            Err(BrokerageError::NotInPlace(_))
        ));
    }

    /// A listed group fills every member's `price` (its stop, else its limit)
    /// and an exit's `tranche`, and states why Taji does not move it; a
    /// lone order states nothing, and a spread has no single order's asked.
    #[test]
    fn a_listed_group_prices_its_members_and_says_it_is_fixed() {
        let mut entry = working(999000014, 14.97);
        entry["orderStrategyType"] = json!("TRIGGER");
        let mut target = working(2002, 15.27);
        target["orderLegCollection"][0]["instruction"] = json!("SELL");
        let mut stop = working(2003, 0.0);
        stop["orderType"] = json!("STOP");
        stop["stopPrice"] = json!(11.27);
        stop.as_object_mut().unwrap().remove("price");
        stop["orderLegCollection"][0]["instruction"] = json!("SELL");
        entry["childOrderStrategies"] = json!([{
            "orderStrategyType": "OCO", "status": "WORKING",
            "childOrderStrategies": [target, stop],
        }]);
        let group = view(&entry).expect("a view");
        let members: Vec<_> = group
            .legs
            .iter()
            .map(|l| (l.role, l.price, l.tranche))
            .collect();
        assert_eq!(
            members,
            [
                (Some(LegRole::Entry), Some(Decimal::new(1497, 2)), None),
                (Some(LegRole::Take), Some(Decimal::new(1527, 2)), Some(0)),
                (Some(LegRole::Stop), Some(Decimal::new(1127, 2)), Some(0)),
            ]
        );
        assert_eq!(group.asked.unwrap().fixed.as_deref(), Some(GROUP_UNPROVEN));

        let lone = view(&working(7, 10.0)).expect("a view");
        assert_eq!(lone.asked.unwrap().fixed, None);
        let mut locked = working(8, 10.0);
        locked["editable"] = json!(false);
        assert_eq!(
            view(&locked).unwrap().asked.unwrap().fixed.as_deref(),
            Some("schwab: the venue marks order 8 not editable")
        );
    }

    /// A listed stop-limit member carries its limit beside its stop `price`; a
    /// plain stop and a limit member carry none.
    #[test]
    fn a_listed_stop_limit_member_carries_its_limit() {
        let mut entry = working(999000014, 14.97);
        entry["orderStrategyType"] = json!("TRIGGER");
        let mut target = working(2002, 15.27);
        target["orderLegCollection"][0]["instruction"] = json!("SELL");
        let mut stop = working(2003, 11.0);
        stop["orderType"] = json!("STOP_LIMIT");
        stop["stopPrice"] = json!(11.27);
        stop["orderLegCollection"][0]["instruction"] = json!("SELL");
        entry["childOrderStrategies"] = json!([{
            "orderStrategyType": "OCO", "status": "WORKING",
            "childOrderStrategies": [target, stop.clone()],
        }]);
        let group = view(&entry).expect("a view");
        let at: Vec<_> = group.legs.iter().map(|l| (l.price, l.limit)).collect();
        assert_eq!(
            at,
            [
                (Some(Decimal::new(1497, 2)), None),
                (Some(Decimal::new(1527, 2)), None),
                (Some(Decimal::new(1127, 2)), Some(Decimal::new(110, 1))),
            ]
        );

        stop["orderType"] = json!("STOP");
        stop.as_object_mut().unwrap().remove("price");
        entry["childOrderStrategies"][0]["childOrderStrategies"][1] = stop;
        let plain = view(&entry).expect("a view");
        assert!(plain.legs.iter().all(|l| l.limit.is_none()));
    }

    /// An OCO container's members share one tranche, a TRIGGER's children
    /// each have their own, and a member the venue marks not editable names
    /// its own id.
    #[test]
    fn an_oco_pair_is_one_tranche_and_a_locked_member_is_named() {
        let mut stop = working(3002, 0.0);
        stop["orderType"] = json!("STOP");
        stop["stopPrice"] = json!(9.0);
        stop["editable"] = json!(false);
        let oco = json!({
            "orderStrategyType": "OCO", "status": "WORKING",
            "childOrderStrategies": [working(3001, 12.0), stop],
        });
        let group = view(&oco).expect("a view");
        assert!(group.legs.iter().all(|l| l.tranche == Some(0)));
        assert_eq!(
            group.legs.iter().map(|l| l.price).collect::<Vec<_>>(),
            [Some(Decimal::new(120, 1)), Some(Decimal::new(90, 1))]
        );
        assert_eq!(
            locked(&oco).as_deref(),
            Some("schwab: the venue marks order 3002 not editable")
        );

        let mut two = working(4000, 10.0);
        two["orderStrategyType"] = json!("TRIGGER");
        two["childOrderStrategies"] = json!([working(4001, 12.0), working(4002, 8.0)]);
        let tranches: Vec<_> = view(&two).unwrap().legs.iter().map(|l| l.tranche).collect();
        assert_eq!(tranches, [None, Some(0), Some(1)]);
    }

    /// An order the venue marks not editable is not replaced: the venue's
    /// word comes back and nothing is sent.
    #[tokio::test]
    async fn an_order_marked_not_editable_is_not_replaced() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        let mut locked = working(5001, 10.0);
        locked["editable"] = json!(false);
        Mock::given(method("GET"))
            .and(path("/trader/v1/accounts/HASH-A/orders/5001"))
            .respond_with(ResponseTemplate::new(200).set_body_json(locked))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .respond_with(ResponseTemplate::new(201))
            .expect(0)
            .mount(&server)
            .await;
        let broker = SchwabBroker::new(account(&server).await);
        let req = taji_plugin::vendor::brokerage::ReplaceRequest::new(
            None,
            None,
            Some(Decimal::new(11, 0)),
        )
        .unwrap();
        let err = broker.replace_order("", "5001", &req).await.unwrap_err();
        assert!(
            matches!(&err, BrokerageError::NotInPlace(why) if why == "schwab: the venue marks order 5001 not editable"),
            "{err:?}"
        );
    }

    /// Every word beyond the PORTAL's examples reaches the venue in its own
    /// field: the route, both special instructions, the lots, the release and
    /// cancel times, the activation price, a tick trail and its link, the
    /// limit's link and offset, the pre-market. The routes read is the twelve
    /// destinations.
    #[tokio::test]
    async fn every_new_order_word_is_posted_in_its_field() {
        use taji_plugin::vendor::brokerage::intent::{
            Constraints, GoodTill, LinkBasis, LinkUnit, PriceLink, TaxLot,
        };
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        listed(&server, vec![json!([])]).await;
        let orders = "/trader/v1/accounts/HASH-A/orders";
        Mock::given(method("POST"))
            .and(path(orders))
            .and(wiremock::matchers::body_partial_json(json!({
                "orderType": "TRAILING_STOP_LIMIT", "session": "AM",
                "duration": "GOOD_TILL_CANCEL", "cancelTime": "2027-06-18T20:00:00Z",
                "releaseTime": "2027-06-18T13:00:00Z",
                "destinationLinkName": "NASDAQ", "specialInstruction": "ALL_OR_NONE_DO_NOT_REDUCE",
                "taxLotMethod": "LOSS_HARVESTER", "activationPrice": 54.03,
                "stopPriceLinkBasis": "MARK", "stopPriceLinkType": "TICK", "stopPriceOffset": 4,
                "priceLinkBasis": "LAST", "priceLinkType": "PERCENT", "priceOffset": 0.5,
            })))
            .respond_with(
                ResponseTemplate::new(201)
                    .insert_header("Location", format!("{orders}/3001").as_str()),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{orders}/3001")))
            .respond_with(ResponseTemplate::new(200).set_body_json(working(3001, 120.0)))
            .mount(&server)
            .await;
        let bound = account(&server).await;
        let broker = SchwabBroker::new(bound.clone());
        let mut intent = limit_buy("AAPL", 1, Decimal::new(120, 0));
        intent.kind = taji_plugin::vendor::brokerage::OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: Some(taji_plugin::vendor::brokerage::Exec::TrailingStopLimit {
                trail: taji_plugin::vendor::brokerage::Trail::Ticks(Decimal::new(4, 0)),
                limit_offset: Decimal::new(5, 1),
            }),
            exits: vec![],
            tif: Tif::Gtd(GoodTill::At("2027-06-18T20:00:00Z".parse().unwrap())),
            session: taji_plugin::vendor::brokerage::EquitySession::Pre,
            notional: None,
            effect: None,
            constraints: Some(Constraints {
                route: Some("NASDAQ".into()),
                all_or_none: true,
                do_not_reduce: true,
                tax_lot: Some(TaxLot::LossHarvester),
                activate_at: Some("2027-06-18T13:00:00Z".parse().unwrap()),
                activation_price: Some(Decimal::new(5403, 2)),
                stop_link: Some(LinkBasis::Mark),
                limit_link: Some(PriceLink {
                    basis: LinkBasis::Last,
                    unit: LinkUnit::Percent,
                }),
                ..Constraints::default()
            }),
            chase: None,
        };
        let placed = broker.place_order("", &intent).await.unwrap();
        assert_eq!(placed.order_id, "3001");
        let reads = SchwabReads::new(bound);
        let routes = reads.routes().await.unwrap().unwrap();
        assert_eq!(routes.len(), 12);
        assert!(routes.iter().any(|r| r.id == "ECN_ARCA"));
    }

    /// A future, a future multibracket and a crypto order never reach the venue.
    #[tokio::test]
    async fn what_schwab_does_not_trade_is_refused_before_any_http() {
        let server = MockServer::start().await;
        listing(&server, "HASH-A", 1).await;
        let broker = SchwabBroker::new(account(&server).await);
        Mock::given(wiremock::matchers::method("POST"))
            .respond_with(ResponseTemplate::new(201))
            .expect(0)
            .mount(&server)
            .await;
        let mut future = limit_buy("AAPL", 1, Decimal::ONE);
        future.kind = taji_plugin::vendor::brokerage::OrderKind::Order {
            instrument: Instrument::Future {
                root: "ES".into(),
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
        };
        let refused = broker.place_order("", &future).await.unwrap_err();
        assert!(
            matches!(refused, BrokerageError::Unsupported(_)),
            "{refused}"
        );
        assert!(broker.preview_order("", &future).await.is_err());
        let mut plan = limit_buy("AAPL", 1, Decimal::ONE);
        let tranche = Tranche {
            qty: Decimal::ONE,
            take: Some(Decimal::TWO),
            stop: Stop {
                price: Decimal::new(1, 2),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        plan.kind = taji_plugin::vendor::brokerage::OrderKind::Order {
            instrument: Instrument::Future {
                root: "ES".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::TWO,
            entry: Some(taji_plugin::vendor::brokerage::intent::Exec::Limit(
                Decimal::ONE,
            )),
            exits: vec![tranche.clone(), tranche],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let refused = broker.place_order("", &plan).await.unwrap_err();
        assert!(
            matches!(refused, BrokerageError::Unsupported(_)),
            "{refused}"
        );
        let caps = broker.capabilities();
        assert!(caps.equity.trade && caps.option.trade && caps.option.multi_leg);
        assert!(!caps.future.trade && !caps.crypto.trade);
    }

    /// A place whose connection is refused never left: `NotSent`, not the
    /// "sent, unconfirmed" reconcile would end as a lost order.
    #[tokio::test]
    async fn a_connect_refused_place_is_not_sent_without_readback() {
        let closed = taji_brokerage::egress::harness::REFUSED;
        let tokens =
            crate::TokenStore::unlisted(crate::auth::tests::login(Some("test-access")), closed)
                .seeded(crate::now_unix() + 1800);
        let account = Arc::new(SchwabAccount {
            client: SchwabClient::new(closed, tokens),
            number: "00001234".into(),
            hash: Mutex::new("HASH-A".into()),
        });
        let err = SchwabBroker::new(account)
            .place_order("", &limit_buy("AAPL", 1, Decimal::new(120, 0)))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
    }

    /// A token refresh that fails before the POST is built is `NotSent`.
    #[tokio::test]
    async fn a_token_refresh_failure_before_place_is_not_sent_without_readback() {
        use tokio::io::AsyncReadExt;
        let orders_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/trader/v1/accounts/HASH-A/orders"))
            .respond_with(ResponseTemplate::new(201))
            .expect(0)
            .mount(&orders_server)
            .await;
        // A token endpoint that closes unanswered fails the refresh as a timeout does.
        let token_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let token_base = format!("http://{}", token_listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut tcp, _)) = token_listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = tokio::time::timeout(
                        std::time::Duration::from_millis(200),
                        tcp.read(&mut buf),
                    )
                    .await;
                });
            }
        });
        let tokens = crate::TokenStore::unlisted(crate::auth::tests::login(None), &token_base);
        let account = Arc::new(SchwabAccount {
            client: SchwabClient::new(&orders_server.uri(), tokens),
            number: "00001234".into(),
            hash: Mutex::new("HASH-A".into()),
        });
        let err = SchwabBroker::new(account)
            .place_order("", &limit_buy("AAPL", 1, Decimal::new(120, 0)))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
    }
}
