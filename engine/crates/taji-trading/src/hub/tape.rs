//! Reads off the recorder's tape, the store alone: no provider routed, gated,
//! priced or pulled, so a tape read works with nothing linked. `depth` reads
//! the flow store's frames ([`flow::read::frames`]) at `tape=<width>`, `100ms`
//! to `1d` in whole 100 ms, one per bucket closing in `[from, to)`, `levels` a
//! side, with `ticks` each folded as a live `ticks` read folds it; `trades` at
//! `tape=ticks` each recorded print received in it. Both name each run read in
//! `spans`, cut to whole seconds of `[from, to)`. Quotes
//! and trades at `tape=1s` are the recorded seconds of [`ProductKey::tape`] in
//! `[from, to)`, a second with no row absent, off the pin where named, else, of
//! the holders with a row in the span, the one whose rows reach latest
//! ([`Store::tape_holders`]). A quote tail with no word is answered off the tape
//! where a row stands at its `to`: that row is the newest quote at or before it;
//! anywhere else the walk asks the vendor.

use arrow::array::RecordBatch;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::read::{TapedPrints, TradeTick};
use taji_brokerage::reference::depth;
use taji_brokerage::{DataProduct, ProviderId};

use super::flow;
use super::flow::db::{Origin, Span};
use super::products::{self, Unit};
use super::store::{ProductKey, Store};
use crate::error::TradingError;

/// The words a 1s tape span refuses: the tape holds every hour its feed
/// published, its prints sided already.
const REFUSED: [&str; 9] = [
    "hold",
    "session",
    "quotes",
    "fields",
    "indicative",
    "ticks",
    "levels",
    "by_order",
    "composite",
];

/// The words a book tape refuses.
const BOOK_REFUSED: [&str; 4] = ["hold", "by_order", "session", "fields"];
/// The most frames one book tape read answers.
const MAX_FRAMES: i64 = 10_000;

/// A tape's answer: its body as a span's, and a book tape's frames as their batch, its
/// body then their page's alone.
pub(super) struct Taped {
    pub body: Value,
    pub book: Option<RecordBatch>,
}

/// `ask` off the tape where it names `tape`, its body as a span's; a quote
/// tail whose `to` the tape holds, as the vendor's tail; `None` otherwise,
/// the read the walk's.
pub(super) fn read(
    ask: &Unit,
    pin: Option<ProviderId>,
    store: &Store,
) -> Option<Result<Taped, TradingError>> {
    let body = |body| Taped { body, book: None };
    match ask.words.get("tape") {
        Some(word) if ask.product == DataProduct::Depth => Some(book(ask, word, pin, store)),
        Some(word) => Some(span(ask, word, pin, store).map(body)),
        None if products::unit_tail(ask) => tail(ask, pin, store).map(|t| Ok(body(t))),
        None => None,
    }
}

/// A quote tail off the pin's tape, else the first holder's, newest first,
/// whose row stands at `to`: the quotes standing at each of the `limit`
/// seconds through `to`, a quote repeated across seconds once, oldest first,
/// in [`products::serve_tail`]'s shape. `None` where no tape holds `to`.
fn tail(ask: &Unit, pin: Option<ProviderId>, store: &Store) -> Option<Value> {
    let (Some(to), Some(limit), Some(item)) = (ask.to, ask.limit, ask.asked.as_ref()) else {
        return None;
    };
    let holders = match pin {
        Some(pin) => vec![pin],
        None => (store.tape_holders(ask.product, item).into_iter())
            .map(|h| h.0)
            .collect(),
    };
    let from = to
        .saturating_add(1)
        .saturating_sub(limit.try_into().unwrap_or(i64::MAX));
    holders.into_iter().find_map(|provider| {
        let key = ProductKey::tape(provider, ask.product, item)?;
        let rows = store.load(&key, from, to + 1).ok()?;
        if rows.last()?.0 != to {
            return None;
        }
        let mut ticks: Vec<Value> = Vec::with_capacity(rows.len());
        for (_, row) in &rows {
            let tick: Value = serde_json::from_str(row).ok()?;
            if ticks
                .last()
                .is_none_or(|last| last["ts_init"] != tick["ts_init"])
            {
                ticks.push(tick);
            }
        }
        let body = json!({
            "symbol": ask.symbol(),
            "from_utc": ask.from,
            "to_utc": ask.to,
            "count": ticks.len(),
            "clamped": false,
            "last_utc": (ticks.last())
                .and_then(|tick| tick["ts_init"].as_str()?.parse::<i64>().ok())
                .map(|ns| ns.div_euclid(1_000_000_000)),
            ask.product.wire(): ticks,
            "source": "cache",
            "fetched_at_utc": store.range(&key)?.fetched_at_utc,
        });
        Some(products::stamped(body, ask, Some(provider)))
    })
}

/// `ask`'s span off the tape its `tape` word names.
fn span(
    ask: &Unit,
    word: &str,
    pin: Option<ProviderId>,
    store: &Store,
) -> Result<Value, TradingError> {
    let refuse = |why: String| Err(TradingError::Ask(why));
    match (ask.product, word) {
        (DataProduct::Trades, "ticks") => ticks(ask, pin, store),
        (DataProduct::Quotes | DataProduct::Trades, "1s") => seconds(ask, pin, store),
        (DataProduct::Quotes, _) => refuse(format!("tape takes 1s alone: not {word}")),
        (DataProduct::Trades, _) => refuse(format!("tape reads trades at 1s or ticks: not {word}")),
        (other, _) => refuse(format!(
            "tape reads quotes, depth and trades; not {}",
            other.wire()
        )),
    }
}

/// The recorded seconds of `ask`'s span, a span's body under the product's wire
/// word: `source` the store's, `provider` the holder where it holds any.
fn seconds(ask: &Unit, pin: Option<ProviderId>, store: &Store) -> Result<Value, TradingError> {
    let refuse = |why: String| Err(TradingError::Ask(why));
    if let Some(other) = REFUSED.iter().find(|w| ask.words.contains_key(**w)) {
        return refuse(format!(
            "tape=1s takes no {other}: the tape holds every hour its feed published"
        ));
    }
    let (Some(from), Some(to), Some(item)) = (ask.from, ask.to, ask.asked.as_ref()) else {
        return refuse("tape=1s needs symbols, from and to".into());
    };
    let holders = match pin {
        Some(pin) => vec![pin],
        None => (store.tape_holders(ask.product, item).into_iter())
            .map(|h| h.0)
            .collect(),
    };
    // The pin, else the holder reaching latest of those with a row in the span.
    let (mut held, mut rows) = (None, Vec::new());
    for provider in holders {
        let Some(key) = ProductKey::tape(provider, ask.product, item) else {
            continue;
        };
        let Some(range) = store.range(&key) else {
            continue;
        };
        let loaded = store.load(&key, from, to).map_err(TradingError::Config)?;
        if pin.is_some() || !loaded.is_empty() {
            (held, rows) = (Some((range, key)), loaded);
            break;
        }
    }
    let fetched_at = held.as_ref().map_or(to, |(held, _)| held.fetched_at_utc);
    // A second of prints states no instant of its own: it carries its second.
    if ask.product == DataProduct::Trades {
        for (second, row) in &mut rows {
            let mut prints: Value = serde_json::from_str(row).unwrap_or_else(|_| json!({}));
            prints["ts_utc"] = (*second).into();
            *row = prints.to_string();
        }
    }
    let mut body = products::range_body(ask, &rows, "cache", fetched_at);
    body[ask.product.wire()] = (body.as_object_mut())
        .and_then(|fields| fields.remove("rows"))
        .unwrap_or_else(|| json!([]));
    body["tape"] = "1s".into();
    if held.is_none() {
        body["fetched_at_utc"] = Value::Null;
    }
    Ok(products::stamped(
        body,
        ask,
        held.map(|(held, _)| held.provider),
    ))
}

/// `word` as a book tape's width, ms: `<n>` then `ms`, `s`, `m`, `h` or `d`, a
/// multiple of 100 ms from 100 ms to a day.
fn width_ms(word: &str) -> Option<i64> {
    let (n, unit) = word.split_at(word.find(|c: char| !c.is_ascii_digit())?);
    let unit = match unit {
        "ms" => 1,
        "s" => 1_000,
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        _ => return None,
    };
    let width = n.parse::<i64>().ok()?.checked_mul(unit)?;
    ((100..=86_400_000).contains(&width) && width % 100 == 0).then_some(width)
}

/// `ask`'s span, `[from, to)` s, in ms, and its item: a book or prints tape's.
fn bounds<'a>(
    ask: &'a Unit,
    word: &str,
) -> Result<(i64, i64, &'a taji_brokerage::Subject), TradingError> {
    let (Some(from), Some(to), Some(item)) = (ask.from, ask.to, ask.asked.as_ref()) else {
        return Err(TradingError::Ask(format!(
            "tape={word} needs symbols, from and to"
        )));
    };
    Ok((from.saturating_mul(1_000), to.saturating_mul(1_000), item))
}

/// The flow store's id of `item`'s `product`; `None` where nothing was recorded.
fn dataset(
    store: &Store,
    product: DataProduct,
    item: &taji_brokerage::Subject,
) -> Result<Option<(std::sync::Arc<flow::db::Flow>, i64)>, TradingError> {
    let flow = store.flow().map_err(TradingError::Config)?;
    let id = flow.find(product, item).map_err(TradingError::Config)?;
    Ok(id.map(|id| (flow, id)))
}

/// A body's `spans`: each run cut to `[from_ms, to_ms)`, in the whole seconds it touches.
fn spans_body(spans: &[Span], from_ms: i64, to_ms: i64) -> Value {
    spans
        .iter()
        .filter_map(|s| {
            let (from, to) = (s.from_ms.max(from_ms), s.to_ms.min(to_ms));
            (from < to).then(|| {
                json!({
                    "from_utc": from.div_euclid(1_000),
                    "to_utc": (to + 999).div_euclid(1_000),
                    "origin": match s.origin {
                        Origin::Recorded => "recorded",
                        Origin::Bought => "bought",
                    },
                    "provider": s.provider.wire(),
                })
            })
        })
        .collect()
}

/// When a tape over `spans` cut at `to_ms` was fetched: its latest run's end, whole seconds.
fn fetched_at(spans: &[Span], to_ms: i64) -> i64 {
    spans
        .last()
        .map_or(0, |s| (s.to_ms.min(to_ms) + 999).div_euclid(1_000))
}

/// A book or prints tape's body off its range `page` ([`products::range_body`]): `rows` under the
/// product's word, `spans` the runs read; its provider the pin, else the latest run's.
fn tape_body(
    ask: &Unit,
    word: &str,
    mut body: Value,
    spans: &[Span],
    (from_ms, to_ms): (i64, i64),
    pin: Option<ProviderId>,
) -> Value {
    let last = spans.last();
    body[ask.product.wire()] = (body.as_object_mut())
        .and_then(|fields| fields.remove("rows"))
        .unwrap_or_else(|| json!([]));
    body["tape"] = word.into();
    body["spans"] = spans_body(spans, from_ms, to_ms);
    if last.is_none() {
        body["fetched_at_utc"] = Value::Null;
    }
    products::stamped(body, ask, pin.or(last.map(|s| s.provider)))
}

/// A depth tape: the flow store's frames `word` wide closing in `[from, to)`, a book a frame,
/// each level's `side`, `level`, `price`, `size`, `count`, `peak` and `step`, `step` null unless
/// `ticks` folds it, as the page's batch; paged on whole seconds as a range is, only the frames
/// through the page's last second read.
fn book(
    ask: &Unit,
    word: &str,
    pin: Option<ProviderId>,
    store: &Store,
) -> Result<Taped, TradingError> {
    let refuse = |why: String| Err(TradingError::Ask(why));
    let Some(width) = width_ms(word) else {
        return refuse(format!(
            "tape reads depth 100ms to 1d wide in whole 100ms: not {word}"
        ));
    };
    if let Some(other) = BOOK_REFUSED.iter().find(|w| ask.words.contains_key(**w)) {
        return refuse(format!("tape={word} takes no {other}"));
    }
    let levels = match ask.words.get("levels") {
        None => 10,
        Some(n) => match n.parse::<u16>() {
            Ok(n @ 1..=1_000) => n,
            _ => return refuse(format!("levels is 1 to 1000: not {n}")),
        },
    };
    let ticks = match ask.words.get("ticks") {
        None => None,
        Some(n) => match n.parse::<u16>() {
            Ok(n @ 1..=1_000) => Some(n),
            _ => return refuse(format!("ticks is a whole number 1 to 1000: not {n}")),
        },
    };
    let (from_ms, to_ms, item) = bounds(ask, word)?;
    let first = from_ms.div_euclid(width) * width + if from_ms % width == 0 { 0 } else { width };
    let count = if first < to_ms {
        (to_ms - 1 - first) / width + 1
    } else {
        0
    };
    if count > MAX_FRAMES {
        return refuse(format!(
            "tape={word} over this span is {count} frames: at most {MAX_FRAMES}"
        ));
    }
    // The page keeps `limit` frames cut on a whole second: the frame past them tells it is
    // clamped, and every frame of that frame's second where it cuts a first second whole.
    let until = ask.limit.and_then(|limit| {
        let past = first.checked_add(i64::try_from(limit).ok()?.checked_mul(width)?)?;
        Some((past.div_euclid(1_000) + 1) * 1_000 - 1)
    });
    let (frames, spans) = match dataset(store, DataProduct::Depth, item)? {
        Some((flow, id)) => {
            let read = flow::read::Ask {
                dataset: id,
                from_ms: from_ms - 1,
                to_ms: to_ms - 1,
                until_ms: until,
                width_ms: width,
                levels,
                fold: ticks.map(|t| (item.clone(), t)),
                pin,
            };
            flow::read::frames(&flow, &read, &ask.symbol().unwrap_or_default())
                .map_err(TradingError::Config)?
        }
        None => (Vec::new(), Vec::new()),
    };
    let frames = match ticks {
        Some(ticks) => refolded(item, &frames, ticks, levels)?,
        None => frames,
    };
    // Each frame keyed by its close's second, inside `[from, to)` as a range's rows are.
    let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
    let books: Vec<(i64, &[depth::Row])> = frames
        .chunk_by(|a, b| a.ts_init == b.ts_init)
        .map(|f| (f[0].ts_init.div_euclid(1_000_000_000), f))
        .filter(|(second, _)| (from..to).contains(second))
        .collect();
    let inside: Vec<&(i64, &[depth::Row])> = books.iter().collect();
    let (kept, clamped) = products::page(&inside, ask.limit.unwrap_or(usize::MAX));
    // `until` counts buckets, not frames: where the span holds a gap it cuts the read with fewer frames than `limit`,
    // and the page still ends at its second where a run is recorded past it.
    let cut = |u: &i64| !clamped && *u < to_ms - 1 && spans.iter().any(|s| s.to_ms > *u);
    let (clamped, last) = match until.filter(cut) {
        Some(u) => (true, Some(u.div_euclid(1_000))),
        None => (clamped, kept.last().map(|(second, _)| *second)),
    };
    let symbol = ask.symbol().unwrap_or_default();
    let rows: Vec<depth::Row> = (kept.iter().flat_map(|(_, f)| f.iter()))
        .map(|r| depth::Row {
            symbol: symbol.clone(),
            ts_event: r.ts_event,
            ts_init: r.ts_init,
            side: r.side.clone(),
            level: r.level,
            price: r.price,
            size: r.size,
            count: r.count,
            peak: r.peak,
            step: r.step,
            ..Default::default()
        })
        .collect();
    let batch = depth::to_batch(&rows).map_err(|e| TradingError::Config(e.to_string()))?;
    let page = products::range_head(
        ask,
        (kept.len(), clamped, last),
        "cache",
        fetched_at(&spans, to_ms),
    );
    Ok(Taped {
        body: tape_body(ask, word, page, &spans, (from_ms, to_ms), pin),
        book: Some(batch),
    })
}

/// Each frame of `frames` (rows in frame order, a frame a `ts_init`) folded onto rows of `ticks`
/// ticks as a live `ticks` read folds it ([`crate::depth::refold`]), `levels` a side.
fn refolded(
    item: &taji_brokerage::Subject,
    frames: &[depth::Row],
    ticks: u16,
    levels: u16,
) -> Result<Vec<depth::Row>, TradingError> {
    let mut out = Vec::with_capacity(frames.len());
    for frame in frames.chunk_by(|a, b| a.ts_init == b.ts_init) {
        let batch = depth::to_batch(frame).map_err(|e| TradingError::Config(e.to_string()))?;
        let close = frame[0].ts_init;
        out.extend(crate::depth::refold(
            item,
            &batch,
            ticks,
            Some(levels),
            close,
        ));
    }
    Ok(out)
}

/// A trades tape of ticks: each print the flow store holds received in `[from, to)`, a
/// trades span's tick, on the run's provider.
fn ticks(ask: &Unit, pin: Option<ProviderId>, store: &Store) -> Result<Value, TradingError> {
    if let Some(other) = REFUSED.iter().find(|w| ask.words.contains_key(**w)) {
        return Err(TradingError::Ask(format!("tape=ticks takes no {other}")));
    }
    let (from_ms, to_ms, item) = bounds(ask, "ticks")?;
    let (prints, spans) = match dataset(store, DataProduct::Trades, item)? {
        Some((flow, id)) => {
            flow::read::prints(&flow, id, from_ms, to_ms, pin).map_err(TradingError::Config)?
        }
        None => (Vec::new(), Vec::new()),
    };
    let dec = |m: i128| {
        Decimal::try_from_i128_with_scale(m, 10)
            .map(|d| d.normalize())
            .map_err(|e| TradingError::Config(format!("a print's {m}e-10: {e}")))
    };
    let mut rows = Vec::with_capacity(prints.len());
    for p in prints {
        let ms = p.ts_init.div_euclid(1_000_000);
        let run = spans
            .iter()
            .find(|s| (s.from_ms..s.to_ms).contains(&ms))
            .or(spans.last());
        let Some(provider) = run.map(|s| s.provider) else {
            continue;
        };
        let tick = TradeTick {
            symbol: ask.symbol().unwrap_or_default(),
            class: ask.class,
            provider,
            price: dec(p.price)?,
            size: Some(dec(p.size)?),
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(p.ts_event),
            ts_init: p.ts_init,
            delayed: None,
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        };
        let text = serde_json::to_string(&tick).map_err(|e| TradingError::Config(e.to_string()))?;
        rows.push((p.ts_init.div_euclid(1_000_000_000), text));
    }
    let page = products::range_body(ask, &rows, "cache", fetched_at(&spans, to_ms));
    Ok(tape_body(ask, "ticks", page, &spans, (from_ms, to_ms), pin))
}

/// A trades tape body's seconds as [`TapedPrints`], each stamped at its
/// second's end: every print received in the second before it.
pub(super) fn trades_rows(body: &Value) -> Vec<TapedPrints> {
    let symbol = body["symbol"].as_str().unwrap_or_default();
    let dec = |v: &Value| v.as_str().and_then(|d| d.parse::<Decimal>().ok());
    let seconds = body[DataProduct::Trades.wire()]
        .as_array()
        .into_iter()
        .flatten();
    seconds
        .filter_map(|prints| {
            Some(TapedPrints {
                symbol: symbol.to_string(),
                ts_init: prints["ts_utc"].as_i64()?.checked_mul(1_000_000_000)?,
                open: dec(&prints["open"]),
                high: dec(&prints["high"]),
                low: dec(&prints["low"]),
                close: dec(&prints["close"]),
                volume: dec(&prints["volume"]).unwrap_or_default(),
                buy_volume: dec(&prints["buy"]).unwrap_or_default(),
                sell_volume: dec(&prints["sell"]).unwrap_or_default(),
                trades: prints["n"].as_i64().unwrap_or_default(),
            })
        })
        .collect()
}

/// Tape reads of the books and the prints.
#[cfg(test)]
mod booked {
    use std::collections::BTreeMap;

    use arrow::array::{Array, AsArray, RecordBatch};
    use arrow::datatypes::Int64Type;
    use taji_brokerage::{Get, Part, Policy, Source, Subject};

    use super::*;
    use crate::hub::fake::{store, stored_hub};
    use crate::hub::flow::codec::{Body, Print};
    use crate::hub::flow::db::Segment;
    use crate::hub::flow::db::tests::{provider, recorded};
    use crate::hub::flow::read::tests::{LEVELS, SYMBOL, Watched, direct, seal, watched};
    use crate::hub::read::sole_part;

    /// 2025-03-03 15:00 UTC, a Monday in session.
    const AT: i64 = 1_741_014_000;
    const NS: i64 = 1_000_000_000;

    fn spy() -> Subject {
        "equity:SPY".parse().unwrap()
    }

    /// `provider`'s tape of SPY's `product`, `row(second)` at each of `seconds`.
    fn kept(
        store: &Store,
        provider: ProviderId,
        product: DataProduct,
        seconds: impl Iterator<Item = i64>,
        row: impl Fn(i64) -> Value,
    ) {
        let key = ProductKey::tape(provider, product, &spy()).expect("a class");
        let rows: Vec<_> = seconds.map(|s| (s, row(s).to_string())).collect();
        let at = rows.last().map_or(AT, |(s, _)| s + 1);
        store.keep(&key, &rows, at).expect("kept");
        store.settled().expect("landed");
    }

    /// SPY's `product` over `[from, to)` off the tape, `limit` rows a page,
    /// typed as a get types it.
    fn read(
        store: &Store,
        product: DataProduct,
        (from, to): (i64, i64),
        limit: Option<usize>,
    ) -> Part {
        sole_part(answered(store, product, (from, to), limit)).expect("the tape answers")
    }

    /// [`read`]'s answer.
    fn answered(
        store: &Store,
        product: DataProduct,
        (from, to): (i64, i64),
        limit: Option<usize>,
    ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let hub = stored_hub(&runtime, store);
        let g = Get {
            words: BTreeMap::from([("tape".to_string(), "1s".to_string())]),
            from: Some(from),
            limit,
            ..Get::new(product, vec![spy()], to)
        };
        let now = taji_types::clock::now().as_second();
        runtime.block_on(crate::hub::reference::answer(
            &*hub,
            &g,
            &Policy::default(),
            now,
        ))
    }

    fn ints(batch: &RecordBatch, name: &str) -> Vec<i64> {
        let column = batch.column_by_name(name).expect(name);
        column.as_primitive::<Int64Type>().values().to_vec()
    }

    /// BTC/USD's book over three minutes from `AT` s 0.3, as T3's fixture seals it.
    fn btc() -> Subject {
        SYMBOL.parse().unwrap()
    }

    /// `w` sealed into `store`'s flow store as the recorder seals it.
    fn booked(store: &Store, w: &Watched) {
        let flow = store.flow().expect("flow.db");
        let ds = flow.dataset(DataProduct::Depth, &btc()).expect("a dataset");
        seal(&flow, ds, w, None);
    }

    /// `product` of BTC/USD over `[from, to)` s with `words`, typed as a get types it.
    fn asked(
        store: &Store,
        product: DataProduct,
        (from, to): (i64, i64),
        words: &[(&str, &str)],
        limit: Option<usize>,
        at: Option<i64>,
    ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let hub = stored_hub(&runtime, store);
        let g = Get {
            words: (words.iter())
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            from: Some(from),
            limit,
            at,
            ..Get::new(product, vec![btc()], to)
        };
        let now = taji_types::clock::now().as_second();
        runtime
            .block_on(crate::hub::get::answer(
                &*hub,
                store,
                &g,
                &Policy::default(),
                now,
            ))
            .map(|answer| answer.expect("the store answers"))
    }

    /// A batch's frames as rows: `T3`'s fold names its symbol in full.
    fn frames_of(batch: &RecordBatch, symbol: &str) -> RecordBatch {
        let rows: Vec<depth::Row> = direct_rows(batch)
            .into_iter()
            .map(|r| depth::Row {
                symbol: symbol.into(),
                ..r
            })
            .collect();
        depth::to_batch(&rows).unwrap()
    }

    /// `batch`'s rows read back: what `depth::to_batch` wrote.
    fn direct_rows(batch: &RecordBatch) -> Vec<depth::Row> {
        let dec = |name: &str, i| {
            taji_brokerage::read::dec_at(batch[name].as_any().downcast_ref().unwrap(), i)
        };
        let ts = |name: &str| ints(batch, name);
        let (ts_event, ts_init, level) = (ts("ts_event"), ts("ts_init"), ts("level"));
        let counts = batch["count"].as_primitive::<Int64Type>();
        (0..batch.num_rows())
            .map(|i| depth::Row {
                symbol: batch["symbol"].as_string::<i32>().value(i).into(),
                ts_event: ts_event[i],
                ts_init: ts_init[i],
                side: Some(batch["side"].as_string::<i32>().value(i).into()),
                level: level[i],
                price: dec("price", i),
                size: dec("size", i),
                count: counts.is_valid(i).then(|| counts.value(i)),
                peak: dec("peak", i),
                ..Default::default()
            })
            .collect()
    }

    /// `tape=1s` depth is the flow store's frames closing in `[from, to)`, each row with its
    /// peak, `levels` a side: as a fold of the frames watched.
    #[test]
    fn a_depth_tape_is_its_frames_off_the_flow_store_with_peak_and_levels() {
        let (_tmp, store) = store();
        let w = watched("coinbase", AT * 1_000 + 300, (AT + 180) * 1_000);
        booked(&store, &w);
        let levels = LEVELS.to_string();
        for (word, width) in [("1s", 1_000), ("100ms", 100), ("5s", 5_000), ("1m", 60_000)] {
            let answer = asked(
                &store,
                DataProduct::Depth,
                (AT + 10, AT + 70),
                &[("tape", word), ("levels", &levels)],
                None,
                None,
            )
            .expect("the tape answers");
            let part = sole_part(Ok(answer)).expect("a part");
            assert_eq!(
                (part.provider, part.source, part.clamped),
                (Some(w.provider), Source::Store, false),
                "{word}"
            );
            let batch = part.rows.batch().expect("a depth batch");
            assert_eq!(batch.schema().fields(), depth::schema().fields());
            let want = direct(&[&w], (AT + 10) * 1_000 - 1, (AT + 70) * 1_000 - 1, width);
            assert!(!want.is_empty());
            assert_eq!(
                frames_of(batch, SYMBOL),
                depth::to_batch(&want).unwrap(),
                "{word}"
            );
            assert!(batch["peak"].null_count() == 0, "{word}");
        }
    }

    /// `tape` read off BTC/USD's sealed book over `[AT + 10, AT + 70)` with `words`.
    fn tape_batch(store: &Store, item: &str, words: &[(&str, &str)]) -> RecordBatch {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let hub = stored_hub(&runtime, store);
        let g = Get {
            words: (words.iter())
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            from: Some(AT + 10),
            ..Get::new(DataProduct::Depth, vec![item.parse().unwrap()], AT + 70)
        };
        let now = taji_types::clock::now().as_second();
        let answer = runtime
            .block_on(crate::hub::get::answer(
                &*hub,
                store,
                &g,
                &Policy::default(),
                now,
            ))
            .map(|answer| answer.expect("the store answers"));
        let part = sole_part(answer).expect("a part");
        part.rows.batch().expect("a depth batch").clone()
    }

    /// Each row's frame close, side, price, size and step.
    fn priced(batch: &RecordBatch) -> Vec<(i64, String, Decimal, Decimal, Option<Decimal>)> {
        let step = batch["step"].as_any().downcast_ref().unwrap();
        direct_rows(batch)
            .into_iter()
            .enumerate()
            .map(|(i, r)| {
                let step = taji_brokerage::read::dec_at(step, i);
                (
                    r.ts_init,
                    r.side.unwrap(),
                    r.price.unwrap(),
                    r.size.unwrap(),
                    step,
                )
            })
            .collect()
    }

    /// `ticks=1` folds each frame as a live `ticks` read folds it: its live rows are
    /// `depth::fold`'s of the same frame, `step` and all, `levels` cut after the fold.
    #[test]
    fn a_depth_tape_at_one_tick_is_the_live_fold_of_each_frame() {
        let (_tmp, store) = store();
        booked(
            &store,
            &watched("coinbase", AT * 1_000 + 300, (AT + 180) * 1_000),
        );
        let whole = tape_batch(&store, SYMBOL, &[("tape", "1s"), ("levels", "1000")]);
        let levels = LEVELS.to_string();
        let ticked = tape_batch(
            &store,
            SYMBOL,
            &[("tape", "1s"), ("ticks", "1"), ("levels", &levels)],
        );
        let mut closes = ints(&whole, "ts_init");
        closes.dedup();
        assert!(closes.len() > 50);
        let mut want = Vec::new();
        for close in closes {
            let frame: Vec<depth::Row> = (direct_rows(&whole).into_iter())
                .filter(|r| r.ts_init == close)
                .map(|r| depth::Row {
                    symbol: SYMBOL.into(),
                    ..r
                })
                .collect();
            let folded =
                crate::depth::fold(&btc(), &depth::to_batch(&frame).unwrap(), 1, Some(LEVELS));
            want.extend(priced(&folded));
        }
        let live: Vec<_> = (priced(&ticked).into_iter())
            .filter(|r| !r.3.is_zero())
            .collect();
        assert_eq!(live, want);
        assert!(ticked["peak"].null_count() == 0);
    }

    /// A ticked tape cut by folded rows is the refold of the whole book's tape, peak and step.
    #[test]
    fn a_ticked_depth_tape_equals_its_refold_of_the_whole_book() {
        let (_tmp, store) = store();
        booked(
            &store,
            &watched("coinbase", AT * 1_000 + 300, (AT + 180) * 1_000),
        );
        for width in ["1s", "1m"] {
            let whole = tape_batch(&store, SYMBOL, &[("tape", width), ("levels", "1000")]);
            let whole = frames_of(&whole, SYMBOL);
            let whole = direct_rows(&whole);
            for (ticks, levels) in [(50, 10), (200, 1), (300, 2)] {
                let (t, l) = (ticks.to_string(), levels.to_string());
                let ticked = tape_batch(
                    &store,
                    SYMBOL,
                    &[("tape", width), ("ticks", &t), ("levels", &l)],
                );
                let want: Vec<depth::Row> = whole
                    .chunk_by(|a, b| a.ts_init == b.ts_init)
                    .flat_map(|frame| {
                        let batch = depth::to_batch(frame).unwrap();
                        crate::depth::refold(&btc(), &batch, ticks, Some(levels), frame[0].ts_init)
                    })
                    .collect();
                let want = depth::to_batch(&want).unwrap();
                assert!(ticked.num_rows() > 0, "{width} {ticks} {levels}");
                assert_eq!(priced(&ticked), priced(&want), "{width} {ticks} {levels}");
                assert_eq!(
                    direct_rows(&ticked),
                    direct_rows(&frames_of(&want, &direct_rows(&ticked)[0].symbol)),
                    "{width} {ticks} {levels}"
                );
            }
        }
    }

    /// An ES book at `ticks=4` sums onto 1.00 rows from zero, `levels` cut after the fold.
    #[test]
    fn a_depth_tape_at_four_ticks_sums_an_es_book_onto_whole_points() {
        use crate::hub::flow::db::{Origin, Run};
        use crate::hub::flow::fold::{Book, roll};
        let (_tmp, store) = store();
        let es: Subject = "future:ESZ26".parse().unwrap();
        let level = |side: &str, price: &str, size: i64| depth::Row {
            symbol: "ESZ26".into(),
            ts_event: 1,
            ts_init: 1,
            side: Some(side.into()),
            price: Some(price.parse().unwrap()),
            size: Some(Decimal::from(size)),
            ..Default::default()
        };
        let mut book = Book::new();
        book.take(
            &depth::to_batch(&[
                level("bid", "5000.75", 3),
                level("bid", "5000.50", 2),
                level("bid", "5000.25", 1),
                level("bid", "5000.00", 4),
                level("bid", "4999.75", 5),
                level("ask", "5001.00", 2),
                level("ask", "5001.25", 3),
                level("ask", "5002.00", 7),
            ])
            .unwrap(),
        )
        .unwrap();
        let start = AT * 1_000;
        let rows = book.close(start);
        let flow = store.flow().expect("flow.db");
        let ds = flow.dataset(DataProduct::Depth, &es).expect("a dataset");
        let run = Run {
            provider: provider("databento"),
            origin: Origin::Recorded,
            pull: None,
        };
        let segment = |tier_ms, body| Segment {
            tier_ms,
            from_ms: start,
            to_ms: start + 60_000,
            body,
        };
        flow.seal(
            ds,
            &run,
            &[
                Segment {
                    tier_ms: 0,
                    from_ms: start,
                    to_ms: start,
                    body: Body::Key(Vec::new()),
                },
                segment(100, Body::Book(rows.clone())),
                segment(1_000, Body::Book(roll(&rows, 1_000))),
                segment(15_000, Body::Book(roll(&rows, 15_000))),
            ],
        )
        .unwrap();
        let ticked = tape_batch(
            &store,
            "future:ESZ26",
            &[("tape", "1s"), ("ticks", "4"), ("levels", "1")],
        );
        let frame: Vec<_> = (priced(&ticked).into_iter())
            .filter(|r| r.0 == (AT + 11) * NS)
            .map(|(_, side, price, size, step)| (side, price, size, step))
            .collect();
        let point = Some(Decimal::ONE);
        assert_eq!(
            frame,
            [
                (
                    "bid".to_string(),
                    Decimal::from(5000),
                    Decimal::from(10),
                    point
                ),
                (
                    "ask".to_string(),
                    Decimal::from(5001),
                    Decimal::from(5),
                    point
                ),
            ]
        );
    }

    /// A depth page ends on a whole second, clamped, its cursor the second after its last frame's.
    #[test]
    fn a_depth_tape_page_is_clamped_on_a_second() {
        let (_tmp, store) = store();
        booked(&store, &watched("coinbase", AT * 1_000, (AT + 60) * 1_000));
        let answer = asked(
            &store,
            DataProduct::Depth,
            (AT + 1, AT + 10),
            &[("tape", "100ms")],
            Some(15),
            None,
        )
        .expect("the tape answers");
        let page = sole_part(Ok(answer)).expect("a part");
        assert!(page.clamped);
        let batch = page.rows.batch().expect("a depth batch");
        let mut closes = ints(batch, "ts_init");
        closes.dedup();
        assert_eq!(
            closes,
            Vec::from_iter((0..10).map(|i| (AT + 1) * NS + i * 100_000_000))
        );
        assert_eq!(page.through_utc, Some(AT + 2));
    }

    /// A clamped page reads only the frames it keeps: the store past them is never decoded, so a
    /// page's cost is its own and not the rest of the span's.
    #[test]
    fn a_depth_tape_page_reads_only_its_own_frames() {
        let (_tmp, store) = store();
        booked(&store, &watched("coinbase", AT * 1_000, (AT + 180) * 1_000));
        let flow = store.flow().expect("flow.db");
        let ds = flow.dataset(DataProduct::Depth, &btc()).expect("a dataset");
        crate::hub::flow::db::tests::spoil(&flow, ds, (AT + 60) * 1_000);
        let answer = asked(
            &store,
            DataProduct::Depth,
            (AT + 10, AT + 170),
            &[("tape", "1s")],
            Some(10),
            None,
        )
        .expect("the tape answers");
        let page = sole_part(Ok(answer)).expect("a part");
        assert!(page.clamped);
        let mut closes = ints(page.rows.batch().expect("a depth batch"), "ts_init");
        closes.dedup();
        assert_eq!(closes, Vec::from_iter((0..9).map(|i| (AT + 10 + i) * NS)));
        assert_eq!(page.through_utc, Some(AT + 19));
    }

    /// A span whose first `limit` seconds the recorder holds no frame in still pages on: paging
    /// reads every frame the span's single read does, and ends on the page holding the last.
    #[test]
    fn a_depth_tape_span_starting_before_its_frames_pages_on() {
        let (_tmp, store) = store();
        booked(
            &store,
            &watched("coinbase", (AT + 30) * 1_000, (AT + 60) * 1_000),
        );
        let closes = |limit, from| {
            let answer = asked(
                &store,
                DataProduct::Depth,
                (from, AT + 90),
                &[("tape", "1s")],
                limit,
                None,
            );
            let page = sole_part(Ok(answer.expect("the tape answers"))).expect("a part");
            let mut closes = ints(page.rows.batch().expect("a depth batch"), "ts_init");
            closes.dedup();
            (closes, page.clamped.then_some(page.through_utc).flatten())
        };
        let (whole, _) = closes(None, AT);
        assert!(!whole.is_empty());
        let (mut paged, mut from) = (Vec::new(), Some(AT));
        // Bounded: a cursor that does not move on would page forever.
        for _ in 0..20 {
            let Some(at) = from else { break };
            let (page, next) = closes(Some(10), at);
            assert!(
                next.is_some() || !page.is_empty(),
                "the walk ends on an empty page"
            );
            paged.extend(page);
            from = next;
        }
        assert_eq!(paged, whole);
    }

    /// A width off the tiers, or past a day, a `levels` off 1 to 1000, a word the books
    /// cannot honour, or more than 10,000 frames is a bad ask; quotes read at 1s alone.
    #[test]
    fn a_depth_tape_of_another_width_level_or_word_is_a_bad_ask() {
        let (_tmp, store) = store();
        let day = (AT, AT + 86_400);
        for (product, words, span) in [
            (DataProduct::Depth, vec![("tape", "250ms")], (AT, AT + 60)),
            (DataProduct::Depth, vec![("tape", "2d")], (AT, AT + 60)),
            (DataProduct::Depth, vec![("tape", "0s")], (AT, AT + 60)),
            (DataProduct::Depth, vec![("tape", "ticks")], (AT, AT + 60)),
            (
                DataProduct::Depth,
                vec![("tape", "1s"), ("levels", "0")],
                (AT, AT + 60),
            ),
            (
                DataProduct::Depth,
                vec![("tape", "1s"), ("levels", "1001")],
                (AT, AT + 60),
            ),
            (
                DataProduct::Depth,
                vec![("tape", "1s"), ("by_order", "1")],
                (AT, AT + 60),
            ),
            (
                DataProduct::Depth,
                vec![("tape", "1s"), ("ticks", "0")],
                (AT, AT + 60),
            ),
            (
                DataProduct::Depth,
                vec![("tape", "1s"), ("ticks", "1001")],
                (AT, AT + 60),
            ),
            (DataProduct::Depth, vec![("tape", "1s")], day),
            (DataProduct::Quotes, vec![("tape", "100ms")], (AT, AT + 60)),
            (DataProduct::Trades, vec![("tape", "1m")], (AT, AT + 60)),
        ] {
            let refused = asked(&store, product, span, &words, None, None);
            assert!(
                matches!(&refused, Err(taji_brokerage::ReadError::BadAsk { .. })),
                "{words:?}: {refused:?}"
            );
        }
        for word in ["1d", "100ms", "15m", "2h"] {
            let span = if word == "100ms" { (AT, AT + 60) } else { day };
            asked(
                &store,
                DataProduct::Depth,
                span,
                &[("tape", word)],
                None,
                None,
            )
            .unwrap_or_else(|e| panic!("{word}: {e:?}"));
        }
    }

    /// `at` cuts a tape read as every read's: a `to` past its second is 400 `lookahead`; one
    /// through it serves the frames closed by `at`.
    #[test]
    fn a_depth_tape_at_refuses_lookahead_and_frames_through_its_second() {
        let (_tmp, store) = store();
        booked(&store, &watched("coinbase", AT * 1_000, (AT + 60) * 1_000));
        let at = AT + 20;
        let refused = asked(
            &store,
            DataProduct::Depth,
            (AT + 10, at + 2),
            &[("tape", "100ms")],
            None,
            Some(at),
        );
        assert!(
            matches!(&refused, Err(taji_brokerage::ReadError::Lookahead { .. })),
            "{refused:?}"
        );
        assert_eq!(refused.unwrap_err().status(), 400);
        let answer = asked(
            &store,
            DataProduct::Depth,
            (AT + 10, at + 1),
            &[("tape", "100ms")],
            None,
            Some(at),
        )
        .expect("through at");
        let part = sole_part(Ok(answer)).expect("a part");
        let closes = ints(part.rows.batch().expect("a depth batch"), "ts_init");
        assert_eq!(closes.iter().max(), Some(&(at * NS)));
        let unbounded = asked(
            &store,
            DataProduct::Depth,
            (AT + 10, at + 1),
            &[("tape", "100ms")],
            None,
            None,
        )
        .expect("now");
        let part = sole_part(Ok(unbounded)).expect("a part");
        let closes = ints(part.rows.batch().expect("a depth batch"), "ts_init");
        assert_eq!(closes.iter().max(), Some(&(at * NS + 900_000_000)));
    }

    /// `spans` names each run read, cut to `[from, to)`, whole seconds: a gap's two sides.
    #[test]
    fn a_depth_tapes_spans_name_a_gaps_two_sides() {
        let (_tmp, store) = store();
        let first = watched("coinbase", AT * 1_000 + 300, (AT + 30) * 1_000 + 500);
        let second = watched("kraken", (AT + 40) * 1_000, (AT + 90) * 1_000);
        booked(&store, &first);
        booked(&store, &second);
        let unit = Unit {
            product: DataProduct::Depth,
            class: taji_brokerage::InstrumentClass::Crypto,
            asked: Some(btc()),
            from: Some(AT + 10),
            to: Some(AT + 60),
            limit: None,
            words: BTreeMap::from([("tape".to_string(), "1s".to_string())]),
            refresh: false,
        };
        let taped = super::read(&unit, None, &store)
            .expect("a tape ask")
            .expect("the tape answers");
        let body = taped.body;
        assert_eq!(
            body["spans"],
            json!([
                {"from_utc": AT + 10, "to_utc": AT + 31, "origin": "recorded", "provider": "coinbase"},
                {"from_utc": AT + 40, "to_utc": AT + 60, "origin": "recorded", "provider": "kraken"},
            ])
        );
        assert_eq!(body["provider"], "kraken");
        let closes: Vec<i64> = ints(&taped.book.expect("a book"), "ts_init")
            .into_iter()
            .map(|ns| ns / NS)
            .collect();
        assert!(closes.contains(&(AT + 30)) && closes.contains(&(AT + 41)));
        assert!(
            closes.iter().all(|s| *s <= AT + 31 || *s > AT + 40),
            "{closes:?}"
        );
        let answer = asked(
            &store,
            DataProduct::Depth,
            (AT + 10, AT + 60),
            &[("tape", "1s")],
            None,
            None,
        );
        let part = sole_part(answer).expect("a part");
        assert_eq!(summary(&part)["spans"], body["spans"]);
    }

    /// `part`'s batch's `summary` figures.
    fn summary(part: &Part) -> Value {
        let batch = part.rows.batch().expect("a batch");
        let said = taji_brokerage::read::meta::of(batch, taji_brokerage::read::meta::SUMMARY);
        serde_json::from_str(said.expect("a summary")).expect("JSON")
    }

    /// `tape=ticks` is each recorded print, a row per print on the live trades schema, with
    /// the runs read.
    #[test]
    fn a_trades_tape_of_ticks_is_each_recorded_print() {
        let (_tmp, store) = store();
        let flow = store.flow().expect("flow.db");
        let ds = flow
            .dataset(DataProduct::Trades, &btc())
            .expect("a dataset");
        let print = |ms: i64, side: i8| Print {
            ts_event: ms * 1_000_000 - 7,
            ts_init: ms * 1_000_000,
            price: (ms % 7 + 100) as i128 * 10_000_000_000,
            size: 2 * 10_000_000_000,
            side,
        };
        let minute = AT * 1_000 - (AT * 1_000) % 60_000;
        let prints = vec![
            print(AT * 1_000 + 5, 1),
            print(AT * 1_000 + 900, -1),
            print((AT + 3) * 1_000, 0),
        ];
        flow.seal(
            ds,
            &recorded("coinbase"),
            &[Segment {
                tier_ms: 0,
                from_ms: minute,
                to_ms: minute + 60_000,
                body: Body::Prints(prints.clone()),
            }],
        )
        .expect("sealed");
        let answer = asked(
            &store,
            DataProduct::Trades,
            (AT, AT + 10),
            &[("tape", "ticks")],
            None,
            None,
        )
        .expect("the tape answers");
        let part = sole_part(Ok(answer)).expect("a part");
        assert_eq!(part.provider, Some(provider("coinbase")));
        let batch = part.rows.batch().expect("a trades batch");
        assert_eq!(
            batch.schema().fields(),
            taji_brokerage::read::trades_batch(&[]).schema().fields()
        );
        assert_eq!(
            ints(batch, "ts_init"),
            prints.iter().map(|p| p.ts_init).collect::<Vec<_>>()
        );
        let price =
            |i| taji_brokerage::read::dec_at(batch["price"].as_any().downcast_ref().unwrap(), i);
        assert_eq!(price(1), Some(Decimal::from((AT * 1_000 + 900) % 7 + 100)));
        assert_eq!(
            summary(&part)["spans"],
            json!([{"from_utc": AT, "to_utc": AT + 10, "origin": "recorded", "provider": "coinbase"}])
        );
    }

    /// The prints of second `s`: three, every third second none.
    fn prints(s: i64) -> Value {
        if s % 3 == 0 {
            return json!({"n": 0});
        }
        json!({"n": 3, "open": "10", "high": "12", "low": "9", "close": "11",
               "volume": "6", "buy": "3", "sell": "2"})
    }

    /// A trades span is its recorded seconds on the tape's schema, each
    /// stamped at its second's end; a quiet second's prices null.
    #[test]
    fn a_trades_tape_is_its_seconds_off_the_store() {
        let (_tmp, store) = store();
        let alpaca = taji_alpaca::provider();
        let seconds = (AT..AT + 3).chain(AT + 4..AT + 6);
        kept(&store, alpaca, DataProduct::Trades, seconds, prints);
        let part = read(&store, DataProduct::Trades, (AT, AT + 5), None);
        assert_eq!(
            (part.provider, part.source, part.clamped),
            (Some(alpaca), Source::Store, false)
        );
        let batch = part.rows.batch().expect("a trades batch");
        assert_eq!(batch.schema(), taji_brokerage::read::trades_tape_schema());
        let at: Vec<_> = [AT, AT + 1, AT + 2, AT + 4].map(|s| s * NS).into();
        assert_eq!(ints(batch, "ts_init"), at);
        let quiet = (0..4)
            .find(|&i| (at[i] / NS) % 3 == 0)
            .expect("a quiet second");
        let busy = (0..4)
            .find(|&i| (at[i] / NS) % 3 != 0)
            .expect("a busy second");
        assert_eq!(ints(batch, "trades")[quiet], 0);
        assert!(batch["open"].is_null(quiet));
        let dec = |name: &str, i| {
            taji_brokerage::read::dec_at(batch[name].as_any().downcast_ref().unwrap(), i)
        };
        assert_eq!(dec("volume", quiet), Some(Decimal::ZERO));
        assert_eq!(ints(batch, "trades")[busy], 3);
        assert_eq!(
            [
                "open",
                "high",
                "low",
                "close",
                "volume",
                "buy_volume",
                "sell_volume"
            ]
            .map(|name| dec(name, busy)),
            [10, 12, 9, 11, 6, 3, 2].map(|n| Some(Decimal::from(n)))
        );
    }

    /// A get's rows of a trades tape are on the tape's schema, held or not.
    #[test]
    fn a_trades_tape_answer_is_its_rows_on_the_tapes_schema() {
        let (_tmp, store) = store();
        let empty = answered(&store, DataProduct::Trades, (AT, AT + 5), None).expect("an answer");
        kept(
            &store,
            taji_alpaca::provider(),
            DataProduct::Trades,
            AT..AT + 5,
            prints,
        );
        let held = answered(&store, DataProduct::Trades, (AT, AT + 5), None).expect("an answer");
        for (answer, rows) in [(empty, 0), (held, 5)] {
            let batch = crate::hub::get::batch(DataProduct::Trades, &answer);
            assert_eq!(batch.schema(), taji_brokerage::read::trades_tape_schema());
            assert_eq!(batch.num_rows(), rows);
        }
    }

    /// A trades page ends on a whole second, clamped, its cursor the second
    /// after its last row's.
    #[test]
    fn a_trades_tape_page_is_clamped_on_a_second() {
        let (_tmp, store) = store();
        kept(
            &store,
            taji_alpaca::provider(),
            DataProduct::Trades,
            AT..AT + 10,
            prints,
        );
        let page = read(&store, DataProduct::Trades, (AT, AT + 10), Some(3));
        assert!(page.clamped);
        let batch = page.rows.batch().expect("a trades batch");
        assert_eq!(ints(batch, "ts_init"), [AT * NS, (AT + 1) * NS]);
        assert_eq!(page.through_utc, Some(AT + 2));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use arrow::array::AsArray;
    use taji_brokerage::{
        Get, InstrumentClass, Part, Policy, QuoteTick, ReadError, Source, Subject,
    };

    use super::*;
    use crate::hub::Hub;
    use crate::hub::fake::{store, stored_hub};
    use crate::hub::read::sole_part;
    use crate::hub::store::Paid;

    /// 2025-03-03 15:00 UTC, a Monday in session.
    const AT: i64 = 1_741_014_000;

    fn spy() -> Subject {
        "equity:SPY".parse().unwrap()
    }

    /// The standing quote at second `s`, received half a second before it.
    fn quote(provider: ProviderId, s: i64) -> (i64, String) {
        let tick = QuoteTick {
            volume: None,
            day: None,
            symbol: "SPY".into(),
            class: InstrumentClass::Equity,
            provider,
            bid_price: Some(s.into()),
            ask_price: Some((s + 1).into()),
            bid_size: Some(1.into()),
            ask_size: Some(2.into()),
            ts_event: None,
            ts_init: s * 1_000_000_000 - 500_000_000,
            delayed: Some(false),
            halted: None,
            session: None,
        };
        (s, serde_json::to_string(&tick).expect("a tick"))
    }

    /// `provider`'s tape of SPY's quotes over each `[from, to)` of `runs`.
    fn kept(store: &crate::hub::store::Store, provider: ProviderId, runs: &[(i64, i64)]) {
        let key = ProductKey::tape(provider, DataProduct::Quotes, &spy()).expect("a class");
        for &(from, to) in runs {
            let rows: Vec<_> = (from..to).map(|s| quote(provider, s)).collect();
            store.keep(&key, &rows, to).expect("kept");
        }
        store.settled().expect("landed");
    }

    /// A hub over `store` with nothing linked: a read that asks a provider
    /// is refused, so a part is the store's alone.
    fn hub(store: &crate::hub::store::Store) -> (tokio::runtime::Runtime, Arc<Hub>) {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let hub = stored_hub(&runtime, store);
        (runtime, hub)
    }

    fn get(from: i64, to: i64, words: &[(&str, &str)], limit: Option<usize>) -> Get {
        Get {
            words: (words.iter())
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect::<BTreeMap<_, _>>(),
            from: Some(from),
            limit,
            ..Get::new(DataProduct::Quotes, vec![spy()], to)
        }
    }

    fn fetched(
        runtime: &tokio::runtime::Runtime,
        hub: &Hub,
        g: &Get,
        pin: Option<ProviderId>,
    ) -> Result<Part, ReadError> {
        let policy = Policy {
            provider: pin,
            ..Policy::default()
        };
        fetched_under(runtime, hub, g, &policy)
    }

    fn fetched_under(
        runtime: &tokio::runtime::Runtime,
        hub: &Hub,
        g: &Get,
        policy: &Policy,
    ) -> Result<Part, ReadError> {
        sole_part(runtime.block_on(hub.fetch(g, policy, &Paid::default())))
    }

    /// The seconds a part's quotes were recorded at: each stands half a
    /// second before its own ([`quote`]).
    fn recorded(part: &Part) -> Vec<i64> {
        let batch = part.rows.batch().expect("a quotes batch");
        assert_eq!(batch.schema(), taji_brokerage::read::quotes_schema());
        let inits = batch.column_by_name("ts_init").expect("ts_init");
        let inits = inits.as_primitive::<arrow::datatypes::Int64Type>();
        (inits.values().iter())
            .map(|ns| (ns + 500_000_000) / 1_000_000_000)
            .collect()
    }

    /// A span with the word is its recorded seconds off the store, no
    /// provider linked: a second with no row absent, the holder named.
    #[test]
    fn a_tape_span_is_its_recorded_seconds_off_the_store() {
        let (_tmp, store) = store();
        let alpaca = taji_alpaca::provider();
        kept(&store, alpaca, &[(AT, AT + 5), (AT + 6, AT + 10)]);
        let (runtime, hub) = hub(&store);
        let part = fetched(
            &runtime,
            &hub,
            &get(AT + 2, AT + 8, &[("tape", "1s")], None),
            None,
        )
        .expect("the tape answers");
        assert_eq!(
            (part.provider, part.source, part.clamped),
            (Some(alpaca), Source::Store, false)
        );
        assert_eq!(recorded(&part), [AT + 2, AT + 3, AT + 4, AT + 6, AT + 7]);
        // Without the word the walk asks a vendor, and none is linked.
        let unworded = fetched(&runtime, &hub, &get(AT + 2, AT + 8, &[], None), None);
        assert!(unworded.is_err(), "{unworded:?}");
    }

    /// A `limit` page ends on a whole second, clamped; the holder reaching
    /// latest answers where none is pinned, the pin where one is.
    #[test]
    fn a_tape_page_is_clamped_and_its_holder_reaches_latest() {
        let (_tmp, store) = store();
        let (early, late) = (taji_alpaca::provider(), ProviderId::SYNTHETIC);
        kept(&store, early, &[(AT, AT + 20)]);
        kept(&store, late, &[(AT + 10, AT + 30)]);
        let (runtime, hub) = hub(&store);
        let page = fetched(
            &runtime,
            &hub,
            &get(AT, AT + 30, &[("tape", "1s")], Some(4)),
            None,
        )
        .expect("the tape answers");
        assert_eq!((page.provider, page.clamped), (Some(late), true));
        // Its last second is dropped, as any span's page is: the next page's.
        assert_eq!(recorded(&page), Vec::from_iter(AT + 10..AT + 13));
        assert_eq!(page.through_utc, Some(AT + 13));
        let pinned = fetched(
            &runtime,
            &hub,
            &get(AT, AT + 30, &[("tape", "1s")], None),
            Some(early),
        )
        .expect("the pin's tape");
        assert_eq!(pinned.provider, Some(early));
        assert_eq!(recorded(&pinned), Vec::from_iter(AT..AT + 20));
    }

    /// After a reroute, an unpinned span before it reads the earlier holder:
    /// of the holders with a row in the span, the one reaching latest.
    #[test]
    fn a_tape_span_before_a_reroute_reads_the_holder_with_rows_in_it() {
        let (_tmp, store) = store();
        let (early, late) = (taji_alpaca::provider(), ProviderId::SYNTHETIC);
        kept(&store, early, &[(AT, AT + 20)]);
        kept(&store, late, &[(AT + 100, AT + 120)]);
        let (runtime, hub) = hub(&store);
        let part = fetched(
            &runtime,
            &hub,
            &get(AT + 5, AT + 10, &[("tape", "1s")], None),
            None,
        )
        .expect("the tape answers");
        assert_eq!(part.provider, Some(early));
        assert_eq!(recorded(&part), Vec::from_iter(AT + 5..AT + 10));
        let between = fetched(
            &runtime,
            &hub,
            &get(AT + 40, AT + 60, &[("tape", "1s")], None),
            None,
        )
        .expect("an empty tape");
        assert_eq!((between.provider, between.count), (None, 0));
    }

    /// A quote standing across whole pages repeats its `ts_init` in each
    /// row: each page's cursor is the second after its last row's, so paging
    /// on reads every second once.
    #[test]
    fn a_tape_page_of_a_standing_quote_pages_on_by_its_rows_seconds() {
        let (_tmp, store) = store();
        let alpaca = taji_alpaca::provider();
        let key = ProductKey::tape(alpaca, DataProduct::Quotes, &spy()).expect("a class");
        let standing = quote(alpaca, AT).1;
        let rows: Vec<_> = (AT..AT + 20).map(|s| (s, standing.clone())).collect();
        store.keep(&key, &rows, AT + 20).expect("kept");
        store.settled().expect("landed");
        let (runtime, hub) = hub(&store);
        let (mut from, mut throughs, mut read) = (AT, Vec::new(), 0);
        // Bounded: a cursor that does not move on would page forever.
        for _ in 0..10 {
            let page = fetched(
                &runtime,
                &hub,
                &get(from, AT + 20, &[("tape", "1s")], Some(4)),
                None,
            )
            .expect("a page");
            read += page.count;
            if !page.clamped {
                break;
            }
            from = page.through_utc.expect("a clamped page's cursor");
            throughs.push(from);
        }
        assert_eq!(
            throughs,
            [AT + 3, AT + 6, AT + 9, AT + 12, AT + 15, AT + 18]
        );
        assert_eq!(read, 20);
    }

    /// Under `dry_run` the tape answers the same rows: nothing is priced.
    #[test]
    fn a_tape_span_under_dry_run_is_the_same_rows() {
        let (_tmp, store) = store();
        let alpaca = taji_alpaca::provider();
        kept(&store, alpaca, &[(AT, AT + 5)]);
        let (runtime, hub) = hub(&store);
        let g = get(AT, AT + 10, &[("tape", "1s")], None);
        let dry = Policy {
            dry_run: true,
            ..Policy::default()
        };
        let part = fetched_under(&runtime, &hub, &g, &dry).expect("the tape answers");
        let wet = fetched(&runtime, &hub, &g, None).expect("the tape answers");
        assert_eq!(
            (part.provider, part.source, part.cost_usd),
            (Some(alpaca), Source::Store, None)
        );
        assert_eq!(recorded(&part), Vec::from_iter(AT..AT + 5));
        assert_eq!(recorded(&part), recorded(&wet));
    }

    /// Nothing held is a part of no rows naming no provider.
    #[test]
    fn a_tape_span_holding_nothing_is_no_rows() {
        let (_tmp, store) = store();
        let (runtime, hub) = hub(&store);
        let part = fetched(
            &runtime,
            &hub,
            &get(AT, AT + 30, &[("tape", "1s")], None),
            None,
        )
        .expect("an empty tape");
        assert_eq!(
            (part.provider, part.source, part.count),
            (None, Source::Store, 0)
        );
        assert!(recorded(&part).is_empty());
    }

    /// Another width, or a word the tape cannot honour, is a bad ask.
    #[test]
    fn a_tape_of_another_width_or_word_is_a_bad_ask() {
        let (_tmp, store) = store();
        let (runtime, hub) = hub(&store);
        for (words, said) in [
            (vec![("tape", "5s")], "tape takes 1s alone: not 5s"),
            (
                vec![("tape", "1s"), ("fields", "bid")],
                "tape=1s takes no fields: the tape holds every hour its feed published",
            ),
        ] {
            let refused = fetched(&runtime, &hub, &get(AT, AT + 30, &words, None), None);
            assert!(
                matches!(&refused, Err(ReadError::BadAsk { reason }) if reason == said),
                "{refused:?}"
            );
        }
    }

    /// An hour of one symbol's tape at realistic width, a new quote, a full
    /// ten-level book and a second of prints each second: `tape_bytes` grows by
    /// each product's row text, printed per symbol-hour.
    #[test]
    fn a_symbol_hours_tape_text_is_measured() {
        use rust_decimal::Decimal;
        let (_tmp, store) = store();
        let alpaca = taji_alpaca::provider();
        let cents = |c: i64| Decimal::new(c, 2).to_string();
        let ns = |s: i64, off: i64| s * 1_000_000_000 - off;
        let quote = |s: i64| {
            let tick = QuoteTick {
                volume: None,
                day: None,
                symbol: "SPY".into(),
                class: InstrumentClass::Equity,
                provider: alpaca,
                bid_price: Some(Decimal::new(60_437 + s % 50, 2)),
                ask_price: Some(Decimal::new(60_438 + s % 50, 2)),
                bid_size: Some((300 + s % 900).into()),
                ask_size: Some((500 + s % 700).into()),
                ts_event: Some(ns(s, 412_337_118)),
                ts_init: ns(s, 411_902_664),
                delayed: Some(false),
                halted: None,
                session: None,
            };
            serde_json::to_string(&tick).expect("a tick")
        };
        let depth = |s: i64| {
            let rows: Vec<Value> = (["bid", "ask"].iter())
                .flat_map(|side| (0..10).map(move |level| (*side, level)))
                .map(|(side, level)| {
                    let sign = if side == "bid" { -1 } else { 1 };
                    json!([
                        side,
                        level,
                        cents(60_437 + s % 50 + sign * level),
                        (100 + (s * 7 + level * 131) % 4_900).to_string(),
                        1 + (s + level) % 20,
                    ])
                })
                .collect();
            json!({
                "ts_event": ns(s, 207_551_903).to_string(),
                "ts_init": ns(s, 207_118_420).to_string(),
                "rows": rows,
            })
            .to_string()
        };
        let trades = |s: i64| {
            json!({
                "n": 20 + s % 40,
                "open": cents(60_437 + s % 50),
                "high": cents(60_441 + s % 50),
                "low": cents(60_433 + s % 50),
                "close": cents(60_438 + s % 50),
                "volume": (8_000 + s % 9_000).to_string(),
                "buy": (4_100 + s % 4_000).to_string(),
                "sell": (3_900 + s % 5_000).to_string(),
            })
            .to_string()
        };
        let hour = (AT..AT + 3_600).collect::<Vec<_>>();
        let mut per_hour = Vec::new();
        for (product, row) in [
            (DataProduct::Quotes, &quote as &dyn Fn(i64) -> String),
            (DataProduct::Depth, &depth),
            (DataProduct::Trades, &trades),
        ] {
            let key = ProductKey::tape(alpaca, product, &spy()).expect("a class");
            let before = store.tape_bytes();
            let rows: Vec<_> = hour.iter().map(|&s| (s, row(s))).collect();
            let text: usize = rows.iter().map(|(_, row)| row.len()).sum();
            for minute in rows.chunks(60) {
                store.keep(&key, minute, minute[0].0 + 60).expect("kept");
            }
            store.settled().expect("landed");
            assert_eq!(store.tape_bytes() - before, text as u64, "{product:?}");
            per_hour.push(format!("{} {text}", product.wire()));
        }
        println!(
            "tape text bytes per symbol-hour: {}; the store on disk: {}",
            per_hour.join(", "),
            store.disk_bytes()
        );
    }
}
