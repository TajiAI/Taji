//! The helpers a source makes its stream's frames with: a print, a quote, a
//! span's rows, a pair as events, a live chain's relay.

use arrow::array::RecordBatch;
use futures_util::{Stream, StreamExt as _, stream};
use rust_decimal::Decimal;
use serde_json::Value;
use taji_brokerage::chain::ChainRow;
use taji_brokerage::{DataProduct, InstrumentClass, ProviderId, QuoteTick, TradeTick};
use taji_types::px;

use super::{Cx, Pair, TickEvent, TickTx};

/// Now in ns: a tick's `ts_init`.
pub fn now_ns() -> i64 {
    i64::try_from(taji_brokerage::clock::now().as_nanosecond()).unwrap_or(i64::MAX)
}

/// A mapper's rows as one frame: none is no event, and a batch its schema
/// refuses is a log line, not a frame.
pub fn batched<E: std::fmt::Display>(of: &str, batch: Result<RecordBatch, E>) -> Option<TickEvent> {
    match batch {
        Ok(batch) if batch.num_rows() > 0 => Some(TickEvent::Batch(batch)),
        Ok(_) => None,
        Err(e) => {
            log::warn!("hub: dropped a {of} frame: {e}");
            None
        }
    }
}

/// The vendor's instant in ns off an RFC 3339 stamp, its digits whole.
pub fn rfc3339_ns(t: &Value) -> Option<i64> {
    let at = t.as_str()?.parse::<jiff::Timestamp>().ok()?;
    i64::try_from(at.as_nanosecond()).ok()
}

/// A trade's `conditions` off the vendor's codes: a list element-wise, a
/// string one element, absent none.
pub fn conditions(codes: &Value) -> Vec<String> {
    let text = |code: &Value| match code {
        Value::String(code) => Some(code.clone()),
        Value::Null => None,
        code => Some(code.to_string()),
    };
    match codes {
        Value::Array(codes) => codes.iter().filter_map(text).collect(),
        code => text(code).into_iter().collect(),
    }
}

/// What a tick is of: `(symbol, class, provider)`.
pub type Of<'a> = (&'a str, InstrumentClass, ProviderId);

/// Each of `sizes` as [`px::count`] states it for `class` (a vendor's
/// fraction of a share or contract rounded); false, said in the log, for a
/// negative one.
fn count_sizes(symbol: &str, class: InstrumentClass, sizes: &mut [&mut Option<Decimal>]) -> bool {
    let coin = class == InstrumentClass::Crypto;
    for size in sizes {
        if let Some(n) = size.as_mut() {
            match px::count(symbol, *n, coin) {
                Ok(counted) => *n = counted,
                Err(e) => {
                    log::warn!("hub: dropped a tick: {e}");
                    return false;
                }
            }
        }
    }
    true
}

/// `quote` with its sizes [`px::count`]ed; `None` for a negative one.
pub fn whole_quote(mut quote: QuoteTick) -> Option<QuoteTick> {
    let (symbol, class) = (quote.symbol.clone(), quote.class);
    count_sizes(
        &symbol,
        class,
        &mut [&mut quote.bid_size, &mut quote.ask_size],
    )
    .then_some(quote)
}

/// `trade` with its size [`px::count`]ed; `None` for a negative one.
pub fn whole_trade(mut trade: TradeTick) -> Option<TradeTick> {
    let (symbol, class) = (trade.symbol.clone(), trade.class);
    count_sizes(&symbol, class, &mut [&mut trade.size]).then_some(trade)
}

/// A print of `of` off `frame`: `price`, `size` and `conditions` its figures
/// under those keys (`""` none), `ts_event` the vendor's own instant,
/// `ts_init` when Taji took it. `None` without a price or with a
/// [`whole_trade`] refusal.
pub fn print(
    frame: &Value,
    (symbol, class, provider): Of<'_>,
    (price, size, codes): (&str, &str, &str),
    (ts_event, ts_init): (Option<i64>, i64),
) -> Option<TradeTick> {
    whole_trade(TradeTick {
        symbol: symbol.to_string(),
        class,
        provider,
        price: px::from_json(&frame[price])?,
        size: px::from_json(&frame[size]),
        exchange: None,
        conditions: conditions(&frame[codes]),
        ts_event,
        ts_init,
        delayed: None,
        last_eligible: None,
        aggressor: None,
        off_exchange: None,
        bid: None,
        ask: None,
        side: None,
    })
}

/// `of`'s quote off `[bid, ask, bid_size, ask_size]`, `None` when it holds
/// none of them or a size is no [`whole_quote`].
pub fn quote_tick(
    (symbol, class, provider): Of<'_>,
    [bid_price, ask_price, bid_size, ask_size]: [Option<Decimal>; 4],
    (ts_event, ts_init): (Option<i64>, i64),
    delayed: Option<bool>,
) -> Option<QuoteTick> {
    [bid_price, ask_price, bid_size, ask_size]
        .iter()
        .any(Option::is_some)
        .then(|| QuoteTick {
            volume: None,
            day: None,
            symbol: symbol.to_string(),
            class,
            provider,
            bid_price,
            ask_price,
            bid_size,
            ask_size,
            ts_event,
            ts_init,
            delayed,
            halted: None,
            session: None,
        })
        .and_then(whole_quote)
}

/// `of`'s trade at `price`, no conditions yet; `None`
/// where its size is no [`whole_trade`].
pub fn trade_tick(
    (symbol, class, provider): Of<'_>,
    (price, size): (Decimal, Option<Decimal>),
    (ts_event, ts_init): (Option<i64>, i64),
    delayed: Option<bool>,
) -> Option<TradeTick> {
    whole_trade(TradeTick {
        symbol: symbol.to_string(),
        class,
        provider,
        price,
        size,
        exchange: None,
        conditions: Vec::new(),
        ts_event,
        ts_init,
        delayed,
        last_eligible: None,
        aggressor: None,
        off_exchange: None,
        bid: None,
        ask: None,
        side: None,
    })
}

/// A span's ticks as its rows; a row no tick was made of (no instant, or a
/// print with no price) is dropped, counted in one line.
pub fn span_rows<T: serde::Serialize>(
    (symbol, _, provider): Of<'_>,
    product: DataProduct,
    ticks: impl IntoIterator<Item = Option<T>>,
) -> Vec<Value> {
    let mut dropped = 0;
    let rows: Vec<Value> = ticks
        .into_iter()
        .filter_map(|tick| {
            dropped += usize::from(tick.is_none());
            serde_json::to_value(tick?).ok()
        })
        .collect();
    if dropped > 0 {
        log::warn!(
            "hub: {} {} {symbol}: {dropped} row(s) with no instant or price dropped",
            provider.wire(),
            product.wire()
        );
    }
    rows
}

/// A pair as stream events, the trade first.
pub fn events((quote, trade): Pair) -> impl Iterator<Item = TickEvent> {
    trade
        .map(TickEvent::Trade)
        .into_iter()
        .chain(quote.map(TickEvent::Quote))
}

/// A symbol's last trade sent on a stream, as `(ts_event, price, size)`.
pub type Sent = Option<(Option<i64>, Decimal, Option<Decimal>)>;

/// `pair` with its trade dropped when it is `sent`'s: a source that folds a
/// whole book re-reads its last trade on every book change.
pub fn fresh((quote, trade): Pair, sent: &mut Sent) -> Pair {
    let trade = trade.filter(|t| {
        let key = (t.ts_event, t.price, t.size);
        sent.replace(key) != Some(key)
    });
    (quote, trade)
}

/// A live chain relayed: `held` one state per contract, `rxs` its receivers
/// each tagged with its contract's index in `held`, `fold` one update into its
/// contract's state at `now` (UTC seconds) answering the row to send, none, or
/// the event that ends the chain. Each row goes out as a [`Cx::chain_frame`];
/// the fold's end is returned, and `None` once a receiver ends or no consumer
/// listens. The receivers are polled in turn, so one busy contract starves none.
pub async fn chain_relay<S, U>(
    cx: &Cx,
    tx: &TickTx,
    mut held: Vec<S>,
    rxs: impl IntoIterator<Item = (usize, impl Stream<Item = U> + Unpin)>,
    mut fold: impl FnMut(&mut S, U, i64) -> Result<Option<ChainRow>, Box<TickEvent>>,
) -> Option<TickEvent> {
    let tagged = rxs.into_iter().map(|(i, rx)| {
        rx.map(move |update| (i, Some(update)))
            .chain(stream::iter([(i, None)]))
    });
    let mut updates = stream::select_all(tagged);
    while let Some((i, Some(update))) = updates.next().await {
        let now = taji_brokerage::clock::now().as_second();
        match fold(&mut held[i], update, now) {
            Err(end) => return Some(*end),
            Ok(row) => {
                if let Some(frame) = row.and_then(|row| cx.chain_frame(row, now)) {
                    tx.send(frame).ok()?;
                }
            }
        }
    }
    None
}
