//! The order book the kernel shapes for every depth reader: `fold` sums one
//! book's orders by price onto rows of `ticks` ticks (`levels` best rows a side),
//! and a `Slice` holds one symbol's book over a time slice, framing its last
//! state at the close with each row's peak and the levels pulled on the way.

use std::collections::BTreeMap;

use arrow::array::{Array, BooleanArray, Decimal128Array, Int64Array, StringArray};
use arrow::record_batch::RecordBatch;
use rust_decimal::Decimal;
use taji_brokerage::Subject;
use taji_brokerage::read::dec_at;
use taji_brokerage::reference::depth::{Row as Out, to_batch};

use crate::instrument::tick_at;

/// A level a book states, a side and price kept (an order, or a row of orders).
struct Row {
    bid: bool,
    price: Decimal,
    size: Decimal,
    count: Option<i64>,
    ts_event: i64,
    ts_init: i64,
}

/// A row of the fold: a price's orders summed.
struct Lv {
    price: Decimal,
    size: Decimal,
    count: Option<i64>,
    ts_event: i64,
    ts_init: i64,
}

struct Folded {
    step: Decimal,
    bids: Vec<Lv>,
    asks: Vec<Lv>,
}

fn col<'a, T: 'static>(book: &'a RecordBatch, name: &str) -> Option<&'a T> {
    book.column_by_name(name)?.as_any().downcast_ref()
}

/// The book's symbol and its levels: a null side, price or size, or a size not over 0, is no level.
fn read(book: &RecordBatch) -> (Option<String>, Vec<Row>) {
    let cols = || {
        Some((
            col::<StringArray>(book, "symbol")?,
            col::<Int64Array>(book, "ts_event")?,
            col::<Int64Array>(book, "ts_init")?,
            col::<StringArray>(book, "side")?,
            col::<Decimal128Array>(book, "price")?,
            col::<Decimal128Array>(book, "size")?,
            col::<Int64Array>(book, "count")?,
        ))
    };
    let Some((symbol, ts_event, ts_init, side, price, size, count)) = cols() else {
        return (None, Vec::new());
    };
    let rows = (0..book.num_rows())
        .filter_map(|i| {
            let bid = match side.is_valid(i).then(|| side.value(i))? {
                "bid" => true,
                "ask" => false,
                _ => return None,
            };
            let size = dec_at(size, i).filter(|s| *s > Decimal::ZERO)?;
            Some(Row {
                bid,
                price: dec_at(price, i)?,
                size,
                count: count.is_valid(i).then(|| count.value(i)),
                ts_event: ts_event.value(i),
                ts_init: ts_init.value(i),
            })
        })
        .collect();
    let symbol = (book.num_rows() > 0).then(|| symbol.value(0).to_owned());
    (symbol, rows)
}

/// The grid a book's rows round to: the item's tick at the mid (the present
/// side's best), else a cent at 1 and over and four significant figures under.
fn grid(item: &Subject, rows: &[Row]) -> Option<Decimal> {
    let bid = rows.iter().filter(|r| r.bid).map(|r| r.price).max();
    let ask = rows.iter().filter(|r| !r.bid).map(|r| r.price).min();
    let at = match (bid, ask) {
        (Some(b), Some(a)) => (b + a) / Decimal::TWO,
        (one, other) => one.or(other)?,
    };
    Some(tick_at(item, at).unwrap_or_else(|| {
        let cent = Decimal::new(1, 2);
        if at >= Decimal::ONE || at <= Decimal::ZERO {
            return cent;
        }
        let mut place = Decimal::ONE;
        while place > at {
            place /= Decimal::TEN;
        }
        place / Decimal::ONE_THOUSAND
    }))
}

/// The row holding `price`: rounded to the grid, floored to `ticks` of it, a multiple of `step` from zero.
fn row_of(price: Decimal, grid: Decimal, ticks: u16, step: Decimal) -> Decimal {
    let tick = (price / grid + Decimal::new(5, 1)).floor();
    (tick / Decimal::from(ticks)).floor() * step
}

/// `rows` summed by row of `ticks` ticks, each side best first.
fn shape(item: &Subject, rows: &[Row], ticks: u16) -> Option<Folded> {
    let grid = grid(item, rows)?;
    let step = grid * Decimal::from(ticks);
    let mut sides = [BTreeMap::<Decimal, Lv>::new(), BTreeMap::new()];
    for r in rows {
        let at = row_of(r.price, grid, ticks, step);
        sides[usize::from(!r.bid)]
            .entry(at)
            .and_modify(|lv| {
                lv.size += r.size;
                lv.count = lv.count.zip(r.count).map(|(a, b)| a + b);
                lv.ts_event = lv.ts_event.max(r.ts_event);
                lv.ts_init = lv.ts_init.max(r.ts_init);
            })
            .or_insert(Lv {
                price: at,
                size: r.size,
                count: r.count,
                ts_event: r.ts_event,
                ts_init: r.ts_init,
            });
    }
    let [bids, asks] = sides;
    Some(Folded {
        step,
        bids: bids.into_values().rev().collect(),
        asks: asks.into_values().collect(),
    })
}

fn out(
    symbol: &str,
    bid: bool,
    level: usize,
    lv: &Lv,
    peak: Option<Decimal>,
    step: Decimal,
) -> Out {
    Out {
        symbol: symbol.to_owned(),
        ts_event: lv.ts_event,
        ts_init: lv.ts_init,
        side: Some(if bid { "bid" } else { "ask" }.to_owned()),
        level: i64::try_from(level).unwrap_or(i64::MAX),
        price: Some(lv.price),
        size: Some(lv.size),
        count: lv.count,
        peak,
        step: Some(step),
    }
}

fn batch(rows: &[Out]) -> RecordBatch {
    to_batch(rows).expect("a depth row keeps its keys")
}

/// `book` summed by row of `ticks` ticks, and cut to the `levels` best rows a side where given.
#[must_use]
pub fn fold(item: &Subject, book: &RecordBatch, ticks: u16, levels: Option<u16>) -> RecordBatch {
    let (symbol, rows) = read(book);
    let (Some(symbol), Some(folded)) = (symbol, shape(item, &rows, ticks)) else {
        return batch(&[]);
    };
    let keep = levels.map_or(usize::MAX, usize::from);
    let side = |bid: bool, lvs: &[Lv]| {
        lvs.iter()
            .take(keep)
            .enumerate()
            .map(|(level, lv)| out(&symbol, bid, level, lv, None, folded.step))
            .collect::<Vec<_>>()
    };
    let rows: Vec<Out> = [side(true, &folded.bids), side(false, &folded.asks)].concat();
    batch(&rows)
}

/// A row seen in the slice: the last book's `size` (0 once pulled), the largest `peak`.
struct Seen {
    size: Decimal,
    peak: Decimal,
    count: Option<i64>,
}

/// One symbol's book over a slice of time.
pub struct Slice {
    item: Subject,
    ticks: Option<u16>,
    levels: Option<u16>,
    symbol: Option<String>,
    step: Option<Decimal>,
    ts_event: i64,
    bids: BTreeMap<Decimal, Seen>,
    asks: BTreeMap<Decimal, Seen>,
    /// Without `ticks`: the last book, framed as sent.
    raw: Option<RecordBatch>,
    /// A book has come since the last frame.
    dirty: bool,
}

impl Slice {
    #[must_use]
    pub fn new(item: Subject, ticks: Option<u16>, levels: Option<u16>) -> Self {
        Self {
            item,
            ticks,
            levels,
            symbol: None,
            step: None,
            ts_event: 0,
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            raw: None,
            dirty: false,
        }
    }

    /// Fold `book` in as the slice's newest. A book on another grid than the
    /// slice's ends it: the slice, stamped at the book's receipt, and `book`
    /// opens the next.
    pub fn take(&mut self, book: &RecordBatch) -> Option<RecordBatch> {
        let Some(ticks) = self.ticks else {
            self.raw = Some(book.clone());
            self.dirty = true;
            return None;
        };
        let (symbol, rows) = read(book);
        self.symbol = self.symbol.take().or(symbol);
        let folded = shape(&self.item, &rows, ticks);
        let mut closed = None;
        if let Some(f) = &folded
            && self.step.is_some_and(|step| step != f.step)
        {
            if self.dirty {
                let at = rows.iter().map(|r| r.ts_init).max().unwrap_or_default();
                closed = Some(self.frame(at));
            }
            self.bids.clear();
            self.asks.clear();
        }
        if let Some(r) = rows.iter().map(|r| r.ts_event).max() {
            self.ts_event = r;
        }
        let (bids, asks) = folded
            .as_ref()
            .map_or((&[][..], &[][..]), |f| (&f.bids[..], &f.asks[..]));
        for (seen, lvs) in [(&mut self.bids, bids), (&mut self.asks, asks)] {
            seen.values_mut().for_each(|s| {
                s.size = Decimal::ZERO;
                s.count = None;
            });
            for lv in lvs {
                let s = seen.entry(lv.price).or_insert(Seen {
                    size: lv.size,
                    peak: lv.size,
                    count: lv.count,
                });
                s.size = lv.size;
                s.peak = s.peak.max(lv.size);
                s.count = lv.count;
            }
        }
        if let Some(f) = folded {
            self.step = Some(f.step);
        }
        self.dirty = true;
        closed
    }

    /// The slice's last state stamped at `close_ns`, then the next slice opens on it.
    pub fn close(&mut self, close_ns: i64) -> RecordBatch {
        let frame = self.frame(close_ns);
        self.bids.retain(|_, s| s.size > Decimal::ZERO);
        self.asks.retain(|_, s| s.size > Decimal::ZERO);
        for s in self.bids.values_mut().chain(self.asks.values_mut()) {
            s.peak = s.size;
        }
        self.dirty = false;
        frame
    }

    fn frame(&self, close_ns: i64) -> RecordBatch {
        if self.ticks.is_none() {
            return self
                .raw
                .as_ref()
                .map_or_else(|| batch(&[]), |raw| self.restamp(raw, close_ns));
        }
        let (Some(symbol), Some(step)) = (&self.symbol, self.step) else {
            return batch(&[]);
        };
        let mut rows = Vec::new();
        for (bid, seen) in [(true, &self.bids), (false, &self.asks)] {
            let best_first: Vec<(&Decimal, &Seen)> = if bid {
                seen.iter().rev().collect()
            } else {
                seen.iter().collect()
            };
            let (live, pulled): (Vec<_>, Vec<_>) = best_first
                .into_iter()
                .partition(|(_, s)| s.size > Decimal::ZERO);
            let keep = self.levels.map_or(usize::MAX, usize::from);
            let edge = self
                .levels
                .and_then(|n| live.get(usize::from(n).checked_sub(1)?))
                .map(|(price, _)| **price);
            let among = |price: &Decimal| {
                edge.is_none_or(|edge| if bid { *price >= edge } else { *price <= edge })
            };
            let rows_in = live
                .into_iter()
                .take(keep)
                .chain(pulled.into_iter().filter(|(price, _)| among(price)));
            for (level, (price, s)) in rows_in.enumerate() {
                let lv = Lv {
                    price: *price,
                    size: s.size,
                    count: s.count,
                    ts_event: self.ts_event,
                    ts_init: close_ns,
                };
                rows.push(out(symbol, bid, level, &lv, Some(s.peak), step));
            }
        }
        batch(&rows)
    }

    /// `raw` with its `ts_init` at the close, and each side cut to its first `levels` rows.
    fn restamp(&self, raw: &RecordBatch, close_ns: i64) -> RecordBatch {
        let mut cols = raw.columns().to_vec();
        if let Ok(i) = raw.schema().index_of("ts_init") {
            cols[i] = std::sync::Arc::new(Int64Array::from(vec![close_ns; raw.num_rows()]));
        }
        let stamped = RecordBatch::try_new(raw.schema(), cols).expect("the book's own columns");
        cut(&stamped, self.levels)
    }
}

/// `book` with each side cut to its first `levels` rows as sent; a row on neither `bid` nor
/// `ask` stays.
#[must_use]
pub fn cut(book: &RecordBatch, levels: Option<u16>) -> RecordBatch {
    let (Some(n), Some(side)) = (levels, col::<StringArray>(book, "side")) else {
        return book.clone();
    };
    let mut seen = [0usize; 2];
    let keep: BooleanArray = (0..side.len())
        .map(|i| {
            let at = match side.is_valid(i).then(|| side.value(i)) {
                Some("bid") => 0,
                Some("ask") => 1,
                _ => return Some(true),
            };
            seen[at] += 1;
            Some(seen[at] <= usize::from(n))
        })
        .collect();
    arrow::compute::filter_record_batch(book, &keep).expect("a mask of the book's rows")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn it(text: &str) -> Subject {
        text.parse().expect("an item")
    }

    /// A book of `(side, price, size, count)` at `at` for `symbol`.
    fn book(symbol: &str, at: i64, rows: &[(&str, &str, &str, Option<i64>)]) -> RecordBatch {
        let rows: Vec<Out> = rows
            .iter()
            .enumerate()
            .map(|(level, (side, price, size, count))| Out {
                symbol: symbol.into(),
                ts_event: at,
                ts_init: at,
                side: Some((*side).into()),
                level: i64::try_from(level).unwrap(),
                price: Some(d(price)),
                size: Some(d(size)),
                count: *count,
                ..Out::default()
            })
            .collect();
        to_batch(&rows).unwrap()
    }

    /// A frame's `(side, level, price, size, peak)` text, in frame order.
    fn read_frame(b: &RecordBatch) -> Vec<(String, i64, String, String, Option<String>)> {
        let text = |name: &str, i: usize| -> Option<String> {
            let c = col::<Decimal128Array>(b, name)?;
            dec_at(c, i).map(|v| v.to_string())
        };
        let side = col::<StringArray>(b, "side").unwrap();
        let level = col::<Int64Array>(b, "level").unwrap();
        (0..b.num_rows())
            .map(|i| {
                (
                    side.value(i).to_owned(),
                    level.value(i),
                    text("price", i).unwrap(),
                    text("size", i).unwrap(),
                    text("peak", i),
                )
            })
            .collect()
    }

    fn row(
        side: &str,
        level: i64,
        price: &str,
        size: &str,
        peak: Option<&str>,
    ) -> (String, i64, String, String, Option<String>) {
        (
            side.into(),
            level,
            price.into(),
            size.into(),
            peak.map(Into::into),
        )
    }

    #[test]
    fn the_fold_floors_to_multiples_of_step_from_zero_and_sums_orders() {
        // ES at 0.25 a tick, 4 ticks a row: 1.00-point rows from zero.
        let es = it("future:ESZ26");
        let b = book(
            "ESZ26",
            10,
            &[
                ("bid", "5000.25", "3", Some(1)),
                ("bid", "5000.00", "2", Some(2)),
                ("bid", "4999.75", "4", None),
                ("ask", "5000.50", "5", Some(1)),
                ("ask", "5001.25", "6", Some(2)),
                ("ask", "5001.00", "7", Some(3)),
                ("ask", "5001.50", "0", None),
                ("ask", "5002.00", "1", None),
            ],
        );
        let folded = fold(&es, &b, 4, None);
        let rows = read_frame(&folded);
        assert_eq!(
            rows,
            vec![
                // 5000.25 and 5000.00 share the 5000.00 row; 4999.75 floors to 4999.00.
                row("bid", 0, "5000", "5", None),
                row("bid", 1, "4999", "4", None),
                // The ask 5000.50 floors below itself, to the best ask's 5000.00 row.
                row("ask", 0, "5000", "5", None),
                row("ask", 1, "5001", "13", None),
                row("ask", 2, "5002", "1", None),
            ]
        );
        let step = col::<Decimal128Array>(&folded, "step").unwrap();
        assert_eq!(dec_at(step, 0), Some(d("1")));
        // The merged row's count states a sum only where every order stated one.
        let count = col::<Int64Array>(&folded, "count").unwrap();
        assert_eq!(count.value(0), 3);
        assert!(count.is_null(1), "4999.75 states none");
        assert_eq!(count.value(3), 5, "5001.25 and 5001.00 states 2 and 3");
    }

    #[test]
    fn levels_keeps_the_n_best_live_rows_a_side() {
        let es = it("future:ESZ26");
        let b = book(
            "ESZ26",
            10,
            &[
                ("bid", "5000.00", "1", None),
                ("bid", "4999.00", "2", None),
                ("bid", "4998.00", "3", None),
                ("ask", "5000.25", "1", None),
                ("ask", "5001.25", "2", None),
                ("ask", "5002.25", "3", None),
            ],
        );
        let rows = read_frame(&fold(&es, &b, 4, Some(2)));
        assert_eq!(rows.iter().filter(|r| r.0 == "bid").count(), 2);
        assert_eq!(rows.iter().filter(|r| r.0 == "ask").count(), 2);
        assert_eq!(rows[0].2, "5000");
        assert_eq!(rows[1].2, "4999");
    }

    #[test]
    fn a_book_without_a_tick_folds_on_the_fallback_grid() {
        // A coin at 60000: a cent grid; at 0.5, four figures under: 0.1 / 1000.
        let btc = it("crypto:BTC/USD");
        let b = book(
            "BTC/USD",
            10,
            &[
                ("bid", "60000.004", "1", None),
                ("ask", "60000.016", "2", None),
            ],
        );
        let rows = read_frame(&fold(&btc, &b, 1, None));
        assert_eq!(
            rows,
            vec![
                row("bid", 0, "60000", "1", None),
                row("ask", 0, "60000.02", "2", None)
            ]
        );
        let coin = book("X/USD", 10, &[("bid", "0.50001", "1", None)]);
        let rows = read_frame(&fold(&it("crypto:X/USD"), &coin, 10, None));
        assert_eq!(rows, vec![row("bid", 0, "0.5", "1", None)]);
    }

    #[test]
    fn a_pulled_level_is_a_zero_row_with_its_peak_after_the_live_rows() {
        let es = it("future:ESZ26");
        let mut slice = Slice::new(es, Some(1), None);
        let mid_slice = [
            ("bid", "5000.00", "4", None),
            ("bid", "4999.75", "9", None),
            ("ask", "5000.25", "2", None),
        ];
        assert!(slice.take(&book("ESZ26", 10, &mid_slice)).is_none());
        // 4999.75 is pulled, 5000.00 grows then shrinks, 5000.50 appears.
        let grown = [("bid", "5000.00", "7", None), ("ask", "5000.25", "2", None)];
        assert!(slice.take(&book("ESZ26", 20, &grown)).is_none());
        let last = [
            ("bid", "5000.00", "3", None),
            ("ask", "5000.25", "1", None),
            ("ask", "5000.50", "6", None),
        ];
        assert!(slice.take(&book("ESZ26", 30, &last)).is_none());
        let frame = slice.close(1_000);
        assert_eq!(
            read_frame(&frame),
            vec![
                row("bid", 0, "5000", "3", Some("7")),
                row("bid", 1, "4999.75", "0", Some("9")),
                row("ask", 0, "5000.25", "1", Some("2")),
                row("ask", 1, "5000.5", "6", Some("6")),
            ]
        );
        assert!(
            read_frame(&frame)
                .iter()
                .all(|r| r.4.as_deref().map(d) >= Some(d(&r.3))),
            "peak >= size"
        );
        let stamped = col::<Int64Array>(&frame, "ts_init").unwrap();
        assert!((0..4).all(|i| stamped.value(i) == 1_000));
        let event = col::<Int64Array>(&frame, "ts_event").unwrap();
        assert!((0..4).all(|i| event.value(i) == 30));
    }

    #[test]
    fn an_unchanged_slice_frames_again_and_peaks_reset_at_the_close() {
        let mut slice = Slice::new(it("future:ESZ26"), Some(1), None);
        slice.take(&book("ESZ26", 10, &[("bid", "5000.00", "9", None)]));
        slice.take(&book("ESZ26", 20, &[("bid", "5000.00", "2", None)]));
        let first = read_frame(&slice.close(100));
        assert_eq!(first, vec![row("bid", 0, "5000", "2", Some("9"))]);
        let second = read_frame(&slice.close(200));
        assert_eq!(
            second,
            vec![row("bid", 0, "5000", "2", Some("2"))],
            "no row is not recorded: the state again, its peak reset"
        );
    }

    #[test]
    fn an_empty_book_pulls_every_row_and_an_unseen_slice_frames_none() {
        let mut slice = Slice::new(it("future:ESZ26"), Some(1), None);
        assert_eq!(slice.close(100).num_rows(), 0);
        slice.take(&book("ESZ26", 10, &[("bid", "5000.00", "2", None)]));
        slice.take(&book("ESZ26", 20, &[]));
        assert_eq!(
            read_frame(&slice.close(100)),
            vec![row("bid", 0, "5000", "0", Some("2"))]
        );
        assert_eq!(
            slice.close(200).num_rows(),
            0,
            "a pulled row is gone after its frame"
        );
    }

    #[test]
    fn a_grid_change_closes_the_slice() {
        let mut slice = Slice::new(it("equity:AAPL"), Some(1), None);
        let before = book(
            "AAPL",
            10,
            &[("bid", "200.00", "5", None), ("ask", "200.02", "5", None)],
        );
        assert!(slice.take(&before).is_none());
        // Same grid: stays in the slice.
        let again = book(
            "AAPL",
            20,
            &[("bid", "200.01", "6", None), ("ask", "200.02", "5", None)],
        );
        assert!(slice.take(&again).is_none());
        // A mid under a dollar is another rung of the ladder.
        let after = book(
            "AAPL",
            30,
            &[("bid", "0.50", "7", None), ("ask", "0.5002", "7", None)],
        );
        let closed = slice.take(&after).expect("the grid changed");
        assert_eq!(
            read_frame(&closed),
            vec![
                row("bid", 0, "200.01", "6", Some("6")),
                row("bid", 1, "200", "0", Some("5")),
                row("ask", 0, "200.02", "5", Some("5")),
            ]
        );
        let stamped = col::<Int64Array>(&closed, "ts_init").unwrap();
        assert_eq!(stamped.value(0), 30, "stamped at the new book's receipt");
        let next = read_frame(&slice.close(100));
        assert_eq!(next.len(), 2, "the new book opens the next slice alone");
        assert!(next.iter().all(|r| r.4.as_deref() == Some(r.3.as_str())));
    }

    #[test]
    fn a_grid_change_after_a_frame_with_no_book_since_closes_nothing() {
        let mut slice = Slice::new(it("equity:AAPL"), Some(1), None);
        slice.take(&book("AAPL", 10, &[("bid", "200.00", "5", None)]));
        slice.close(100);
        assert!(
            slice
                .take(&book("AAPL", 110, &[("bid", "0.50", "7", None)]))
                .is_none()
        );
        assert_eq!(
            read_frame(&slice.close(200)),
            vec![row("bid", 0, "0.5", "7", Some("7"))]
        );
    }

    #[test]
    fn levels_keeps_n_live_rows_a_side_and_the_pulled_rows_priced_among_them() {
        let mut slice = Slice::new(it("future:ESZ26"), Some(1), Some(2));
        let start = [
            ("bid", "5000.00", "1", None),
            ("bid", "4999.75", "1", None),
            ("bid", "4999.50", "1", None),
            ("bid", "4990.00", "8", None),
            ("ask", "5000.25", "1", None),
        ];
        slice.take(&book("ESZ26", 10, &start));
        // 4999.75 and 4990.00 are pulled; the best live bids are 5000.00 and 4999.50, the pulled bid
        // among them is 4999.75 and 4990.00 is below the worst kept.
        let last = [
            ("bid", "5000.00", "2", None),
            ("bid", "4999.50", "3", None),
            ("bid", "4999.25", "4", None),
            ("ask", "5000.25", "1", None),
        ];
        slice.take(&book("ESZ26", 20, &last));
        let rows = read_frame(&slice.close(100));
        assert_eq!(
            rows,
            vec![
                row("bid", 0, "5000", "2", Some("2")),
                row("bid", 1, "4999.5", "3", Some("3")),
                row("bid", 2, "4999.75", "0", Some("1")),
                row("ask", 0, "5000.25", "1", Some("1")),
            ]
        );
    }

    #[test]
    fn without_ticks_a_slice_frames_the_last_book_as_sent_at_the_close() {
        let mut slice = Slice::new(it("future:ESZ26"), None, Some(1));
        let a = book(
            "ESZ26",
            10,
            &[("bid", "5000.00", "1", None), ("bid", "4999.75", "1", None)],
        );
        let b = book(
            "ESZ26",
            20,
            &[
                ("bid", "5000.00", "2", None),
                ("bid", "4999.75", "3", None),
                ("ask", "5000.25", "4", None),
            ],
        );
        assert!(slice.take(&a).is_none());
        assert!(slice.take(&b).is_none());
        let frame = slice.close(77);
        assert_eq!(
            read_frame(&frame),
            vec![
                row("bid", 0, "5000", "2", None),
                row("ask", 2, "5000.25", "4", None)
            ]
        );
        let stamped = col::<Int64Array>(&frame, "ts_init").unwrap();
        assert!((0..2).all(|i| stamped.value(i) == 77));
        assert_eq!(
            slice.close(88).num_rows(),
            2,
            "a static book frames each slice"
        );
    }
}
