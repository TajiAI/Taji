//! A provider series' rows, its tier's table ([`bars_table`]): `t` UTC seconds,
//! prices [`PRICE`], `trade_count` [`COUNT`], volumes `DECIMAL(38,10)` (a
//! coin's places and the largest share volume do not both fit an `i64`).

use std::path::Path;
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, Decimal128Array, Int64Array, RecordBatch};
use rust_decimal::Decimal;
use taji_brokerage::read::{dec_array, dec_at, dec_mantissa};
use taji_brokerage::traits::Raw;
use taji_brokerage::{InstrumentClass, Subject};
use taji_types::{OHLCV, Timeframe};

use super::Piece;
use super::db::{self, COUNT, PRICE};
use super::layout::{bars_table, dataset_id};
use super::ledger::Provenance;

/// A bars table's columns as [`bars_of`] reads them.
const COLUMNS: &str =
    "t, open, high, low, close, volume, vwap, trade_count, up_volume, down_volume";

/// `p`'s rows over `[from, to)` under `root` in the session it is read in
/// (`request.session`, [`Provenance::view`]): clipped to `held`, an equity's
/// minutes to that session's ([`super::cut`]), and aggregated from the base
/// tier, an intraday bar counted from that session's open
/// ([`crate::hub::session_opens`]), as history and the live fold count it.
/// The ledger is the truth: rows outside `held` stay invisible.
///
/// # Errors
/// DuckDB's words, or a provenance that is not a provider's.
pub fn read(
    root: &Path,
    p: &Provenance,
    timeframe: Timeframe,
    from: i64,
    to: i64,
    landed: &[Arc<Piece>],
) -> Result<Vec<OHLCV>, String> {
    Ok(bounded(root, p, timeframe, (from, to), None, true, landed)?.0)
}

/// `p`'s base rows over `[from, to)` in every session it holds: what a
/// merge writes back beside the minutes it fetched.
///
/// # Errors
/// As [`read`].
pub fn read_all(
    root: &Path,
    p: &Provenance,
    from: i64,
    to: i64,
    landed: &[Arc<Piece>],
) -> Result<Vec<OHLCV>, String> {
    let request = p
        .request()
        .ok_or("a registered dataset is read by read_table")?;
    let base = request.interval.timeframe();
    Ok(bounded(
        root,
        &p.clone().whole(),
        base,
        (from, to),
        None,
        false,
        landed,
    )?
    .0)
}

/// [`read`]'s first `limit + 1` rows, a page and the sign of the next: the
/// base tier read `ORDER BY t LIMIT`, never past what the page needs.
///
/// # Errors
/// As [`read`].
pub fn read_page(
    root: &Path,
    p: &Provenance,
    timeframe: Timeframe,
    from: i64,
    to: i64,
    limit: usize,
    landed: &[Arc<Piece>],
) -> Result<Vec<OHLCV>, String> {
    let (mut rows, _) = bounded(
        root,
        p,
        timeframe,
        (from, to),
        Some((Order::Head, limit + 1)),
        true,
        landed,
    )?;
    rows.truncate(limit + 1);
    Ok(rows)
}

/// [`read`]'s last `n` rows before `to`, off the base tier read
/// `ORDER BY t DESC LIMIT`, never from the series' start.
///
/// # Errors
/// As [`read`].
pub fn read_tail(
    root: &Path,
    p: &Provenance,
    timeframe: Timeframe,
    to: i64,
    n: usize,
    landed: &[Arc<Piece>],
) -> Result<Vec<OHLCV>, String> {
    let (mut rows, _) = bounded(
        root,
        p,
        timeframe,
        (i64::MIN, to),
        Some((Order::Tail, n)),
        true,
        landed,
    )?;
    rows.drain(..rows.len().saturating_sub(n));
    Ok(rows)
}

/// Whether [`parse`] reads `format`.
pub(super) fn parses(format: &str) -> bool {
    crate::hub::plugin::bars(format).is_some()
}

pub(crate) use taji_plugin::vendor::Pulled;

/// `item`'s bars in `pages` of `format`, as `pulled` asked them: a live read's and a replay's one parse.
///
/// # Errors
/// A format no parser reads, or a parser's words.
pub(in crate::hub) fn parse(
    format: &str,
    pages: &[bytes::Bytes],
    item: &Subject,
    pulled: Pulled,
) -> Result<Vec<OHLCV>, String> {
    match crate::hub::plugin::bars(format) {
        Some(parse) => parse(format, pages, item, pulled),
        None => Err(format!("no parser for {format}")),
    }
}

/// [`parse`] of a provider's answer.
///
/// # Errors
/// As [`parse`].
pub(in crate::hub) fn parse_raw(
    raw: &Raw,
    item: &Subject,
    pulled: Pulled,
) -> Result<Vec<OHLCV>, String> {
    parse(raw.format, &raw.pages, item, pulled)
}

/// `dataset`'s rows of `table` in `[from, to)` on `c`, a transaction's own view.
pub(super) fn rows_in(
    c: &duckdb::Connection,
    table: &str,
    dataset: i64,
    (from, to): (i64, i64),
) -> Result<Vec<OHLCV>, String> {
    let sql =
        format!("SELECT {COLUMNS} FROM {table} WHERE dataset = ? AND t >= ? AND t < ? ORDER BY t");
    let mut rows = Vec::new();
    for batch in &db::query(c, &sql, duckdb::params![dataset, from, to])? {
        rows.extend(bars_of(batch)?);
    }
    Ok(rows)
}

/// Which end of a span a bounded read keeps.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    Head,
    Tail,
}

/// `p`'s rows over `[from, to)` as [`read`] answers them, with `bound` the
/// `want` rows nearest its end: base rows are asked `LIMIT k`, `k` doubled
/// until the answer holds `want` whole bars or the span runs out. A bucket a
/// `LIMIT` cut is partial, so one more than `want` is asked where bars
/// aggregate, the one `from` falls inside left out
/// ([`crate::hub::whole_from`]). `cut` false keeps every minute held, any session. `landed`, the
/// reader's own pieces still queued, lie over the rows in the order queued; one
/// touching the span reads it whole, unbounded. The base rows read, beside.
fn bounded(
    root: &Path,
    p: &Provenance,
    timeframe: Timeframe,
    (from, to): (i64, i64),
    bound: Option<(Order, usize)>,
    cut: bool,
    landed: &[Arc<Piece>],
) -> Result<(Vec<OHLCV>, usize), String> {
    let request = p
        .request()
        .ok_or("a registered dataset is read by read_table")?;
    let held = p.held();
    let (Some(first), Some(last)) = (held.first(), held.last()) else {
        return Ok((Vec::new(), 0));
    };
    let (from, to) = (from.max(first.0), to.min(last.1));
    if to <= from {
        return Ok((Vec::new(), 0));
    }
    let base = request.interval.timeframe();
    let folds = timeframe != base;
    // One series holds every session fetched: an intraday bar is cut to the read's
    // session unless only spans of that session hold it (an extended fetch
    // upserts over regular spans).
    let spans = |own: bool| -> Vec<(i64, i64)> {
        p.sessions()
            .iter()
            .filter(|s| (s.0 == request.session) == own)
            .map(|&(_, from, to)| (from, to))
            .collect()
    };
    let (own, other) = (spans(true), spans(false));
    let inside = |spans: &[(i64, i64)], t: i64| spans.iter().any(|&(a, b)| (a..b).contains(&t));
    let minutes = cut
        && request.interval.is_intraday()
        && request.item.class() == Some(InstrumentClass::Equity)
        && p.sessions().iter().any(|s| s.0 != request.session);
    let per_bar = usize::try_from((timeframe.seconds() / base.seconds()).max(1)).unwrap_or(1);
    let touching = (landed.iter()).any(|w| w.replace || (w.piece.0 < to && from < w.piece.1));
    let mut k = bound
        .filter(|_| !touching)
        .map(|(_, want)| (want + 1) * per_bar);
    loop {
        let order = match bound {
            Some((Order::Tail, _)) => "DESC",
            _ => "ASC",
        };
        let limit = k.map_or_else(String::new, |k| format!(" LIMIT {k}"));
        let (id, table) = (dataset_id(&p.id), bars_table(request.interval));
        let mut rows = super::db::read(root, move |c| {
            let sql = format!(
                "SELECT {COLUMNS} FROM {table} \
                 WHERE dataset = ? AND t >= ? AND t < ? ORDER BY t {order}{limit}"
            );
            let mut rows = Vec::new();
            for batch in &super::db::query(c, &sql, duckdb::params![id, from, to])? {
                rows.extend(bars_of(batch)?);
            }
            Ok(rows)
        })
        .map_err(|e| format!("{}: {e}", p.id))?;
        let read = rows.len();
        #[cfg(test)]
        ROWS_READ.with(|n| n.set(n.get() + read));
        if bound.is_some_and(|(order, _)| order == Order::Tail) {
            rows.reverse();
        }
        if touching {
            for w in landed {
                rows.retain(|r| !(w.replace || (w.piece.0..w.piece.1).contains(&r.time)));
                rows.extend(
                    piece_bars(w)?
                        .into_iter()
                        .filter(|bar| (from..to).contains(&bar.time)),
                );
            }
            rows.sort_unstable_by_key(|bar| bar.time);
        }
        // An hour tier's rows count from their session's open, off the UTC grid.
        if !request.interval.is_hours() {
            taji_types::enforce_canonical(&mut rows, base, "store");
        }
        if minutes {
            let (mut kept, wider): (Vec<OHLCV>, Vec<OHLCV>) = rows
                .into_iter()
                .partition(|bar| inside(&own, bar.time) && !inside(&other, bar.time));
            kept.extend(super::cut(
                wider,
                &request.item.key(),
                InstrumentClass::Equity,
                request.session,
            ));
            kept.sort_unstable_by_key(|bar| bar.time);
            rows = kept;
            // Spans off the read's grid ([`super::ledger::one_grid`]) hold their
            // bars beside its own: only those starting on the read's are its.
            if request.interval.is_hours() {
                let key = request.item.key();
                rows.retain(|bar| {
                    crate::hub::bar_start(
                        &key,
                        InstrumentClass::Equity,
                        request.session,
                        bar.time,
                        base,
                    ) == bar.time
                });
            }
        }
        if folds && let Some(class) = request.item.class() {
            let on = (request.item.key(), class, request.session);
            rows = crate::hub::whole_from(&rows, from, timeframe, (&on.0, on.1, on.2));
        }
        rows.retain(|bar| {
            held.iter()
                .any(|&(start, end)| (start..end).contains(&bar.time))
        });
        let (Some((_, want)), Some(asked)) = (bound, k) else {
            return Ok((rows, read));
        };
        if read < asked || rows.len() >= want + usize::from(folds) {
            return Ok((rows, read));
        }
        k = Some(asked * 2);
    }
}

#[cfg(test)]
thread_local! {
    /// Base rows this thread's reads took off the store: what a bounded read
    /// is held to.
    pub static ROWS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `write`'s rows: its batch less the `dataset` column [`batch`] leads with.
fn piece_bars(write: &Piece) -> Result<Vec<OHLCV>, String> {
    let columns: Vec<usize> = (1..write.batch.num_columns()).collect();
    bars_of(&write.batch.project(&columns).map_err(|e| e.to_string())?)
}

/// A bars answer's rows: `t`, then `open`..`down_volume`.
fn bars_of(batch: &RecordBatch) -> Result<Vec<OHLCV>, String> {
    let column = |k: usize| {
        batch
            .column(k)
            .as_any()
            .downcast_ref::<Decimal128Array>()
            .ok_or_else(|| format!("bars column {k} is no decimal"))
    };
    let t = batch
        .column(0)
        .as_any()
        .downcast_ref::<Int64Array>()
        .ok_or("bars `t` is no integer")?;
    let (open, high, low, close, volume, vwap, trade_count, up_volume, down_volume) = (
        column(1)?,
        column(2)?,
        column(3)?,
        column(4)?,
        column(5)?,
        column(6)?,
        column(7)?,
        column(8)?,
        column(9)?,
    );
    (0..batch.num_rows())
        .map(|i| {
            let price = |c: &Decimal128Array| {
                dec_at(c, i).ok_or_else(|| format!("bar {} has a null price", t.value(i)))
            };
            Ok(OHLCV {
                time: t.value(i),
                open: price(open)?,
                high: price(high)?,
                low: price(low)?,
                close: price(close)?,
                volume: price(volume)?,
                vwap: dec_at(vwap, i),
                trade_count: dec_at(trade_count, i),
                up_volume: dec_at(up_volume, i),
                down_volume: dec_at(down_volume, i),
            })
        })
        .collect()
}

/// `bars` as `id`'s rows in its tier's table.
///
/// # Errors
/// The first bar a column cannot carry ([`unfit`]), named.
pub(super) fn batch(id: &str, bars: &[OHLCV]) -> Result<RecordBatch, String> {
    if let Some((bar, field)) = bars.iter().find_map(|b| unfit(b).map(|field| (b, field))) {
        return Err(format!(
            "{id}: bar {}'s {field} is no store figure",
            bar.time
        ));
    }
    let at = |width, f: fn(&OHLCV) -> Option<Decimal>| -> ArrayRef {
        Arc::new(db::column(bars.iter().map(f), width))
    };
    let wide =
        |f: fn(&OHLCV) -> Option<Decimal>| -> ArrayRef { Arc::new(dec_array(bars.iter().map(f))) };
    RecordBatch::try_from_iter([
        (
            "dataset",
            Arc::new(Int64Array::from(vec![dataset_id(id); bars.len()])) as ArrayRef,
        ),
        (
            "t",
            Arc::new(Int64Array::from_iter_values(bars.iter().map(|b| b.time))),
        ),
        ("open", at(PRICE, |b| Some(b.open))),
        ("high", at(PRICE, |b| Some(b.high))),
        ("low", at(PRICE, |b| Some(b.low))),
        ("close", at(PRICE, |b| Some(b.close))),
        ("volume", wide(|b| Some(b.volume))),
        ("vwap", at(PRICE, |b| b.vwap)),
        ("trade_count", at(COUNT, |b| b.trade_count)),
        ("up_volume", wide(|b| b.up_volume)),
        ("down_volume", wide(|b| b.down_volume)),
    ])
    .map_err(|e| e.to_string())
}

/// The first of `b`'s figures its column cannot carry exactly: a price or
/// `vwap` past [`PRICE`], `trade_count` past [`COUNT`]; a volume past
/// [`dec_mantissa`]'s range (a finer one rounds, as on the wire), or negative.
fn unfit(b: &OHLCV) -> Option<&'static str> {
    let past = |v: Option<Decimal>, width| v.is_some_and(|v| db::mantissa(v, width).is_none());
    let wide = |v: Option<Decimal>| v.is_some_and(|v| dec_mantissa(v).is_none());
    [
        ("open", past(Some(b.open), PRICE)),
        ("high", past(Some(b.high), PRICE)),
        ("low", past(Some(b.low), PRICE)),
        ("close", past(Some(b.close), PRICE)),
        ("volume", wide(Some(b.volume)) || b.volume < Decimal::ZERO),
        ("vwap", past(b.vwap, PRICE)),
        ("trade_count", past(b.trade_count, COUNT)),
        ("up_volume", wide(b.up_volume)),
        ("down_volume", wide(b.down_volume)),
    ]
    .into_iter()
    .find_map(|(field, past)| past.then_some(field))
}
