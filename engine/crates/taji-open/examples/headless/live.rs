//! `fake`'s live side for [`SYMBOL`], what the wire's live reads and streams
//! serve: each subscription is sent one frame at once, then
//! nothing more, so no test waits on a clock and no frame moves a resting
//! order. A bars subscription gets the forming bar of the minute or day it
//! opens in, the bar history serves there (kept only inside the session it
//! asks); a tick stream gets one row stamped at [`OPEN`], inside a regular
//! session whatever the wall clock, at the fake's prices.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

use rust_decimal::Decimal;
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::reference::{self, Stat};
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{
    BarEvent, BrokerageError, DataProduct, InstrumentClass, Subject,
};
use taji_plugin::vendor::types::{BarSnapshot, Timeframe};
use taji_plugin::vendor::{TickAsk, TickEvent, TickTx, VendorError, ticks};
use tokio::sync::broadcast;
use tokio::task::AbortHandle;

use crate::book::{BOOK, OPEN, PRINTS};
use crate::fake::{QUOTE, SYMBOL, price, provider};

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
            let now = jiff::Timestamp::now().as_second();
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

/// `ask`'s one frame sent, its upstream then held open until the hub aborts it.
pub fn open_ticks(cx: &Cx, ask: &TickAsk, tx: TickTx) -> Result<AbortHandle, VendorError> {
    if ask.class != InstrumentClass::Equity || ask.symbol() != SYMBOL {
        return Err(VendorError::NoSource(format!(
            "fake streams {SYMBOL} alone, not {}",
            ask.asked
        )));
    }
    let frame = frame(ask.product)
        .ok_or_else(|| VendorError::NoSource(format!("fake streams no {}", ask.product.wire())))?;
    let _ = tx.send(frame);
    Ok(cx.spawn(async move {
        let _held = tx;
        std::future::pending::<()>().await;
    }))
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
