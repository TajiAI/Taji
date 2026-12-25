//! The book over four live rows, two brokerages holding AMD, a futures row and
//! a cash row with a position found at the venue, beside the two paper rows;
//! the fixture writes the same (`wire::fixture`).

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::capabilities::EquitySession;
use taji_brokerage::execution::FillSource;
use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif};
use taji_brokerage::state::OrderState;
use taji_brokerage::trips::RoundTrip;
use taji_brokerage::{Fill, Subject};
use taji_trading::{
    Account, Brokerage, Intent, LineState, Order, PlacedOrder, Placement, VenueOrder, accounts,
};

use super::{Stage, describe, query_error, read};
use crate::tree::tests::desk_id;

/// 2026-11-05 00:00 America/New_York, UTC seconds.
pub(crate) const SINCE: i64 = 1_793_854_800;
pub(crate) const SCHWAB: &str = "schwab_live_0000";
pub(crate) const IBKR: &str = "ibkr_live_000007";
pub(crate) const TRADOVATE: &str = "tradovate_live_xxxx";
pub(crate) const ROBINHOOD: &str = "robinhood_live_test";

/// The UTC second of `hh:mm` ET on the sample day (EST, UTC−5).
fn et(hh: i64, mm: i64) -> i64 {
    SINCE + hh * 3600 + mm * 60
}

fn d(text: &str) -> Decimal {
    text.parse().expect("a decimal")
}

fn breakout() -> String {
    format!("seat:{}/breakout", desk_id())
}

fn equity(symbol: &str) -> Instrument {
    Instrument::Equity {
        symbol: symbol.to_string(),
    }
}

fn mnq() -> Instrument {
    Instrument::Future {
        root: "MNQ".to_string(),
        year: 2026,
        month: 12,
    }
}

fn row(brokerage: Brokerage, tail: &str, kind: &str) -> Account {
    let _vendors = crate::wire::fixture::composed();
    Account {
        id: format!("{}_live_{}", brokerage.handle_word(), tail.to_lowercase()),
        brokerage,
        live: true,
        alias: accounts::default_alias(brokerage, true, "", tail),
        tail: tail.to_string(),
        hash: String::new(),
        kind: kind.to_string(),
        record: brokerage.handle_word().to_string(),
        linked_at: "2026-10-01T00:00:00Z".to_string(),
        approved: true,
        approvals: None,
        mac: String::new(),
    }
}

/// The four live rows, in link order.
pub(crate) fn live_rows() -> Vec<Account> {
    vec![
        row(Brokerage::of(taji_schwab::venue()), "0000", "margin"),
        row(Brokerage::of(taji_ibkr::venue()), "000007", "margin"),
        row(Brokerage::of(taji_tradovate::venue()), "XXXX", "futures"),
        row(Brokerage::of(taji_robinhood::venue()), "test", "cash"),
    ]
}

/// A `link.accounts` row as the overlay writes one, `state` its word.
fn link_row(account: &Account, state: &str, classes: &[&str], allocated: &str) -> Value {
    json!({
        "id": account.id,
        "brokerage": account.brokerage,
        "live": account.live,
        "alias": account.alias,
        "tail": account.tail,
        "kind": account.kind,
        "record": account.record,
        "linked_at": account.linked_at,
        "arm": if account.live { "live" } else { "paper" },
        "state": state,
        "bound": state == "bound",
        "reason": (state == "locked").then_some("no credential"),
        "settling": false,
        "approved": account.approved,
        "classes": classes,
        "allocated_usd": allocated,
    })
}

/// The four live rows bound, the sim bound and an Alpaca paper row locked.
fn link() -> Value {
    let _vendors = crate::wire::fixture::composed();
    let live = live_rows();
    let sim = Account {
        id: "taji_sim".to_string(),
        brokerage: Brokerage::Sim,
        live: false,
        alias: "sim".to_string(),
        tail: String::new(),
        hash: String::new(),
        kind: String::new(),
        record: String::new(),
        linked_at: "2026-09-15T00:00:00Z".to_string(),
        approved: true,
        approvals: None,
        mac: String::new(),
    };
    let paper = Account {
        id: "alpaca_paper_0000".to_string(),
        brokerage: Brokerage::of(taji_alpaca::venue()),
        live: false,
        alias: accounts::default_alias(Brokerage::of(taji_alpaca::venue()), false, "", "0000"),
        tail: "0000".to_string(),
        ..sim.clone()
    };
    json!({
        "accounts": [
            link_row(&live[0], "bound", &["equity", "option"], "50000"),
            link_row(&live[1], "bound", &["equity", "option", "future"], "0"),
            link_row(&live[2], "bound", &["future"], "0"),
            link_row(&live[3], "bound", &["equity"], "0"),
            link_row(&sim, "bound", &["equity"], "0"),
            link_row(&paper, "locked", &[], "0"),
        ],
    })
}

struct Pos<'a> {
    instrument: Instrument,
    net: &'a str,
    basis: &'a str,
    mark: &'a str,
    unrealized: &'a str,
    day_pnl: &'a str,
    owner: Option<String>,
    liveness: &'a str,
    as_of: &'a str,
    /// `(price, qty, order id)`, every stop the venue works.
    stops: Vec<(&'a str, &'a str, &'a str)>,
    multiplier: &'a str,
}

/// A position row as `position_node` writes one.
fn position(p: Pos) -> Value {
    let net = d(p.net);
    let basis = d(p.basis);
    let mark = d(p.mark);
    let side = if net.is_sign_negative() {
        -Decimal::ONE
    } else {
        Decimal::ONE
    };
    let stopped: Decimal = p
        .stops
        .iter()
        .map(|(_, qty, _)| d(qty))
        .sum::<Decimal>()
        .min(net.abs());
    let venue_held = p.owner.is_none();
    json!({
        "symbol": p.instrument.id(),
        "item": Subject::Instrument(p.instrument.clone()),
        "net": p.net,
        "basis": p.basis,
        "venue_held": venue_held,
        "unconfirmed": false,
        "mark": p.mark,
        "unrealized": p.unrealized,
        "day_pnl": p.day_pnl,
        "pct": ((mark - basis) / basis * Decimal::ONE_HUNDRED * side).round_dp(2).to_string(),
        "ticks": null,
        "pnl_per_point": (net * d(p.multiplier)).to_string(),
        "tick": null,
        "as_of": p.as_of,
        "liveness": p.liveness,
        "desk_id": p.owner.as_deref().and_then(super::desk_of),
        "owner": p.owner,
        "stopped": stopped.normalize().to_string(),
        "stops": p.stops.iter().map(|(price, qty, id)| json!({
            "price": price, "qty": qty, "held": "venue", "order_id": id,
        })).collect::<Vec<_>>(),
        "option": null,
    })
}

#[allow(clippy::too_many_arguments)]
fn account_node(
    id: &str,
    money: (Option<&str>, Option<&str>, Option<&str>),
    day: (&str, &str, &str, usize),
    open_risk: Option<&str>,
    margin: Value,
    positions: Vec<Value>,
) -> Value {
    let (cash, equity, buying_power) = money;
    let (pnl, pct, realized, fills) = day;
    json!({
        "account": id,
        "arm": "live",
        "positions": positions,
        "halt": false, "halt_reason": null,
        "day": {
            "since_utc": SINCE,
            "fills": fills,
            "venue_fills": 0,
            "unpriced": 0,
            "realized": realized,
            "closed": "0",
            "unrealized": null,
            "fees": null,
            "fee_rows": null,
            "pnl": pnl,
            "pct": pct,
        },
        "open_risk": open_risk,
        "money": {
            "cash": cash,
            "equity": equity,
            "buying_power": buying_power,
            "regt_buying_power": null,
            "options_buying_power": null,
            "non_marginable_buying_power": null,
            "maintenance_margin": null,
            "options_level": null,
            "shorting_enabled": null,
            "asof_utc": SINCE,
        },
        "margin": margin,
        "clock": null,
        "routes": null,
        "as_of": "2026-11-05T15:42:00Z",
        "paused_until": null,
        "refresh_failed": null,
    })
}

struct F<'a> {
    instrument: Instrument,
    side: Side,
    qty: &'a str,
    price: &'a str,
    at: i64,
    x: &'a str,
    /// What it closed and booked, with the multiplier and basis it met.
    closed: Option<(&'a str, &'a str, &'a str, &'a str)>,
    /// `None`: the venue's own, of an order Taji did not place.
    owner: Option<String>,
}

/// A fill row as an account's `fills` writes one.
fn fill(f: F) -> Value {
    let venue = f.owner.is_none();
    let mut row = json!(Fill {
        id: uuid::Uuid::from_u128(f.x.bytes().fold(0u128, |h, b| {
            h.wrapping_mul(131).wrapping_add(u128::from(b))
        }),),
        instrument: f.instrument.clone(),
        leg: None,
        side: f.side,
        qty: d(f.qty),
        price: d(f.price),
        at: f.at,
        order_id: Some(format!("o-{}", f.x)),
        execution_id: Some(f.x.to_string()),
        fee: None,
        fee_in_kind: None,
        realized: f.closed.map(|(_, realized, _, _)| d(realized)),
        source: FillSource::BrokerWire,
    });
    row["item"] = json!(Subject::Instrument(f.instrument));
    if venue {
        row["id"] = Value::Null;
        row["source"] = json!("Venue");
    }
    row["owner"] = json!(f.owner);
    let part = |at: usize| {
        f.closed
            .map_or(Value::Null, |c| json!([c.0, c.1, c.2, c.3][at]))
    };
    row["closed"] = part(0);
    row["multiplier"] = part(2);
    row["basis_at_close"] = part(3);
    row
}

struct T<'a> {
    instrument: Instrument,
    side: &'a str,
    qty: &'a str,
    entry: &'a str,
    exit: Option<&'a str>,
    opened: i64,
    closed: Option<i64>,
    multiplier: &'a str,
    owner: Option<String>,
    fills: &'a [&'a str],
}

/// A trade row as `round_trips` writes one.
fn trade(t: T) -> Value {
    let (entry, exit) = (d(t.entry), t.exit.map(d));
    let sign = if t.side == "short" {
        -Decimal::ONE
    } else {
        Decimal::ONE
    };
    let qty = d(t.qty);
    json!(RoundTrip {
        id: t.fills[0].to_string(),
        symbol: t.instrument.id(),
        instrument: t.instrument,
        side: t.side.to_string(),
        desk_id: t
            .owner
            .as_deref()
            .and_then(super::desk_of)
            .map(str::to_string),
        owner: t.owner,
        qty,
        entry_price: Some(entry),
        exit_price: exit,
        opened_at: Some(t.opened),
        closed_at: t.closed,
        last_at: t.closed.unwrap_or(t.opened),
        pnl: exit.map(|exit| ((exit - entry) * qty * d(t.multiplier) * sign).normalize()),
        fees: None,
        return_pct: exit
            .map(|exit| ((exit - entry) / entry * Decimal::ONE_HUNDRED * sign).normalize()),
        fills: t.fills.iter().map(|x| (*x).to_string()).collect(),
    })
}

/// Every `trading/<acct>/…` body the sample's live rows answer.
#[allow(clippy::too_many_lines)]
pub(crate) fn nodes() -> BTreeMap<String, Value> {
    let human = || Some("human".to_string());
    let agent = || Some("agent:claude".to_string());
    let amd = || equity("AMD");
    let schwab_stop = "00000000-0000-4000-8000-000000000001";
    let schwab = account_node(
        SCHWAB,
        (Some("50000"), Some("100000"), Some("100000")),
        ("612.30", "0.33", "250.00", 2),
        Some("920.00"),
        Value::Null,
        vec![
            position(Pos {
                instrument: equity("AAPL"),
                net: "150",
                basis: "228.40",
                mark: "231.12",
                unrealized: "408.00",
                day_pnl: "252.00",
                owner: human(),
                liveness: "live",
                as_of: "2026-11-05T15:42:00Z",
                stops: vec![],
                multiplier: "1",
            }),
            position(Pos {
                instrument: amd(),
                net: "400",
                basis: "99.00",
                mark: "101.00",
                unrealized: "800.00",
                day_pnl: "900.00",
                owner: Some(breakout()),
                liveness: "live",
                as_of: "2026-11-05T15:42:00Z",
                stops: vec![("98.5", "400", schwab_stop)],
                multiplier: "1",
            }),
        ],
    );
    let ibkr = account_node(
        IBKR,
        (Some("50000.00"), Some("100000.00"), Some("200000")),
        ("340.10", "0.22", "225.00", 3),
        Some("225.00"),
        Value::Null,
        vec![
            position(Pos {
                instrument: amd(),
                net: "200",
                basis: "102.00",
                mark: "101.00",
                unrealized: "-200.00",
                day_pnl: "-96.00",
                owner: human(),
                liveness: "delayed",
                as_of: "2026-11-05T15:27:00Z",
                stops: vec![],
                multiplier: "1",
            }),
            position(Pos {
                instrument: equity("NVDA"),
                net: "300",
                basis: "141.25",
                mark: "139.90",
                unrealized: "-405.00",
                day_pnl: "-180.00",
                owner: agent(),
                liveness: "delayed",
                as_of: "2026-11-05T15:27:00Z",
                stops: vec![("140.5", "300", "00000000-0000-4000-8000-000000000002")],
                multiplier: "1",
            }),
        ],
    );
    let tradovate = account_node(
        TRADOVATE,
        (None, Some("50000"), Some("40000")),
        ("-210.50", "-0.54", "-123.50", 3),
        Some("49.00"),
        json!({
            "initial": "5000",
            "maintenance": "4500",
            "used": "5000",
            "position": null,
            "auto_liq_level": "25000",
            "liq_only_level": null,
            "liquidation_only": false,
            "admin_action": null,
            "limits": null,
            "asof_utc": et(15, 42),
        }),
        vec![position(Pos {
            instrument: mnq(),
            net: "2",
            basis: "20812.25",
            mark: "20790.5",
            unrealized: "-87.00",
            day_pnl: "-87.00",
            owner: human(),
            liveness: "live",
            as_of: "2026-11-05T15:42:00Z",
            stops: vec![("20800", "2", "00000000-0000-4000-8000-000000000003")],
            multiplier: "2",
        })],
    );
    let robinhood = account_node(
        ROBINHOOD,
        (Some("5000.00"), Some("10000.00"), Some("5000")),
        ("240.00", "0.63", "-96.00", 2),
        None,
        Value::Null,
        vec![position(Pos {
            instrument: equity("AAPL"),
            net: "50",
            basis: "230.10",
            mark: "231.12",
            unrealized: "51.00",
            day_pnl: "50.00",
            owner: None,
            liveness: "live",
            as_of: "2026-11-05T15:42:00Z",
            stops: vec![],
            multiplier: "1",
        })],
    );
    let fills = [
        (
            SCHWAB,
            vec![
                fill(F {
                    instrument: equity("AAPL"),
                    side: Side::Buy,
                    qty: "150",
                    price: "228.40",
                    at: et(-48, 0) + 10 * 3600 + 5 * 60,
                    x: "s-aapl-1",
                    closed: None,
                    owner: human(),
                }),
                fill(F {
                    instrument: amd(),
                    side: Side::Buy,
                    qty: "500",
                    price: "99.00",
                    at: et(9, 34),
                    x: "s-amd-1",
                    closed: None,
                    owner: Some(breakout()),
                }),
                fill(F {
                    instrument: amd(),
                    side: Side::Sell,
                    qty: "100",
                    price: "101.50",
                    at: et(9, 51),
                    x: "s-amd-2",
                    closed: Some(("100", "250.00", "1", "99.00")),
                    owner: Some(breakout()),
                }),
            ],
        ),
        (
            IBKR,
            vec![
                fill(F {
                    instrument: equity("NVDA"),
                    side: Side::Buy,
                    qty: "300",
                    price: "141.25",
                    at: et(-24, 0) + 11 * 3600,
                    x: "i-nvda-1",
                    closed: None,
                    owner: agent(),
                }),
                fill(F {
                    instrument: equity("TSLA"),
                    side: Side::Sell,
                    qty: "100",
                    price: "251.40",
                    at: et(10, 5),
                    x: "i-tsla-1",
                    closed: None,
                    owner: agent(),
                }),
                fill(F {
                    instrument: amd(),
                    side: Side::Buy,
                    qty: "200",
                    price: "102.00",
                    at: et(10, 42),
                    x: "i-amd-1",
                    closed: None,
                    owner: human(),
                }),
                fill(F {
                    instrument: equity("TSLA"),
                    side: Side::Buy,
                    qty: "100",
                    price: "249.15",
                    at: et(11, 20),
                    x: "i-tsla-2",
                    closed: Some(("100", "225.00", "1", "251.40")),
                    owner: agent(),
                }),
            ],
        ),
        (
            TRADOVATE,
            vec![
                fill(F {
                    instrument: mnq(),
                    side: Side::Buy,
                    qty: "1",
                    price: "20862.75",
                    at: et(9, 31),
                    x: "t-mnq-1",
                    closed: None,
                    owner: human(),
                }),
                fill(F {
                    instrument: mnq(),
                    side: Side::Sell,
                    qty: "1",
                    price: "20801.00",
                    at: et(10, 15),
                    x: "t-mnq-2",
                    closed: Some(("1", "-123.50", "2", "20862.75")),
                    owner: human(),
                }),
                fill(F {
                    instrument: mnq(),
                    side: Side::Buy,
                    qty: "2",
                    price: "20812.25",
                    at: et(10, 20),
                    x: "t-mnq-3",
                    closed: None,
                    owner: human(),
                }),
            ],
        ),
        (
            ROBINHOOD,
            vec![
                fill(F {
                    instrument: equity("PLTR"),
                    side: Side::Buy,
                    qty: "200",
                    price: "41.10",
                    at: et(9, 40),
                    x: "r-pltr-1",
                    closed: None,
                    owner: None,
                }),
                fill(F {
                    instrument: equity("PLTR"),
                    side: Side::Sell,
                    qty: "200",
                    price: "40.62",
                    at: et(10, 30),
                    x: "r-pltr-2",
                    closed: Some(("200", "-96.00", "1", "41.10")),
                    owner: None,
                }),
            ],
        ),
    ];
    let trades = [
        (
            SCHWAB,
            vec![
                trade(T {
                    instrument: amd(),
                    side: "long",
                    qty: "500",
                    entry: "99.00",
                    exit: None,
                    opened: et(9, 34),
                    closed: None,
                    multiplier: "1",
                    owner: Some(breakout()),
                    fills: &["s-amd-1", "s-amd-2"],
                }),
                trade(T {
                    instrument: equity("META"),
                    side: "long",
                    qty: "40",
                    entry: "588.20",
                    exit: Some("594.10"),
                    opened: et(-24, 0) + 13 * 3600 + 2 * 60,
                    closed: Some(et(-24, 0) + 15 * 3600 + 48 * 60),
                    multiplier: "1",
                    owner: Some(breakout()),
                    fills: &["s-meta-1", "s-meta-2"],
                }),
                trade(T {
                    instrument: equity("AAPL"),
                    side: "long",
                    qty: "150",
                    entry: "228.40",
                    exit: None,
                    opened: et(-48, 0) + 10 * 3600 + 5 * 60,
                    closed: None,
                    multiplier: "1",
                    owner: human(),
                    fills: &["s-aapl-1"],
                }),
            ],
        ),
        (
            IBKR,
            vec![
                trade(T {
                    instrument: equity("TSLA"),
                    side: "short",
                    qty: "100",
                    entry: "251.40",
                    exit: Some("249.15"),
                    opened: et(10, 5),
                    closed: Some(et(11, 20)),
                    multiplier: "1",
                    owner: agent(),
                    fills: &["i-tsla-1", "i-tsla-2"],
                }),
                trade(T {
                    instrument: amd(),
                    side: "long",
                    qty: "200",
                    entry: "102.00",
                    exit: None,
                    opened: et(10, 42),
                    closed: None,
                    multiplier: "1",
                    owner: human(),
                    fills: &["i-amd-1"],
                }),
            ],
        ),
        (
            TRADOVATE,
            vec![trade(T {
                instrument: mnq(),
                side: "long",
                qty: "1",
                entry: "20862.75",
                exit: Some("20801.00"),
                opened: et(9, 31),
                closed: Some(et(10, 15)),
                multiplier: "2",
                owner: human(),
                fills: &["t-mnq-1", "t-mnq-2"],
            })],
        ),
        (
            ROBINHOOD,
            vec![trade(T {
                instrument: equity("PLTR"),
                side: "long",
                qty: "200",
                entry: "41.10",
                exit: Some("40.62"),
                opened: et(9, 40),
                closed: Some(et(10, 30)),
                multiplier: "1",
                owner: None,
                fills: &["r-pltr-1", "r-pltr-2"],
            })],
        ),
    ];
    let working =
        |rows: Value| json!({"rows_total": rows.as_array().map_or(0, Vec::len), "rows": rows});
    let mut nodes = BTreeMap::new();
    for (id, node) in [
        (SCHWAB, schwab),
        (IBKR, ibkr),
        (TRADOVATE, tradovate),
        (ROBINHOOD, robinhood),
    ] {
        nodes.insert(format!("trading/{id}/account"), node);
    }
    for (id, rows) in fills {
        nodes.insert(format!("trading/{id}/fills"), Value::Array(rows));
    }
    for (id, mut rows) in trades {
        rows.sort_by_key(|t| std::cmp::Reverse(t["last_at"].as_i64()));
        let total = rows.len();
        nodes.insert(
            format!("trading/{id}/trades?limit=10000"),
            json!({"rows": rows, "rows_total": total}),
        );
    }
    nodes.insert(
        format!("trading/{IBKR}/orders?working=1"),
        working(json!([Order::Venue(Box::new(VenueOrder {
            order_id: "o-i-amd-2".into(),
            venue_held: true,
            symbol: Some("AMD".into()),
            item: Some(Subject::Instrument(equity("AMD"))),
            side: Some(Side::Sell),
            exec: Some(taji_trading::Exec::Lmt.into()),
            price: Some(d("215")),
            limit: Some(d("215")),
            stop: None,
            qty: Some(d("200")),
            tif: Some("Day".into()),
            state: "new".into(),
            cancelable: true,
            group: Vec::new(),
        }))])),
    );
    nodes.insert(
        format!("trading/{SCHWAB}/orders?working=1"),
        working(json!([stop_of_ours(
            schwab_stop,
            SCHWAB,
            "98.5",
            "400",
            et(9, 45)
        )])),
    );
    nodes
}

/// A working stop of ours on AMD placed at `at_utc`, as `orders` serves it.
pub(crate) fn stop_of_ours(id: &str, account: &str, price: &str, qty: &str, at_utc: i64) -> Order {
    let id = id.parse().expect("a uuid");
    let kind = OrderKind::Order {
        instrument: equity("AMD"),
        side: Side::Sell,
        qty: d(qty),
        entry: Some(Exec::Stop(d(price))),
        exits: Vec::new(),
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    };
    Order::Placed(Box::new(PlacedOrder {
        intent_id: id,
        item: kind.item(),
        at_utc,
        intent: Intent::Whole(Box::new(OrderIntent {
            intent_id: id,
            account: account.into(),
            source: OrderSource::Human,
            ref_price: d(price),
            ref_price_asof: jiff::Timestamp::from_second(at_utc).expect("an instant"),
            kind,
            hedge_ref: None,
        })),
        state: OrderState::Acked,
        ended: None,
        line_state: Some(LineState::Working),
        filled_qty: Decimal::ZERO,
        limit_now: None,
        stop_now: None,
        price_now: Some(d(price)),
        resting_qty: Some(d(qty)),
        held: None,
        answer: None,
        why: None,
        acked_utc: Some(at_utc),
        replaced_utc: Vec::new(),
        ended_utc: None,
        adopted: false,
        draft_rev: None,
        ours: Placement {
            account: account.into(),
            live: true,
            ..Placement::default()
        },
    }))
}

fn book(query: &str) -> Value {
    book_over(query, &link(), &nodes())
}

fn book_over(query: &str, link: &Value, nodes: &BTreeMap<String, Value>) -> Value {
    read(
        &format!("trading/book{query}"),
        link,
        Stage::Live,
        &|path| nodes.get(path).cloned(),
    )
    .expect("the book answers")
}

fn amd(book: &Value) -> &Value {
    book["positions"]
        .as_array()
        .and_then(|rows| rows.iter().find(|p| p["symbol"] == "AMD"))
        .expect("AMD is held")
}

/// The totals sum each account's own figures, and buying power is none of
/// them: each account keeps its own. The book's own line says the same.
#[test]
fn the_totals_sum_the_accounts_and_never_buying_power() {
    let book = book("");
    let totals = &book["totals"];
    assert_eq!(totals["equity"], "260000", "{totals}");
    assert_eq!(totals["cash"], "105000", "{totals}");
    assert_eq!(totals["day_pnl"], "981.9", "{totals}");
    assert_eq!(totals["day_pct"], "0.38", "{totals}");
    assert_eq!(totals["open_risk"], "1194", "{totals}");
    assert_eq!(totals["capital_allocated_usd"], "50000", "{totals}");
    assert_eq!(totals["accounts"], 4);
    assert!(totals.get("buying_power").is_none(), "{totals}");
    assert_eq!(totals["unstated"]["cash"], json!([TRADOVATE]));
    assert_eq!(totals["unstated"]["open_risk"], json!([ROBINHOOD]));
    let bp: Vec<&Value> = book["accounts"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|a| &a["buying_power"])
        .collect();
    assert_eq!(
        bp,
        [
            &json!("100000"),
            &json!("200000"),
            &json!("40000"),
            &json!("5000")
        ]
    );
    let schwab = &book["accounts"][0];
    assert_eq!(schwab["share_pct"], "38.46", "{schwab}");
    assert_eq!(book["accounts"][1]["liveness"], "delayed");
    assert_eq!(
        book["accounts"][2]["margin_used_pct"], "10",
        "{}",
        book["accounts"][2]
    );
    assert_eq!(book["accounts"][2]["margin"]["auto_liq_level"], "25000");
    assert_eq!(book["since_utc"], SINCE);

    let nodes = nodes();
    let line = describe("trading/book", &link(), Stage::Live, &|path| {
        nodes.get(path).cloned()
    });
    assert_eq!(
        line.as_deref(),
        Some("live book · 4 accounts · equity 260000 · 4 positions")
    );
}

/// A figure a row does not state (TradeStation's `Equity` can be `null`) is
/// named, not summed, in every total; a leg with none nulls the merged row's,
/// as a partial sum would understate; with none stated the total is `null`. A
/// row kept in yen is left out of equity and cash the same way, its own figures as
/// its venue sent them; its P&L is its instruments', in dollars, and joins theirs.
#[test]
fn a_figure_a_row_does_not_state_is_named_and_left_out_of_its_total() {
    let without = |ids: &[&str], unstate: fn(&mut Value)| {
        let mut nodes = nodes();
        for id in ids {
            unstate(
                nodes
                    .get_mut(&format!("trading/{id}/account"))
                    .expect("row"),
            );
        }
        book_over("", &link(), &nodes)
    };
    let equity = without(&[IBKR], |node| node["money"]["equity"] = Value::Null);
    let unrealized = without(&[IBKR], |node| {
        node["positions"][0]["unrealized"] = Value::Null;
    });
    let realized = without(&[IBKR], |node| node["day"]["realized"] = Value::Null);
    let stated = book("");
    for (figure, book, total) in [
        ("equity", &equity, "160000"),
        ("unrealized", &unrealized, "767"),
        ("realized_today", &realized, "30.5"),
    ] {
        let totals = &book["totals"];
        assert_eq!(totals["unstated"][figure], json!([IBKR]), "{figure}");
        assert_eq!(totals[figure], total, "{figure}: {totals}");
        assert_eq!(
            stated["totals"]["unstated"][figure],
            json!([]),
            "{figure} stated by every row"
        );
    }
    assert_eq!(equity["accounts"][1]["share_pct"], Value::Null);
    assert_eq!(equity["accounts"][1]["equity"], Value::Null);
    assert_eq!(equity["totals"]["day_pct"], "0.4", "{}", equity["totals"]);
    assert_eq!(amd(&unrealized)["unrealized"], Value::Null);

    let every = [SCHWAB, IBKR, TRADOVATE, ROBINHOOD];
    let none = without(&every, |node| node["money"]["equity"] = Value::Null);
    assert_eq!(none["totals"]["equity"], Value::Null);
    assert_eq!(none["totals"]["day_pct"], Value::Null);
    assert_eq!(none["totals"]["unstated"]["equity"], json!(every));

    let yen = without(&[IBKR], |node| node["money"]["currency"] = json!("JPY"));
    let mut left_out = stated["totals"].clone();
    left_out["equity"] = json!("160000");
    left_out["cash"] = json!("55000");
    left_out["day_pct"] = json!("0.4");
    left_out["unstated"]["equity"] = json!([IBKR]);
    left_out["unstated"]["cash"] = json!([IBKR, TRADOVATE]);
    assert_eq!(yen["totals"], left_out);
    let (schwab, ibkr) = (&yen["accounts"][0], &yen["accounts"][1]);
    for (key, want) in [
        ("currency", json!("JPY")),
        ("equity", json!("100000")),
        ("cash", json!("50000")),
        ("buying_power", json!("200000")),
        ("share_pct", Value::Null),
    ] {
        assert_eq!(ibkr[key], want, "{key}: {ibkr}");
    }
    assert_eq!(schwab.get("currency"), None, "its venue states none");
    let dollars = without(&every, |node| node["money"]["currency"] = json!("USD"));
    assert_eq!(dollars["totals"], stated["totals"]);
}

/// AMD held in two accounts is one row: the signed net, the blended
/// average, the legs' unrealized summed, each leg its own account's. Long in
/// one account and short in another, it has no one average. As its figures sum
/// every leg it reads as stale as its stalest: a disconnected leg outranks
/// every other, and legs that do not rank as stale keep their state.
#[test]
fn a_symbol_held_in_two_accounts_merges_into_one_row() {
    let book = book("");
    let held = amd(&book);
    assert_eq!(held["net"], "600", "{held}");
    assert_eq!(held["basis"], "100", "{held}");
    assert_eq!(held["unrealized"], "600", "{held}");
    assert_eq!(held["day_pnl"], "804", "{held}");
    assert_eq!(held["realized_today"], "250", "{held}");
    assert_eq!(held["stopped"], "400", "{held}");
    assert_eq!(held["accounts"], 2);
    // The freshest mark is Schwab's, but the sums span IBKR's delayed leg too.
    assert_eq!(
        (&held["mark"], &held["liveness"]),
        (&json!("101.00"), &json!("delayed"))
    );
    let legs = held["legs"].as_array().expect("legs");
    assert_eq!(legs[0]["account"], SCHWAB);
    assert_eq!(legs[0]["placed_by"], breakout().as_str());
    assert_eq!(legs[0]["desk_id"], desk_id().to_string().as_str());
    assert_eq!(legs[0]["realized_today"], "250");
    assert_eq!(legs[0]["stops"][0]["price"], "98.5");
    assert_eq!(legs[1]["account"], IBKR);
    assert_eq!(legs[1]["placed_by"], "human");
    assert_eq!(legs[1]["realized_today"], "0");
    // A cash row's position found at the venue merges as any other.
    let aapl = book["positions"]
        .as_array()
        .and_then(|rows| rows.iter().find(|p| p["symbol"] == "AAPL"))
        .expect("AAPL");
    assert_eq!(
        (&aapl["net"], &aapl["basis"]),
        (&json!("200"), &json!("228.825"))
    );
    assert_eq!(aapl["legs"][1]["placed_by"], "venue");
    let symbols: Vec<&str> = book["positions"]
        .as_array()
        .expect("rows")
        .iter()
        .filter_map(|p| p["symbol"].as_str())
        .collect();
    assert_eq!(symbols, ["AAPL", "AMD", "MNQZ26", "NVDA"]);

    for (schwab, ibkr, merged) in [
        ("live", "stale", "stale"),
        ("live", "disconnected", "disconnected"),
        ("disconnected", "disconnected", "disconnected"),
        ("historical", "historical", "historical"),
    ] {
        let mut nodes = nodes();
        for (id, at, state) in [(SCHWAB, 1, schwab), (IBKR, 0, ibkr)] {
            nodes
                .get_mut(&format!("trading/{id}/account"))
                .expect("node")["positions"][at]["liveness"] = json!(state);
        }
        let book = book_over("", &link(), &nodes);
        assert_eq!(amd(&book)["liveness"], merged, "{schwab} and {ibkr}");
    }

    let mut nodes = nodes();
    let leg = &mut nodes
        .get_mut(&format!("trading/{IBKR}/account"))
        .expect("ibkr")["positions"][0];
    leg["net"] = json!("-150");
    let book = book_over("", &link(), &nodes);
    let held = amd(&book);
    assert_eq!(held["net"], "250", "{held}");
    assert_eq!(held["basis"], Value::Null, "{held}");
    // What a stop holds is read against every share held, not the net.
    assert_eq!(held["gross"], "550", "{held}");
}

/// `live` is the four live rows, `paper` every other (the sim's included);
/// with no word, the window's stage; any other word is 400, `all` among them:
/// no book adds paper money to live.
#[test]
fn the_stage_picks_the_rows() {
    let ids = |book: &Value| -> Vec<String> {
        book["accounts"]
            .as_array()
            .expect("rows")
            .iter()
            .filter_map(|a| a["id"].as_str().map(str::to_string))
            .collect()
    };
    assert_eq!(
        ids(&book("?stage=live")),
        [SCHWAB, IBKR, TRADOVATE, ROBINHOOD]
    );
    assert_eq!(
        ids(&book("?stage=paper")),
        ["taji_sim", "alpaca_paper_0000"]
    );
    assert_eq!(book("")["stage"], "live");
    assert_eq!(Stage::of("sim"), None);
    assert_eq!(Stage::of("all"), None);
    for stage in ["stage=sim", "stage=all"] {
        assert_eq!(
            query_error("trading/book", stage),
            Some("stage is live or paper")
        );
    }
    assert_eq!(
        query_error("trading/book/trades", "limit=0"),
        Some("limit is 1..10000")
    );
    assert_eq!(query_error("trading/book/orders", "stage=paper"), None);
    assert!(read("trading/book/positions", &link(), Stage::Paper, &|_| None).is_none());
}

/// A row with no book here, no money yet or a node that is not the shape its
/// row serves is listed with its state and reason, every figure `null`, and
/// named in every total it leaves out; the bound row beside it keeps its own.
/// With no book at all the node still answers off the link rows.
#[test]
fn a_row_with_no_figures_is_listed_with_nulls_and_costs_no_other_row() {
    let paper = book("?stage=paper");
    let locked = &paper["accounts"][1];
    assert_eq!(
        (&locked["state"], &locked["reason"]),
        (&json!("locked"), &json!("no credential"))
    );
    for key in [
        "equity",
        "cash",
        "buying_power",
        "day",
        "open_risk",
        "positions",
        "share_pct",
    ] {
        assert_eq!(locked[key], Value::Null, "{key}: {locked}");
    }
    assert_eq!(paper["totals"]["equity"], Value::Null);
    assert_eq!(
        paper["totals"]["unstated"]["equity"],
        json!(["taji_sim", "alpaca_paper_0000"])
    );
    assert_eq!(paper["positions"], json!([]));
    let none = book_over("?stage=live", &link(), &BTreeMap::new());
    assert_eq!(none["accounts"].as_array().map(Vec::len), Some(4));
    assert_eq!(none["totals"]["equity"], Value::Null);

    let live = live_rows();
    let connecting = json!({"accounts": [
        link_row(&live[0], "bound", &["equity", "option"], "50000"),
        link_row(&live[1], "connecting", &[], "0"),
    ]});
    let ibkr_node = format!("trading/{IBKR}/account");
    let mut no_money = nodes()[&ibkr_node].clone();
    no_money["money"] = Value::Null;
    let unreadable = json!({"positions": "none"});
    for (state, link, node, equity) in [
        ("connecting", connecting, no_money, "100000"),
        ("bound", link(), unreadable, "160000"),
    ] {
        let mut nodes = nodes();
        nodes.insert(ibkr_node.clone(), node);
        let book = book_over("?stage=live", &link, &nodes);
        let (schwab, ibkr) = (&book["accounts"][0], &book["accounts"][1]);
        assert_eq!(schwab["equity"], "100000", "{schwab}");
        assert_eq!(ibkr["state"], state, "{ibkr}");
        for key in ["equity", "cash", "buying_power", "share_pct"] {
            assert_eq!(ibkr[key], Value::Null, "{state}, {key}: {ibkr}");
        }
        assert_eq!(book["totals"]["equity"], equity, "{state}");
        assert_eq!(
            book["totals"]["unstated"]["equity"],
            json!([IBKR]),
            "{state}"
        );
    }
}

/// "Who placed it": each seat, then the user and their agent, then what
/// the venue holds that Taji did not place, each with its open and today's
/// P&L.
#[test]
fn the_placed_groups_are_seat_manual_venue() {
    let book = book("");
    let placed = book["placed"].as_array().expect("groups");
    let by: Vec<&str> = placed.iter().filter_map(|g| g["by"].as_str()).collect();
    assert_eq!(by, [breakout().as_str(), "manual", "venue"]);
    assert_eq!(placed[0]["desk_id"], desk_id().to_string().as_str());
    assert_eq!(placed[0]["unrealized"], "800");
    assert_eq!(placed[0]["realized_today"], "250");
    assert_eq!(placed[1]["desk_id"], Value::Null);
    assert_eq!(placed[1]["unrealized"], "-284", "{}", placed[1]);
    assert_eq!(placed[1]["realized_today"], "101.5");
    assert_eq!(placed[1]["legs"].as_array().map(Vec::len), Some(4));
    assert_eq!(placed[2]["legs"][0]["account"], ROBINHOOD);
    assert_eq!(placed[2]["unrealized"], "51");
    assert_eq!(placed[2]["realized_today"], "-96");
}

/// A coin's day starts at 16:00 ET of the previous session's date, so its
/// closing fill at 20:00 ET yesterday is today's; a stock's at the same
/// instant is yesterday's.
#[test]
fn a_coins_realized_today_counts_from_four_pm_new_york() {
    let btc = || Instrument::Crypto {
        pair: "BTC/USD".to_string(),
    };
    let yesterday_evening = et(-4, 0);
    let mut nodes = nodes();
    let held = book_over("", &link(), &nodes);
    let (aapl_before, manual_before) = (
        held["positions"]
            .as_array()
            .and_then(|rows| rows.iter().find(|p| p["symbol"] == "AAPL"))
            .expect("AAPL is held")["realized_today"]
            .clone(),
        held["placed"][1]["realized_today"].clone(),
    );
    nodes
        .get_mut(&format!("trading/{SCHWAB}/account"))
        .and_then(|node| node["positions"].as_array_mut())
        .expect("positions")
        .push(position(Pos {
            instrument: btc(),
            net: "1",
            basis: "49000",
            mark: "50000",
            unrealized: "1000",
            day_pnl: "0",
            owner: Some("human".to_string()),
            liveness: "live",
            as_of: "2026-11-05T15:42:00Z",
            stops: vec![],
            multiplier: "1",
        }));
    let fills = nodes
        .get_mut(&format!("trading/{SCHWAB}/fills"))
        .and_then(Value::as_array_mut)
        .expect("fills");
    for (instrument, x) in [(btc(), "s-btc-1"), (equity("AAPL"), "s-aapl-y")] {
        fills.push(fill(F {
            instrument,
            side: Side::Sell,
            qty: "1",
            price: "50000",
            at: yesterday_evening,
            x,
            closed: Some(("1", "7", "1", "49993")),
            owner: Some("human".to_string()),
        }));
    }
    let book = book_over("", &link(), &nodes);
    let row = |symbol: &str| {
        book["positions"]
            .as_array()
            .and_then(|rows| rows.iter().find(|p| p["symbol"] == symbol))
            .unwrap_or_else(|| panic!("{symbol} is held"))
    };
    assert_eq!(row("BTC/USD")["realized_today"], "7", "{book}");
    assert_eq!(row("BTC/USD")["legs"][0]["realized_today"], "7", "{book}");
    assert_eq!(row("AAPL")["realized_today"], aapl_before, "{book}");
    assert_eq!(
        book["placed"][1]["realized_today"],
        json!((d(manual_before.as_str().expect("a decimal")) + d("7")).to_string()),
        "{book}"
    );
}

/// Every account's round trips in one list, newest first, each naming its
/// account and who placed it; bounded and cut as any `trades` node.
#[test]
fn the_trades_merge_newest_first() {
    let all = read(
        "trading/book/trades?stage=live",
        &link(),
        Stage::Paper,
        &|path| nodes().get(path).cloned(),
    )
    .expect("trades");
    assert_eq!(all["rows_total"], 7);
    let rows = all["rows"].as_array().expect("rows");
    let at: Vec<i64> = rows.iter().filter_map(|t| t["last_at"].as_i64()).collect();
    assert!(at.windows(2).all(|w| w[0] >= w[1]), "{at:?}");
    let tsla = rows.iter().find(|t| t["symbol"] == "TSLA").expect("TSLA");
    assert_eq!(
        (
            &tsla["account"],
            &tsla["placed_by"],
            &tsla["pnl"],
            &tsla["item"]
        ),
        (
            &json!(IBKR),
            &json!("agent:claude"),
            &json!("225"),
            &json!("equity:TSLA")
        )
    );
    let pltr = rows.iter().find(|t| t["symbol"] == "PLTR").expect("PLTR");
    assert_eq!(pltr["placed_by"], "venue");

    let cut = read(
        &format!("trading/book/trades?stage=live&limit=2&from={SINCE}&account={IBKR}"),
        &link(),
        Stage::Paper,
        &|path| nodes().get(path).cloned(),
    )
    .expect("trades");
    assert_eq!(cut["rows_total"], 2, "{cut}");
    assert_eq!(cut["rows"].as_array().map(Vec::len), Some(2));
}

/// Today's fills across the book, ascending, from ET midnight unless `from`
/// says otherwise, narrowed by item; the working orders by account.
#[test]
fn the_fills_and_orders_lists() {
    let read_list = |path: &str| {
        read(path, &link(), Stage::Live, &|p| nodes().get(p).cloned()).expect("a list")
    };
    let today = read_list("trading/book/fills?item=equity%3AAMD");
    let rows = today.as_array().expect("rows");
    let words: Vec<(&str, &str)> = rows
        .iter()
        .filter_map(|f| Some((f["account"].as_str()?, f["qty"].as_str()?)))
        .collect();
    assert_eq!(words, [(SCHWAB, "500"), (SCHWAB, "100"), (IBKR, "200")]);
    let every = read_list("trading/book/fills?from=0");
    assert_eq!(every.as_array().map(Vec::len), Some(12));

    let orders = read_list("trading/book/orders?item=AMD");
    assert_eq!(
        orders["rows_total"], 1,
        "an order of ours names no symbol: {orders}"
    );
    assert_eq!(
        (&orders["rows"][0]["account"], &orders["rows"][0]["exec"]),
        (&json!(IBKR), &json!("LMT"))
    );
    // An order row of Taji's own carries its item and no `symbol`: the window
    // narrows by the charted item, which every row carries.
    let ours = read_list("trading/book/orders?item=equity%3AAMD");
    assert_eq!(ours["rows_total"], 2, "{ours}");
    assert_eq!(
        (&ours["rows"][0]["account"], &ours["rows"][0]["intent_id"]),
        (
            &json!(SCHWAB),
            &json!("00000000-0000-4000-8000-000000000001")
        ),
        "{ours}"
    );

    // A spread of futures at work costs its account's other orders nothing.
    let leg = |year, month, side| taji_brokerage::intent::Leg {
        instrument: Instrument::Future {
            root: "ES".into(),
            year,
            month,
        },
        side,
        ratio: 1,
        effect: None,
    };
    let kind = OrderKind::Spread {
        legs: vec![leg(2026, 12, Side::Sell), leg(2027, 3, Side::Buy)],
        qty: d("1"),
        net: taji_brokerage::intent::NetPrice::Debit(d("55")),
        tif: Tif::Day,
        session: EquitySession::Regular,
        constraints: None,
        chase: None,
        exits: Vec::new(),
    };
    let id = "00000000-0000-4000-8000-000000000002";
    let Order::Placed(mut order) = stop_of_ours(id, SCHWAB, "98.5", "1", et(9, 50)) else {
        unreachable!("an order of ours")
    };
    order.item = kind.item();
    let Intent::Whole(intent) = &mut order.intent else {
        unreachable!("an order's own intent")
    };
    intent.kind = kind;
    let mut nodes = nodes();
    let node = (nodes.get_mut(&format!("trading/{SCHWAB}/orders?working=1"))).expect("orders");
    let rows = node["rows"].as_array_mut().expect("rows");
    rows.push(serde_json::to_value(Order::Placed(order)).expect("an order"));
    node["rows_total"] = json!(2);
    let all = read("trading/book/orders", &link(), Stage::Live, &|p| {
        nodes.get(p).cloned()
    });
    let all = all.expect("a list");
    let ids =
        (all["rows"].as_array().expect("rows").iter()).filter_map(|r| r["intent_id"].as_str());
    assert_eq!(
        ids.collect::<Vec<_>>(),
        ["00000000-0000-4000-8000-000000000001", id],
        "{all}"
    );
}

#[test]
fn what_moves_the_book_is_what_it_reads() {
    for path in [
        "link",
        "ui/stage",
        "trading/exits",
        "trading/taji_sim/account",
        "trading/taji_sim/orders",
        "trading/taji_sim/orders/0190a0f0-0000-7000-8000-000000000000/legs/stop",
        "trading/schwab_live_0000/fills",
    ] {
        assert!(super::moves(path), "{path}");
    }
    for path in [
        "trading/book",
        "trading/book/fills",
        "trading/taji_sim/draft",
        "trading/taji_sim/ticket",
        "trading/taji_sim/breaks",
        "trading/taji_sim",
        "ui/active",
        "ui/display_tz",
        "linked",
        "data/hub",
    ] {
        assert!(!super::moves(path), "{path}");
    }
}

/// The budget for any `GET /read/*` (release, p50 ≤ 1 ms, p99 ≤ 5 ms),
/// times the 5 a dev build is allowed.
const READ_P50_MS: f64 = 1.0;
const READ_P99_MS: f64 = 5.0;
const DEV_OVER_RELEASE: f64 = 5.0;

/// The book over four sim rows each holding the same fifty symbols, read off
/// their models as the lazy root's `trading` field does, its `link` already
/// composed: p50 and p99 of [`BOOK_READS`] against the budget, beside the
/// one-account `trading/<acct>/account` read it is built from.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement: cargo test -p taji --lib the_book_reads_within_the_read_budget -- --ignored --nocapture"]
async fn the_book_reads_within_the_read_budget() {
    const ACCOUNTS: usize = 4;
    const POSITIONS: usize = 50;
    const BOOK_READS: usize = 400;
    let symbols: Vec<String> = (0..POSITIONS)
        .map(|n| {
            let letter = |at: usize| char::from(b'A' + u8::try_from(at % 26).expect("a letter"));
            format!("Z{}{}", letter(n / 26), letter(n))
        })
        .collect();
    let mut held = Vec::new();
    for n in 0..ACCOUNTS {
        let id = match n {
            0 => "taji_sim".to_string(),
            n => format!("taji_sim_{}", n + 1),
        };
        let (dir, model) = crate::tree::tests::sim_model_as(&id).await;
        for (at, symbol) in symbols.iter().enumerate() {
            let price = Decimal::from(100 + at) + Decimal::new(i64::try_from(n).expect("n"), 2);
            model.mark(symbol, price, taji_types::clock::now());
            model
                .place_at_market_by(
                    &Subject::Instrument(equity(symbol)),
                    Side::Buy,
                    Decimal::from(n + 1),
                    false,
                    &taji_trading::Actor::Human,
                    taji_types::ids::mint("intent"),
                )
                .await
                .expect("a sim market order");
        }
        held.push((id, dir, model));
    }
    let link = json!({
        "accounts": held.iter().map(|(id, _, _)| json!({
            "id": id, "brokerage": "sim", "live": false, "alias": id, "tail": "",
            "kind": "", "record": "", "linked_at": "2026-09-15T00:00:00Z", "arm": "sim",
            "state": "bound", "bound": true, "reason": null, "settling": false,
            "approved": true, "classes": ["equity"],
            "allocated_usd": "0",
        })).collect::<Vec<_>>(),
    });
    let trading = crate::tree::TradingNode::live(
        held.iter().map(|(_, _, model)| model.clone()).collect(),
        BTreeMap::new(),
    );
    let read_book = || {
        read("trading/book?stage=paper", &link, Stage::Paper, &|path| {
            trading.read(path)
        })
        .expect("the book")
    };
    let legs = |book: &Value| {
        book["positions"].as_array().map_or(0, |rows| {
            rows.iter()
                .map(|row| row["legs"].as_array().map_or(0, Vec::len))
                .sum::<usize>()
        })
    };
    taji_types::testing::until_async("every leg in the book", || {
        legs(&read_book()) == ACCOUNTS * POSITIONS
    })
    .await;
    let book = read_book();
    assert_eq!(book["positions"].as_array().map(Vec::len), Some(POSITIONS));
    let bytes = serde_json::to_vec(&book).expect("its JSON").len();
    let timed = |f: &dyn Fn()| {
        let mut ms: Vec<f64> = (0..BOOK_READS)
            .map(|_| {
                let at = std::time::Instant::now();
                f();
                at.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        (ms[ms.len() / 2], ms[ms.len() * 99 / 100])
    };
    let (b50, b99) = timed(&|| {
        std::hint::black_box(serde_json::to_vec(&read_book()).expect("its JSON"));
    });
    let account = format!("trading/{}/account", held[0].0);
    let (a50, a99) = timed(&|| {
        std::hint::black_box(serde_json::to_vec(&trading.read(&account)).expect("its JSON"));
    });
    let fills = format!("trading/{}/fills", held[0].0);
    let (f50, _) = timed(&|| {
        std::hint::black_box(trading.read(&fills));
    });
    // The book's own fold: its inputs read once, each ask a clone as a read's is.
    let inputs: BTreeMap<String, Value> = held
        .iter()
        .flat_map(|(id, _, _)| ["account", "fills"].map(|node| format!("trading/{id}/{node}")))
        .filter_map(|path| Some((path.clone(), trading.read(&path)?)))
        .collect();
    let (o50, o99) = timed(&|| {
        let book = read("trading/book?stage=paper", &link, Stage::Paper, &|path| {
            inputs.get(path).cloned()
        });
        std::hint::black_box(serde_json::to_vec(&book).expect("its JSON"));
    });
    let (build, scale) = if cfg!(debug_assertions) {
        ("debug", DEV_OVER_RELEASE)
    } else {
        ("release", 1.0)
    };
    let (p50, p99) = (READ_P50_MS * scale, READ_P99_MS * scale);
    println!(
        "book {build} accounts={ACCOUNTS} positions={POSITIONS} json_bytes={bytes} \
         book p50={b50:.3}ms p99={b99:.3}ms; one account p50={a50:.3}ms p99={a99:.3}ms; \
         one account's fills p50={f50:.3}ms; the fold alone p50={o50:.3}ms p99={o99:.3}ms; \
         budget p50 {p50} ms p99 {p99} ms"
    );
    assert!(
        b50 <= p50 && b99 <= p99,
        "the book: p50 {b50:.3} ms, p99 {b99:.3} ms"
    );
}
