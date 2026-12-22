//! Dated-future orders, the book and the account's money, on one
//! account of one login.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::VENUE_CALL_WAIT;
use taji_plugin::vendor::brokerage::capabilities::{
    AssetCapability, CapabilityMatrix, NativeBracket, OrderCoverage, ProtectionCapability,
    ProtectionMatrix, RestingProtective,
};
use taji_plugin::vendor::brokerage::execution::fan_out;
use taji_plugin::vendor::brokerage::intent::{
    Exec, GoodTill, Instrument, OrderIntent, OrderKind, OrderSource, PositionIntentEffect, Side,
    Stop, Tif, Trail,
};
use taji_plugin::vendor::brokerage::queue::Kind;
use taji_plugin::vendor::brokerage::traits::{
    AutoLiq, ExecutionOps, FuturesOps, Margin, Money, VenueClock, VenueReads,
};
use taji_plugin::vendor::brokerage::{
    Asked, BrokerageError, Execution, GroupLink, InstrumentClass, InstrumentPosition, Leg, LegRole,
    LegState, OrderSnapshot, OrderWord, ReplaceAck, ReplaceRequest, SessionSet, TifWord, Tri,
};

use crate::session::{Account, Session};
use crate::{BROKER_ID, TradovateError, symbol};

type Boxed<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

/// What this adapter sends: one dated future, alone or in a bracket, OTO or
/// OCO, or an exit plan's brackets as one multibracket strategy, whole
/// contracts.
#[must_use]
pub fn tradovate_capabilities() -> CapabilityMatrix {
    CapabilityMatrix {
        future: AssetCapability {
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
                    OrderWord::Mit,
                    OrderWord::Bracket,
                    OrderWord::Oto,
                    OrderWord::Oco,
                    OrderWord::MultiBracket,
                ],
                tifs: vec![
                    TifWord::Day,
                    TifWord::Gtc,
                    TifWord::Gtd,
                    TifWord::Ioc,
                    TifWord::Fok,
                ],
                sessions: SessionSet::regular_only(),
                ..OrderCoverage::default()
            },
        },
        ..CapabilityMatrix::default()
    }
}

/// A future's entry carries its pair (`order/placeoso`) and a held position
/// one OCO (`order/placeoco`), each measured resting and cancelling on the
/// demo host (`plugins/tradovate/scripts/tradovate_walk.py` `bracket` and `oco`).
#[must_use]
pub fn tradovate_protection() -> ProtectionMatrix {
    ProtectionMatrix {
        future: ProtectionCapability {
            native_bracket: NativeBracket::BracketNative,
            bracket_depth: Some(1),
            oco: true,
            resting_protective: RestingProtective::Yes,
            ..ProtectionCapability::default()
        },
        ..ProtectionMatrix::default()
    }
}

fn unsent(shape: &str) -> BrokerageError {
    BrokerageError::unsent(BROKER_ID, shape)
}

/// `PlaceOrder.clOrdId`'s `maxLength` in the OpenAPI.
const CL_ORD_ID_MAX: usize = 64;

/// How long one place, cancel or replace may run, every request inside it included: stadium
/// stops waiting on a venue call at [`VENUE_CALL_WAIT`] and books it unconfirmed, which this
/// answers sooner.
const CALL_BUDGET: std::time::Duration = std::time::Duration::from_secs(8);
const _: () = assert!(CALL_BUDGET.as_millis() < VENUE_CALL_WAIT.as_millis());

/// `call`, or past `budget` an unconfirmed outcome for reconcile to settle.
async fn within_call<T>(
    budget: std::time::Duration,
    what: &str,
    call: impl Future<Output = Result<T, BrokerageError>>,
) -> Result<T, BrokerageError> {
    tokio::time::timeout(budget, call)
        .await
        .unwrap_or_else(|_| {
            Err(BrokerageError::AckedUnconfirmed(format!(
                "tradovate {what} did not finish in {} s; reconcile will settle it",
                budget.as_secs()
            )))
        })
}

const PLACE: &str = "/order/placeorder";
const PLACE_OSO: &str = "/order/placeoso";
const PLACE_OCO: &str = "/order/placeoco";

/// Taji's order id for a multibracket strategy: its members are orders, the
/// strategy is not, so its id must never read as one.
const STRATEGY: &str = "strategy:";

fn strategy_of(order_id: &str) -> Option<i64> {
    order_id.strip_prefix(STRATEGY)?.parse().ok()
}

fn checked_client(id: String) -> Result<String, BrokerageError> {
    if id.len() > CL_ORD_ID_MAX {
        return Err(unsent(&format!("clOrdId of {} characters", id.len())));
    }
    Ok(id)
}

/// The fields every placement opens with; a closing intent's is
/// `reduceOnly`, refused by the venue where nothing is left to close.
fn head(
    account: &Account,
    intent: &OrderIntent,
    symbol: &str,
    side: Side,
    qty: Decimal,
) -> Result<Value, BrokerageError> {
    let contracts = contracts(qty)?;
    let mut body = json!({
        "accountSpec": account.name,
        "accountId": account.id,
        "action": action(side),
        "symbol": symbol,
        "orderQty": contracts,
        "isAutomated": automated(&intent.source),
        "clOrdId": checked_client(intent.intent_id.to_string())?,
    });
    if let OrderKind::Order {
        effect: Some(PositionIntentEffect::Close),
        ..
    } = intent.kind
    {
        body["reduceOnly"] = json!(true);
    }
    Ok(body)
}

/// `isAutomated`: whether anyone but the person in the window asked, an exit
/// asking as the order it carries out.
fn automated(source: &OrderSource) -> bool {
    match source {
        OrderSource::Human => false,
        OrderSource::Exit(owner) => automated(owner),
        _ => true,
    }
}

fn contracts(qty: Decimal) -> Result<u64, BrokerageError> {
    qty.to_u64()
        .filter(|n| *n > 0 && Decimal::from(*n) == qty)
        .ok_or_else(|| unsent(&format!("qty {qty}")))
}

/// `exec` and `tif` into `body`: `orderType`, its prices and `timeInForce`.
fn priced(body: &mut Value, exec: &Exec, tif: Tif) -> Result<(), BrokerageError> {
    let (kind, price, stop) = match exec {
        Exec::Market => ("Market", None, None),
        Exec::Limit(px) => ("Limit", Some(*px), None),
        Exec::Stop(px) => ("Stop", None, Some(*px)),
        Exec::StopLimit { stop, limit } => ("StopLimit", Some(*limit), Some(*stop)),
        // The `placeorder` page's table: `MIT` needs `price` and takes no `stopPrice`.
        Exec::Mit(px) => ("MIT", Some(*px), None),
        // The venue's staff name a `stopPrice` the schema does not, and
        // `pegDifference`'s sign is unmeasured.
        Exec::TrailingStop(Trail::Amount(_)) => return Err(unsent("trailing_stop")),
        Exec::TrailingStop(Trail::Percent(_)) => return Err(unsent("trailing_stop percent")),
        Exec::TrailingStop(Trail::Ticks(_)) => return Err(unsent("trailing_stop ticks")),
        // No field for `limit_offset` is documented.
        Exec::TrailingStopLimit { .. } => return Err(unsent("trailing_stop_limit")),
        Exec::Moc
        | Exec::Moo
        | Exec::Loo(_)
        | Exec::Loc(_)
        | Exec::Lit { .. }
        | Exec::Mtl
        | Exec::Auction(_)
        | Exec::Vol { .. } => return Err(unsent(exec.order_word().wire())),
    };
    body["orderType"] = json!(kind);
    if let Some(px) = price {
        body["price"] = number(px);
    }
    if let Some(px) = stop {
        body["stopPrice"] = number(px);
    }
    body["timeInForce"] = json!(match tif {
        Tif::Day => "Day",
        Tif::Gtc => "GTC",
        Tif::Ioc => "IOC",
        Tif::Fok => "FOK",
        Tif::Gtd(GoodTill::At(at)) => {
            body["expireTime"] = json!(at.to_string());
            "GTD"
        }
        Tif::Gtd(GoodTill::Date(_)) => return Err(unsent("tif gtd on a date")),
        other => return Err(unsent(&format!("tif {}", other.word()))),
    });
    Ok(())
}

/// A group's entry: `Market` or `Limit` alone.
fn entered(
    account: &Account,
    intent: &OrderIntent,
    contract: &str,
    side: Side,
    qty: Decimal,
    entry: &Exec,
    tif: Tif,
) -> Result<Value, BrokerageError> {
    if !matches!(entry, Exec::Market | Exec::Limit(_)) {
        return Err(unsent(&format!("{} entry", entry.order_word().wire())));
    }
    let mut body = head(account, intent, contract, side, qty)?;
    priced(&mut body, entry, tif)?;
    Ok(body)
}

/// A `RestrainedOrderVersion`; `isAutomated` rides on it though the schema
/// lists it on the parent alone.
fn leg(
    intent: &OrderIntent,
    role: &str,
    side: Side,
    exec: &Exec,
    tif: Tif,
) -> Result<Value, BrokerageError> {
    let mut leg = json!({
        "action": action(side),
        "clOrdId": checked_client(format!("{}:{role}", intent.intent_id))?,
        "isAutomated": automated(&intent.source),
    });
    priced(&mut leg, exec, tif)?;
    Ok(leg)
}

fn stop_member(
    intent: &OrderIntent,
    side: Side,
    stop: &Stop,
    tif: Tif,
) -> Result<Value, BrokerageError> {
    if stop.adjust.is_some() {
        return Err(unsent("adjust"));
    }
    let exec = match stop.limit {
        Some(limit) => Exec::StopLimit {
            stop: stop.price,
            limit,
        },
        None => Exec::Stop(stop.price),
    };
    leg(intent, "sl", side, &exec, tif)
}

const fn opposite(side: Side) -> Side {
    match side {
        Side::Buy => Side::Sell,
        Side::Sell => Side::Buy,
    }
}

/// The path and body that place `intent`, or the word it does not send.
fn order_body(
    account: &Account,
    intent: &OrderIntent,
) -> Result<(&'static str, Value), BrokerageError> {
    let OrderKind::Order {
        instrument: instrument @ Instrument::Future { .. },
        side,
        qty,
        entry,
        exits,
        tif,
        constraints,
        ..
    } = &intent.kind
    else {
        return Err(unsent(intent.kind.word().wire()));
    };
    let contract = &symbol::spell(instrument)?;
    let exit = opposite(*side);
    match (entry, exits.as_slice()) {
        (Some(exec), []) => {
            if let Some(word) = constraints
                .as_ref()
                .and_then(|c| c.words().first().copied())
            {
                return Err(unsent(word.wire()));
            }
            let mut body = head(account, intent, contract, *side, *qty)?;
            priced(&mut body, exec, *tif)?;
            Ok((PLACE, body))
        }
        // Tradovate links `bracket1` and `bracket2` as an OCO.
        (Some(entry), [one]) => {
            let mut body = entered(account, intent, contract, *side, *qty, entry, *tif)?;
            match one.take {
                Some(take) => {
                    body["bracket1"] = leg(intent, "tp", exit, &Exec::Limit(take), *tif)?;
                    body["bracket2"] = stop_member(intent, exit, &one.stop, *tif)?;
                }
                None => body["bracket1"] = stop_member(intent, exit, &one.stop, *tif)?,
            }
            Ok((PLACE_OSO, body))
        }
        // The take-profit is the order, the stop its `other`.
        (None, [one]) => {
            let Some(take) = one.take else {
                return Err(unsent("an OCO without a take"));
            };
            let mut body = head(account, intent, contract, *side, *qty)?;
            priced(&mut body, &Exec::Limit(take), *tif)?;
            body["other"] = stop_member(intent, *side, &one.stop, *tif)?;
            Ok((PLACE_OCO, body))
        }
        _ => Err(unsent(intent.kind.word().wire())),
    }
}

const fn action(side: Side) -> &'static str {
    match side {
        Side::Buy => "Buy",
        Side::Sell => "Sell",
    }
}

fn number(d: Decimal) -> Value {
    json!(d.to_f64())
}

fn dec(v: &Value) -> Option<Decimal> {
    let text = v.as_number()?.to_string();
    Decimal::from_str(&text)
        .or_else(|_| Decimal::from_scientific(&text))
        .ok()
}

/// The fold's word for `ordStatus`: [`OrderSnapshot::state`]'s vocabulary. A
/// cancel or an expiry over part of the order keeps its word, the fold reading
/// the fills under it; a rejection cannot have executed, so one over a fill is
/// `terminal_partial`. The venue does not define `Completed`: short of the
/// quantity it reads `unknown`, which ends nothing.
fn state_word(status: &str, filled: Decimal, qty: Decimal) -> String {
    let partly = filled > Decimal::ZERO && filled < qty;
    match status {
        // `Filled` before its fills list: journaled done, it would carry no
        // execution, so it keeps polling.
        "Filled" if partly || filled.is_zero() => "filling".into(),
        "Filled" => "filled".into(),
        "Completed" if qty > Decimal::ZERO && filled >= qty => "filled".into(),
        "Completed" => "unknown".into(),
        "Rejected" if partly => "terminal_partial".into(),
        "Canceled" => "canceled".into(),
        "Expired" => "expired".into(),
        "Rejected" => "rejected".into(),
        // A modify keeps the order's id, so Tradovate has no "replaced".
        "PendingReplace" => "pending_replace".into(),
        _ if partly => "partially_filled".into(),
        other => other.to_lowercase(),
    }
}

fn tif_of(version: &Value) -> Option<Tif> {
    Some(match version["timeInForce"].as_str()? {
        "Day" => Tif::Day,
        "GTC" => Tif::Gtc,
        "IOC" => Tif::Ioc,
        "FOK" => Tif::Fok,
        "GTD" => Tif::Gtd(GoodTill::At(version["expireTime"].as_str()?.parse().ok()?)),
        _ => return None,
    })
}

/// The command that placed the order.
fn placing<'a>(commands: &[&'a Value], order_id: i64) -> Option<&'a Value> {
    commands
        .iter()
        .copied()
        .find(|c| c["orderId"].as_i64() == Some(order_id) && c["commandType"] == "New")
}

/// The `clOrdId` the order was placed under, off its `New` command: neither
/// `Order` nor `OrderVersion` carries it.
fn client_id(commands: &[&Value], order_id: i64) -> Option<String> {
    placing(commands, order_id)
        .and_then(|c| c["clOrdId"].as_str())
        .map(str::to_string)
}

fn working(status: &str) -> bool {
    matches!(
        status,
        "Working" | "PendingNew" | "PendingReplace" | "Suspended"
    )
}

/// The side `row`'s `action` states: one missing or unknown is an error.
fn stated_side(row: &Value, what: &str) -> Result<Side, BrokerageError> {
    match row["action"].as_str() {
        Some("Buy") => Ok(Side::Buy),
        Some("Sell") => Ok(Side::Sell),
        _ => Err(shape(&format!("{what} action"))),
    }
}

/// One order with its latest version, its fills with their fees by fill id,
/// and the `clOrdId` it was placed under; `symbol` is Taji's contract word.
/// A fill it cannot read is an error, never left out; one no longer `active`
/// (the exchange took it back) is no execution, and the leg then states what
/// stands. The order is as filled as every fill made it, busted ones too.
fn snapshot(
    order: &Value,
    version: &Value,
    fills: &[&Value],
    fees: &HashMap<i64, Decimal>,
    client: Option<String>,
    symbol: &str,
) -> Result<OrderSnapshot, BrokerageError> {
    let side = stated_side(order, "order")?;
    let executions = fills
        .iter()
        .filter(|fill| fill["active"] != false)
        .map(|fill| {
            Ok(Execution {
                corrects: None,
                price: dec(&fill["price"]).ok_or_else(|| shape("fill price"))?,
                quantity: dec(&fill["qty"]).ok_or_else(|| shape("fill qty"))?,
                timestamp: fill["timestamp"]
                    .as_str()
                    .ok_or_else(|| shape("fill timestamp"))?
                    .to_string(),
                execution_id: fill["id"].as_i64().map(|id| id.to_string()),
                fee: fill["id"].as_i64().and_then(|id| fees.get(&id).copied()),
                fee_in_kind: None,
            })
        })
        .collect::<Result<Vec<_>, BrokerageError>>()?;
    let stands: Decimal = executions.iter().map(|e| e.quantity).sum();
    let busted = executions.len() < fills.len();
    let qty = dec(&version["orderQty"]).unwrap_or_default();
    let status = order["ordStatus"].as_str().unwrap_or("Unknown");
    let filled = if matches!(status, "Filled" | "Completed") {
        fills.iter().filter_map(|fill| dec(&fill["qty"])).sum()
    } else {
        stands
    };
    let kind = version["orderType"].as_str().unwrap_or_default();
    Ok(OrderSnapshot {
        order_id: order["id"].as_i64().unwrap_or_default().to_string(),
        native_id: order["id"].as_i64().map(|id| id.to_string()),
        ref_id: client,
        state: state_word(status, filled, qty),
        cancelable: working(status),
        legs: vec![LegState {
            instrument_id: symbol.to_string(),
            side,
            executions,
            role: None,
            order_id: None,
            state: None,
            tranche: None,
            price: None,
            filled: busted.then_some(stands),
            limit: None,
        }],
        asked: Some(Asked {
            symbol: symbol.to_string(),
            side,
            qty,
            limit: matches!(kind, "Limit" | "StopLimit")
                .then(|| dec(&version["price"]))
                .flatten(),
            stop: match kind {
                "Stop" | "StopLimit" => dec(&version["stopPrice"]),
                "MIT" => dec(&version["price"]),
                _ => None,
            },
            tif: tif_of(version),
            group: Vec::new(),
            algo: None,
            volatility: None,
            effect: None,
            legs: Vec::new(),
            net: None,
            fixed: None,
        }),
        why: None,
    })
}

/// A group's members beside its head (the entry, or an OCO's take-profit):
/// what [`Leg::Take`] and [`Leg::Stop`] name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Members {
    tp: Option<i64>,
    sl: Option<i64>,
}

impl Members {
    /// Each member but the head, with its role.
    fn others(self, head: i64) -> impl Iterator<Item = (&'static str, i64)> {
        [("tp", self.tp), ("sl", self.sl)]
            .into_iter()
            .filter_map(move |(role, id)| id.filter(|id| *id != head).map(|id| (role, id)))
    }

    /// An OCO's head is its own take-profit; any other head is the entry.
    fn head_role(self, head: i64) -> LegRole {
        if self.tp == Some(head) {
            LegRole::Take
        } else {
            LegRole::Entry
        }
    }
}

/// The four lists a fold reads.
struct Lists {
    orders: Value,
    versions: Value,
    fills: Value,
    commands: Value,
}

/// This account's orders off [`Lists`], each group's members found: the held
/// ids, overridden by any order whose `clOrdId` is a head's plus `:tp` or
/// `:sl`, which is how a restart finds them.
struct Book<'a> {
    orders: Vec<&'a Value>,
    versions: Vec<&'a Value>,
    fills: Vec<&'a Value>,
    commands: Vec<&'a Value>,
    /// Each of this account's fills' fee and rejected orders' reason, seated
    /// by [`TradovateBroker::priced_book`].
    fees: HashMap<i64, Decimal>,
    reasons: HashMap<i64, String>,
    clients: HashMap<i64, String>,
    groups: HashMap<i64, Members>,
}

impl<'a> Book<'a> {
    fn of(
        lists: &'a Lists,
        account: i64,
        held: &HashMap<i64, Members>,
    ) -> Result<Self, BrokerageError> {
        let orders: Vec<&Value> = rows(&lists.orders)?
            .into_iter()
            .filter(|o| {
                o["accountId"].as_i64() == Some(account)
                    && o["id"].as_i64().is_some()
                    && o["contractId"].as_i64().is_some()
            })
            .collect();
        let commands = rows(&lists.commands)?;
        let clients: HashMap<i64, String> = orders
            .iter()
            .filter_map(|o| {
                let id = o["id"].as_i64()?;
                Some((id, client_id(&commands, id)?))
            })
            .collect();
        let heads: HashMap<&str, i64> = clients.iter().map(|(id, c)| (c.as_str(), *id)).collect();
        let mut groups: HashMap<i64, Members> = held
            .iter()
            .filter(|(head, _)| orders.iter().any(|o| o["id"] == **head))
            .map(|(head, m)| (*head, *m))
            .collect();
        for (id, client) in &clients {
            let Some((root, role)) = client.rsplit_once(':') else {
                continue;
            };
            let Some(head) = heads.get(root) else {
                continue;
            };
            let members = groups.entry(*head).or_default();
            match role {
                "tp" => members.tp = Some(*id),
                "sl" => members.sl = Some(*id),
                _ => {}
            }
        }
        // An OCO's head is its own take-profit (U: `Order.ocoId` read as the
        // mark of one).
        for (head, members) in &mut groups {
            let oco = orders
                .iter()
                .any(|o| o["id"] == *head && o["ocoId"].as_i64().is_some());
            if members.tp.is_none() && oco {
                members.tp = Some(*head);
            }
        }
        Ok(Self {
            orders,
            versions: rows(&lists.versions)?,
            fills: rows(&lists.fills)?,
            commands,
            fees: HashMap::new(),
            reasons: HashMap::new(),
            clients,
            groups,
        })
    }

    fn order(&self, id: i64) -> Option<&'a Value> {
        self.orders.iter().copied().find(|o| o["id"] == id)
    }

    /// The fills of this account's orders.
    fn own_fills(&self) -> Vec<&'a Value> {
        self.fills
            .iter()
            .copied()
            .filter(|f| self.orders.iter().any(|o| o["id"] == f["orderId"]))
            .collect()
    }

    fn is_member(&self, id: i64) -> bool {
        self.groups
            .iter()
            .any(|(head, m)| m.others(*head).any(|(_, member)| member == id))
    }
}

/// What a member rests at: its stop else its limit, and its limit when it is a
/// stop-limit.
fn resting(asked: &Asked) -> (Option<Decimal>, Option<Decimal>) {
    (asked.stop.or(asked.limit), asked.stop.and(asked.limit))
}

/// A group as one order: the head's id, ref and terms; the state of the
/// first member with fills, else of one still working, else the head's;
/// cancelable while any member works; the head's leg as `own`, then each
/// member's as a named leg, each with its resting price and, for an exit, its
/// tranche: a bracket's own pair is tranche 0, a multibracket's exit its
/// label's bracket index. A refused member is named in `why`, never dropped.
fn grouped(
    mut head: OrderSnapshot,
    own: LegRole,
    others: Vec<(&str, i64, OrderSnapshot)>,
) -> OrderSnapshot {
    let all = || std::iter::once(&head).chain(others.iter().map(|(_, _, s)| s));
    let filled = |s: &&OrderSnapshot| s.legs.iter().any(|l| !l.executions.is_empty());
    let state = all()
        .find(filled)
        .or_else(|| all().find(|s| s.cancelable))
        .map_or_else(|| head.state.clone(), |s| s.state.clone());
    let cancelable = all().any(|s| s.cancelable);
    let why = head.why.clone().or_else(|| {
        others
            .iter()
            .find(|(_, _, s)| s.state == "rejected")
            .map(|(role, id, _)| format!("{role} leg {id} rejected"))
    });
    if let Some(asked) = &mut head.asked {
        asked.group = others
            .iter()
            .map(|(role, id, _)| GroupLink {
                relationship: (*role).to_string(),
                order_id: id.to_string(),
            })
            .collect();
    }
    let (rests, own_limit) = head.asked.as_ref().map_or((None, None), resting);
    for leg in &mut head.legs {
        leg.role = Some(own);
        leg.price = rests;
        leg.limit = own_limit;
        leg.tranche = (own != LegRole::Entry).then_some(0);
    }
    for (label, id, s) in &others {
        let role = match *label {
            "tp" => Some(LegRole::Take),
            "sl" => Some(LegRole::Stop),
            _ => s.asked.as_ref().and_then(|a| {
                if a.stop.is_some() {
                    Some(LegRole::Stop)
                } else {
                    a.limit.map(|_| LegRole::Take)
                }
            }),
        };
        let tranche = match *label {
            "tp" | "sl" => Some(0),
            _ => label.parse().ok(),
        };
        let (price, limit) = s.asked.as_ref().map_or((None, None), resting);
        head.legs.extend(s.legs.iter().map(|leg| LegState {
            role,
            order_id: Some(id.to_string()),
            state: Some(s.state.clone()),
            tranche,
            price,
            limit,
            ..leg.clone()
        }));
    }
    OrderSnapshot {
        state,
        cancelable,
        why,
        ..head
    }
}

/// The multibracket's `orderStrategyTypeId`, the vendor example's: the demo
/// host answers `orderStrategyType/find` 401 to an API key (walk, 2026-10-01).
const MULTIBRACKET: i64 = 2;

/// `startorderstrategy`'s body less `orderStrategyTypeId`: the limit entry,
/// and per tranche its exits at their own prices (`absPrice`), each a whole
/// number of ticks; without it the venue reads them as offsets off the fill.
fn strategy_body(
    account: &Account,
    intent: &OrderIntent,
    tick: Decimal,
) -> Result<Value, BrokerageError> {
    let OrderKind::Order {
        instrument: instrument @ Instrument::Future { .. },
        side,
        qty,
        entry: Some(entry),
        exits: tranches,
        tif,
        ..
    } = &intent.kind
    else {
        return Err(unsent(intent.kind.word().wire()));
    };
    if !matches!(entry, Exec::Limit(_)) {
        return Err(unsent(&format!(
            "a multibracket {} entry",
            entry.order_word().wire()
        )));
    }
    let on_tick = |px: Decimal| {
        if (px / tick).fract().is_zero() {
            Ok(number(px))
        } else {
            Err(unsent(&format!(
                "an exit at {}, off the {} tick",
                px.normalize(),
                tick.normalize()
            )))
        }
    };
    let brackets = tranches
        .iter()
        .map(|t| {
            if t.stop.limit.is_some() {
                return Err(unsent("a multibracket stop-limit"));
            }
            if t.stop.adjust.is_some() {
                return Err(unsent("adjust"));
            }
            let Some(take) = t.take else {
                return Err(unsent("a multibracket tranche without a take"));
            };
            Ok(json!({
                "qty": contracts(t.qty)?,
                "profitTarget": on_tick(take)?,
                "stopLoss": on_tick(t.stop.price)?,
                "absPrice": true,
                "trailingStop": false,
            }))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut entry_version = json!({ "orderQty": contracts(*qty)? });
    priced(&mut entry_version, entry, *tif)?;
    let symbol = symbol::spell(instrument)?;
    Ok(json!({
        "accountId": account.id,
        "accountSpec": account.name,
        "symbol": symbol,
        "action": action(*side),
        "params": json!({ "entryVersion": entry_version, "brackets": brackets }).to_string(),
        "uuid": intent.intent_id.to_string(),
        "isAutomated": automated(&intent.source),
    }))
}

/// `(label, order id)` of each link of `strategy` among `links`.
fn links_of(links: &[&Value], strategy: i64) -> Vec<(String, i64)> {
    links
        .iter()
        .filter(|l| l["orderStrategyId"].as_i64().is_none_or(|s| s == strategy))
        .filter_map(|l| {
            Some((
                l["label"].as_str().unwrap_or_default().to_string(),
                l["orderId"].as_i64()?,
            ))
        })
        .collect()
}

/// A multibracket strategy as one order: its entry member (the one on the
/// strategy's side) as the head, the brackets as its group folded by
/// [`grouped`], every member linked by its label. Before any member exists
/// the strategy's own status and `params` speak; a failed strategy that
/// filled nothing reads rejected in its `failureMessage`, and a running one
/// whose entry filled is still filling until an exit is read.
fn strategy_fold(
    strategy: &Value,
    mut members: Vec<(String, i64, OrderSnapshot)>,
    symbol: &str,
) -> Result<OrderSnapshot, BrokerageError> {
    let side = stated_side(strategy, "strategy")?;
    let status = strategy["status"].as_str().unwrap_or_default();
    let links: Vec<GroupLink> = members
        .iter()
        .map(|(label, id, _)| GroupLink {
            relationship: label.clone(),
            order_id: id.to_string(),
        })
        .collect();
    let entry = members
        .iter()
        .position(|(_, _, s)| s.asked.as_ref().is_some_and(|a| a.side == side));
    let mut folded = if let Some(at) = entry {
        let (_, _, mut head) = members.remove(at);
        if members.is_empty() && status == "ActiveStrategy" && head.state == "filled" {
            head.state = "filling".into();
        }
        let others = members
            .iter()
            .map(|(label, id, s)| (label.as_str(), *id, s.clone()))
            .collect();
        grouped(head, LegRole::Entry, others)
    } else {
        let params: Value = strategy["params"]
            .as_str()
            .and_then(|p| serde_json::from_str(p).ok())
            .unwrap_or_default();
        let ord_status = match status {
            "ActiveStrategy" => "Working",
            "InactiveStrategy" => "PendingNew",
            _ => "Canceled",
        };
        snapshot(
            &json!({ "action": strategy["action"], "ordStatus": ord_status }),
            &params["entryVersion"],
            &[],
            &HashMap::new(),
            None,
            symbol,
        )?
    };
    let filled = folded.legs.iter().any(|l| !l.executions.is_empty());
    if matches!(status, "ExecutionFailed" | "NotEnoughLiquidity") && !filled {
        folded.state = "rejected".into();
        folded.why = strategy["failureMessage"].as_str().map(str::to_string);
    }
    if let Some(asked) = &mut folded.asked {
        asked.group = links;
    }
    Ok(OrderSnapshot {
        order_id: format!("{STRATEGY}{}", strategy["id"].as_i64().unwrap_or_default()),
        ref_id: strategy["uuid"].as_str().map(str::to_string),
        ..folded
    })
}

/// Contract ids both ways, per process: events carry the id, orders the
/// name, and Taji names the contract by its full year.
#[derive(Default)]
struct Contracts {
    ids: Mutex<HashMap<String, i64>>,
    words: Mutex<HashMap<i64, String>>,
}

impl Contracts {
    fn hold(&self, id: i64, name: &str, word: &str) {
        self.ids
            .lock()
            .expect("never poisoned")
            .insert(name.to_string(), id);
        self.words
            .lock()
            .expect("never poisoned")
            .insert(id, word.to_string());
    }
}

/// One account's orders and book.
pub struct TradovateBroker {
    session: Arc<Session>,
    account: Account,
    /// Taji's row id, what every [`ExecutionOps`] call names.
    handle: String,
    contracts: Contracts,
    /// Each group placed or folded, by its head's id.
    groups: Mutex<HashMap<i64, Members>>,
    /// Each fill's fee row, summed: a fill's fee never changes.
    fees: Mutex<HashMap<i64, Option<Decimal>>>,
    /// Each rejected order's reason: a rejection is final.
    reasons: Mutex<HashMap<i64, String>>,
    /// [`CALL_BUDGET`] but in a test that crosses it.
    call_budget: std::time::Duration,
}

impl TradovateBroker {
    #[must_use]
    pub fn new(session: Arc<Session>, account: Account, handle: String) -> Self {
        Self {
            session,
            account,
            handle,
            contracts: Contracts::default(),
            groups: Mutex::new(HashMap::new()),
            fees: Mutex::new(HashMap::new()),
            reasons: Mutex::new(HashMap::new()),
            call_budget: CALL_BUDGET,
        }
    }

    /// [`Session::warm`] on this adapter's session.
    pub async fn warm(&self) {
        self.session.warm().await;
    }

    /// The id of the contract Tradovate names `name` and Taji `word`, off
    /// `contract/find` once; only a place reads it.
    async fn contract_id(&self, name: &str, word: &str) -> Result<i64, TradovateError> {
        if let Some(id) = self.contracts.ids.lock().expect("never poisoned").get(name) {
            return Ok(*id);
        }
        let found = self
            .session
            .get_as(&format!("/contract/find?name={name}"), Kind::Write)
            .await?;
        let id = found["id"]
            .as_i64()
            .ok_or_else(|| TradovateError::Shape(format!("contract/find {name}: no id")))?;
        self.contracts.hold(id, name, word);
        Ok(id)
    }

    /// Taji's word for a contract id, off the cache, else `contract/item`:
    /// its name's one year digit read from its maturity's year, never the
    /// clock's, so an expired contract still listed keeps its decade.
    async fn contract_word(&self, id: i64) -> Result<String, TradovateError> {
        let held = (self.contracts.words.lock().expect("never poisoned"))
            .get(&id)
            .cloned();
        if let Some(word) = held {
            return Ok(word);
        }
        let item = self.session.get(&format!("/contract/item?id={id}")).await?;
        let missing = |what: &str| TradovateError::Shape(format!("contract/item {id}: no {what}"));
        let name = item["name"].as_str().ok_or_else(|| missing("name"))?;
        let maturity = item["contractMaturityId"]
            .as_i64()
            .ok_or_else(|| missing("contractMaturityId"))?;
        let maturity = self
            .session
            .get(&format!("/contractMaturity/item?id={maturity}"))
            .await?;
        let year = (maturity["expirationMonth"].as_i64())
            .and_then(|month| u16::try_from(month / 100).ok())
            .ok_or_else(|| missing("expirationMonth on its maturity"))?;
        // An expiry precedes or shares its contract's year (crude's January
        // expires in December), so the name's digit is read from it forward.
        let word = symbol::inbound_at(name, year).unwrap_or_else(|| name.to_string());
        self.contracts.hold(id, name, &word);
        Ok(word)
    }

    fn check_account(&self, account: &str) -> Result<(), BrokerageError> {
        if account == self.handle {
            Ok(())
        } else {
            Err(BrokerageError::Provider(format!(
                "this arm holds {}, not {account}",
                self.handle
            )))
        }
    }

    fn held(&self) -> HashMap<i64, Members> {
        self.groups.lock().expect("never poisoned").clone()
    }

    /// The group `order_id` heads, held or folded.
    fn group_of(&self, order_id: &str) -> Option<i64> {
        let id = order_id.parse().ok()?;
        self.groups
            .lock()
            .expect("never poisoned")
            .contains_key(&id)
            .then_some(id)
    }

    async fn place(&self, intent: OrderIntent) -> Result<OrderSnapshot, BrokerageError> {
        intent
            .validate()
            .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
        // Exits must rest, which these two never do.
        if let OrderKind::Order {
            exits,
            tif: tif @ (Tif::Ioc | Tif::Fok),
            ..
        } = &intent.kind
            && !exits.is_empty()
        {
            return Err(unsent(&format!("tif {} with exits", tif.word())));
        }
        if intent.kind.word() == OrderWord::MultiBracket {
            return self.start_strategy(&intent).await;
        }
        let (path, body) = order_body(&self.account, &intent)?;
        // Seats the id the order's events will carry; a contract the venue
        // does not list is refused before anything is sent.
        let name = body["symbol"].as_str().unwrap_or_default();
        self.contract_id(name, &intent.kind.instrument().id())
            .await
            .map_err(|e| BrokerageError::NotSent(format!("contract {name}: {e}")))?;
        let answer = self
            .session
            .post_write(path, &body)
            .await
            .map_err(place_err)?;
        if let Some(e) = place_failed(&answer) {
            return Err(e);
        }
        let order_id = answer["orderId"].as_i64().ok_or_else(|| {
            BrokerageError::AckedUnconfirmed(format!("{path} answered no order id"))
        })?;
        let members = match path {
            PLACE_OSO if body.get("bracket2").is_some() => Some(Members {
                tp: answer["oso1Id"].as_i64(),
                sl: answer["oso2Id"].as_i64(),
            }),
            PLACE_OSO => Some(Members {
                tp: None,
                sl: answer["oso1Id"].as_i64(),
            }),
            PLACE_OCO => Some(Members {
                tp: Some(order_id),
                sl: answer["ocoId"].as_i64(),
            }),
            _ => None,
        };
        let version = json!({
            "orderQty": body["orderQty"],
            "orderType": body["orderType"],
            "price": body["price"],
            "stopPrice": body["stopPrice"],
            "timeInForce": body["timeInForce"],
            "expireTime": body["expireTime"],
        });
        let head = snapshot(
            &json!({"id": order_id, "action": body["action"], "ordStatus": "PendingNew"}),
            &version,
            &[],
            &HashMap::new(),
            body["clOrdId"].as_str().map(str::to_string),
            &intent.kind.instrument().id(),
        )?;
        let Some(members) = members else {
            return Ok(head);
        };
        self.groups
            .lock()
            .expect("never poisoned")
            .insert(order_id, members);
        let pending = |id: i64| OrderSnapshot {
            order_id: id.to_string(),
            native_id: Some(id.to_string()),
            ..head.clone()
        };
        let others = members
            .others(order_id)
            .map(|(role, id)| (role, id, pending(id)))
            .collect();
        Ok(grouped(head, members.head_role(order_id), others))
    }

    /// The contract's tick, off its product's `tickSize`; only a place reads it.
    async fn tick(&self, contract: &Instrument) -> Result<Decimal, BrokerageError> {
        let Instrument::Future { root, .. } = contract else {
            return Err(unsent(&format!("contract {}", contract.id())));
        };
        let product = self
            .session
            .get_as(&format!("/product/find?name={root}"), Kind::Write)
            .await?;
        dec(&product["tickSize"])
            .filter(|t| *t > Decimal::ZERO)
            .ok_or_else(|| shape("product/find"))
    }

    /// `orderStrategy/startorderstrategy` under the intent's id as `uuid`; an
    /// answer naming no strategy, or one of the venue's own faults
    /// (`start-order-strategy`), may still have started one, which
    /// [`Self::orders`] finds by that `uuid`.
    async fn start_strategy(&self, intent: &OrderIntent) -> Result<OrderSnapshot, BrokerageError> {
        let contract = intent.kind.instrument().id();
        let tick =
            (self.tick(intent.kind.instrument()).await).map_err(BrokerageError::before_send)?;
        let mut body = strategy_body(&self.account, intent, tick)?;
        body["orderStrategyTypeId"] = json!(MULTIBRACKET);
        let name = body["symbol"].as_str().unwrap_or_default().to_string();
        self.contract_id(&name, &contract)
            .await
            .map_err(|e| BrokerageError::NotSent(format!("contract {name}: {e}")))?;
        let answer = self
            .session
            .post_write("/orderStrategy/startorderstrategy", &body)
            .await
            .map_err(place_err)?;
        if let Some(text) = answer["errorText"].as_str().filter(|t| !t.is_empty()) {
            let undecided = ["Request Timeout", "Internal Server Error"];
            return Err(if undecided.iter().any(|fault| text.starts_with(fault)) {
                BrokerageError::AckedUnconfirmed(format!("tradovate place answered {text}"))
            } else {
                BrokerageError::OrderRejected(text.to_string())
            });
        }
        let mut strategy = answer["orderStrategy"].clone();
        if strategy["id"].as_i64().is_none() {
            return Err(BrokerageError::AckedUnconfirmed(
                "orderStrategy/startorderstrategy answered no strategy id".into(),
            ));
        }
        for field in ["action", "params", "uuid"] {
            if strategy[field].is_null() {
                strategy[field] = body[field].clone();
            }
        }
        strategy_fold(&strategy, Vec::new(), &contract)
    }

    /// The strategy's member orders and their labels.
    async fn links(&self, strategy: i64, kind: Kind) -> Result<Vec<(String, i64)>, BrokerageError> {
        let links = self
            .session
            .get_as(
                &format!("/orderStrategyLink/deps?masterid={strategy}"),
                kind,
            )
            .await?;
        Ok(links_of(&rows(&links)?, strategy))
    }

    async fn strategy_view(
        &self,
        book: &Book<'_>,
        strategy: &Value,
        links: &[(String, i64)],
    ) -> Result<OrderSnapshot, BrokerageError> {
        let mut members = Vec::new();
        for (label, id) in links {
            if let Some(row) = book.order(*id) {
                members.push((label.clone(), *id, self.listed(book, row).await?));
            }
        }
        let symbol = self
            .contract_word(strategy["contractId"].as_i64().unwrap_or_default())
            .await?;
        strategy_fold(strategy, members, &symbol)
    }

    async fn strategy_status(&self, id: i64) -> Result<OrderSnapshot, BrokerageError> {
        let lists = self.lists(Kind::Read).await?;
        let strategy = self
            .session
            .get(&format!("/orderStrategy/item?id={id}"))
            .await?;
        let links = self.links(id, Kind::Read).await?;
        let book = self.priced_book(&lists).await?;
        self.strategy_view(&book, &strategy, &links).await
    }

    /// `interruptorderstrategy`, then `cancelorder` on each member still
    /// working; the first refusal answers once each is tried, and a failed
    /// read of the members after an interrupt the venue took is unconfirmed.
    async fn interrupt(&self, id: i64) -> Result<(), BrokerageError> {
        let answer = self
            .session
            .post_write(
                "/orderStrategy/interruptorderstrategy",
                &json!({ "orderStrategyId": id }),
            )
            .await
            .map_err(placement_err)?;
        let mut first = answer["errorText"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(|t| BrokerageError::OrderRejected(t.to_string()));
        let read = async {
            Ok::<_, BrokerageError>((
                self.links(id, Kind::Write).await?,
                self.lists(Kind::Write).await?,
            ))
        };
        let (links, lists) = match read.await {
            Ok(read) => read,
            Err(e) => return Err(first.unwrap_or_else(|| unconfirmed("interrupt", e))),
        };
        let book = Book::of(&lists, self.account.id, &self.held())?;
        for (_, member) in &links {
            let live = book
                .order(*member)
                .is_some_and(|o| working(o["ordStatus"].as_str().unwrap_or_default()));
            if live && let Err(e) = self.cancel_one(*member).await {
                first.get_or_insert(e);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// Each fill's fee: those not held off `fillFee/items`, [`FEE_PAGE`]
    /// ids a call. A fill the venue has no fee row for is absent, and asked
    /// again.
    async fn fees(&self, fills: &[&Value]) -> Result<HashMap<i64, Decimal>, BrokerageError> {
        let ids: Vec<i64> = fills.iter().filter_map(|f| f["id"].as_i64()).collect();
        let unheld: Vec<String> = {
            let held = self.fees.lock().expect("never poisoned");
            ids.iter()
                .filter(|id| !held.contains_key(id))
                .map(ToString::to_string)
                .collect()
        };
        for page in unheld.chunks(FEE_PAGE) {
            let items = self
                .session
                .get(&format!("/fillFee/items?ids={}", page.join(",")))
                .await?;
            let rows: Vec<(i64, Option<Decimal>)> = rows(&items)?
                .into_iter()
                .filter_map(|item| Some((item["id"].as_i64()?, fee_total(item))))
                .collect();
            self.fees.lock().expect("never poisoned").extend(rows);
        }
        let held = self.fees.lock().expect("never poisoned");
        Ok(ids
            .into_iter()
            .filter_map(|id| Some((id, (*held.get(&id)?)?)))
            .collect())
    }

    /// Each rejected order's reason among `orders`: those not held off one
    /// `executionReport/ldeps` over their commands. An order no report yet
    /// says `Rejected` is absent, and asked again.
    async fn reasons(
        &self,
        orders: &[&Value],
        commands: &[&Value],
    ) -> Result<HashMap<i64, String>, BrokerageError> {
        let rejected: Vec<i64> = orders
            .iter()
            .filter(|o| o["ordStatus"] == "Rejected")
            .filter_map(|o| o["id"].as_i64())
            .collect();
        // Each unheld rejection's commands, by command id.
        let asked: std::collections::BTreeMap<i64, i64> = {
            let held = self.reasons.lock().expect("never poisoned");
            commands
                .iter()
                .filter_map(|c| Some((c["id"].as_i64()?, c["orderId"].as_i64()?)))
                .filter(|(_, order)| rejected.contains(order) && !held.contains_key(order))
                .collect()
        };
        if !asked.is_empty() {
            let ids: Vec<String> = asked.keys().map(ToString::to_string).collect();
            let reports = self
                .session
                .get(&format!(
                    "/executionReport/ldeps?masterids={}",
                    ids.join(",")
                ))
                .await?;
            let reports = rows(&reports)?;
            let mut found = self.reasons.lock().expect("never poisoned");
            for order in asked.values() {
                let own: Vec<&Value> = (reports.iter().copied())
                    .filter(|r| r["commandId"].as_i64().and_then(|c| asked.get(&c)) == Some(order))
                    .collect();
                if let Some(why) = rejection(&own) {
                    found.insert(*order, why);
                }
            }
        }
        let held = self.reasons.lock().expect("never poisoned");
        Ok(rejected
            .into_iter()
            .filter_map(|id| Some((id, held.get(&id)?.clone())))
            .collect())
    }

    /// [`Book::of`] with its fills' fees and its rejections' reasons seated.
    async fn priced_book<'a>(&self, lists: &'a Lists) -> Result<Book<'a>, BrokerageError> {
        let mut book = Book::of(lists, self.account.id, &self.held())?;
        book.fees = self.fees(&book.own_fills()).await?;
        book.reasons = self.reasons(&book.orders, &book.commands).await?;
        Ok(book)
    }

    async fn lists(&self, kind: Kind) -> Result<Lists, BrokerageError> {
        Ok(Lists {
            orders: self.session.get_as("/order/list", kind).await?,
            versions: self.session.get_as("/orderVersion/list", kind).await?,
            fills: self.session.get_as("/fill/list", kind).await?,
            commands: self.session.get_as("/command/list", kind).await?,
        })
    }

    /// One listed order, alone.
    async fn listed(
        &self,
        book: &Book<'_>,
        order: &Value,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let id = order["id"].as_i64().unwrap_or_default();
        let of = |row: &&Value| row["orderId"].as_i64() == Some(id);
        let version = latest(book.versions.iter().copied().filter(|v| of(v)));
        let fills: Vec<&Value> = book.fills.iter().copied().filter(|f| of(f)).collect();
        let word = self
            .contract_word(order["contractId"].as_i64().unwrap_or_default())
            .await?;
        Ok(OrderSnapshot {
            why: book.reasons.get(&id).cloned(),
            ..snapshot(
                order,
                version.unwrap_or(&Value::Null),
                &fills,
                &book.fees,
                book.clients.get(&id).cloned(),
                &word,
            )?
        })
    }

    /// A listed order, its group folded in when it heads one.
    async fn view(&self, book: &Book<'_>, order: &Value) -> Result<OrderSnapshot, BrokerageError> {
        let head = self.listed(book, order).await?;
        let id = order["id"].as_i64().unwrap_or_default();
        let Some(members) = book.groups.get(&id) else {
            return Ok(head);
        };
        let mut others = Vec::new();
        for (role, member) in members.others(id) {
            if let Some(row) = book.order(member) {
                others.push((role, member, self.listed(book, row).await?));
            }
        }
        Ok(grouped(head, members.head_role(id), others))
    }

    /// An order alone, or the group it heads: held, else found by its
    /// `:tp`/`:sl` siblings on `command/list`, which is how a restart sees one.
    async fn status(&self, order_id: &str) -> Result<OrderSnapshot, BrokerageError> {
        let not_found = || BrokerageError::NotFound(format!("tradovate order {order_id}"));
        if let Some(id) = strategy_of(order_id) {
            return self.strategy_status(id).await;
        }
        if self.group_of(order_id).is_none() {
            let commands = self.session.get("/command/list").await?;
            let commands = rows(&commands)?;
            let client: Option<String> = order_id
                .parse()
                .ok()
                .and_then(|id| client_id(&commands, id));
            let heads = client.as_deref().is_some_and(|head| {
                commands.iter().any(|c| {
                    c["clOrdId"]
                        .as_str()
                        .and_then(|id| id.strip_prefix(head))
                        .is_some_and(|role| role == ":tp" || role == ":sl")
                })
            });
            if !heads {
                return self.single(order_id, client, &commands).await;
            }
        }
        let head: i64 = order_id.parse().map_err(|_| not_found())?;
        let lists = self.lists(Kind::Read).await?;
        let book = self.priced_book(&lists).await?;
        self.groups
            .lock()
            .expect("never poisoned")
            .extend(book.groups.iter().map(|(head, m)| (*head, *m)));
        let order = book.order(head).ok_or_else(not_found)?;
        self.view(&book, order).await
    }

    async fn single(
        &self,
        order_id: &str,
        client: Option<String>,
        commands: &[&Value],
    ) -> Result<OrderSnapshot, BrokerageError> {
        let order = self
            .session
            .get(&format!("/order/item?id={order_id}"))
            .await?;
        let versions = self
            .session
            .get(&format!("/orderVersion/deps?masterid={order_id}"))
            .await?;
        let fills = self
            .session
            .get(&format!("/fill/deps?masterid={order_id}"))
            .await?;
        let contract = order["contractId"]
            .as_i64()
            .ok_or_else(|| BrokerageError::NotFound(format!("tradovate order {order_id}")))?;
        let word = self.contract_word(contract).await?;
        let fills = rows(&fills)?;
        let fees = self.fees(&fills).await?;
        let why = self
            .reasons(&[&order], commands)
            .await?
            .into_values()
            .next();
        Ok(OrderSnapshot {
            why,
            ..snapshot(
                &order,
                latest(rows(&versions)?.iter().copied()).unwrap_or(&Value::Null),
                &fills,
                &fees,
                client,
                &word,
            )?
        })
    }

    async fn orders(&self, since: jiff::Timestamp) -> Result<Vec<OrderSnapshot>, BrokerageError> {
        let recent = |row: &Value| {
            row["timestamp"]
                .as_str()
                .and_then(|at| at.parse::<jiff::Timestamp>().ok())
                .is_some_and(|at| at >= since)
        };
        // Before the strategies and their links: an order listed is then linked by the time
        // its link is read, never taken for one of its own.
        let lists = self.lists(Kind::Read).await?;
        // A strategy's brackets carry no `clOrdId`: its link is how they are
        // ours, and how a restart adopts the strategy by `uuid`.
        let listed = self
            .session
            .get(&format!("/orderStrategy/deps?masterid={}", self.account.id))
            .await?;
        let recent_strategies: Vec<_> = rows(&listed)?.into_iter().filter(|s| recent(s)).collect();
        let mut strategies = Vec::new();
        if !recent_strategies.is_empty() {
            let every = self.session.get("/orderStrategyLink/list").await?;
            let every = rows(&every)?;
            for strategy in recent_strategies {
                let id = strategy["id"]
                    .as_i64()
                    .ok_or_else(|| shape("orderStrategy/deps"))?;
                strategies.push((strategy, links_of(&every, id)));
            }
        }
        let book = self.priced_book(&lists).await?;
        let mut out = Vec::new();
        for order in &book.orders {
            let id = order["id"].as_i64().unwrap_or_default();
            let linked = strategies
                .iter()
                .any(|(_, links)| links.iter().any(|(_, member)| *member == id));
            if recent(order) && !book.is_member(id) && !linked {
                out.push(self.view(&book, order).await?);
            }
        }
        for (strategy, links) in &strategies {
            out.push(self.strategy_view(&book, strategy, links).await?);
        }
        self.groups
            .lock()
            .expect("never poisoned")
            .extend(book.groups.iter().map(|(head, m)| (*head, *m)));
        Ok(out)
    }

    async fn book(&self) -> Result<Vec<InstrumentPosition>, BrokerageError> {
        let listed = self.session.get("/position/list").await?;
        let mut out = Vec::new();
        for row in rows(&listed)? {
            if row["accountId"].as_i64() != Some(self.account.id) {
                continue;
            }
            let net = dec(&row["netPos"]).ok_or_else(|| shape("position/list"))?;
            if net.is_zero() {
                continue;
            }
            let contract = row["contractId"]
                .as_i64()
                .ok_or_else(|| shape("position/list"))?;
            out.push(InstrumentPosition {
                instrument_id: self.contract_word(contract).await?,
                side_quantity: net,
                avg_entry_price: dec(&row["netPrice"]),
                current_price: None,
            });
        }
        Ok(out)
    }

    async fn cancel_one(&self, id: i64) -> Result<(), BrokerageError> {
        let answer = self
            .session
            .post_write(
                "/order/cancelorder",
                &json!({ "orderId": id, "clOrdId": format!("cancel:{id}") }),
            )
            .await
            .map_err(placement_err)?;
        failed(&answer).map_or(Ok(()), Err)
    }

    /// One order, or every working member of a group; the first refusal
    /// answers once each is tried. A finished head goes off the lists before
    /// its exits do, so the group held stands in for one no longer listed, and
    /// with no member listed the venue is asked of each.
    async fn cancel(&self, order_id: &str) -> Result<(), BrokerageError> {
        if let Some(id) = strategy_of(order_id) {
            return self.interrupt(id).await;
        }
        let Some(head) = self.group_of(order_id) else {
            let id: i64 = order_id
                .parse()
                .map_err(|_| BrokerageError::NotFound(format!("tradovate order {order_id}")))?;
            return self.cancel_one(id).await;
        };
        let lists = self.lists(Kind::Write).await?;
        let book = Book::of(&lists, self.account.id, &self.held())?;
        let members = (book.groups.get(&head).copied())
            .or_else(|| self.held().get(&head).copied())
            .unwrap_or_default();
        let ids: Vec<i64> = std::iter::once(head)
            .chain(members.others(head).map(|(_, id)| id))
            .collect();
        let unlisted = ids.iter().all(|id| book.order(*id).is_none());
        let mut answers = Vec::with_capacity(ids.len());
        for id in ids {
            let live = book.order(id).map_or(unlisted, |o| {
                working(o["ordStatus"].as_str().unwrap_or_default())
            });
            if live {
                answers.push(self.cancel_one(id).await);
            }
        }
        fan_out::cancelled(answers)
    }

    /// The members of the group `head` heads, held, else folded off the
    /// lists; only a replace reads them.
    async fn members(&self, head: i64) -> Result<Option<Members>, BrokerageError> {
        if let Some(m) = self.held().get(&head) {
            return Ok(Some(*m));
        }
        let lists = self.lists(Kind::Write).await?;
        let book = Book::of(&lists, self.account.id, &HashMap::new())?;
        let found = book.groups.get(&head).copied();
        if let Some(m) = found {
            self.groups.lock().expect("never poisoned").insert(head, m);
        }
        Ok(found)
    }

    /// A filled multibracket's exit: the member labelled with the bracket
    /// index (the entry's label is never one), its order type telling take
    /// from stop. No such member means the entry has not filled.
    async fn strategy_exit(
        &self,
        strategy: i64,
        leg: Leg,
        tranche: Option<u32>,
    ) -> Result<i64, BrokerageError> {
        let label = tranche.unwrap_or(0).to_string();
        let members: Vec<i64> = (self.links(strategy, Kind::Write).await?.into_iter())
            .filter(|(l, _)| *l == label)
            .map(|(_, id)| id)
            .collect();
        if members.is_empty() {
            return Err(BrokerageError::NotInPlace(
                "a multibracket's exits are its strategy's params until the entry fills".into(),
            ));
        }
        for id in members {
            let versions = self
                .session
                .get_as(&format!("/orderVersion/deps?masterid={id}"), Kind::Write)
                .await?;
            let kind = latest(rows(&versions)?.into_iter())
                .and_then(|v| v["orderType"].as_str())
                .unwrap_or_default();
            let is_leg = match leg {
                Leg::Take => kind == "Limit",
                Leg::Stop => kind.starts_with("Stop"),
            };
            if is_leg {
                return Ok(id);
            }
        }
        Err(unsent("a multibracket leg"))
    }

    /// `order/modifyorder` on the order or its named leg.
    async fn replace(
        &self,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Result<ReplaceAck, BrokerageError> {
        let (target, body, client) =
            (self.modification(order_id, req).await).map_err(BrokerageError::before_send)?;
        let answer = self
            .session
            .post_write("/order/modifyorder", &body)
            .await
            .map_err(placement_err)?;
        if let Some(e) = failed(&answer) {
            return Err(e);
        }
        // Modified in place: the id and its `clOrdId` stay.
        Ok(ReplaceAck {
            replaced_order_id: target.to_string(),
            new_order_id: target.to_string(),
            new_ref: client,
            state: "working".into(),
        })
    }

    /// The order a modify moves, its body and the order's `clOrdId`: the current
    /// version's terms, with only the price or stop asked for moved.
    async fn modification(
        &self,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Result<(i64, Value, Option<String>), BrokerageError> {
        let not_found = || BrokerageError::NotFound(format!("tradovate order {order_id}"));
        let target = match (strategy_of(order_id), req.leg) {
            // The brackets are the strategy's params until the entry fills,
            // and `modifyorderstrategy`'s command is undocumented.
            (Some(_), None) => {
                return Err(BrokerageError::NotInPlace("a multibracket entry".into()));
            }
            (Some(strategy), Some(leg)) => self.strategy_exit(strategy, leg, req.tranche).await?,
            (None, leg) => {
                let head: i64 = order_id.parse().map_err(|_| not_found())?;
                match leg {
                    None => head,
                    Some(leg) => {
                        let members = self.members(head).await?.unwrap_or_default();
                        let (word, id) = match leg {
                            Leg::Take => ("take-profit", members.tp),
                            Leg::Stop => ("stop", members.sl),
                        };
                        id.ok_or_else(|| {
                            BrokerageError::NotFound(format!(
                                "tradovate order {order_id} has no {word} leg"
                            ))
                        })?
                    }
                }
            }
        };
        let versions = self
            .session
            .get_as(
                &format!("/orderVersion/deps?masterid={target}"),
                Kind::Write,
            )
            .await?;
        let version = latest(rows(&versions)?.into_iter()).ok_or_else(not_found)?;
        let commands = self
            .session
            .get_as(&format!("/command/deps?masterid={target}"), Kind::Write)
            .await?;
        let commands = rows(&commands)?;
        let kind = version["orderType"].as_str().unwrap_or_default();
        // Keyed on the version it moves: a resent modify reuses the key, the
        // next modify (a new version) gets its own.
        let key = format!("modify:{}", version["id"]);
        let mut body = json!({
            "orderId": target,
            "clOrdId": checked_client(key)?,
            "orderQty": version["orderQty"],
            "orderType": kind,
            "timeInForce": version["timeInForce"],
            "isAutomated": req.source.as_ref().is_none_or(automated),
        });
        // One left out is empty on the new version (`modify-order`).
        for field in [
            "price",
            "stopPrice",
            "limitIfTouchedPrice",
            "pegDifference",
            "expireTime",
            "maxShow",
            "text",
        ] {
            if !version[field].is_null() {
                body[field] = version[field].clone();
            }
        }
        if let Some(px) = req.limit_price {
            if !matches!(kind, "Limit" | "StopLimit") {
                return Err(unsent(&format!("a limit price on {kind}")));
            }
            body["price"] = number(px);
        }
        if let Some(px) = req.stop_price {
            let field = match kind {
                "Stop" | "StopLimit" => "stopPrice",
                "MIT" => "price",
                _ => return Err(unsent(&format!("a stop price on {kind}"))),
            };
            body[field] = number(px);
        }
        Ok((target, body, client_id(&commands, target)))
    }
}

fn rows(v: &Value) -> Result<Vec<&Value>, BrokerageError> {
    v.as_array()
        .map(|rows| rows.iter().collect())
        .ok_or_else(|| shape("a list"))
}

fn latest<'a>(versions: impl Iterator<Item = &'a Value>) -> Option<&'a Value> {
    versions.max_by_key(|v| v["id"].as_i64())
}

/// The most fill ids one `fillFee/items` names: the URL grows with each.
const FEE_PAGE: usize = 100;

/// `FillFee`'s parts, each beside the field naming its currency.
const FEE_PARTS: [(&str, &str); 7] = [
    ("clearingFee", "clearingCurrencyId"),
    ("exchangeFee", "exchangeCurrencyId"),
    ("nfaFee", "nfaCurrencyId"),
    ("brokerageFee", "brokerageCurrencyId"),
    ("ipFee", "ipCurrencyId"),
    ("commission", "commissionCurrencyId"),
    ("orderRoutingFee", "orderRoutingCurrencyId"),
];

/// A `FillFee`'s parts summed, or `None` when they are in more than one
/// currency: a sum across currencies is no figure.
fn fee_total(item: &Value) -> Option<Decimal> {
    let mut currency = None;
    let mut total = Decimal::ZERO;
    for (fee, currency_of) in FEE_PARTS {
        let Some(amount) = dec(&item[fee]) else {
            continue;
        };
        if let Some(id) = item[currency_of].as_i64() {
            if currency.is_some_and(|held| held != id) {
                return None;
            }
            currency = Some(id);
        }
        total += amount;
    }
    Some(total.normalize())
}

/// The newest `Rejected` execution report's words: `<rejectReason>: <text>`.
fn rejection(reports: &[&Value]) -> Option<String> {
    let report = reports
        .iter()
        .filter(|r| r["execType"] == "Rejected")
        .max_by_key(|r| {
            (
                r["timestamp"]
                    .as_str()
                    .and_then(|at| at.parse::<jiff::Timestamp>().ok()),
                r["id"].as_i64(),
            )
        })?;
    let reason = report["rejectReason"].as_str();
    let text = report["text"].as_str().filter(|t| !t.is_empty());
    match (reason, text) {
        (Some(reason), Some(text)) => Some(format!("{reason}: {text}")),
        (Some(word), None) | (None, Some(word)) => Some(word.to_string()),
        (None, None) => None,
    }
}

/// Names the answer, never its body: a row can hold an account number.
fn shape(what: &str) -> BrokerageError {
    BrokerageError::Provider(format!("tradovate {what}: unexpected answer"))
}

/// A `PlaceOrderResult`/`CommandResult` whose `failureReason` is not
/// `Success`.
fn failed(answer: &Value) -> Option<BrokerageError> {
    answer["failureReason"]
        .as_str()
        .is_some_and(|reason| reason != "Success")
        .then(|| refused(answer))
}

/// [`failed`] on a place: unconfirmed when the answer names an order, or its
/// reason does not say the venue declined it (`PlaceOrderResult` permits
/// both fields; neither case is documented).
fn place_failed(answer: &Value) -> Option<BrokerageError> {
    let undecided = answer["orderId"].as_i64().is_some()
        || matches!(
            answer["failureReason"].as_str(),
            Some(
                "RiskCheckTimeout"
                    | "ExecutionProviderUnavailable"
                    | "OtherExecutionRelated"
                    | "UnknownReason"
                    | "AnotherCommandPending"
            )
        );
    match failed(answer)? {
        BrokerageError::OrderRejected(why) if undecided => Some(BrokerageError::AckedUnconfirmed(
            format!("tradovate place answered {why}"),
        )),
        e => Some(e),
    }
}

/// A read's failure after the venue took `write`: the write stands, so the
/// kernel reconciles rather than retries.
fn unconfirmed(write: &str, e: BrokerageError) -> BrokerageError {
    BrokerageError::AckedUnconfirmed(format!("tradovate {write} sent, then {e}"))
}

/// A determinate refusal in the venue's own words.
fn refused(answer: &Value) -> BrokerageError {
    let reason = answer["failureText"]
        .as_str()
        .or_else(|| answer["failureReason"].as_str())
        .unwrap_or("refused without a reason")
        .to_string();
    BrokerageError::OrderRejected(reason)
}

/// [`placement_err`] on a place: the venue never says a 429'd place was not
/// handled, so it is unconfirmed (the hold still refuses what follows).
fn place_err(e: TradovateError) -> BrokerageError {
    match e {
        TradovateError::Http { status: 429, .. } => {
            BrokerageError::AckedUnconfirmed(format!("tradovate place: {e}"))
        }
        e => placement_err(e),
    }
}

/// A write's failure, by whether the venue may hold it.
fn placement_err(e: TradovateError) -> BrokerageError {
    match e {
        TradovateError::Denied(text) | TradovateError::Connect(text) => {
            BrokerageError::NotSent(text)
        }
        // Not handled, so not resent: the caller retries after the wait.
        TradovateError::Captcha
        | TradovateError::Penalized(_)
        | TradovateError::Held { .. }
        | TradovateError::Budget(_) => e.into(),
        // The venue did not handle it; the hour restarts per call.
        TradovateError::Http { status: 429, .. } => {
            BrokerageError::NotSent("tradovate penalty: not sent, retry after 3600 s".into())
        }
        // A 408 does not say whether the venue took the write.
        TradovateError::Http { status, text } if status != 408 && (400..500).contains(&status) => {
            BrokerageError::Refused {
                status,
                body: text.unwrap_or_default(),
            }
        }
        TradovateError::Http { .. } | TradovateError::Transport(_) | TradovateError::Shape(_) => {
            BrokerageError::AckedUnconfirmed(e.to_string())
        }
    }
}

impl FuturesOps for TradovateBroker {
    fn place_future_order(&self, _token: &str, intent: &OrderIntent) -> Boxed<'_, OrderSnapshot> {
        let intent = intent.clone();
        Box::pin(within_call(
            self.call_budget,
            "place_order",
            self.place(intent),
        ))
    }

    fn future_order_status(&self, _token: &str, order_id: &str) -> Boxed<'_, OrderSnapshot> {
        let order_id = order_id.to_string();
        Box::pin(async move { self.status(&order_id).await })
    }

    fn future_orders(
        &self,
        _token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Boxed<'_, Vec<OrderSnapshot>> {
        let checked = self.check_account(account);
        Box::pin(async move {
            checked?;
            self.orders(since).await
        })
    }

    fn future_positions(&self, _token: &str, account: &str) -> Boxed<'_, Vec<InstrumentPosition>> {
        let checked = self.check_account(account);
        Box::pin(async move {
            checked?;
            self.book().await
        })
    }

    fn cancel_future_order(&self, _token: &str, order_id: &str) -> Boxed<'_, ()> {
        let order_id = order_id.to_string();
        Box::pin(async move {
            within_call(self.call_budget, "cancel_order", self.cancel(&order_id)).await
        })
    }
}

impl ExecutionOps for TradovateBroker {
    fn broker_id(&self) -> &'static str {
        BROKER_ID
    }

    fn capabilities(&self) -> CapabilityMatrix {
        tradovate_capabilities()
    }

    fn protection(&self) -> ProtectionMatrix {
        tradovate_protection()
    }

    /// The intent id, sent as `clOrdId` and read back off the `New` command.
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        Some(intent.intent_id.to_string())
    }

    fn place_order(&self, token: &str, intent: &OrderIntent) -> Boxed<'_, OrderSnapshot> {
        self.place_future_order(token, intent)
    }

    fn order_status(&self, token: &str, order_id: &str) -> Boxed<'_, OrderSnapshot> {
        self.future_order_status(token, order_id)
    }

    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Boxed<'_, Vec<OrderSnapshot>> {
        self.future_orders(token, account, since)
    }

    fn positions(&self, token: &str, account: &str) -> Boxed<'_, Vec<InstrumentPosition>> {
        self.future_positions(token, account)
    }

    fn cancel_order(&self, token: &str, order_id: &str) -> Boxed<'_, ()> {
        self.cancel_future_order(token, order_id)
    }

    fn supports_replace(&self, class: InstrumentClass) -> Tri {
        if class == InstrumentClass::Future {
            Tri::Yes
        } else {
            Tri::No
        }
    }

    fn replace_order(
        &self,
        _token: &str,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Boxed<'_, ReplaceAck> {
        let order_id = order_id.to_string();
        let req = req.clone();
        Box::pin(async move {
            within_call(
                self.call_budget,
                "replace_order",
                self.replace(&order_id, &req),
            )
            .await
        })
    }
}

/// A figure as decimal text, `None` when the venue did not send it.
fn text(row: &Value, key: &str) -> Option<String> {
    row[key].as_number().map(ToString::to_string)
}

/// `adminAction` words under which the account may only reduce positions.
const LIQ_ONLY_ACTIONS: [&str; 2] = [
    "LiquidateOnlyModeImmediately",
    "AgreedOnLiqOnlyModeByAutoLiq",
];

/// The account's money, margin and a contract's point value.
pub struct TradovateReads {
    session: Arc<Session>,
    account_id: i64,
}

impl TradovateReads {
    #[must_use]
    pub fn new(session: Arc<Session>, account_id: i64) -> Self {
        Self {
            session,
            account_id,
        }
    }
}

impl VenueReads for TradovateReads {
    fn money(&self, _account: &str) -> Boxed<'_, Money> {
        Box::pin(async move {
            let cash = self
                .session
                .post(
                    "/cashBalance/getcashbalancesnapshot",
                    &json!({ "accountId": self.account_id }),
                )
                .await?;
            if let Some(text) = cash["errorText"].as_str().filter(|t| !t.is_empty()) {
                return Err(BrokerageError::Provider(text.to_string()));
            }
            let figure = |k: &str| cash[k].as_number().map(ToString::to_string);
            Ok(Money {
                cash: figure("totalCashValue"),
                equity: figure("netLiq").ok_or_else(|| shape("cash balance"))?,
                buying_power: None,
                regt_buying_power: None,
                options_buying_power: None,
                non_marginable_buying_power: None,
                maintenance_margin: figure("maintenanceMargin"),
                options_level: None,
                shorting_enabled: None,
                asof_utc: taji_plugin::clock::now().as_second(),
            })
        })
    }

    fn margin(&self, _account: &str) -> Boxed<'_, Option<Margin>> {
        Box::pin(async move {
            let id = self.account_id;
            let snapshots = self
                .session
                .get(&format!("/marginSnapshot/ldeps?masterids={id}"))
                .await?;
            let risk = self
                .session
                .get(&format!("/accountRiskStatus/deps?masterid={id}"))
                .await?;
            let auto_liq = self
                .session
                .get(&format!("/userAccountAutoLiq/ldeps?masterids={id}"))
                .await?;
            let snapshot = rows(&snapshots)?.into_iter().max_by_key(|r| {
                r["timestamp"]
                    .as_str()
                    .and_then(|at| at.parse::<jiff::Timestamp>().ok())
            });
            let risk = rows(&risk)?.into_iter().next();
            let limits = rows(&auto_liq)?.into_iter().next().map(|r| AutoLiq {
                daily_loss: text(r, "dailyLossAutoLiq"),
                weekly_loss: text(r, "weeklyLossAutoLiq"),
                daily_profit: text(r, "dailyProfitAutoLiq"),
                weekly_profit: text(r, "weeklyProfitAutoLiq"),
                trailing_max_drawdown: text(r, "trailingMaxDrawdown"),
                trailing_max_drawdown_limit: text(r, "trailingMaxDrawdownLimit"),
                margin_pct: text(r, "marginPercentageAutoLiq"),
                daily_loss_liq_only: text(r, "dailyLossLiqOnly"),
                margin_pct_liq_only: text(r, "marginPercentageLiqOnly"),
                trailing_max_drawdown_mode: r["trailingMaxDrawdownMode"]
                    .as_str()
                    .map(str::to_string),
            });
            let snap = |key: &str| snapshot.and_then(|r| text(r, key));
            let admin_action = risk.and_then(|r| r["adminAction"].as_str().map(str::to_string));
            Ok(Some(Margin {
                initial: snap("initialMargin"),
                maintenance: snap("maintenanceMargin"),
                used: snap("totalUsedMargin"),
                position: snap("positionMargin"),
                auto_liq_level: snap("autoLiqLevel"),
                liq_only_level: snap("liqOnlyLevel"),
                liquidation_only: risk.map(|r| {
                    r["userTriggeredLiqOnly"].as_bool() == Some(true)
                        || admin_action
                            .as_deref()
                            .is_some_and(|a| LIQ_ONLY_ACTIONS.contains(&a))
                }),
                admin_action,
                limits,
                asof_utc: taji_plugin::clock::now().as_second(),
            }))
        })
    }

    /// Tradovate publishes no clock.
    fn clock(&self) -> Boxed<'_, Option<VenueClock>> {
        Box::pin(async { Ok(None) })
    }

    fn multiplier(&self, contract: &str) -> Boxed<'_, Option<Decimal>> {
        let root = taji_plugin::vendor::brokerage::dated_future_parts(contract)
            .map(|(root, ..)| root.to_string());
        Box::pin(async move {
            let Some(root) = root else { return Ok(None) };
            let product = self
                .session
                .get(&format!("/product/find?name={root}"))
                .await?;
            Ok(dec(&product["valuePerPoint"]))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::{session_on, spend_reads, token};
    use taji_plugin::vendor::brokerage::EquitySession;
    use taji_plugin::vendor::brokerage::intent::{Constraints, Instrument, OcaMode, Stop, Tranche};
    use wiremock::matchers::{body_json, body_partial_json, method, path, path_regex, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn account() -> Account {
        Account {
            id: 41,
            name: "DEMO0000000".into(),
            kind: "customer".into(),
        }
    }

    fn intent(exec: Exec, tif: Tif) -> OrderIntent {
        OrderIntent {
            intent_id: taji_plugin::ids::mint("intent"),
            account: "tradovate_paper_0000".into(),
            source: OrderSource::Human,
            ref_price: Decimal::new(21000, 0),
            ref_price_asof: taji_plugin::clock::now(),
            kind: OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 12,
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
            },
            hedge_ref: None,
        }
    }

    fn px(n: i64) -> Decimal {
        Decimal::new(n, 2)
    }

    // Rows in the vendor spec's component schemas, every required field present.
    fn contract(id: i64, name: &str) -> Value {
        json!({"id": id, "name": name, "contractMaturityId": 52_000})
    }

    fn order(id: i64, account: i64, status: &str, at: &str) -> Value {
        json!({
            "id": id, "accountId": account, "contractId": 3570, "timestamp": at,
            "action": "Buy", "ordStatus": status, "admin": false,
        })
    }

    fn command(id: i64, order: i64, kind: &str, client: &str) -> Value {
        json!({
            "id": id, "orderId": order, "timestamp": "2026-09-30T14:00:00Z",
            "clOrdId": client, "commandType": kind, "commandStatus": "RiskPassed",
            "isAutomated": false,
        })
    }

    fn fill(id: i64, order: i64, at: &str, price: f64) -> Value {
        json!({
            "id": id, "orderId": order, "contractId": 3570, "timestamp": at,
            "tradeDate": {"year": 2026, "month": 9, "day": 30}, "action": "Buy",
            "qty": 1, "price": price, "active": true, "finallyPaired": 0,
        })
    }

    fn position(id: i64, account: i64, contract: i64, net: i64, price: f64) -> Value {
        json!({
            "id": id, "accountId": account, "contractId": contract,
            "timestamp": "2026-09-30T14:00:00Z",
            "tradeDate": {"year": 2026, "month": 9, "day": 30},
            "netPos": net, "netPrice": price, "bought": 0, "boughtValue": 0,
            "sold": -net, "soldValue": price * -net as f64, "prevPos": 0,
        })
    }

    #[test]
    fn every_kind_and_tif_maps_and_the_rest_is_unsent() {
        let body = |exec, tif| order_body(&account(), &intent(exec, tif)).unwrap().1;
        let sold = intent(Exec::Market, Tif::Day);
        let (path, market) = order_body(&account(), &sold).unwrap();
        assert_eq!(path, PLACE);
        assert_eq!(
            market,
            json!({
                "accountSpec": "DEMO0000000", "accountId": 41, "action": "Sell",
                "symbol": "MNQZ6", "orderQty": 1, "isAutomated": false,
                "orderType": "Market", "timeInForce": "Day",
                "clOrdId": sold.intent_id.to_string(),
            })
        );
        let limit = body(Exec::Limit(px(2_100_025)), Tif::Gtc);
        assert_eq!(
            (limit["orderType"].clone(), limit["price"].clone()),
            (json!("Limit"), json!(21000.25))
        );
        assert_eq!(limit["timeInForce"], "GTC");
        let stop = body(Exec::Stop(px(2_090_000)), Tif::Ioc);
        assert_eq!(
            (stop["orderType"].clone(), stop["stopPrice"].clone()),
            (json!("Stop"), json!(20900.0))
        );
        assert_eq!(stop["timeInForce"], "IOC");
        let stop_limit = body(
            Exec::StopLimit {
                stop: px(2_090_000),
                limit: px(2_089_000),
            },
            Tif::Fok,
        );
        assert_eq!(
            (
                stop_limit["orderType"].clone(),
                stop_limit["stopPrice"].clone(),
                stop_limit["price"].clone()
            ),
            (json!("StopLimit"), json!(20900.0), json!(20890.0))
        );
        assert_eq!(stop_limit["timeInForce"], "FOK");
        let mit = body(Exec::Mit(px(2_090_000)), Tif::Day);
        assert_eq!(
            (&mit["orderType"], &mit["price"], &mit["stopPrice"]),
            (&json!("MIT"), &json!(20900.0), &Value::Null)
        );
        let at: jiff::Timestamp = "2026-12-01T21:00:00Z".parse().unwrap();
        let gtd = body(Exec::Market, Tif::Gtd(GoodTill::At(at)));
        assert_eq!(
            (gtd["timeInForce"].clone(), gtd["expireTime"].clone()),
            (json!("GTD"), json!("2026-12-01T21:00:00Z"))
        );

        let refused = |i: OrderIntent| order_body(&account(), &i).unwrap_err().to_string();
        assert!(
            refused(intent(
                Exec::TrailingStop(Trail::Amount(px(1000))),
                Tif::Day
            ))
            .contains("tradovate does not send trailing_stop")
        );
        assert!(
            refused(intent(
                Exec::TrailingStop(Trail::Percent(Decimal::ONE)),
                Tif::Day
            ))
            .contains("tradovate does not send trailing_stop percent")
        );
        assert!(
            refused(intent(
                Exec::TrailingStopLimit {
                    trail: Trail::Amount(px(1000)),
                    limit_offset: px(25),
                },
                Tif::Day
            ))
            .contains("tradovate does not send trailing_stop_limit")
        );
        for tif in [Tif::Dtc, Tif::Gtx, Tif::Minutes] {
            let word = tif.word();
            assert!(
                refused(intent(Exec::Market, tif)).contains(&format!("does not send tif {word}"))
            );
        }
        let date = jiff::civil::date(2026, 12, 1);
        assert!(
            refused(intent(Exec::Market, Tif::Gtd(GoodTill::Date(date)))).contains("gtd on a date")
        );
        let mut half = intent(Exec::Market, Tif::Day);
        if let OrderKind::Order { qty, .. } = &mut half.kind {
            *qty = Decimal::new(15, 1);
        }
        assert!(refused(half).contains("does not send qty 1.5"));
        let mut shown = intent(Exec::Limit(px(100)), Tif::Day);
        if let OrderKind::Order { constraints, .. } = &mut shown.kind {
            *constraints = Some(Constraints {
                show_only: Some(Decimal::ONE),
                ..Constraints::default()
            });
        }
        assert!(refused(shown).contains("does not send show_only"));
        let mut equity = intent(Exec::Market, Tif::Day);
        equity.kind = OrderKind::Order {
            instrument: Instrument::Crypto {
                pair: "BTC/USD".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(taji_plugin::vendor::brokerage::intent::Exec::Market),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        assert!(refused(equity).contains("does not send market"));
    }

    #[test]
    fn ord_status_folds_to_map_broker_terminals_words() {
        let (zero, one, two) = (Decimal::ZERO, Decimal::ONE, Decimal::TWO);
        assert_eq!(state_word("Working", zero, one), "working");
        assert_eq!(state_word("PendingNew", zero, one), "pendingnew");
        assert_eq!(state_word("Working", one, two), "partially_filled");
        assert_eq!(state_word("Filled", one, one), "filled");
        assert_eq!(state_word("Filled", zero, one), "filling");
        assert_eq!(state_word("Completed", one, one), "filled");
        assert_eq!(state_word("Completed", zero, one), "unknown");
        assert_eq!(state_word("Canceled", zero, one), "canceled");
        assert_eq!(state_word("Canceled", one, two), "canceled");
        assert_eq!(state_word("Completed", one, two), "unknown");
        // No version listed yet, so no quantity to reach.
        assert_eq!(state_word("Completed", zero, zero), "unknown");
        assert_eq!(state_word("Completed", one, zero), "unknown");
        assert_eq!(state_word("Expired", one, two), "expired");
        assert_eq!(state_word("Rejected", one, two), "terminal_partial");
        assert_eq!(state_word("Expired", zero, one), "expired");
        assert_eq!(state_word("Rejected", zero, one), "rejected");
        assert_eq!(state_word("PendingReplace", zero, one), "pending_replace");
        // Every `Order.ordStatus` in the OpenAPI lands on a `map_broker_terminal` terminal or
        // a still-working word.
        let terminal = [
            "filled",
            "canceled",
            "rejected",
            "expired",
            "terminal_partial",
        ];
        let working = [
            "pending_replace",
            "pendingnew",
            "pendingcancel",
            "working",
            "suspended",
            "unknown",
            "filling",
            "partially_filled",
        ];
        for status in [
            "Canceled",
            "Completed",
            "Expired",
            "Filled",
            "PendingCancel",
            "PendingNew",
            "PendingReplace",
            "Rejected",
            "Suspended",
            "Unknown",
            "Working",
        ] {
            for (filled, qty) in [(zero, one), (one, two), (one, one)] {
                let word = state_word(status, filled, qty);
                assert!(
                    terminal.contains(&word.as_str()) || working.contains(&word.as_str()),
                    "{status} {filled}/{qty} -> {word}"
                );
            }
        }
    }

    async fn broker_on(server: &MockServer) -> TradovateBroker {
        Mock::given(method("GET"))
            .and(path("/v1/contract/find"))
            .and(query_param("name", "MNQZ6"))
            .respond_with(ResponseTemplate::new(200).set_body_json(contract(3570, "MNQZ6")))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/contractMaturity/item"))
            .and(query_param("id", "52000"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": 52_000, "productId": 9, "expirationMonth": 202_612,
            })))
            .mount(server)
            .await;
        TradovateBroker::new(
            session_on(server, "t1").await,
            account(),
            "tradovate_paper_0000".into(),
        )
    }

    #[tokio::test]
    async fn a_limit_is_placed_working_and_cancelled() {
        let server = MockServer::start().await;
        let limit = intent(Exec::Limit(px(2_100_025)), Tif::Day);
        let client = limit.intent_id.to_string();
        Mock::given(method("POST"))
            .and(path("/v1/order/placeorder"))
            .and(body_json(json!({
                "accountSpec": "DEMO0000000", "accountId": 41, "action": "Sell",
                "symbol": "MNQZ6", "orderQty": 1, "isAutomated": false,
                "orderType": "Limit", "price": 21000.25, "timeInForce": "Day",
                "clOrdId": client,
            })))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"failureReason": "Success", "orderId": 112345})),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/order/item"))
            .and(query_param("id", "112345"))
            .respond_with(ResponseTemplate::new(200).set_body_json({
                let mut sell = order(112345, 41, "Working", "2026-09-30T14:00:00Z");
                sell["action"] = json!("Sell");
                sell
            }))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/orderVersion/deps"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": 1, "orderId": 112345, "orderQty": 1, "orderType": "Limit", "price": 21000.25, "timeInForce": "Day"},
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/fill/deps"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/command/list"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!([command(1, 112345, "New", &client),])),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/contract/item"))
            .and(query_param("id", "3570"))
            .respond_with(ResponseTemplate::new(200).set_body_json(contract(3570, "MNQZ6")))
            .expect(0)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/order/cancelorder"))
            .and(body_json(
                json!({"orderId": 112345, "clOrdId": "cancel:112345"}),
            ))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"failureReason": "Success", "commandId": 77})),
            )
            .expect(1)
            .mount(&server)
            .await;

        let broker = broker_on(&server).await;
        let placed = broker.place_order("", &limit).await.unwrap();
        assert_eq!(
            (placed.order_id.as_str(), placed.state.as_str()),
            ("112345", "pendingnew")
        );
        assert_eq!(placed.native_id.as_deref(), Some("112345"));
        assert_eq!(placed.ref_id, broker.expected_ref(&limit));
        let working = broker.order_status("", "112345").await.unwrap();
        assert_eq!(working.state, "working");
        assert_eq!(working.ref_id.as_deref(), Some(client.as_str()));
        assert!(working.cancelable);
        assert_eq!(working.legs[0].instrument_id, "MNQZ26");
        let asked = working.asked.unwrap();
        assert_eq!(
            (asked.limit, asked.tif, asked.side),
            (Some(px(2_100_025)), Some(Tif::Day), Side::Sell)
        );
        broker.cancel_order("", "112345").await.unwrap();
    }

    #[tokio::test]
    async fn a_place_and_a_cancel_the_venue_never_answers_end_at_the_call_budget() {
        let server = MockServer::start().await;
        for at in ["/v1/order/placeorder", "/v1/order/cancelorder"] {
            Mock::given(method("POST"))
                .and(path(at))
                .respond_with(
                    ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(60)),
                )
                .mount(&server)
                .await;
        }
        let mut broker = broker_on(&server).await;
        broker.call_budget = std::time::Duration::from_millis(200);
        let placed = broker
            .place_order("", &intent(Exec::Market, Tif::Day))
            .await
            .unwrap_err();
        let cancelled = broker.cancel_order("", "112345").await.unwrap_err();
        for (err, what) in [(placed, "place_order"), (cancelled, "cancel_order")] {
            assert!(
                matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains(&format!("{what} did not finish"))),
                "{err:?}"
            );
        }
    }

    /// The contract lookup ahead of the POST never answers: the whole place, not the POST
    /// alone, ends at the call's budget.
    #[tokio::test]
    async fn a_place_whose_contract_lookup_never_answers_ends_at_the_call_budget() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/contract/find"))
            .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(60)))
            .mount(&server)
            .await;
        let mut broker = TradovateBroker::new(
            session_on(&server, "t1").await,
            account(),
            "tradovate_paper_0000".into(),
        );
        broker.call_budget = std::time::Duration::from_millis(200);
        let err = broker
            .place_order("", &intent(Exec::Market, Tif::Day))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains("place_order did not finish")),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn place_does_not_follow_a_redirect() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/order/placeorder"))
            .respond_with(ResponseTemplate::new(307).insert_header("Location", "/elsewhere"))
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let err = broker
            .place_order("", &intent(Exec::Market, Tif::Day))
            .await
            .unwrap_err();
        let reqs = server.received_requests().await.unwrap();
        let posts = reqs
            .iter()
            .filter(|r| {
                r.method.as_str() == "POST" && r.url.path() != "/v1/auth/accesstokenrequest"
            })
            .count();
        assert_eq!(posts, 1, "{reqs:?}");
        assert!(format!("{err:?}").contains("307"), "{err:?}");
    }

    #[tokio::test]
    async fn a_refused_placement_and_cancel_are_the_venues_words() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/order/placeorder"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "failureReason": "SessionClosed", "failureText": "Session is closed",
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/order/cancelorder"))
            .respond_with(ResponseTemplate::new(400).set_body_string("no such order"))
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let err = broker
            .place_order("", &intent(Exec::Market, Tif::Day))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::OrderRejected(m) if m == "Session is closed"),
            "{err:?}"
        );
        let err = broker.cancel_order("", "1").await.unwrap_err();
        assert!(
            matches!(err, BrokerageError::Refused { status: 400, .. }),
            "{err:?}"
        );
    }

    /// A 2xx naming no order and no failure is no refusal: the venue may hold it.
    #[tokio::test]
    async fn a_success_naming_no_order_is_unconfirmed() {
        for answer in [json!({"failureReason": "Success"}), json!({})] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/v1/order/placeorder"))
                .respond_with(ResponseTemplate::new(200).set_body_json(answer))
                .expect(1)
                .mount(&server)
                .await;
            let err = broker_on(&server)
                .await
                .place_order("", &intent(Exec::Market, Tif::Day))
                .await
                .unwrap_err();
            assert!(
                matches!(err, BrokerageError::AckedUnconfirmed(_)),
                "{err:?}"
            );
        }
    }

    /// A penalised write answers 200 with a ticket and was not handled.
    async fn ticketed_broker(server: &MockServer) -> TradovateBroker {
        Mock::given(method("GET"))
            .and(path("/v1/orderVersion/deps"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([version(
                1,
                112345,
                "Limit",
                Some(21000.0),
                None
            ),])))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/command/deps"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!([command(1, 112345, "New", "c")])),
            )
            .mount(server)
            .await;
        Mock::given(method("POST"))
            .and(path_regex("/v1/order/(placeorder|cancelorder|modifyorder)"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"p-ticket": "tk", "p-time": 12})),
            )
            .expect(1)
            .mount(server)
            .await;
        broker_on(server).await
    }

    /// A `p-ticket` write was not handled: the caller waits `p-time`.
    fn assert_rate_limited(err: &BrokerageError) {
        assert!(
            matches!(
                err,
                BrokerageError::RateLimited {
                    retry_after_ms: 12_000
                }
            ),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn a_penalised_place_is_rate_limited_and_not_resent() {
        let server = MockServer::start().await;
        let broker = ticketed_broker(&server).await;
        let err = broker
            .place_order("", &intent(Exec::Market, Tif::Day))
            .await
            .unwrap_err();
        assert_rate_limited(&err);
        let posts = server.received_requests().await.unwrap();
        let places = posts
            .iter()
            .filter(|r| r.url.path() == "/v1/order/placeorder")
            .count();
        assert_eq!(places, 1);
    }

    /// The venue says nothing on whether a place it answered 429 was
    /// handled: unconfirmed, sent once, and every call after held.
    #[tokio::test]
    async fn a_429_place_is_unconfirmed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/order/placeorder"))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let err = broker
            .place_order("", &intent(Exec::Market, Tif::Day))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
        let again = broker
            .place_order("", &intent(Exec::Market, Tif::Day))
            .await
            .unwrap_err();
        assert!(
            matches!(&again, BrokerageError::RateLimited { .. }),
            "{again:?}"
        );
    }

    /// A 2xx `failureReason` other than `Success` is a refusal only when it
    /// names no order and says the venue declined it; the rest may stand.
    #[tokio::test]
    async fn a_failure_naming_an_order_or_saying_nothing_is_unconfirmed() {
        let undecided = [
            json!({"failureReason": "InvalidContract", "orderId": 112345}),
            json!({"failureReason": "RiskCheckTimeout"}),
            json!({"failureReason": "ExecutionProviderUnavailable"}),
            json!({"failureReason": "OtherExecutionRelated"}),
            json!({"failureReason": "UnknownReason"}),
            json!({"failureReason": "AnotherCommandPending", "orderId": 112345}),
        ];
        for (answer, rejected) in undecided
            .into_iter()
            .map(|a| (a, false))
            .chain([(json!({"failureReason": "AccountClosed"}), true)])
        {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/v1/order/placeorder"))
                .respond_with(ResponseTemplate::new(200).set_body_json(&answer))
                .expect(1)
                .mount(&server)
                .await;
            let err = broker_on(&server)
                .await
                .place_order("", &intent(Exec::Market, Tif::Day))
                .await
                .unwrap_err();
            if rejected {
                assert!(
                    matches!(err, BrokerageError::OrderRejected(_)),
                    "{answer}: {err:?}"
                );
            } else {
                assert!(
                    matches!(err, BrokerageError::AckedUnconfirmed(_)),
                    "{answer}: {err:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn a_penalised_cancel_is_rate_limited() {
        let server = MockServer::start().await;
        let broker = ticketed_broker(&server).await;
        assert_rate_limited(&broker.cancel_order("", "112345").await.unwrap_err());
    }

    #[tokio::test]
    async fn a_penalised_modify_is_rate_limited() {
        let server = MockServer::start().await;
        let broker = ticketed_broker(&server).await;
        let entry = ReplaceRequest::new(None, Some(px(2_100_025)), None).unwrap();
        let err = broker
            .replace_order("", "112345", &entry)
            .await
            .unwrap_err();
        assert_rate_limited(&err);
    }

    #[tokio::test]
    async fn orders_since_joins_versions_and_fills_for_this_account_alone() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategy/deps"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/order/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                order(1, 41, "Filled", "2026-09-30T14:00:00Z"),
                order(2, 99, "Working", "2026-09-30T14:00:00Z"),
                order(3, 41, "Canceled", "2026-09-01T14:00:00Z"),
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/orderVersion/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": 10, "orderId": 1, "orderQty": 2, "orderType": "Market", "timeInForce": "Day"},
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/fill/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                fill(100, 1, "2026-09-30T14:00:01Z", 21000.25),
                fill(101, 1, "2026-09-30T14:00:02Z", 21000.5),
            ])))
            .mount(&server)
            .await;
        // 101 has no fee row yet.
        Mock::given(method("GET"))
            .and(path("/v1/fillFee/items"))
            .and(query_param("ids", "100,101"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
                "id": 100, "clearingFee": 0.2, "clearingCurrencyId": 1,
                "exchangeFee": 0.3, "exchangeCurrencyId": 1, "nfaFee": 0.05,
                "nfaCurrencyId": 1, "commission": 0, "commissionCurrencyId": 1,
            }])))
            .mount(&server)
            .await;
        // A placement whose answer was lost still names its intent here.
        Mock::given(method("GET"))
            .and(path("/v1/command/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                command(20, 1, "New", "intent-1"),
                command(21, 1, "Cancel", "other"),
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/contract/item"))
            .respond_with(ResponseTemplate::new(200).set_body_json(contract(3570, "MNQZ6")))
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let since: jiff::Timestamp = "2026-09-30T00:00:00Z".parse().unwrap();
        let orders = broker
            .orders_since("", "tradovate_paper_0000", since)
            .await
            .unwrap();
        assert_eq!(orders.len(), 1, "{orders:?}");
        let order = &orders[0];
        assert_eq!(
            (order.order_id.as_str(), order.state.as_str()),
            ("1", "filled")
        );
        assert_eq!(order.ref_id.as_deref(), Some("intent-1"));
        let fills = &order.legs[0].executions;
        assert_eq!(
            fills.iter().map(|f| f.price).collect::<Vec<_>>(),
            vec![px(2_100_025), px(2_100_050)]
        );
        assert_eq!(fills[0].execution_id.as_deref(), Some("100"));
        assert_eq!(
            (fills[0].fee, fills[1].fee),
            (Some(Decimal::new(55, 2)), None)
        );
        assert!(
            broker
                .orders_since("", "tradovate_paper_00000", since)
                .await
                .is_err()
        );
    }

    /// A cancel rewrites the order's `clOrdId` to
    /// `cancel:<id>` and a modify's version carries none, so a bracket modified
    /// then cancelled is still read by its id, under the ref its `New` placed.
    #[tokio::test]
    async fn a_modified_then_cancelled_bracket_reads_canceled_under_its_ref() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategy/deps"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(&server)
            .await;
        let at = "2026-10-06T17:55:52Z";
        let mut head = order(112345, 41, "Canceled", at);
        head["clOrdId"] = json!("cancel:112345");
        let mut tp = order(212345, 41, "Canceled", at);
        (tp["parentId"], tp["ocoId"], tp["clOrdId"]) = (json!(112345), json!(312345), Value::Null);
        let mut sl = order(312345, 41, "Canceled", at);
        (sl["ocoId"], sl["clOrdId"]) = (json!(212345), Value::Null);
        Mock::given(method("GET"))
            .and(path("/v1/order/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([head, tp, sl])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/orderVersion/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": 10, "orderId": 112345, "orderQty": 1, "orderType": "Limit", "price": 20000.25, "timeInForce": "Day", "clOrdId": null},
                {"id": 11, "orderId": 212345, "orderQty": 1, "orderType": "Limit", "price": 20100.5, "timeInForce": "Day", "clOrdId": null},
                {"id": 12, "orderId": 312345, "orderQty": 1, "orderType": "Stop", "stopPrice": 19900.0, "timeInForce": "Day", "clOrdId": null},
                {"id": 13, "orderId": 112345, "orderQty": 1, "orderType": "Limit", "price": 20000.5, "timeInForce": "Day", "clOrdId": null},
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/fill/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/command/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                command(20, 112345, "New", "intent-1"),
                command(21, 212345, "New", "intent-1:tp"),
                command(22, 312345, "New", "intent-1:sl"),
                command(23, 112345, "Modify", "modify:10"),
                command(24, 112345, "Cancel", "cancel:112345"),
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/contract/item"))
            .respond_with(ResponseTemplate::new(200).set_body_json(contract(3570, "MNQZ6")))
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let since: jiff::Timestamp = "2026-10-06T00:00:00Z".parse().unwrap();
        let orders = broker
            .orders_since("", "tradovate_paper_0000", since)
            .await
            .unwrap();
        assert_eq!(orders.len(), 1, "{orders:?}");
        let bracket = &orders[0];
        assert_eq!(
            (bracket.order_id.as_str(), bracket.state.as_str()),
            ("112345", "canceled")
        );
        assert_eq!(bracket.ref_id.as_deref(), Some("intent-1"));
        assert_eq!(bracket.asked.as_ref().unwrap().limit, Some(px(2_000_050)));
        assert!(!bracket.cancelable);
        assert!(
            bracket.legs[1..]
                .iter()
                .all(|l| l.state.as_deref() == Some("canceled")),
            "{:?}",
            bracket.legs
        );
    }

    #[tokio::test]
    async fn positions_read_net_pos_and_a_failed_read_is_never_flat() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/position/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                position(5, 41, 3570, -2, 21010.5),
                position(6, 41, 3571, 0, 5000.0),
                position(7, 99, 3570, 1, 21000.0),
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/contract/item"))
            .respond_with(ResponseTemplate::new(200).set_body_json(contract(3570, "MNQZ6")))
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let book = broker.positions("", "tradovate_paper_0000").await.unwrap();
        assert_eq!(
            book,
            vec![InstrumentPosition {
                instrument_id: "MNQZ26".into(),
                side_quantity: Decimal::new(-2, 0),
                avg_entry_price: Some(px(2_101_050)),
                current_price: None,
            }]
        );

        let down = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/position/list"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&down)
            .await;
        assert!(
            broker_on(&down)
                .await
                .positions("", "tradovate_paper_0000")
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn the_book_answers_tajis_handle_and_never_names_the_number() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/position/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        assert!(
            broker
                .future_positions("", "tradovate_paper_0000")
                .await
                .is_ok()
        );
        let refused = broker
            .future_positions("", "tradovate_paper_000000")
            .await
            .unwrap_err()
            .to_string();
        assert!(!refused.contains("DEMO0000000"), "{refused}");
    }

    #[tokio::test]
    async fn money_and_multiplier_read_the_venues_figures() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/cashBalance/getcashbalancesnapshot"))
            .and(body_json(json!({"accountId": 41})))
            // `errorText` is "non-empty if the request failed".
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "totalCashValue": 50000.5, "netLiq": 50120.75, "maintenanceMargin": 1200,
                "errorText": "",
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/product/find"))
            .and(query_param("name", "MNQ"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": 1500, "name": "MNQ", "currencyId": 1, "productType": "Futures",
                "description": "Micro E-mini NASDAQ-100", "exchangeId": 2,
                "contractGroupId": 3, "status": "Verified", "valuePerPoint": 2,
                "priceFormatType": "Decimal", "priceFormat": -2, "tickSize": 0.25,
            })))
            .mount(&server)
            .await;
        let reads = TradovateReads::new(session_on(&server, "t1").await, 41);
        let money = reads.money("DEMO0000000").await.unwrap();
        assert_eq!(
            (
                money.cash.as_deref(),
                money.equity.as_str(),
                money.maintenance_margin.as_deref()
            ),
            (Some("50000.5"), "50120.75", Some("1200"))
        );
        assert_eq!(
            reads.multiplier("MNQZ26").await.unwrap(),
            Some(Decimal::TWO)
        );
        assert_eq!(reads.clock().await.unwrap(), None);
    }

    async fn margin_lists(server: &MockServer, snapshots: Value, risk: Value, auto_liq: Value) {
        for (route, key, body) in [
            ("/v1/marginSnapshot/ldeps", "masterids", snapshots),
            ("/v1/accountRiskStatus/deps", "masterid", risk),
            ("/v1/userAccountAutoLiq/ldeps", "masterids", auto_liq),
        ] {
            Mock::given(method("GET"))
                .and(path(route))
                .and(query_param(key, "41"))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(server)
                .await;
        }
    }

    #[tokio::test]
    async fn margin_reads_the_newest_snapshot_the_risk_status_and_the_auto_liq() {
        let server = MockServer::start().await;
        let snapshot = |id: i64, at: &str, initial: f64| {
            json!({
                "id": id, "timestamp": at, "riskTimePeriodId": 1,
                "initialMargin": initial, "maintenanceMargin": 1500,
                "totalUsedMargin": 1650.5, "fullInitialMargin": 1650.5,
                "positionMargin": 1500, "autoLiqLevel": 48000, "liqOnlyLevel": 49000.25,
            })
        };
        margin_lists(
            &server,
            json!([
                snapshot(2, "2026-10-01T15:00:00Z", 1650.5),
                snapshot(1, "2026-10-01T14:00:00Z", 900.0),
            ]),
            json!([{"id": 41, "adminAction": "Normal", "userTriggeredLiqOnly": true}]),
            json!([{
                "id": 41, "dailyLossAutoLiq": 1000, "weeklyLossAutoLiq": 2500,
                "dailyProfitAutoLiq": 3000, "trailingMaxDrawdown": 2000,
                "trailingMaxDrawdownLimit": 50000, "trailingMaxDrawdownMode": "EOD",
                "marginPercentageAutoLiq": 100, "dailyLossLiqOnly": 800,
                "marginPercentageLiqOnly": 90,
            }]),
        )
        .await;
        let reads = TradovateReads::new(session_on(&server, "t1").await, 41);
        let margin = reads.margin("DEMO0000000").await.unwrap().unwrap();
        assert_eq!(
            margin,
            Margin {
                initial: Some("1650.5".into()),
                maintenance: Some("1500".into()),
                used: Some("1650.5".into()),
                position: Some("1500".into()),
                auto_liq_level: Some("48000".into()),
                liq_only_level: Some("49000.25".into()),
                liquidation_only: Some(true),
                admin_action: Some("Normal".into()),
                limits: Some(AutoLiq {
                    daily_loss: Some("1000".into()),
                    weekly_loss: Some("2500".into()),
                    daily_profit: Some("3000".into()),
                    weekly_profit: None,
                    trailing_max_drawdown: Some("2000".into()),
                    trailing_max_drawdown_limit: Some("50000".into()),
                    margin_pct: Some("100".into()),
                    daily_loss_liq_only: Some("800".into()),
                    margin_pct_liq_only: Some("90".into()),
                    trailing_max_drawdown_mode: Some("EOD".into()),
                }),
                asof_utc: margin.asof_utc,
            }
        );

        let server = MockServer::start().await;
        margin_lists(
            &server,
            json!([]),
            json!([{"id": 41, "adminAction": "LiquidateOnlyModeImmediately"}]),
            json!([]),
        )
        .await;
        let reads = TradovateReads::new(session_on(&server, "t1").await, 41);
        let margin = reads.margin("DEMO0000000").await.unwrap().unwrap();
        assert_eq!(margin.liquidation_only, Some(true));
    }

    #[tokio::test]
    async fn empty_margin_lists_leave_their_fields_none() {
        let server = MockServer::start().await;
        margin_lists(&server, json!([]), json!([]), json!([])).await;
        let reads = TradovateReads::new(session_on(&server, "t1").await, 41);
        let margin = reads.margin("DEMO0000000").await.unwrap().unwrap();
        assert_eq!(
            (
                margin.initial,
                margin.liquidation_only,
                margin.admin_action,
                margin.limits
            ),
            (None, None, None, None)
        );
    }

    #[tokio::test]
    async fn a_failed_margin_read_is_an_error() {
        let server = MockServer::start().await;
        margin_lists(&server, json!([]), json!([]), json!([])).await;
        Mock::given(method("GET"))
            .and(path("/v1/accountRiskStatus/deps"))
            .respond_with(ResponseTemplate::new(500))
            .with_priority(1)
            .mount(&server)
            .await;
        let reads = TradovateReads::new(session_on(&server, "t1").await, 41);
        assert!(reads.margin("DEMO0000000").await.is_err());
    }

    fn kind(kind: OrderKind) -> OrderIntent {
        OrderIntent {
            kind,
            ..intent(Exec::Market, Tif::Day)
        }
    }

    fn stop(stop_price: i64, limit: Option<i64>) -> Stop {
        Stop {
            price: px(stop_price),
            limit: limit.map(px),
            adjust: None,
        }
    }

    fn bracket(entry: Exec) -> OrderIntent {
        kind(OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(entry),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: Some(px(2_110_000)),
                stop: stop(2_090_000, Some(2_089_000)),
                oca: OcaMode::default(),
            }],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        })
    }

    #[test]
    fn a_bracket_oto_and_oco_mark_every_leg_manual() {
        let entered = bracket(Exec::Limit(px(2_100_000)));
        let id = entered.intent_id;
        let (path, body) = order_body(&account(), &entered).unwrap();
        assert_eq!(path, PLACE_OSO);
        assert_eq!(
            body,
            json!({
                "accountSpec": "DEMO0000000", "accountId": 41, "action": "Buy",
                "symbol": "MNQZ6", "orderQty": 1, "isAutomated": false, "clOrdId": id.to_string(),
                "orderType": "Limit", "price": 21000.0, "timeInForce": "Day",
                "bracket1": {
                    "action": "Sell", "clOrdId": format!("{id}:tp"), "isAutomated": false,
                    "orderType": "Limit", "price": 21100.0, "timeInForce": "Day",
                },
                "bracket2": {
                    "action": "Sell", "clOrdId": format!("{id}:sl"), "isAutomated": false,
                    "orderType": "StopLimit", "stopPrice": 20900.0, "price": 20890.0,
                    "timeInForce": "Day",
                },
            })
        );

        let oto = kind(OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Sell,
            qty: Decimal::TWO,
            entry: Some(Exec::Market),
            exits: vec![Tranche {
                qty: Decimal::TWO,
                take: None,
                stop: stop(2_110_000, None),
                oca: OcaMode::default(),
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        let (path, body) = order_body(&account(), &oto).unwrap();
        assert_eq!(path, PLACE_OSO);
        assert_eq!(
            (body["orderType"].clone(), body["orderQty"].clone()),
            (json!("Market"), json!(2))
        );
        assert_eq!(
            body["bracket1"],
            json!({
                "action": "Buy", "clOrdId": format!("{}:sl", oto.intent_id), "isAutomated": false,
                "orderType": "Stop", "stopPrice": 21100.0, "timeInForce": "GTC",
            })
        );
        assert!(body.get("bracket2").is_none());

        let oco = kind(OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: None,
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: Some(px(2_110_000)),
                stop: stop(2_090_000, None),
                oca: OcaMode::default(),
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        let (path, body) = order_body(&account(), &oco).unwrap();
        assert_eq!(path, PLACE_OCO);
        assert_eq!(
            body,
            json!({
                "accountSpec": "DEMO0000000", "accountId": 41, "action": "Sell",
                "symbol": "MNQZ6", "orderQty": 1, "isAutomated": false,
                "clOrdId": oco.intent_id.to_string(),
                "orderType": "Limit", "price": 21100.0, "timeInForce": "GTC",
                "other": {
                    "action": "Sell", "clOrdId": format!("{}:sl", oco.intent_id),
                    "isAutomated": false, "orderType": "Stop", "stopPrice": 20900.0,
                    "timeInForce": "GTC",
                },
            })
        );

        let refused = |i: OrderIntent| order_body(&account(), &i).unwrap_err().to_string();
        assert!(refused(bracket(Exec::Stop(px(100)))).contains("does not send stop entry"));
        let mut adjusted = bracket(Exec::Market);
        if let OrderKind::Order { exits, .. } = &mut adjusted.kind {
            exits[0].stop.adjust = Some(taji_plugin::vendor::brokerage::intent::Adjust {
                at: px(2_105_000),
                to: taji_plugin::vendor::brokerage::intent::AdjustTo::Stop(px(2_100_000)),
            });
        }
        assert!(refused(adjusted).contains("does not send adjust"));
    }

    fn listed(id: i64, status: &str) -> Value {
        order(id, 41, status, "2026-09-30T14:00:00Z")
    }

    fn version(id: i64, order: i64, kind: &str, price: Option<f64>, stop: Option<f64>) -> Value {
        json!({
            "id": id, "orderId": order, "orderQty": 1, "orderType": kind,
            "price": price, "stopPrice": stop, "timeInForce": "Day",
        })
    }

    #[test]
    fn a_fee_is_its_parts_summed_in_one_currency() {
        let fee = |v: Value| fee_total(&v).map(|d| d.to_string());
        assert_eq!(
            fee(json!({
                "id": 1, "clearingFee": 0.2, "clearingCurrencyId": 1, "exchangeFee": 0.3,
                "exchangeCurrencyId": 1, "nfaFee": 0.05, "nfaCurrencyId": 1, "brokerageFee": 0.1,
                "brokerageCurrencyId": 1, "ipFee": 0.01, "ipCurrencyId": 1, "commission": 0.5,
                "commissionCurrencyId": 1, "orderRoutingFee": 0.04, "orderRoutingCurrencyId": 1,
            })),
            Some("1.2".into())
        );
        assert_eq!(
            fee(json!({"id": 1, "clearingFee": 0, "clearingCurrencyId": 1, "commission": 0})),
            Some("0".into())
        );
        assert_eq!(
            fee(json!({
                "id": 1, "clearingFee": 0.2, "clearingCurrencyId": 1,
                "exchangeFee": 0.3, "exchangeCurrencyId": 2,
            })),
            None
        );
    }

    #[tokio::test]
    async fn a_rejected_order_carries_the_venues_reason_off_its_execution_report() {
        let server = MockServer::start().await;
        let rejected = order(512345, 41, "Rejected", "2026-09-30T14:00:00Z");
        Mock::given(method("GET"))
            .and(path("/v1/order/item"))
            .respond_with(ResponseTemplate::new(200).set_body_json(rejected))
            .mount(&server)
            .await;
        for at in ["/v1/orderVersion/deps", "/v1/fill/deps"] {
            Mock::given(method("GET"))
                .and(path(at))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
                .mount(&server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path("/v1/command/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                command(50, 512345, "New", "intent-5"),
                command(51, 9006, "New", "intent-6"),
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/contract/item"))
            .respond_with(ResponseTemplate::new(200).set_body_json(contract(3570, "MNQZ6")))
            .mount(&server)
            .await;
        let report = |id: i64, at: &str, exec: &str, reason: Option<&str>, text: Option<&str>| {
            let mut r = json!({
                "id": id, "commandId": 50, "name": "r", "accountId": 41, "contractId": 3570,
                "timestamp": at, "orderId": 512345, "execType": exec, "action": "Buy",
            });
            if let Some(reason) = reason {
                r["rejectReason"] = json!(reason);
            }
            if let Some(text) = text {
                r["text"] = json!(text);
            }
            r
        };
        Mock::given(method("GET"))
            .and(path("/v1/executionReport/ldeps"))
            .and(query_param("masterids", "50"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                report(1, "2026-09-30T14:00:00Z", "New", None, None),
                report(
                    2,
                    "2026-09-30T14:00:01Z",
                    "Rejected",
                    Some("UnknownReason"),
                    None
                ),
                report(
                    3,
                    "2026-09-30T14:00:02Z",
                    "Rejected",
                    Some("MaxOrderQtyLimitReached"),
                    Some("Max order qty is 5")
                ),
            ])))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let status = broker.order_status("", "512345").await.unwrap();
        assert_eq!(
            (status.state.as_str(), status.why.as_deref()),
            (
                "rejected",
                Some("MaxOrderQtyLimitReached: Max order qty is 5")
            )
        );
        Mock::given(method("GET"))
            .and(path("/v1/executionReport/ldeps"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([report(
                2,
                "2026-09-30T14:00:01Z",
                "Rejected",
                Some("UnknownReason"),
                None
            )])))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        // A broker holds a reason once read: each answer below is a fresh one's.
        let broker = broker_on(&server).await;
        let status = broker.order_status("", "512345").await.unwrap();
        assert_eq!(status.why.as_deref(), Some("UnknownReason"));
        no_fees_or_reports(&server).await;
        let broker = broker_on(&server).await;
        let status = broker.order_status("", "512345").await.unwrap();
        assert_eq!((status.state.as_str(), status.why), ("rejected", None));
    }

    async fn lists_on(
        server: &MockServer,
        orders: Value,
        versions: Value,
        fills: Value,
        commands: Value,
    ) {
        for (at, body) in [
            ("/v1/order/list", orders),
            ("/v1/orderVersion/list", versions),
            ("/v1/fill/list", fills),
            ("/v1/command/list", commands),
        ] {
            Mock::given(method("GET"))
                .and(path(at))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(server)
                .await;
        }
        no_fees_or_reports(server).await;
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategy/deps"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .with_priority(u8::MAX)
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/contract/item"))
            .respond_with(ResponseTemplate::new(200).set_body_json(contract(3570, "MNQZ6")))
            .with_priority(u8::MAX)
            .mount(server)
            .await;
    }

    /// Empty `fillFee/items` and `executionReport/ldeps`, beneath any a test
    /// mounts.
    async fn no_fees_or_reports(server: &MockServer) {
        for at in ["/v1/fillFee/items", "/v1/executionReport/ldeps"] {
            Mock::given(method("GET"))
                .and(path(at))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
                .with_priority(u8::MAX)
                .mount(server)
                .await;
        }
    }

    async fn osoed(server: &MockServer, answer: Value) {
        Mock::given(method("POST"))
            .and(path("/v1/order/placeoso"))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .expect(1)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn a_bracket_folds_its_legs_and_a_refused_leg_is_named() {
        let server = MockServer::start().await;
        let placed = bracket(Exec::Limit(px(2_100_000)));
        let client = placed.intent_id.to_string();
        osoed(
            &server,
            json!({"failureReason": "Success", "orderId": 112345, "oso1Id": 212345, "oso2Id": 312345}),
        )
        .await;
        // The entry filled; the take-profit works; the venue refused the stop.
        lists_on(
            &server,
            json!([
                listed(112345, "Filled"),
                listed(212345, "Working"),
                listed(312345, "Rejected")
            ]),
            json!([
                version(1, 112345, "Limit", Some(21000.0), None),
                version(2, 212345, "Limit", Some(21100.0), None),
                version(3, 312345, "StopLimit", Some(20890.0), Some(20900.0)),
            ]),
            json!([fill(100, 112345, "2026-09-30T14:00:01Z", 21000.0)]),
            json!([
                command(1, 112345, "New", &client),
                command(2, 212345, "New", &format!("{client}:tp")),
                command(3, 312345, "New", &format!("{client}:sl")),
            ]),
        )
        .await;
        let broker = broker_on(&server).await;
        let ack = broker.place_order("", &placed).await.unwrap();
        assert_eq!(
            (
                ack.order_id.as_str(),
                ack.ref_id.as_deref(),
                ack.state.as_str()
            ),
            ("112345", Some(client.as_str()), "pendingnew")
        );
        let links: Vec<_> = ack
            .asked
            .as_ref()
            .unwrap()
            .group
            .iter()
            .map(|l| (l.relationship.as_str(), l.order_id.as_str()))
            .collect();
        assert_eq!(links, vec![("tp", "212345"), ("sl", "312345")]);

        let group = broker.order_status("", "112345").await.unwrap();
        assert_eq!(
            (group.order_id.as_str(), group.state.as_str()),
            ("112345", "filled")
        );
        assert_eq!(group.ref_id.as_deref(), Some(client.as_str()));
        assert!(group.cancelable, "the take-profit still works");
        assert_eq!(group.why.as_deref(), Some("sl leg 312345 rejected"));
        let states: Vec<_> = group.legs.iter().map(|l| l.state.as_deref()).collect();
        assert_eq!(states, [None, Some("working"), Some("rejected")]);
        assert_eq!(group.legs[0].executions[0].price, px(2_100_000));
    }

    /// A listed stop-limit member states its limit beside its stop `price`.
    #[tokio::test]
    async fn a_listed_stop_limit_member_states_its_limit() {
        let server = MockServer::start().await;
        let client = "0192f1c0-0000-7000-8000-000000000001";
        let sell = |id, status| {
            let mut row = listed(id, status);
            row["action"] = json!("Sell");
            row
        };
        lists_on(
            &server,
            json!([
                listed(112345, "Filled"),
                sell(212345, "Working"),
                sell(312345, "Working"),
            ]),
            json!([
                version(1, 112345, "Market", None, None),
                version(2, 212345, "Limit", Some(21100.0), None),
                version(3, 312345, "StopLimit", Some(20890.0), Some(20900.0)),
            ]),
            json!([fill(100, 112345, "2026-09-30T14:00:01Z", 21000.0)]),
            json!([
                command(1, 112345, "New", client),
                command(2, 212345, "New", &format!("{client}:tp")),
                command(3, 312345, "New", &format!("{client}:sl")),
            ]),
        )
        .await;
        let broker = broker_on(&server).await;
        let group = broker.order_status("", "112345").await.unwrap();
        let at: Vec<_> = group.legs.iter().map(|l| (l.price, l.limit)).collect();
        assert_eq!(
            at,
            [
                (None, None),
                (Some(px(2_110_000)), None),
                (Some(px(2_090_000)), Some(px(2_089_000))),
            ]
        );
    }

    /// Every member of a group is a named leg of its head: the entry, the
    /// canceled take, the filled stop with its execution, each with the price
    /// it rests at. A multibracket's exits are named by type and carry the
    /// bracket index their link label is, a working one reads a word no
    /// terminal maps; a single pair is tranche 0.
    #[tokio::test]
    async fn a_brackets_head_names_its_entry_take_and_stop() {
        let server = MockServer::start().await;
        let client = "0192f1c0-0000-7000-8000-000000000001";
        let sell = |id, status| {
            let mut row = listed(id, status);
            row["action"] = json!("Sell");
            row
        };
        let mut stop_fill = fill(101, 312345, "2026-09-30T14:05:00Z", 20900.0);
        stop_fill["action"] = json!("Sell");
        lists_on(
            &server,
            json!([
                listed(112345, "Filled"),
                sell(212345, "Canceled"),
                sell(312345, "Filled"),
                listed(9011, "Filled"),
                sell(9012, "Working"),
                sell(9013, "Working"),
                sell(9014, "Working"),
                sell(9015, "Canceled"),
            ]),
            json!([
                version(1, 112345, "Market", None, None),
                version(2, 212345, "Limit", Some(21100.0), None),
                version(3, 312345, "Stop", None, Some(20900.0)),
                version(11, 9011, "Limit", Some(21000.0), None),
                version(12, 9012, "Limit", Some(21010.0), None),
                version(13, 9013, "Stop", None, Some(20990.0)),
                version(14, 9014, "Limit", Some(21020.0), None),
                version(15, 9015, "Stop", None, Some(20995.0)),
            ]),
            json!([
                fill(100, 112345, "2026-09-30T14:00:01Z", 21000.0),
                stop_fill,
                fill(110, 9011, "2026-09-30T14:00:01Z", 21000.0),
            ]),
            json!([
                command(1, 112345, "New", client),
                command(2, 212345, "New", &format!("{client}:tp")),
                command(3, 312345, "New", &format!("{client}:sl")),
            ]),
        )
        .await;
        let broker = broker_on(&server).await;
        let group = broker.order_status("", "112345").await.unwrap();
        let [entry, take, stop] = group.legs.as_slice() else {
            panic!("the entry and both members: {:?}", group.legs)
        };
        assert_eq!(
            (entry.role, entry.order_id.as_deref(), entry.tranche),
            (Some(LegRole::Entry), None, None)
        );
        assert_eq!(entry.price, None, "a market entry rests at no price");
        assert_eq!(entry.executions.len(), 1);
        assert_eq!(
            (take.role, take.order_id.as_deref(), take.state.as_deref()),
            (Some(LegRole::Take), Some("212345"), Some("canceled"))
        );
        assert!(take.executions.is_empty());
        assert_eq!(
            (stop.role, stop.order_id.as_deref(), stop.state.as_deref()),
            (Some(LegRole::Stop), Some("312345"), Some("filled"))
        );
        assert_eq!(
            (take.tranche, take.price, stop.tranche, stop.price),
            (Some(0), Some(px(2_110_000)), Some(0), Some(px(2_090_000))),
            "a single-pair group"
        );
        assert_eq!(
            (take.limit, stop.limit),
            (None, None),
            "a plain stop and a take state no limit"
        );
        let [ex] = stop.executions.as_slice() else {
            panic!("one execution: {:?}", stop.executions)
        };
        assert_eq!(
            (ex.execution_id.as_deref(), ex.price),
            (Some("101"), px(2_090_000))
        );

        Mock::given(method("GET"))
            .and(path("/v1/orderStrategy/item"))
            .and(query_param("id", "77"))
            .respond_with(ResponseTemplate::new(200).set_body_json(strategy(
                77,
                "ActiveStrategy",
                "0192f1c0-0000-7000-8000-0000000000aa",
            )))
            .mount(&server)
            .await;
        links_on(
            &server,
            77,
            &[
                (9011, "256"),
                (9012, "0"),
                (9013, "0"),
                (9014, "1"),
                (9015, "1"),
            ],
        )
        .await;
        let held = broker.order_status("", "strategy:77").await.unwrap();
        let legs: Vec<_> = held
            .legs
            .iter()
            .map(|l| {
                (
                    l.role,
                    l.order_id.as_deref(),
                    l.state.as_deref(),
                    l.tranche,
                    l.price,
                )
            })
            .collect();
        assert_eq!(
            legs,
            vec![
                (Some(LegRole::Entry), None, None, None, Some(px(2_100_000))),
                (
                    Some(LegRole::Take),
                    Some("9012"),
                    Some("working"),
                    Some(0),
                    Some(px(2_101_000))
                ),
                (
                    Some(LegRole::Stop),
                    Some("9013"),
                    Some("working"),
                    Some(0),
                    Some(px(2_099_000))
                ),
                (
                    Some(LegRole::Take),
                    Some("9014"),
                    Some("working"),
                    Some(1),
                    Some(px(2_102_000))
                ),
                (
                    Some(LegRole::Stop),
                    Some("9015"),
                    Some("canceled"),
                    Some(1),
                    Some(px(2_099_500))
                ),
            ]
        );
        assert!(working("Working"), "a working member keeps the group open");
    }

    #[tokio::test]
    async fn a_refused_group_is_the_venues_words() {
        let server = MockServer::start().await;
        osoed(
            &server,
            json!({"failureReason": "InvalidPrice", "failureText": "Invalid price"}),
        )
        .await;
        let broker = broker_on(&server).await;
        let err = broker
            .place_order("", &bracket(Exec::Market))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::OrderRejected(m) if m == "Invalid price"),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn a_restart_folds_a_group_by_its_client_ids_and_cancels_each_working_member() {
        let server = MockServer::start().await;
        let client = "0192f1c0-0000-7000-8000-000000000001";
        // No group held: the entry filled, both exits work.
        lists_on(
            &server,
            json!([
                listed(112345, "Filled"),
                listed(212345, "Working"),
                listed(312345, "Working"),
                listed(412345, "Working"),
            ]),
            json!([
                version(1, 112345, "Market", None, None),
                version(2, 212345, "Limit", Some(21100.0), None),
                version(3, 312345, "Stop", None, Some(20900.0)),
                version(4, 412345, "Limit", Some(1.0), None),
            ]),
            json!([fill(100, 112345, "2026-09-30T14:00:01Z", 21000.0)]),
            json!([
                command(1, 112345, "New", client),
                command(2, 212345, "New", &format!("{client}:tp")),
                command(3, 312345, "New", &format!("{client}:sl")),
                command(4, 412345, "New", "another"),
            ]),
        )
        .await;
        Mock::given(method("GET"))
            .and(path("/v1/contract/item"))
            .respond_with(ResponseTemplate::new(200).set_body_json(contract(3570, "MNQZ6")))
            .mount(&server)
            .await;
        for id in [212345, 312345] {
            Mock::given(method("POST"))
                .and(path("/v1/order/cancelorder"))
                .and(body_json(
                    json!({"orderId": id, "clOrdId": format!("cancel:{id}")}),
                ))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"failureReason": "Success", "commandId": id})),
                )
                .expect(1)
                .mount(&server)
                .await;
        }
        let broker = broker_on(&server).await;
        let since: jiff::Timestamp = "2026-09-30T00:00:00Z".parse().unwrap();
        let orders = broker
            .orders_since("", "tradovate_paper_0000", since)
            .await
            .unwrap();
        let ids: Vec<&str> = orders.iter().map(|o| o.order_id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["112345", "412345"],
            "members fold into their head"
        );
        let group = &orders[0];
        assert_eq!(group.ref_id.as_deref(), Some(client));
        assert_eq!(group.asked.as_ref().unwrap().group.len(), 2);
        assert!(group.cancelable);
        // A fresh process asked for the head alone finds its siblings too.
        let relaunched = broker_on(&server).await;
        let head = relaunched.order_status("", "112345").await.unwrap();
        assert_eq!(head.asked.as_ref().unwrap().group.len(), 2);
        assert!(head.cancelable, "the exits still work");
        // The fold seated the group: its head's status and cancel reach it.
        assert_eq!(
            broker.order_status("", "112345").await.unwrap().state,
            "filled"
        );
        broker.cancel_order("", "112345").await.unwrap();
    }

    #[tokio::test]
    async fn an_oco_holds_its_stop_as_the_other_leg() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/order/placeoco"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"failureReason": "Success", "orderId": 712345, "ocoId": 9102}),
            ))
            .expect(1)
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let oco = kind(OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: None,
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: Some(px(2_110_000)),
                stop: stop(2_090_000, None),
                oca: OcaMode::default(),
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        let ack = broker.place_order("", &oco).await.unwrap();
        assert_eq!(ack.order_id, "712345");
        let links: Vec<_> = ack
            .asked
            .unwrap()
            .group
            .into_iter()
            .map(|l| (l.relationship, l.order_id))
            .collect();
        assert_eq!(links, vec![("sl".to_string(), "9102".to_string())]);
        assert_eq!(
            broker.held().get(&712345),
            Some(&Members {
                tp: Some(712345),
                sl: Some(9102)
            })
        );
    }

    #[tokio::test]
    async fn a_modify_moves_only_the_named_price_on_the_parent_or_its_leg() {
        let server = MockServer::start().await;
        let placed = bracket(Exec::Limit(px(2_100_000)));
        let client = placed.intent_id.to_string();
        osoed(
            &server,
            json!({"failureReason": "Success", "orderId": 112345, "oso1Id": 212345, "oso2Id": 312345}),
        )
        .await;
        for (id, v, c) in [
            (
                112345,
                version(1, 112345, "Limit", Some(21000.0), None),
                client.clone(),
            ),
            (
                312345,
                version(3, 312345, "StopLimit", Some(20890.0), Some(20900.0)),
                format!("{client}:sl"),
            ),
        ] {
            Mock::given(method("GET"))
                .and(path("/v1/orderVersion/deps"))
                .and(query_param("masterid", id.to_string()))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([v])))
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/v1/command/deps"))
                .and(query_param("masterid", id.to_string()))
                .respond_with(
                    ResponseTemplate::new(200).set_body_json(json!([command(id, id, "New", &c)])),
                )
                .mount(&server)
                .await;
        }
        Mock::given(method("POST"))
            .and(path("/v1/order/modifyorder"))
            .and(body_json(json!({
                "orderId": 112345, "clOrdId": "modify:1", "orderQty": 1, "orderType": "Limit",
                "price": 21000.25,
                "timeInForce": "Day", "isAutomated": true,
            })))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"failureReason": "Success", "commandId": 5})),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/order/modifyorder"))
            .and(body_json(json!({
                "orderId": 312345, "clOrdId": "modify:3", "orderQty": 1, "orderType": "StopLimit",
                "price": 20890.0,
                "stopPrice": 20950.0, "timeInForce": "Day", "isAutomated": true,
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "failureReason": "TooLate", "failureText": "Order is no longer working",
            })))
            .expect(1)
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        assert_eq!(broker.supports_replace(InstrumentClass::Future), Tri::Yes);
        broker.place_order("", &placed).await.unwrap();

        let entry = ReplaceRequest::new(None, Some(px(2_100_025)), None).unwrap();
        let ack = broker.replace_order("", "112345", &entry).await.unwrap();
        assert_eq!(
            (
                ack.replaced_order_id.as_str(),
                ack.new_order_id.as_str(),
                ack.new_ref.as_deref()
            ),
            ("112345", "112345", Some(client.as_str()))
        );

        let stop = ReplaceRequest::new(Some(Leg::Stop), None, Some(px(2_095_000))).unwrap();
        let err = broker.replace_order("", "112345", &stop).await.unwrap_err();
        assert!(
            matches!(&err, BrokerageError::OrderRejected(m) if m == "Order is no longer working"),
            "{err:?}"
        );

        let wrong = ReplaceRequest::new(None, None, Some(px(100))).unwrap();
        let err = broker
            .replace_order("", "112345", &wrong)
            .await
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("does not send a stop price on Limit"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn a_contract_name_resolves_to_its_id_once() {
        let server = MockServer::start().await;
        let broker = broker_on(&server).await;
        assert_eq!(broker.contract_id("MNQZ6", "MNQZ26").await.unwrap(), 3570);
        assert_eq!(broker.contract_id("MNQZ6", "MNQZ26").await.unwrap(), 3570);
        // The reverse read is the same cache.
        assert_eq!(broker.contract_word(3570).await.unwrap(), "MNQZ26");
        let asked = server.received_requests().await.unwrap();
        assert_eq!(
            asked
                .iter()
                .filter(|r| r.url.path() == "/v1/contract/find")
                .count(),
            1
        );
    }

    fn multibracket(side: Side, tranches: &[(i64, i64)]) -> OrderIntent {
        kind(OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side,
            qty: Decimal::from(tranches.len()),
            entry: Some(Exec::Limit(px(2_100_000))),
            exits: tranches
                .iter()
                .map(|(tp, sl)| Tranche {
                    qty: Decimal::ONE,
                    take: Some(px(*tp)),
                    stop: stop(*sl, None),
                    oca: OcaMode::default(),
                })
                .collect(),
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        })
    }

    /// `product/find` (the tick), and `orderStrategyType/find` denied as the
    /// demo host denies it to an API key (walk, 2026-10-01).
    async fn strategy_reads(server: &MockServer) {
        Mock::given(method("GET"))
            .and(path("/v1/product/find"))
            .and(query_param("name", "MNQ"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"id": 9, "name": "MNQ", "tickSize": 0.25})),
            )
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategyType/find"))
            .and(query_param("name", "multibracket"))
            .respond_with(ResponseTemplate::new(401).set_body_string("Access is denied"))
            .mount(server)
            .await;
    }

    fn strategy(id: i64, status: &str, uuid: &str) -> Value {
        json!({
            "id": id, "accountId": 41, "timestamp": "2026-09-30T14:00:00Z", "contractId": 3570,
            "orderStrategyTypeId": 2, "action": "Buy", "uuid": uuid, "status": status,
            "params": json!({
                "entryVersion": {"orderQty": 2, "orderType": "Limit", "price": 21000.0},
                "brackets": [],
            }).to_string(),
        })
    }

    async fn links_on(server: &MockServer, strategy: i64, links: &[(i64, &str)]) {
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategyLink/deps"))
            .and(query_param("masterid", strategy.to_string()))
            .respond_with(ResponseTemplate::new(200).set_body_json(Value::Array(
                links
                    .iter()
                    .enumerate()
                    .map(|(i, (order, label))| {
                        json!({"id": i, "orderStrategyId": strategy, "orderId": order, "label": label})
                    })
                    .collect(),
            )))
            .mount(server)
            .await;
    }

    /// The exits rest at the intent's prices whatever the fill: `absPrice`.
    #[tokio::test]
    async fn a_multibracket_starts_one_strategy_at_its_exits_prices() {
        let server = MockServer::start().await;
        strategy_reads(&server).await;
        Mock::given(method("POST"))
            .and(path("/v1/orderStrategy/startorderstrategy"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "orderStrategy": {"id": 77, "status": "ActiveStrategy"},
            })))
            .expect(2)
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        // A long: targets above the limit, stops below.
        let long = multibracket(Side::Buy, &[(2_101_000, 2_099_000), (2_102_000, 2_099_500)]);
        let placed = broker.place_order("", &long).await.unwrap();
        assert_eq!(
            (placed.order_id.as_str(), placed.state.as_str()),
            ("strategy:77", "working")
        );
        assert_eq!(placed.ref_id, broker.expected_ref(&long));
        // A short: targets below the limit, stops above.
        let short = multibracket(
            Side::Sell,
            &[(2_099_000, 2_101_000), (2_098_000, 2_100_500)],
        );
        broker.place_order("", &short).await.unwrap();

        let sent: Vec<Value> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/v1/orderStrategy/startorderstrategy")
            .map(|r| serde_json::from_slice(&r.body).unwrap())
            .collect();
        let params = |body: &Value| -> Value {
            serde_json::from_str(body["params"].as_str().expect("params is JSON text")).unwrap()
        };
        assert_eq!(
            {
                let mut body = sent[0].clone();
                body.as_object_mut().unwrap().remove("params");
                body
            },
            json!({
                "accountId": 41, "accountSpec": "DEMO0000000", "symbol": "MNQZ6",
                "orderStrategyTypeId": 2, "action": "Buy", "uuid": long.intent_id.to_string(),
                "isAutomated": false,
            })
        );
        assert_eq!(
            params(&sent[0]),
            json!({
                "entryVersion": {"orderQty": 2, "orderType": "Limit", "price": 21000.0,
                                 "timeInForce": "Day"},
                "brackets": [
                    {"qty": 1, "profitTarget": 21010.0, "stopLoss": 20990.0, "absPrice": true,
                     "trailingStop": false},
                    {"qty": 1, "profitTarget": 21020.0, "stopLoss": 20995.0, "absPrice": true,
                     "trailingStop": false},
                ],
            })
        );
        assert_eq!(
            params(&sent[1])["brackets"],
            json!([
                {"qty": 1, "profitTarget": 20990.0, "stopLoss": 21010.0, "absPrice": true,
                 "trailingStop": false},
                {"qty": 1, "profitTarget": 20980.0, "stopLoss": 21005.0, "absPrice": true,
                 "trailingStop": false},
            ])
        );
    }

    #[tokio::test]
    async fn a_multibracket_off_the_tick_is_unsent_and_an_error_text_is_refused() {
        let server = MockServer::start().await;
        strategy_reads(&server).await;
        Mock::given(method("POST"))
            .and(path("/v1/orderStrategy/startorderstrategy"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"errorText": "Invalid params"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let off = multibracket(Side::Buy, &[(2_101_010, 2_099_000), (2_102_000, 2_099_000)]);
        let err = broker.place_order("", &off).await.unwrap_err();
        assert!(
            matches!(&err, BrokerageError::Unsupported(m) if m.contains("off the 0.25 tick")),
            "{err:?}"
        );
        let err = broker
            .place_order(
                "",
                &multibracket(Side::Buy, &[(2_101_000, 2_099_000), (2_102_000, 2_099_000)]),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::OrderRejected(m) if m == "Invalid params"),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn a_strategy_folds_its_members_and_a_failed_one_is_rejected() {
        let server = MockServer::start().await;
        let uuid = "0192f1c0-0000-7000-8000-0000000000aa";
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategy/item"))
            .and(query_param("id", "77"))
            .respond_with(ResponseTemplate::new(200).set_body_json(strategy(
                77,
                "ActiveStrategy",
                uuid,
            )))
            .mount(&server)
            .await;
        let failed = {
            let mut s = strategy(78, "ExecutionFailed", "other");
            s["failureMessage"] = json!("Not enough margin");
            s
        };
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategy/item"))
            .and(query_param("id", "78"))
            .respond_with(ResponseTemplate::new(200).set_body_json(failed))
            .mount(&server)
            .await;
        links_on(
            &server,
            77,
            &[
                (112345, "Entry"),
                (212345, "TP1"),
                (312345, "SL1"),
                (412345, "TP2"),
                (512345, "SL2"),
            ],
        )
        .await;
        links_on(&server, 78, &[]).await;
        let sell = |id, status| {
            let mut row = listed(id, status);
            row["action"] = json!("Sell");
            row
        };
        lists_on(
            &server,
            json!([
                listed(112345, "Filled"),
                sell(212345, "Working"),
                sell(312345, "Working"),
                sell(412345, "Working"),
                sell(512345, "Working"),
            ]),
            json!([
                version(1, 112345, "Limit", Some(21000.0), None),
                version(2, 212345, "Limit", Some(21010.0), None),
                version(3, 312345, "Stop", None, Some(20990.0)),
                version(4, 412345, "Limit", Some(21020.0), None),
                version(5, 512345, "Stop", None, Some(20995.0)),
            ]),
            json!([fill(100, 112345, "2026-09-30T14:00:01Z", 21000.0)]),
            json!([]),
        )
        .await;
        let broker = broker_on(&server).await;
        let held = broker.order_status("", "strategy:77").await.unwrap();
        assert_eq!(
            (
                held.order_id.as_str(),
                held.ref_id.as_deref(),
                held.state.as_str()
            ),
            ("strategy:77", Some(uuid), "filled")
        );
        assert!(held.cancelable, "the brackets still work");
        assert_eq!(held.legs[0].executions[0].price, px(2_100_000));
        let asked = held.asked.unwrap();
        assert_eq!((asked.side, asked.limit), (Side::Buy, Some(px(2_100_000))));
        let links: Vec<_> = asked
            .group
            .iter()
            .map(|l| (l.relationship.as_str(), l.order_id.as_str()))
            .collect();
        assert_eq!(
            links,
            vec![
                ("Entry", "112345"),
                ("TP1", "212345"),
                ("SL1", "312345"),
                ("TP2", "412345"),
                ("SL2", "512345")
            ]
        );
        let refused = broker.order_status("", "strategy:78").await.unwrap();
        assert_eq!(
            (refused.state.as_str(), refused.why.as_deref()),
            ("rejected", Some("Not enough margin"))
        );
        assert!(!refused.cancelable);
    }

    /// The listing reads every strategy's links in ONE call, however many
    /// strategies the account holds: the demo answered 429 once a pass read
    /// each strategy's own (walk, 2026-10-01).
    #[tokio::test]
    async fn a_restart_adopts_a_strategy_by_its_uuid_and_hides_its_members() {
        let server = MockServer::start().await;
        let uuid = "0192f1c0-0000-7000-8000-0000000000aa";
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategy/deps"))
            .and(query_param("masterid", "41"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                strategy(77, "ActiveStrategy", uuid),
                strategy(78, "ExecutionFailed", "other"),
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategyLink/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": 1, "orderStrategyId": 77, "orderId": 112345, "label": "Entry"},
                {"id": 2, "orderStrategyId": 5, "orderId": 612345, "label": "another's"},
            ])))
            .expect(1)
            .mount(&server)
            .await;
        lists_on(
            &server,
            json!([listed(112345, "Working"), listed(612345, "Working")]),
            json!([
                version(1, 112345, "Limit", Some(21000.0), None),
                version(9, 612345, "Limit", Some(1.0), None),
            ]),
            json!([]),
            json!([command(9, 612345, "New", "another")]),
        )
        .await;
        let broker = broker_on(&server).await;
        let since: jiff::Timestamp = "2026-09-30T00:00:00Z".parse().unwrap();
        let orders = broker
            .orders_since("", "tradovate_paper_0000", since)
            .await
            .unwrap();
        let rows: Vec<_> = orders
            .iter()
            .map(|o| (o.order_id.as_str(), o.ref_id.as_deref(), o.state.as_str()))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("612345", Some("another"), "working"),
                ("strategy:77", Some(uuid), "working"),
                ("strategy:78", Some("other"), "rejected"),
            ]
        );
    }

    #[tokio::test]
    async fn a_cancel_interrupts_the_strategy_then_each_working_member() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/orderStrategy/interruptorderstrategy"))
            .and(body_json(json!({"orderStrategyId": 77})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "orderStrategy": strategy(77, "ExecutionInterrupted", "u"),
            })))
            .expect(1)
            .mount(&server)
            .await;
        links_on(
            &server,
            77,
            &[(112345, "Entry"), (212345, "TP1"), (312345, "SL1")],
        )
        .await;
        lists_on(
            &server,
            json!([
                listed(112345, "Filled"),
                listed(212345, "Working"),
                listed(312345, "Canceled")
            ]),
            json!([]),
            json!([]),
            json!([]),
        )
        .await;
        Mock::given(method("POST"))
            .and(path("/v1/order/cancelorder"))
            .and(body_json(
                json!({"orderId": 212345, "clOrdId": "cancel:212345"}),
            ))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"failureReason": "Success", "commandId": 1})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        broker.cancel_order("", "strategy:77").await.unwrap();
    }

    /// Before the entry fills the strategy has no member to move: the venue
    /// cannot move the leg or the entry in place, and only the member list is
    /// read.
    #[tokio::test]
    async fn a_multibracket_leg_before_the_fill_is_not_in_place() {
        let server = MockServer::start().await;
        links_on(&server, 77, &[]).await;
        Mock::given(method("POST"))
            .and(path("/v1/order/modifyorder"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let leg = ReplaceRequest::new(Some(Leg::Take), Some(px(2_101_025)), None).unwrap();
        let entry = ReplaceRequest::new(None, Some(px(2_101_025)), None).unwrap();
        for req in [leg, entry] {
            let err = broker
                .replace_order("", "strategy:77", &req)
                .await
                .unwrap_err();
            assert!(matches!(err, BrokerageError::NotInPlace(_)), "{err:?}");
        }
    }

    /// Demo 2026-11-05: after the fill each exit is an order labelled by its
    /// bracket index, `modifyorder` moves it in place, the rows are unordered.
    #[tokio::test]
    async fn a_filled_multibrackets_exit_moves_in_place_by_bracket_index() {
        let server = MockServer::start().await;
        links_on(
            &server,
            77,
            &[
                (512345, "1"),
                (112345, "256"),
                (412345, "1"),
                (312345, "0"),
                (212345, "0"),
            ],
        )
        .await;
        for (id, v, c) in [
            (
                212345,
                version(12, 212345, "Limit", Some(21200.0), None),
                "t0",
            ),
            (
                312345,
                version(13, 312345, "Stop", None, Some(20800.0)),
                "s0",
            ),
            (
                412345,
                version(14, 412345, "Limit", Some(21300.0), None),
                "t1",
            ),
            (
                512345,
                version(15, 512345, "Stop", None, Some(20750.0)),
                "s1",
            ),
        ] {
            Mock::given(method("GET"))
                .and(path("/v1/orderVersion/deps"))
                .and(query_param("masterid", id.to_string()))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([v])))
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/v1/command/deps"))
                .and(query_param("masterid", id.to_string()))
                .respond_with(
                    ResponseTemplate::new(200).set_body_json(json!([command(id, id, "New", c)])),
                )
                .mount(&server)
                .await;
        }
        let ok = || {
            ResponseTemplate::new(200)
                .set_body_json(json!({"failureReason": "Success", "commandId": 5}))
        };
        Mock::given(method("POST"))
            .and(path("/v1/order/modifyorder"))
            .and(body_json(json!({
                "orderId": 412345, "clOrdId": "modify:14", "orderQty": 1, "orderType": "Limit",
                "price": 21300.5, "timeInForce": "Day", "isAutomated": true,
            })))
            .respond_with(ok())
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/order/modifyorder"))
            .and(body_json(json!({
                "orderId": 312345, "clOrdId": "modify:13", "orderQty": 1, "orderType": "Stop",
                "stopPrice": 20799.75, "timeInForce": "Day", "isAutomated": true,
            })))
            .respond_with(ok())
            .expect(1)
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;

        let mut take = ReplaceRequest::new(Some(Leg::Take), Some(px(2_130_050)), None).unwrap();
        take.tranche = Some(1);
        let ack = broker
            .replace_order("", "strategy:77", &take)
            .await
            .unwrap();
        assert_eq!(
            (
                ack.replaced_order_id.as_str(),
                ack.new_order_id.as_str(),
                ack.new_ref.as_deref()
            ),
            ("412345", "412345", Some("t1"))
        );

        let mut stop = ReplaceRequest::new(Some(Leg::Stop), None, Some(px(2_079_975))).unwrap();
        stop.tranche = Some(0);
        let ack = broker
            .replace_order("", "strategy:77", &stop)
            .await
            .unwrap();
        assert_eq!(ack.new_order_id, "312345");
    }

    /// Every `cancelorder` answered `Success`.
    fn cancelled() -> Mock {
        Mock::given(method("POST"))
            .and(path("/v1/order/cancelorder"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"failureReason": "Success", "commandId": 1})),
            )
    }

    async fn moves(server: &MockServer, id: i64, version: Value, client: &str) {
        Mock::given(method("GET"))
            .and(path("/v1/orderVersion/deps"))
            .and(query_param("masterid", id.to_string()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([version])))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/command/deps"))
            .and(query_param("masterid", id.to_string()))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!([command(id, id, "New", client)])),
            )
            .mount(server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/order/modifyorder"))
            .and(body_partial_json(json!({"orderId": id})))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"failureReason": "Success", "commandId": 5})),
            )
            .expect(1)
            .mount(server)
            .await;
    }

    /// Reconcile can spend the user's reads; a write's own reads are
    /// charged as writes, so placing, moving and cancelling still go.
    #[tokio::test]
    async fn a_bracket_is_placed_moved_and_cancelled_on_a_spent_read_budget() {
        let server = MockServer::start().await;
        let placed = bracket(Exec::Limit(px(2_100_000)));
        let client = placed.intent_id.to_string();
        osoed(
            &server,
            json!({"failureReason": "Success", "orderId": 112345, "oso1Id": 212345, "oso2Id": 312345}),
        )
        .await;
        moves(
            &server,
            312345,
            version(3, 312345, "Stop", None, Some(20900.0)),
            &format!("{client}:sl"),
        )
        .await;
        lists_on(
            &server,
            json!([
                listed(112345, "Working"),
                listed(212345, "Working"),
                listed(312345, "Working"),
            ]),
            json!([]),
            json!([]),
            json!([]),
        )
        .await;
        cancelled().expect(3).mount(&server).await;
        let broker = broker_on(&server).await;
        token(&broker.session).await.unwrap();
        spend_reads(&broker.session);

        broker.place_order("", &placed).await.unwrap();
        let stop = ReplaceRequest::new(Some(Leg::Stop), None, Some(px(2_095_000))).unwrap();
        broker.replace_order("", "112345", &stop).await.unwrap();
        broker.cancel_order("", "112345").await.unwrap();
    }

    #[tokio::test]
    async fn a_multibracket_is_started_moved_and_cancelled_on_a_spent_read_budget() {
        let server = MockServer::start().await;
        strategy_reads(&server).await;
        Mock::given(method("POST"))
            .and(path("/v1/orderStrategy/startorderstrategy"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "orderStrategy": {"id": 77, "status": "ActiveStrategy"},
            })))
            .expect(1)
            .mount(&server)
            .await;
        links_on(
            &server,
            77,
            &[(112345, "Entry"), (212345, "0"), (312345, "0")],
        )
        .await;
        Mock::given(method("GET"))
            .and(path("/v1/orderVersion/deps"))
            .and(query_param("masterid", "212345"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([version(
                2,
                212345,
                "Limit",
                Some(21100.0),
                None
            )])))
            .mount(&server)
            .await;
        moves(
            &server,
            312345,
            version(3, 312345, "Stop", None, Some(20900.0)),
            "s0",
        )
        .await;
        Mock::given(method("POST"))
            .and(path("/v1/orderStrategy/interruptorderstrategy"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "orderStrategy": strategy(77, "ExecutionInterrupted", "u"),
            })))
            .expect(1)
            .mount(&server)
            .await;
        lists_on(
            &server,
            json!([
                listed(112345, "Filled"),
                listed(212345, "Working"),
                listed(312345, "Working"),
            ]),
            json!([]),
            json!([]),
            json!([]),
        )
        .await;
        cancelled().expect(2).mount(&server).await;
        let broker = broker_on(&server).await;
        token(&broker.session).await.unwrap();
        spend_reads(&broker.session);

        let long = multibracket(Side::Buy, &[(2_101_000, 2_099_000), (2_102_000, 2_099_500)]);
        broker.place_order("", &long).await.unwrap();
        let stop = ReplaceRequest::new(Some(Leg::Stop), None, Some(px(2_095_000))).unwrap();
        broker
            .replace_order("", "strategy:77", &stop)
            .await
            .unwrap();
        broker.cancel_order("", "strategy:77").await.unwrap();
    }

    /// A modify reads its order's commands first: a 429 there sends nothing.
    #[tokio::test]
    async fn a_modify_whose_commands_cannot_be_read_is_not_sent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/orderVersion/deps"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([version(
                1,
                112345,
                "Limit",
                Some(21000.0),
                None
            )])))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/order/modifyorder"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/command/deps"))
            .respond_with(ResponseTemplate::new(429).set_body_json(json!({})))
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let entry = ReplaceRequest::new(None, Some(px(2_100_025)), None).unwrap();
        let err = broker
            .replace_order("", "112345", &entry)
            .await
            .unwrap_err();
        assert!(
            !matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
    }

    /// A 429 on the read after an interrupt went through: the venue holds the
    /// write, so the kernel reconciles rather than retries.
    #[tokio::test]
    async fn a_write_whose_follow_up_read_fails_is_unconfirmed() {
        let penalty = || ResponseTemplate::new(429).set_body_json(json!({}));
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/orderStrategy/interruptorderstrategy"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "orderStrategy": strategy(77, "ExecutionInterrupted", "u"),
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategyLink/deps"))
            .respond_with(penalty())
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let err = broker.cancel_order("", "strategy:77").await.unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
    }

    /// A trailing stop's trigger is unmeasured on the venue: offered, not
    /// declared.
    #[test]
    fn a_trailing_stop_is_offered_and_not_declared() {
        let declared = tradovate_capabilities().future.orders.kinds;
        assert!(!declared.contains(&OrderWord::TrailingStop), "{declared:?}");
        let offered = (crate::offer::VENUE_OFFER.orders)(InstrumentClass::Future).unwrap();
        assert!(offered.orders.kinds.contains(&OrderWord::TrailingStop));
    }

    /// `isAutomated` is `false` for the person's order and an exit that carries
    /// one out, `true` for every other source, on the parent, each leg, a
    /// strategy and a modify.
    #[tokio::test]
    async fn is_automated_says_whether_a_person_placed_the_order() {
        let exit = |owner| OrderSource::Exit(Box::new(owner));
        let agent = || OrderSource::Agent("test".into());
        let mb = multibracket(Side::Buy, &[(2_101_000, 2_099_000)]);
        for (source, automated) in [
            (OrderSource::Human, false),
            (exit(OrderSource::Human), false),
            (agent(), true),
            (exit(agent()), true),
            (OrderSource::Seat("1/alpha".into()), true),
            (OrderSource::EodFlatten, true),
        ] {
            let by = |kind: OrderIntent| OrderIntent {
                source: source.clone(),
                ..kind
            };
            let marked = |body: &Value| body["isAutomated"] == automated;
            let (_, oso) =
                order_body(&account(), &by(bracket(Exec::Limit(px(2_100_000))))).unwrap();
            for body in [&oso, &oso["bracket1"], &oso["bracket2"]] {
                assert!(marked(body), "{source:?}: {body}");
            }
            let mut oco = by(bracket(Exec::Market));
            if let OrderKind::Order { entry, .. } = &mut oco.kind {
                *entry = None;
            }
            let (_, oco) = order_body(&account(), &oco).unwrap();
            for body in [&oco, &oco["other"]] {
                assert!(marked(body), "{source:?}: {body}");
            }
            let strategy = strategy_body(&account(), &by(mb.clone()), px(25)).unwrap();
            assert!(marked(&strategy), "{source:?}: {strategy}");

            let mut entry = ReplaceRequest::new(None, Some(px(2_100_025)), None).unwrap();
            entry.source = Some(source.clone());
            assert!(marked(&modified(&entry).await), "{source:?}");
        }
        let unsaid = ReplaceRequest::new(None, Some(px(2_100_025)), None).unwrap();
        assert_eq!(modified(&unsaid).await["isAutomated"], true);
    }

    /// The `modifyorder` body `ask` sends for a resting limit.
    async fn modified(ask: &ReplaceRequest) -> Value {
        let server = MockServer::start().await;
        let resting = version(1, 112345, "Limit", Some(21000.0), None);
        for (at, rows) in [
            ("/v1/orderVersion/deps", json!([resting])),
            ("/v1/command/deps", json!([])),
        ] {
            Mock::given(method("GET"))
                .and(path(at))
                .respond_with(ResponseTemplate::new(200).set_body_json(rows))
                .mount(&server)
                .await;
        }
        Mock::given(method("POST"))
            .and(path("/v1/order/modifyorder"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"failureReason": "Success", "commandId": 5})),
            )
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        broker.replace_order("", "112345", ask).await.unwrap();
        let sent = server.received_requests().await.unwrap();
        let modify = sent
            .iter()
            .find(|r| r.url.path().ends_with("/modifyorder"))
            .expect("a modify sent");
        modify.body_json().unwrap()
    }

    /// A close is `reduceOnly`: past a flat venue position it is refused, not
    /// an opening order the other way.
    #[test]
    fn a_closing_order_is_reduce_only() {
        use taji_plugin::vendor::brokerage::intent::PositionIntentEffect;
        let effected = |mut i: OrderIntent, to: Option<PositionIntentEffect>| {
            if let OrderKind::Order { effect, .. } = &mut i.kind {
                *effect = to;
            }
            order_body(&account(), &i).unwrap().1
        };
        let close = Some(PositionIntentEffect::Close);
        let single = intent(Exec::Limit(px(2_100_000)), Tif::Day);
        assert_eq!(effected(single.clone(), close)["reduceOnly"], true);
        assert!(
            effected(single.clone(), Some(PositionIntentEffect::Open))
                .get("reduceOnly")
                .is_none()
        );
        assert!(effected(single, None).get("reduceOnly").is_none());
        let mut oco = bracket(Exec::Market);
        if let OrderKind::Order { entry, .. } = &mut oco.kind {
            *entry = None;
        }
        assert_eq!(effected(oco, close)["reduceOnly"], true);
    }

    /// The ids a list call's `key` names.
    fn asked_ids(req: &wiremock::Request, key: &str) -> Vec<i64> {
        (req.url.query_pairs())
            .filter(|(k, _)| k == key)
            .flat_map(|(_, v)| {
                v.split(',')
                    .filter_map(|id| id.parse().ok())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// A fill's fee and a rejection's reason never change once answered: a
    /// second pass asks for neither, and a pass asks fees in pages and every
    /// rejected order's reports in one call.
    #[tokio::test]
    async fn a_pass_asks_only_for_the_fees_and_reasons_it_does_not_hold() {
        let server = MockServer::start().await;
        let at = "2026-09-30T14:00:00Z";
        let fills: Vec<Value> = (0..=FEE_PAGE as i64)
            .map(|i| fill(1000 + i, 1, at, 21000.25))
            .collect();
        lists_on(
            &server,
            json!([
                order(1, 41, "Filled", at),
                order(2, 41, "Rejected", at),
                order(3, 41, "Rejected", at),
            ]),
            json!([]),
            json!(fills),
            json!([
                command(20, 2, "New", "intent-2"),
                command(30, 3, "New", "intent-3"),
            ]),
        )
        .await;
        Mock::given(method("GET"))
            .and(path("/v1/fillFee/items"))
            .respond_with(|req: &wiremock::Request| {
                let rows: Vec<Value> = (asked_ids(req, "ids").into_iter())
                    .map(|id| json!({"id": id, "commission": 0.5, "commissionCurrencyId": 1}))
                    .collect();
                ResponseTemplate::new(200).set_body_json(rows)
            })
            .mount(&server)
            .await;
        let report = |id: i64, command: i64, order: i64, reason: &str| {
            json!({
                "id": id, "commandId": command, "name": "r", "accountId": 41,
                "contractId": 3570, "timestamp": at, "orderId": order,
                "execType": "Rejected", "action": "Buy", "rejectReason": reason,
            })
        };
        let reports = [
            report(1, 20, 2, "NoQuote"),
            report(2, 30, 3, "SessionClosed"),
        ];
        Mock::given(method("GET"))
            .and(path("/v1/executionReport/ldeps"))
            .respond_with(move |req: &wiremock::Request| {
                let masters = asked_ids(req, "masterids");
                let rows: Vec<&Value> = (reports.iter())
                    .filter(|r| masters.contains(&r["commandId"].as_i64().unwrap()))
                    .collect();
                ResponseTemplate::new(200).set_body_json(rows)
            })
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let since: jiff::Timestamp = "2026-09-30T00:00:00Z".parse().unwrap();
        for _ in 0..2 {
            let orders = broker
                .orders_since("", "tradovate_paper_0000", since)
                .await
                .unwrap();
            let why = |id: &str| {
                orders
                    .iter()
                    .find(|o| o.order_id == id)
                    .and_then(|o| o.why.clone())
            };
            assert_eq!(
                (why("2").as_deref(), why("3").as_deref()),
                (Some("NoQuote"), Some("SessionClosed"))
            );
            let filled = orders.iter().find(|o| o.order_id == "1").unwrap();
            assert!(
                filled.legs[0]
                    .executions
                    .iter()
                    .all(|e| e.fee == Some(Decimal::new(50, 2)))
            );
        }
        let asked = server.received_requests().await.unwrap();
        let asked_for = |at: &str, key: &str| -> Vec<String> {
            asked
                .iter()
                .filter(|r| r.url.path() == at)
                .filter_map(|r| r.url.query_pairs().find(|(k, _)| k == key))
                .map(|(_, v)| v.into_owned())
                .collect()
        };
        let pages: Vec<usize> = asked_for("/v1/fillFee/items", "ids")
            .iter()
            .map(|ids| ids.split(',').count())
            .collect();
        assert_eq!(pages, vec![FEE_PAGE, 1]);
        assert_eq!(
            asked_for("/v1/executionReport/ldeps", "masterids"),
            vec!["20,30"]
        );
    }

    /// The year is the contract's maturity's, not the clock's: an expired
    /// contract still listed reads as itself.
    #[tokio::test]
    async fn a_contracts_year_is_its_maturitys() {
        let server = MockServer::start().await;
        for (id, name, maturity, month) in
            [(4100, "ESZ5", 51100, 202512), (4200, "CLF7", 51200, 202612)]
        {
            Mock::given(method("GET"))
                .and(path("/v1/contract/item"))
                .and(query_param("id", id.to_string()))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "id": id, "name": name, "contractMaturityId": maturity,
                })))
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/v1/contractMaturity/item"))
                .and(query_param("id", maturity.to_string()))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "id": maturity, "productId": 9, "expirationMonth": month,
                })))
                .expect(1)
                .mount(&server)
                .await;
        }
        let broker = broker_on(&server).await;
        assert_eq!(broker.contract_word(4100).await.unwrap(), "ESZ25");
        assert_eq!(broker.contract_word(4100).await.unwrap(), "ESZ25");
        // Crude's January contract expires in December.
        assert_eq!(broker.contract_word(4200).await.unwrap(), "CLF27");
    }

    /// `orders_since` over one account's one order, `fills` its fills.
    async fn one_order(order: Value, fills: Value) -> Result<Vec<OrderSnapshot>, BrokerageError> {
        let server = MockServer::start().await;
        let mut two = version(1, 112345, "Limit", Some(21000.0), None);
        two["orderQty"] = json!(2);
        lists_on(
            &server,
            json!([order]),
            json!([two]),
            fills,
            json!([command(1, 112345, "New", "intent-1")]),
        )
        .await;
        broker_on(&server)
            .await
            .orders_since(
                "",
                "tradovate_paper_0000",
                "2026-09-30T00:00:00Z".parse().unwrap(),
            )
            .await
    }

    /// The venue's timeout and its own fault do not say the strategy never started.
    #[tokio::test]
    async fn a_strategy_start_the_venue_timed_out_is_unconfirmed() {
        for text in [
            "Request Timeout, error id: 7f3a",
            "Internal Server Error, error id: 7f3a",
        ] {
            let server = MockServer::start().await;
            strategy_reads(&server).await;
            Mock::given(method("POST"))
                .and(path("/v1/orderStrategy/startorderstrategy"))
                .respond_with(
                    ResponseTemplate::new(200).set_body_json(json!({ "errorText": text })),
                )
                .mount(&server)
                .await;
            let two = multibracket(Side::Buy, &[(2_101_000, 2_099_000), (2_102_000, 2_099_000)]);
            let err = broker_on(&server)
                .await
                .place_order("", &two)
                .await
                .unwrap_err();
            assert!(
                matches!(err, BrokerageError::AckedUnconfirmed(_)),
                "{text}: {err:?}"
            );
        }
    }

    /// A fill the exchange took back is no execution, and the leg then states
    /// what stands, which is how the core lowers one it already booked.
    #[tokio::test]
    async fn a_busted_fill_is_not_booked() {
        let kept = fill(101, 112345, "2026-09-30T14:00:02Z", 21000.0);
        let mut busted = fill(100, 112345, "2026-09-30T14:00:01Z", 21000.0);
        busted["active"] = json!(false);
        for (status, fills, booked, filled, state) in [
            (
                "Working",
                json!([busted, kept]),
                1,
                Some(Decimal::ONE),
                "partially_filled",
            ),
            (
                "Working",
                json!([busted]),
                0,
                Some(Decimal::ZERO),
                "working",
            ),
            ("Working", json!([kept]), 1, None, "partially_filled"),
            (
                "Filled",
                json!([
                    busted,
                    kept,
                    fill(102, 112345, "2026-09-30T14:00:03Z", 21000.0)
                ]),
                2,
                Some(Decimal::TWO),
                "filled",
            ),
            // Two were filled, one was taken back: the order is over all the same.
            (
                "Filled",
                json!([busted, kept]),
                1,
                Some(Decimal::ONE),
                "filled",
            ),
        ] {
            let got = one_order(listed(112345, status), fills).await.unwrap();
            let leg = &got[0].legs[0];
            assert_eq!(
                (leg.executions.len(), leg.filled, got[0].state.as_str()),
                (booked, filled, state)
            );
        }
    }

    /// A filled head goes off the lists before its exits do: the cancel still
    /// reaches each exit, and with no member listed the venue is asked of all.
    #[tokio::test]
    async fn a_cancel_of_a_group_whose_head_is_unlisted_reaches_its_exits() {
        for (orders, reached) in [
            (
                json!([listed(212345, "Working"), listed(312345, "Working")]),
                vec![212345, 312345],
            ),
            (json!([]), vec![112345, 212345, 312345]),
        ] {
            let server = MockServer::start().await;
            lists_on(&server, orders, json!([]), json!([]), json!([])).await;
            cancelled().mount(&server).await;
            let broker = broker_on(&server).await;
            broker.groups.lock().unwrap().insert(
                112345,
                Members {
                    tp: Some(212345),
                    sl: Some(312345),
                },
            );
            broker.cancel_order("", "112345").await.unwrap();
            let sent: Vec<i64> = (server.received_requests().await.unwrap().iter())
                .filter(|r| r.url.path().ends_with("/cancelorder"))
                .map(|r| serde_json::from_slice::<Value>(&r.body).unwrap())
                .filter_map(|body| body["orderId"].as_i64())
                .collect();
            assert_eq!(sent, reached);
        }
    }

    /// An entry filled while its strategy runs has exits coming: until one is
    /// read the group is still filling, and the links are read after the
    /// orders, so none they name is taken for an order of its own.
    #[tokio::test]
    async fn a_filled_multibracket_whose_exits_are_unread_is_not_over() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategy/deps"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([strategy(
                77,
                "ActiveStrategy",
                "u"
            )])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/orderStrategyLink/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": 1, "orderStrategyId": 77, "orderId": 112345, "label": "256"},
                {"id": 2, "orderStrategyId": 77, "orderId": 212345, "label": "0"},
            ])))
            .mount(&server)
            .await;
        lists_on(
            &server,
            json!([listed(112345, "Filled")]),
            json!([version(1, 112345, "Limit", Some(21000.0), None)]),
            json!([fill(100, 112345, "2026-09-30T14:00:01Z", 21000.0)]),
            json!([]),
        )
        .await;
        let read = broker_on(&server)
            .await
            .orders_since(
                "",
                "tradovate_paper_0000",
                "2026-09-30T00:00:00Z".parse().unwrap(),
            )
            .await
            .unwrap();
        let read: Vec<_> = (read.iter())
            .map(|o| (o.order_id.as_str(), o.state.as_str()))
            .collect();
        assert_eq!(read, [("strategy:77", "filling")]);
        let asked = server.received_requests().await.unwrap();
        let at = |path: &str| asked.iter().position(|r| r.url.path() == path).unwrap();
        assert!(at("/v1/orderStrategyLink/list") > at("/v1/order/list"));
    }

    /// Nothing leaves before a login: a place, a cancel or a modify it refuses
    /// was never sent, and nor was one whose tick could not be read.
    #[tokio::test]
    async fn a_write_that_ends_before_its_send_is_not_sent() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "errorText": "Incorrect username or password. Please try again."
            })))
            .with_priority(1)
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let two = multibracket(Side::Buy, &[(2_101_000, 2_099_000), (2_102_000, 2_099_000)]);
        let up = ReplaceRequest::new(None, Some(px(2_100_025)), None).unwrap();
        for err in [
            broker.place_order("", &two).await.unwrap_err(),
            broker.cancel_order("", "112345").await.unwrap_err(),
            broker.replace_order("", "112345", &up).await.unwrap_err(),
        ] {
            assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
        }

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/product/find"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let broker = broker_on(&server).await;
        let err = broker.place_order("", &two).await.unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
    }

    /// A field a modify leaves out is empty on the new version, so an order
    /// placed elsewhere keeps what it shows, its note and its touched price.
    #[tokio::test]
    async fn a_modify_carries_every_field_the_version_has() {
        let server = MockServer::start().await;
        let mut placed = version(1, 112345, "MIT", Some(21000.0), None);
        placed["maxShow"] = json!(1);
        placed["text"] = json!("swing");
        placed["limitIfTouchedPrice"] = json!(20999.0);
        moves(&server, 112345, placed, "elsewhere").await;
        let touched = ReplaceRequest::new(None, None, Some(px(2_100_025))).unwrap();
        broker_on(&server)
            .await
            .replace_order("", "112345", &touched)
            .await
            .unwrap();
        let sent = server.received_requests().await.unwrap();
        let body: Value = (sent.iter())
            .find(|r| r.url.path() == "/v1/order/modifyorder")
            .map(|r| serde_json::from_slice(&r.body).unwrap())
            .unwrap();
        assert_eq!(
            (
                &body["price"],
                &body["stopPrice"],
                &body["maxShow"],
                &body["text"],
                &body["limitIfTouchedPrice"]
            ),
            (
                &json!(21000.25),
                &Value::Null,
                &json!(1),
                &json!("swing"),
                &json!(20999.0)
            )
        );
    }

    /// A side the venue did not state is no buy, on an order or a strategy.
    #[tokio::test]
    async fn an_order_or_strategy_naming_no_side_is_an_error() {
        for action in [Value::Null, json!("Hold")] {
            let mut row = listed(112345, "Working");
            row["action"] = action.clone();
            let read = one_order(row, json!([])).await;
            assert!(
                matches!(&read, Err(BrokerageError::Provider(why)) if why.contains("action")),
                "{action}: {read:?}"
            );

            let server = MockServer::start().await;
            let mut row = strategy(77, "ActiveStrategy", "u");
            row["action"] = action.clone();
            Mock::given(method("GET"))
                .and(path("/v1/orderStrategy/item"))
                .respond_with(ResponseTemplate::new(200).set_body_json(row))
                .mount(&server)
                .await;
            links_on(&server, 77, &[]).await;
            lists_on(&server, json!([]), json!([]), json!([]), json!([])).await;
            let read = broker_on(&server)
                .await
                .order_status("", "strategy:77")
                .await;
            assert!(
                matches!(&read, Err(BrokerageError::Provider(why)) if why.contains("action")),
                "{action}: {read:?}"
            );
        }
    }

    /// A fill missing its price, quantity or time is an error, never left out.
    #[tokio::test]
    async fn a_fill_that_cannot_be_read_is_an_error() {
        let at = "2026-09-30T14:00:01Z";
        for field in ["price", "qty", "timestamp"] {
            let mut torn = fill(101, 112345, at, 21000.0);
            torn[field] = Value::Null;
            let read = one_order(
                listed(112345, "Working"),
                json!([fill(100, 112345, at, 21000.0), torn]),
            )
            .await;
            assert!(
                matches!(&read, Err(BrokerageError::Provider(why)) if why.contains(field)),
                "{field}: {read:?}"
            );
        }
    }

    /// The venue does not say what `Completed` means: short of its quantity
    /// it is polled on, its fills booked, and full it is filled.
    #[tokio::test]
    async fn a_completed_order_short_of_its_quantity_is_not_canceled() {
        let at = "2026-09-30T14:00:01Z";
        for (fills, state) in [(0, "unknown"), (1, "unknown"), (2, "filled")] {
            let listed_fills: Vec<Value> = (0..fills)
                .map(|i| fill(100 + i, 112345, at, 21000.0))
                .collect();
            let orders = one_order(listed(112345, "Completed"), json!(listed_fills))
                .await
                .unwrap();
            assert_eq!(
                (orders[0].state.as_str(), orders[0].legs[0].executions.len()),
                (state, listed_fills.len())
            );
        }
    }

    /// A 408 says neither that the venue took a write nor that it did not.
    #[tokio::test]
    async fn a_408_on_a_write_is_unconfirmed() {
        let server = MockServer::start().await;
        for at in ["placeorder", "cancelorder", "modifyorder"] {
            Mock::given(method("POST"))
                .and(path(format!("/v1/order/{at}")))
                .respond_with(ResponseTemplate::new(408))
                .expect(1)
                .mount(&server)
                .await;
        }
        for (at, body) in [
            (
                "/v1/orderVersion/deps",
                json!([version(1, 112345, "Limit", Some(21000.0), None)]),
            ),
            (
                "/v1/command/deps",
                json!([command(1, 112345, "New", "intent-1")]),
            ),
        ] {
            Mock::given(method("GET"))
                .and(path(at))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&server)
                .await;
        }
        let broker = broker_on(&server).await;
        let placed = broker
            .place_order("", &intent(Exec::Market, Tif::Day))
            .await
            .unwrap_err();
        let cancelled = broker.cancel_order("", "112345").await.unwrap_err();
        let up = ReplaceRequest::new(None, Some(px(2_100_025)), None).unwrap();
        let moved = broker.replace_order("", "112345", &up).await.unwrap_err();
        for err in [placed, cancelled, moved] {
            assert!(
                matches!(err, BrokerageError::AckedUnconfirmed(_)),
                "{err:?}"
            );
        }
    }

    /// Exits must rest, which IOC and FOK never do: nothing is sent.
    #[tokio::test]
    async fn an_ioc_or_fok_order_with_exits_is_never_sent() {
        let server = MockServer::start().await;
        strategy_reads(&server).await;
        let broker = broker_on(&server).await;
        let pair = bracket(Exec::Limit(px(2_100_000)));
        let mut oto = pair.clone();
        let mut oco = pair.clone();
        if let OrderKind::Order { exits, .. } = &mut oto.kind {
            exits[0].take = None;
        }
        if let OrderKind::Order { entry, side, .. } = &mut oco.kind {
            (*entry, *side) = (None, Side::Sell);
        }
        let many = multibracket(Side::Buy, &[(2_101_000, 2_099_000), (2_102_000, 2_099_500)]);
        for shape in [pair, oto, oco, many] {
            for (rests, word) in [(Tif::Ioc, "ioc"), (Tif::Fok, "fok")] {
                let mut order = shape.clone();
                if let OrderKind::Order { tif, .. } = &mut order.kind {
                    *tif = rests;
                }
                let err = broker.place_order("", &order).await.unwrap_err();
                assert!(
                    matches!(&err, BrokerageError::Unsupported(why)
                        if why.contains(&format!("does not send tif {word} with exits"))),
                    "{:?} {word}: {err:?}",
                    order.kind.word()
                );
            }
        }
        let sent = server.received_requests().await.unwrap();
        assert!(sent.is_empty(), "{sent:?}");
    }
}
