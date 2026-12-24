//! Bitstamp's messages as order events and prints (bitstamp.net/websocket/v2 and
//! bitstamp.net/api, fetched 2026-12-10). A `live_orders_<market>` event is one
//! [`OrderEvent`]; the REST `order_book` of `group=2` is `Clear` and an `Add` per
//! order; a `live_trades_<market>` trade is a [`TradeTick`] with both order ids.
//! Every figure is read from its text, so its scale is the vendor's.

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::{Aggressor, InstrumentClass, TradeTick};
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::{OrderAction, OrderEvent, ticks};

/// A `microtimestamp`, µs as text, in ns.
fn micros_ns(v: &Value) -> Option<i64> {
    v.as_str()?.parse::<i64>().ok()?.checked_mul(1_000)
}

/// An id as a number or as decimal text.
fn id(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

/// One `live_orders` message as its event; `None` for any other message.
#[must_use]
pub fn order(msg: &Value) -> Option<OrderEvent> {
    let action = match msg["event"].as_str()? {
        "order_created" => OrderAction::Add,
        "order_changed" => OrderAction::Modify,
        "order_deleted" => OrderAction::Remove,
        _ => return None,
    };
    let data = &msg["data"];
    Some(OrderEvent {
        ts_event: micros_ns(&data["microtimestamp"])?,
        action,
        order_id: id(&data["id"])?,
        bid: data["order_type"].as_u64()? == 0,
        price: px::from_json(&data["price_str"])?,
        size: px::from_json(&data["amount_str"])?,
        last: false,
    })
}

/// The REST order book of `group=2`: its `microtimestamp` in ns, and its events.
#[derive(Debug)]
pub struct Snapshot {
    pub ts_event: i64,
    /// `Clear`, then an `Add` per order, the last carrying `last`; an empty book
    /// ends in `Nothing` to carry it.
    pub events: Vec<OrderEvent>,
}

/// The `order_book` body, each side's entries `[price, amount, order_id]`.
#[must_use]
pub fn snapshot(body: &Value) -> Option<Snapshot> {
    let ts_event = micros_ns(&body["microtimestamp"])?;
    let event = |action, order_id, bid, price, size| OrderEvent {
        ts_event,
        action,
        order_id,
        bid,
        price,
        size,
        last: false,
    };
    let mut events = vec![event(
        OrderAction::Clear,
        0,
        false,
        Decimal::ZERO,
        Decimal::ZERO,
    )];
    for (side, bid) in [("bids", true), ("asks", false)] {
        for entry in body[side].as_array()? {
            events.push(event(
                OrderAction::Add,
                id(&entry[2])?,
                bid,
                px::from_json(&entry[0])?,
                px::from_json(&entry[1])?,
            ));
        }
    }
    if events.len() == 1 {
        events.push(event(
            OrderAction::Nothing,
            0,
            false,
            Decimal::ZERO,
            Decimal::ZERO,
        ));
    }
    events.last_mut()?.last = true;
    Some(Snapshot { ts_event, events })
}

/// One `live_trades` print with the orders it matched.
#[derive(Debug)]
pub struct Trade {
    pub tick: TradeTick,
    pub buy_order_id: u64,
    pub sell_order_id: u64,
}

/// One `live_trades` message of `symbol` (Taji's `BTC/USD`) taken at `now` (ns);
/// `None` for any other message.
#[must_use]
pub fn trade(msg: &Value, symbol: &str, now: i64) -> Option<Trade> {
    if msg["event"] != "trade" {
        return None;
    }
    let data = &msg["data"];
    let of = (symbol, InstrumentClass::Crypto, crate::provider());
    let at = micros_ns(&data["microtimestamp"])?;
    let tick = ticks::print(data, of, ("price_str", "amount_str", ""), (Some(at), now))?;
    Some(Trade {
        tick: TradeTick {
            delayed: Some(false),
            aggressor: aggressor(&data["type"]),
            ..tick
        },
        buy_order_id: id(&data["buy_order_id"])?,
        sell_order_id: id(&data["sell_order_id"])?,
    })
}

/// A print's aggressor: `type` is the taker's side, "0 - buy; 1 - sell"
/// (websocket/v2, fetched 2026-12-10), as the probe in `plugins/bitstamp/README.md`
/// § Aggressor measured.
fn aggressor(kind: &Value) -> Option<Aggressor> {
    match kind.as_u64() {
        Some(0) => Some(Aggressor::Buy),
        Some(1) => Some(Aggressor::Sell),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;
    use serde_json::{Value, json};
    use taji_plugin::vendor::OrderAction::{Add, Clear, Modify, Nothing, Remove};
    use taji_plugin::vendor::brokerage::Aggressor;

    use super::{order, snapshot, trade};

    fn dec(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    /// A `live_orders_btcusd` message as the docs lay it out, figures made up.
    fn live_order(event: &str, id: u64, order_type: u8, price: &str, amount: &str) -> Value {
        json!({"event": event, "channel": "live_orders_btcusd",
            "event_id": "00000000-0000-0000-0000-000000000002",
            "pre_event_id": "00000000-0000-0000-0000-000000000001",
            "order_source": "orderbook",
            "data": {"id": id, "id_str": id.to_string(), "amount": 0.5,
                "amount_at_create": "0.50000000", "amount_str": amount,
                "amount_traded": "0.00000000", "price": 100.5, "price_str": price,
                "order_type": order_type, "order_subtype": 0, "datetime": "1700000000",
                "microtimestamp": "1700000000123456", "is_liquidation": false}})
    }

    #[test]
    fn a_live_orders_message_is_add_modify_or_remove_at_its_text_scale_and_any_other_is_none() {
        let created = order(&live_order("order_created", 7, 0, "100.50", "0.50000000")).unwrap();
        assert_eq!(
            (created.action, created.order_id, created.bid, created.last),
            (Add, 7, true, false)
        );
        assert_eq!(created.ts_event, 1_700_000_000_123_456_000);
        assert_eq!(created.price.to_string(), "100.50");
        assert_eq!(created.size.to_string(), "0.50000000");
        let changed = order(&live_order("order_changed", 7, 1, "101.25", "0.20000000")).unwrap();
        assert_eq!(
            (changed.action, changed.bid, changed.price, changed.size),
            (Modify, false, dec("101.25"), dec("0.2"))
        );
        let deleted = order(&live_order("order_deleted", 7, 1, "101.25", "0")).unwrap();
        assert_eq!((deleted.action, deleted.order_id), (Remove, 7));
        for (case, msg) in [
            (
                "subscription ack",
                json!({"event": "bts:subscription_succeeded",
                    "channel": "live_orders_btcusd", "data": {}}),
            ),
            (
                "heartbeat",
                json!({"event": "bts:heartbeat", "channel": "", "data": {"status": "success"}}),
            ),
        ] {
            assert!(order(&msg).is_none(), "{case}");
        }
    }

    #[test]
    fn a_snapshot_is_clear_then_each_order_the_last_whole() {
        let body = json!({"timestamp": "1700000000", "microtimestamp": "1700000000500000",
            "bids": [["100.00", "1.00000000", "11"], ["100.00", "0.25000000", "12"]],
            "asks": [["100.10", "2.00000000", "21"]]});
        let snap = snapshot(&body).unwrap();
        assert_eq!(snap.ts_event, 1_700_000_000_500_000_000);
        let got: Vec<_> = (snap.events.iter())
            .map(|e| (e.action, e.order_id, e.bid, e.price, e.size, e.last))
            .collect();
        let zero = Decimal::ZERO;
        assert_eq!(
            got,
            [
                (Clear, 0, false, zero, zero, false),
                (Add, 11, true, dec("100"), dec("1"), false),
                (Add, 12, true, dec("100"), dec("0.25"), false),
                (Add, 21, false, dec("100.1"), dec("2"), true),
            ]
        );
        assert!(snap.events.iter().all(|e| e.ts_event == snap.ts_event));
        let empty = json!({"timestamp": "1700000000", "microtimestamp": "1700000000500000",
            "bids": [], "asks": []});
        let got: Vec<_> = (snapshot(&empty).unwrap().events.iter())
            .map(|e| (e.action, e.last))
            .collect();
        assert_eq!(got, [(Clear, false), (Nothing, true)], "empty snapshot");
    }

    /// A `live_trades_btcusd` message as the docs lay it out, figures made up.
    fn live_trade(kind: u8) -> Value {
        json!({"event": "trade", "channel": "live_trades_btcusd",
            "data": {"id": 5, "id_str": "5", "amount": 0.01, "amount_str": "0.01000000",
                "price": 100.25, "price_str": "100.25", "type": kind,
                "timestamp": "1700000001", "microtimestamp": "1700000001000001",
                "buy_order_id": 31, "sell_order_id": 32}})
    }

    #[test]
    fn a_trade_is_a_print_with_its_taker_and_both_order_ids() {
        let bought = trade(&live_trade(0), "BTC/USD", 7).unwrap();
        let t = &bought.tick;
        assert_eq!(
            (
                t.symbol.as_str(),
                t.price,
                t.size,
                t.ts_event,
                t.ts_init,
                t.delayed
            ),
            (
                "BTC/USD",
                dec("100.25"),
                Some(dec("0.01")),
                Some(1_700_000_001_000_001_000),
                7,
                Some(false)
            )
        );
        assert_eq!(t.size.unwrap().to_string(), "0.01000000");
        assert_eq!(t.aggressor, Some(Aggressor::Buy));
        assert_eq!((bought.buy_order_id, bought.sell_order_id), (31, 32));
        let sold = trade(&live_trade(1), "BTC/USD", 7).unwrap();
        assert_eq!(sold.tick.aggressor, Some(Aggressor::Sell));
        let beat = json!({"event": "bts:heartbeat", "channel": "", "data": {"status": "success"}});
        assert!(trade(&beat, "BTC/USD", 1).is_none(), "heartbeat");
    }
}
