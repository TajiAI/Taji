//! A symbol's book folded to the changed levels of each bucket. `take` diffs whole frames
//! on the `depth` schema (a level absent from a frame is pulled); `close` hands back each
//! level changed since the last close with its last size and its peak, **the size standing
//! at the bucket's start included**, so [`roll`] of finer rows onto a coarser tier is exact:
//! a level's first row in a coarse bucket already holds the size it stood at when it opened.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

use arrow::array::{Array, Decimal128Array, Int64Array, StringArray};
use arrow::datatypes::DataType;
use arrow::record_batch::RecordBatch;
use taji_brokerage::read::DEC;

use super::codec::Delta;

struct Level {
    size: i128,
    count: Option<i64>,
    peak: i128,
    changed: bool,
    /// The last frame that stated it.
    generation: u64,
}

/// One book's levels, `(bid, price)` to its state since the last close.
#[derive(Default)]
pub struct Book {
    levels: HashMap<(bool, i128), Level>,
    generation: u64,
}

impl Book {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A whole-book frame on the `depth` schema: a level absent from it is pulled. `peak` is the frame's where stated, else `size`.
    pub fn take(&mut self, frame: &RecordBatch) -> Result<(), String> {
        let side = column::<StringArray>(frame, "side")?;
        let price = decimals(frame, "price")?;
        let size = decimals(frame, "size")?;
        let count = column::<Int64Array>(frame, "count")?;
        let peak = frame
            .column_by_name("peak")
            .map(|_| decimals(frame, "peak"))
            .transpose()?;
        self.generation += 1;
        let generation = self.generation;
        for i in 0..frame.num_rows() {
            let bid = match side.is_valid(i).then(|| side.value(i)) {
                Some("bid") => true,
                Some("ask") => false,
                _ => continue,
            };
            if !price.is_valid(i) || !size.is_valid(i) {
                continue;
            }
            let at = size.value(i);
            let stated = peak
                .filter(|p| p.is_valid(i))
                .map_or(at, |p| p.value(i).max(at));
            let count = count.is_valid(i).then(|| count.value(i));
            match self.levels.entry((bid, price.value(i))) {
                Entry::Occupied(mut level) => {
                    let level = level.get_mut();
                    if level.size != at || level.count != count || stated > level.peak {
                        level.changed = true;
                    }
                    level.size = at;
                    level.count = count;
                    level.peak = level.peak.max(stated);
                    level.generation = generation;
                }
                Entry::Vacant(level) => {
                    if stated > 0 {
                        level.insert(Level {
                            size: at,
                            count,
                            peak: stated,
                            changed: true,
                            generation,
                        });
                    }
                }
            }
        }
        for level in self.levels.values_mut() {
            if level.generation != generation && level.size != 0 {
                level.size = 0;
                level.changed = true;
            }
        }
        Ok(())
    }

    /// The levels changed since the last close, stamped `bucket_ms`; each kept level's `peak` then restarts at its `size`, a pulled one is dropped.
    pub fn close(&mut self, bucket_ms: i64) -> Vec<Delta> {
        let mut rows: Vec<Delta> = self
            .levels
            .iter()
            .filter(|(_, l)| l.changed)
            .map(|(&(bid, price), l)| Delta {
                ts_ms: bucket_ms,
                bid,
                price,
                size: l.size,
                peak: l.peak,
                count: l.count,
            })
            .collect();
        self.levels.retain(|_, l| l.size != 0);
        for level in self.levels.values_mut() {
            level.peak = level.size;
            level.changed = false;
        }
        rows.sort_unstable_by_key(|r| (r.bid, r.price));
        rows
    }

    /// Every standing level at `at_ms`, `peak` its size: a keyframe's rows.
    #[must_use]
    pub fn standing(&self, at_ms: i64) -> Vec<Delta> {
        let mut rows: Vec<Delta> = self
            .levels
            .iter()
            .filter(|(_, l)| l.size != 0)
            .map(|(&(bid, price), l)| Delta {
                ts_ms: at_ms,
                bid,
                price,
                size: l.size,
                peak: l.size,
                count: l.count,
            })
            .collect();
        rows.sort_unstable_by_key(|r| (r.bid, r.price));
        rows
    }

    /// A keyframe then deltas, to rebuild state.
    pub fn apply(&mut self, rows: &[Delta]) {
        for r in rows {
            if r.size == 0 {
                self.levels.remove(&(r.bid, r.price));
            } else {
                self.levels.insert(
                    (r.bid, r.price),
                    Level {
                        size: r.size,
                        count: r.count,
                        peak: r.size,
                        changed: false,
                        generation: self.generation,
                    },
                );
            }
        }
    }
}

fn column<'a, T: 'static>(frame: &'a RecordBatch, name: &str) -> Result<&'a T, String> {
    frame
        .column_by_name(name)
        .and_then(|c| c.as_any().downcast_ref())
        .ok_or_else(|| format!("depth frame: no {name} column of its type"))
}

/// A `Decimal128` column at the `depth` schema's scale, so its values are the mantissas kept.
fn decimals<'a>(frame: &'a RecordBatch, name: &str) -> Result<&'a Decimal128Array, String> {
    let c = column::<Decimal128Array>(frame, name)?;
    match c.data_type() {
        DataType::Decimal128(_, scale) if DataType::Decimal128(38, *scale) == DEC => Ok(c),
        other => Err(format!("depth frame: {name} is {other}, not {DEC}")),
    }
}

/// `rows` of a finer tier onto `tier_ms` buckets: per bucket and level, the last `size` and `count`, the max `peak`.
#[must_use]
pub fn roll(rows: &[Delta], tier_ms: i64) -> Vec<Delta> {
    let mut out: BTreeMap<(i64, bool, i128), (i64, Delta)> = BTreeMap::new();
    for r in rows {
        let bucket = r.ts_ms.div_euclid(tier_ms) * tier_ms;
        out.entry((bucket, r.bid, r.price))
            .and_modify(|(last, d)| {
                if r.ts_ms >= *last {
                    *last = r.ts_ms;
                    d.size = r.size;
                    d.count = r.count;
                }
                d.peak = d.peak.max(r.peak);
            })
            .or_insert_with(|| {
                (
                    r.ts_ms,
                    Delta {
                        ts_ms: bucket,
                        ..r.clone()
                    },
                )
            });
    }
    out.into_values().map(|(_, d)| d).collect()
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;
    use taji_brokerage::reference::depth::{Row, to_batch};

    use super::*;

    const UNIT: i128 = 10_000_000_000;

    /// A frame of `(bid, price, size)` levels in whole units; `peaks` states a `peak` column.
    fn frame(levels: &[(bool, i64, i64)], peaks: Option<&[i64]>) -> RecordBatch {
        let rows: Vec<Row> = levels
            .iter()
            .enumerate()
            .map(|(i, &(bid, price, size))| Row {
                symbol: "crypto:BTC/USD".into(),
                ts_event: 1,
                ts_init: 1,
                side: Some(if bid { "bid" } else { "ask" }.into()),
                level: i as i64,
                price: Some(Decimal::from(price)),
                size: Some(Decimal::from(size)),
                count: Some(1),
                peak: peaks.map(|p| Decimal::from(p[i])),
                ..Default::default()
            })
            .collect();
        to_batch(&rows).unwrap()
    }

    fn delta(ts_ms: i64, bid: bool, price: i64, size: i64, peak: i64) -> Delta {
        Delta {
            ts_ms,
            bid,
            price: i128::from(price) * UNIT,
            size: i128::from(size) * UNIT,
            peak: i128::from(peak) * UNIT,
            count: Some(1),
        }
    }

    /// Each close hands back the levels changed since the last, a pulled one
    /// once at size 0, each at its peak since then: the size it opened at, or
    /// the largest a frame stated. A keyframe then those rows rebuild the
    /// standing book.
    #[test]
    fn a_close_hands_back_each_changed_level_at_its_size_and_peak() {
        for (walk, frames, standing) in [
            (
                "resized, then pulled",
                vec![
                    (
                        &[(true, 100, 5), (false, 101, 7)][..],
                        None,
                        vec![delta(0, false, 101, 7, 7), delta(0, true, 100, 5, 5)],
                    ),
                    (
                        &[(true, 100, 3), (false, 101, 7)][..],
                        None,
                        vec![delta(100, true, 100, 3, 5)],
                    ),
                    (
                        &[(false, 101, 7)][..],
                        None,
                        vec![delta(200, true, 100, 0, 3)],
                    ),
                ],
                vec![delta(300, false, 101, 7, 7)],
            ),
            (
                "a stated peak",
                vec![
                    (&[(true, 100, 5)][..], None, vec![delta(0, true, 100, 5, 5)]),
                    (&[(true, 100, 5)][..], None, Vec::new()),
                    (
                        &[(true, 100, 5), (true, 99, 0)][..],
                        Some(&[9, 4][..]),
                        vec![delta(200, true, 99, 0, 4), delta(200, true, 100, 5, 9)],
                    ),
                ],
                vec![delta(300, true, 100, 5, 5)],
            ),
            (
                "one resized, one pulled, one new",
                vec![
                    (
                        &[(true, 100, 5), (true, 99, 2), (false, 101, 7)][..],
                        None,
                        vec![
                            delta(0, false, 101, 7, 7),
                            delta(0, true, 99, 2, 2),
                            delta(0, true, 100, 5, 5),
                        ],
                    ),
                    (
                        &[(true, 100, 3), (false, 101, 7), (false, 102, 1)][..],
                        None,
                        vec![
                            delta(100, false, 102, 1, 1),
                            delta(100, true, 99, 0, 2),
                            delta(100, true, 100, 3, 5),
                        ],
                    ),
                ],
                vec![
                    delta(300, false, 101, 7, 7),
                    delta(300, false, 102, 1, 1),
                    delta(300, true, 100, 3, 3),
                ],
            ),
        ] {
            let (mut book, mut rebuilt) = (Book::new(), Book::new());
            for (at, (levels, peaks, want)) in [0, 100, 200].into_iter().zip(frames) {
                book.take(&frame(levels, peaks)).unwrap();
                let rows = book.close(at);
                assert_eq!(rows, want, "{walk}: {at}");
                let key = book.standing(at);
                rebuilt.apply(if at == 0 { &key } else { &rows });
                assert_eq!(rebuilt.standing(at), key, "{walk}: rebuilt at {at}");
            }
            assert_eq!(book.close(300), Vec::new(), "{walk}");
            assert_eq!(book.standing(300), standing, "{walk}");
        }
    }

    /// Two seconds of frames every 50 ms: a level that only shrinks inside a second, one pulled
    /// and restated, one resized and back, one new then pulled inside a 100 ms bucket.
    fn frames() -> Vec<(i64, RecordBatch)> {
        (0..40)
            .map(|i| {
                let at = i * 50;
                let mut levels = vec![(false, 110, 4)];
                levels.push((true, 100, if at < 1_350 { 10 } else { 4 }));
                if !(600..800).contains(&at) {
                    levels.push((true, 99, 6));
                }
                levels.push((false, 111, if (1_100..1_200).contains(&at) { 9 } else { 2 }));
                if at == 1_500 {
                    levels.push((false, 112, 8));
                }
                (at, frame(&levels, None))
            })
            .collect()
    }

    fn folded(every_ms: i64) -> Vec<Delta> {
        let mut book = Book::new();
        let mut rows = Vec::new();
        let mut open = 0;
        for (at, frame) in frames() {
            while at >= open + every_ms {
                rows.extend(book.close(open));
                open += every_ms;
            }
            book.take(&frame).unwrap();
        }
        rows.extend(book.close(open));
        rows
    }

    #[test]
    fn roll_of_100ms_rows_equals_the_fold_at_1s_peak_included() {
        let fine = folded(100);
        let coarse = folded(1_000);
        assert_eq!(roll(&fine, 1_000), coarse);
        assert!(coarse.contains(&delta(1_000, true, 100, 4, 10)));
        assert!(coarse.contains(&delta(1_000, false, 112, 0, 8)));
        assert!(coarse.contains(&delta(1_000, false, 111, 2, 9)));
    }
}
