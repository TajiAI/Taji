//! `fake`'s live side for [`SYMBOL`], what the wire's live reads and streams
//! serve: each subscription is sent one frame at once, then
//! nothing more, so no test waits on a clock and no frame moves a resting
//! order. A bars subscription gets the forming bar of the minute or day it
//! opens in, the bar history serves there (kept only inside the session it
//! asks); a tick stream gets one row stamped at [`OPEN`], inside a regular
//! session whatever the wall clock, at the fake's prices. Two streams then
//! wait, on a clock pinned before what they send: `fake.levels` sends
//! [`SYMBOL`]'s row knowable at [`drift::LIVE_CROSS`] then, and trades each
//! [`WALL`] print at its stamp.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use arrow::array::{ArrayRef, Float64Array, Int64Array, RecordBatch};
use arrow::datatypes::{DataType, Field, Schema};

use rust_decimal::Decimal;
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::reference::{self, Stat};
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{
    Aggressor, BarEvent, BrokerageError, DataProduct, InstrumentClass, Subject, TradeTick,
};
use taji_plugin::vendor::types::{BarSnapshot, Timeframe};
use taji_plugin::vendor::{TickAsk, TickEvent, TickTx, VendorError, ticks};
use tokio::sync::broadcast;
use tokio::task::AbortHandle;

use crate::book::{BOOK, OPEN, PRINTS, WALL};
use crate::drift;
use crate::fake::{LEVELS, QUOTE, SYMBOL, price, provider};

const NS: i64 = 1_000_000_000;

/// The sender of each `(item, timeframe)` subscribed, shared by every
/// subscription to it and held until it is unsubscribed: a dropped sender
/// ends the stream.
#[derive(Default)]
pub struct Bars(Mutex<HashMap<String, broadcast::Sender<BarEvent>>>);

impl LiveStream for Bars {
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        _from_time: Option<i64>,
    ) -> Pin<
        Box<dyn Future<Output = Result<broadcast::Receiver<BarEvent>, BrokerageError>> + Send + '_>,
    > {
        let key = format!("{item} {timeframe:?}");
        let tx = (self.0.lock().unwrap().entry(key))
            .or_insert_with(|| broadcast::channel(16).0)
            .clone();
        let rx = tx.subscribe();
        let period = match timeframe {
            Timeframe::OneMinute => Some(60),
            Timeframe::Daily => Some(86_400),
            _ => None,
        };
        if let Some(period) = period
            && item.key() == SYMBOL
        {
            let now = taji_types::clock::now().as_second();
            let _ = tx.send(BarEvent::Live(BarSnapshot {
                symbol: SYMBOL.to_string(),
                timeframe,
                bar: price(now - now.rem_euclid(period)),
                is_closed: false,
            }));
        }
        Box::pin(async move { Ok(rx) })
    }

    fn unsubscribe(
        &self,
        item: &Subject,
        timeframe: Timeframe,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let key = format!("{item} {timeframe:?}");
        self.0.lock().unwrap().remove(&key);
        Box::pin(async { Ok(()) })
    }
}

/// `ask`'s one frame sent, its upstream then held open until the hub aborts it;
/// on [`LEVELS`], [`drift::live_levels`]' second row at its knowable
/// instant, and on trades each [`WALL`] print at its stamp, where that is
/// still to come.
pub fn open_ticks(cx: &Cx, ask: &TickAsk, tx: TickTx) -> Result<AbortHandle, VendorError> {
    if ask.class != InstrumentClass::Equity || ask.symbol() != SYMBOL {
        return Err(VendorError::NoSource(format!(
            "fake streams {SYMBOL} alone, not {}",
            ask.asked
        )));
    }
    if ask.product.wire() == LEVELS {
        let [_, row] = drift::live_levels();
        let knowable = row.knowable_utc;
        let ahead = move || knowable > taji_types::clock::now().as_second();
        let coming = ahead();
        return Ok(cx.spawn(async move {
            if coming {
                while ahead() {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                let _ = tx.send(TickEvent::Batch(levels_batch(&row)));
            }
            std::future::pending::<()>().await;
        }));
    }
    let frame = frame(ask.product)
        .ok_or_else(|| VendorError::NoSource(format!("fake streams no {}", ask.product.wire())))?;
    let _ = tx.send(frame);
    let opened = taji_types::clock::now().as_millisecond();
    let wall: Vec<_> = if ask.product == DataProduct::Trades {
        (WALL.iter())
            .map(|&(ms, cents, size)| (drift::LIVE_CROSS * 1_000 + ms, cents, size))
            .filter(|&(at, ..)| at > opened)
            .collect()
    } else {
        Vec::new()
    };
    Ok(cx.spawn(async move {
        for (at, cents, size) in wall {
            while at > taji_types::clock::now().as_millisecond() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            if let Some(tick) = wall_print(at, cents, size) {
                let _ = tx.send(TickEvent::Trade(tick));
            }
        }
        std::future::pending::<()>().await;
    }))
}

/// A [`WALL`] print stamped `at`, UTC milliseconds, its buyer stated.
fn wall_print(at: i64, cents: i64, size: i64) -> Option<TradeTick> {
    let of = (SYMBOL, InstrumentClass::Equity, provider());
    let mut tick = ticks::trade_tick(
        of,
        (Decimal::new(cents, 2), Some(Decimal::from(size))),
        (Some(at * 1_000_000), ticks::now_ns()),
        Some(false),
    )?;
    tick.aggressor = Some(Aggressor::Buy);
    Some(tick)
}

/// One `fake.levels` row as its stream sends it.
fn levels_batch(row: &drift::Levels) -> RecordBatch {
    let int = |name: &str| Field::new(name, DataType::Int64, false);
    let float = |name: &str| Field::new(name, DataType::Float64, false);
    let schema = Schema::new(vec![
        int("ts_utc"),
        int("knowable_utc"),
        float("spot"),
        float("net"),
        float("call_wall"),
        float("put_wall"),
    ]);
    let ints = |v: i64| Arc::new(Int64Array::from(vec![v])) as ArrayRef;
    let floats = |v: f64| Arc::new(Float64Array::from(vec![v])) as ArrayRef;
    let columns = vec![
        ints(row.ts_utc),
        ints(row.knowable_utc),
        floats(row.spot),
        floats(row.net),
        floats(row.call_wall),
        floats(row.put_wall),
    ];
    RecordBatch::try_new(Arc::new(schema), columns).expect("a levels row")
}

/// `product`'s row at [`OPEN`]: the quote at [`QUOTE`]'s bid and ask, the
/// first of [`PRINTS`], the [`BOOK`], a trading status, a buy imbalance of
/// 100 at the last, and the session's open off its first minute's bar.
fn frame(product: DataProduct) -> Option<TickEvent> {
    let of = (SYMBOL, InstrumentClass::Equity, provider());
    let (at, now) = (OPEN * NS, ticks::now_ns());
    let cents = |c| Some(Decimal::new(c, 2));
    let symbol = SYMBOL.to_string();
    match product {
        DataProduct::Quotes => ticks::quote_tick(
            of,
            [cents(QUOTE[0]), cents(QUOTE[1]), None, None],
            (Some(at), now),
            Some(false),
        )
        .map(TickEvent::Quote),
        DataProduct::Trades => {
            let (t, last, size) = PRINTS[0];
            ticks::trade_tick(
                of,
                (Decimal::new(last, 2), Some(Decimal::from(size))),
                (Some((OPEN + t) * NS), now),
                Some(false),
            )
            .map(TickEvent::Trade)
        }
        DataProduct::Depth => ticks::batched(
            "fake depth",
            reference::depth::to_batch(&BOOK.map(|(side, level, at_cents, size)| {
                reference::depth::Row {
                    symbol: symbol.clone(),
                    ts_event: at,
                    ts_init: now,
                    side: Some(side.to_string()),
                    level,
                    price: cents(at_cents),
                    size: Some(Decimal::from(size)),
                    ..Default::default()
                }
            })),
        ),
        DataProduct::Status => ticks::batched(
            "fake status",
            reference::status::to_batch(&[reference::status::Row {
                symbol,
                ts_event: at,
                ts_init: now,
                action: Some("trading".into()),
                is_trading: Some(true),
                is_quoting: Some(true),
                ..Default::default()
            }]),
        ),
        DataProduct::Imbalance => ticks::batched(
            "fake imbalance",
            reference::imbalance::to_batch(&[reference::imbalance::Row {
                symbol,
                ts_event: at,
                ts_init: now,
                ref_price: cents(QUOTE[2]),
                imbalance_qty: Some(Decimal::from(100)),
                side: Some("buy".into()),
                auction: Some("open".into()),
                ..Default::default()
            }]),
        ),
        DataProduct::Statistics => ticks::batched(
            "fake statistics",
            reference::statistics::to_batch(&[reference::statistics::Row {
                symbol,
                ts_event: at,
                ts_init: now,
                stat: Some(Stat::Open),
                price: Some(price(OPEN).open),
                ..Default::default()
            }]),
        ),
        _ => None,
    }
}
