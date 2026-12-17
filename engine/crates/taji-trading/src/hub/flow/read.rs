//! A dataset's history read back: [`frames`] one book frame per `width_ms` bucket, from the
//! coarsest tier dividing the width (the rest of an open hour or day from the next finer
//! window level's), each run's state from its nearest usable keyframe; [`prints`] each print.

use std::collections::{BTreeMap, HashMap};

use rust_decimal::Decimal;
use taji_brokerage::reference::depth;
use taji_brokerage::{ProviderId, Subject};

use super::codec::{Body, Delta, Print};
use super::db::{Flow, Span};
use super::{KEY_EVERY_MS, TIERS_MS, window_ms};

/// A frames read of `dataset`: buckets `width_ms` wide closing in `(from_ms, to_ms]`, `levels` rows a
/// side, each row of `fold`'s ticks of the item's grid where given, else a level; `until_ms`, where
/// given, the last close a frame is built for, `spans` still cut to `to_ms`.
#[derive(Clone, Debug)]
pub struct Ask {
    pub dataset: i64,
    pub from_ms: i64,
    pub to_ms: i64,
    pub until_ms: Option<i64>,
    pub width_ms: i64,
    pub levels: u16,
    pub fold: Option<(Subject, u16)>,
    pub pin: Option<ProviderId>,
}

/// The tiers `width_ms` is read at: the coarsest of [`TIERS_MS`] dividing it, then for an open
/// window's tail the coarsest dividing it of each finer window level, down to the minute's.
fn tiers(width_ms: i64) -> Result<Vec<i64>, String> {
    let dividing = |t: &&i64| width_ms > 0 && width_ms % **t == 0;
    let mut out = vec![
        *TIERS_MS
            .iter()
            .rev()
            .find(dividing)
            .ok_or_else(|| format!("no tier divides a width of {width_ms} ms"))?,
    ];
    while let Some(finer) = TIERS_MS
        .iter()
        .rev()
        .filter(|t| window_ms(**t) < window_ms(out[out.len() - 1]))
        .find(dividing)
    {
        out.push(*finer);
    }
    Ok(out)
}

/// One frame per `width_ms` bucket closing in `(from, to]` inside a covered run.
///
/// A bucket meeting two runs is the later run's. `spans` are the runs met, cut to `[from, to)`.
///
/// # Errors
/// A width no tier divides, a body that does not decode, or the store's words.
pub fn frames(
    flow: &Flow,
    ask: &Ask,
    symbol: &str,
) -> Result<(Vec<depth::Row>, Vec<Span>), String> {
    let w = ask.width_ms;
    let tiers = tiers(w)?;
    let first = ask.from_ms.div_euclid(w) * w + w;
    let runs: Vec<Span> = flow
        .covered(ask.dataset, first - w, ask.to_ms)?
        .into_iter()
        .filter(|s| ask.pin.is_none_or(|p| s.provider == p))
        .collect();
    let mut out = Vec::new();
    for (i, run) in runs.iter().enumerate() {
        let lo = ask.from_ms.max(run.from_ms).div_euclid(w) * w + w;
        let hi = [
            Some(ask.to_ms),
            ask.until_ms,
            runs.get(i + 1).map(|n| n.from_ms),
            Some(run.to_ms + w - 1),
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(ask.to_ms)
        .div_euclid(w)
            * w;
        if lo <= hi {
            out.extend(run_frames(flow, ask, run, &tiers, lo, hi, symbol)?);
        }
    }
    let spans = runs
        .into_iter()
        .filter_map(|s| {
            let cut = Span {
                from_ms: s.from_ms.max(ask.from_ms),
                to_ms: s.to_ms.min(ask.to_ms),
                ..s
            };
            (cut.from_ms < cut.to_ms).then_some(cut)
        })
        .collect();
    Ok((out, spans))
}

/// A book's standing levels a side, price to size and count.
#[derive(Default)]
struct Standing {
    bids: BTreeMap<i128, (i128, Option<i64>)>,
    asks: BTreeMap<i128, (i128, Option<i64>)>,
}

impl Standing {
    fn set(&mut self, bid: bool, price: i128, size: i128, count: Option<i64>) {
        let side = if bid { &mut self.bids } else { &mut self.asks };
        if size == 0 {
            side.remove(&price);
        } else {
            side.insert(price, (size, count));
        }
    }
}

/// `run`'s frames closing from `lo` to `hi`: its state at the first bucket's start from the
/// newest keyframe there that sits on a `tiers[0]` boundary or that no read segment straddles
/// (the run's start), then its rows (each changed level's last size and count, largest peak) a bucket at a time.
fn run_frames(
    flow: &Flow,
    ask: &Ask,
    run: &Span,
    tiers: &[i64],
    lo: i64,
    hi: i64,
    symbol: &str,
) -> Result<Vec<depth::Row>, String> {
    let (w, tier) = (ask.width_ms, tiers[0]);
    let first = lo - w;
    let state_at = first.max(run.from_ms);
    let every = tier.max(KEY_EVERY_MS);
    let lookback = state_at.div_euclid(every) * every;
    let same =
        |s: &Span| s.origin == run.origin && s.provider == run.provider && s.from_ms < run.to_ms;

    // Each row with its segment's start: a coarse tier up to where it ends, then the tail.
    let mut rows: Vec<(i64, Delta)> = Vec::new();
    let mut read: Vec<Span> = Vec::new();
    let mut at = lookback;
    for &t in tiers {
        let mut end = at;
        for (span, body) in flow.segments(ask.dataset, t, at, hi, Some(run.provider))? {
            if !same(&span) || (t != tier && span.from_ms < at) {
                continue;
            }
            let Body::Book(deltas) = body else {
                return Err(format!("tier {t} holds no book rows"));
            };
            end = end.max(span.to_ms);
            rows.extend(deltas.into_iter().map(|d| (span.from_ms, d)));
            read.push(span);
        }
        at = end;
    }

    let keys = flow.segments(ask.dataset, 0, lookback, state_at + 1, Some(run.provider))?;
    let straddled = |k: i64| read.iter().any(|s| s.from_ms < k && k < s.to_ms);
    let key = keys
        .into_iter()
        .rev()
        .find(|(s, _)| same(s) && (s.from_ms % tier == 0 || !straddled(s.from_ms)));
    let mut book = Standing::default();
    let since = match key {
        Some((span, Body::Key(levels))) => {
            for d in levels {
                book.set(d.bid, d.price, d.size, d.count);
            }
            span.from_ms
        }
        _ => {
            log::warn!(
                "flow: no keyframe for {} at {state_at} in dataset {}",
                run.provider.wire(),
                ask.dataset
            );
            lookback
        }
    };
    // A row at or after the keyframe, or of a segment begun at or after it, holds only what followed it.
    let mut rows = rows
        .into_iter()
        .filter(|(from, d)| d.ts_ms >= since || *from >= since)
        .map(|(_, d)| d)
        .peekable();
    while let Some(d) = rows.next_if(|d| d.ts_ms < first) {
        book.set(d.bid, d.price, d.size, d.count);
    }

    let mut out = Vec::new();
    let mut close = lo;
    while close <= hi {
        let mut seen: HashMap<(bool, i128), (i128, Option<i64>, i128)> = HashMap::new();
        while let Some(d) = rows.next_if(|d| d.ts_ms < close) {
            let level = seen
                .entry((d.bid, d.price))
                .or_insert((d.size, d.count, d.peak));
            *level = (d.size, d.count, level.2.max(d.peak));
        }
        for (&(bid, price), &(size, count, _)) in &seen {
            book.set(bid, price, size, count);
        }
        frame(&book, &seen, ask, close, symbol, &mut out)?;
        close += w;
    }
    Ok(out)
}

/// The frame closing at `close_ms`, the live sliced frame's shape: each side's best `levels`
/// (with `fold`, every level of its best `levels` rows), `peak` the bucket's where `seen` else
/// its size, then each level emptied in the bucket at or inside the last kept row, `size` 0
/// with its peak.
fn frame(
    book: &Standing,
    seen: &HashMap<(bool, i128), (i128, Option<i64>, i128)>,
    ask: &Ask,
    close_ms: i64,
    symbol: &str,
    out: &mut Vec<depth::Row>,
) -> Result<(), String> {
    let at = close_ms * 1_000_000;
    let dec = |m: i128| {
        Decimal::try_from_i128_with_scale(m, 10).map_err(|e| format!("flow: {m}e-10: {e}"))
    };
    let n = usize::from(ask.levels);
    // The grid and row width a level's row is of: with no fold, a level is its own row.
    let fold = match &ask.fold {
        None => None,
        Some((item, ticks)) => {
            let bid = book.bids.keys().next_back().copied();
            let mid = match (bid, book.asks.keys().next().copied()) {
                (Some(b), Some(a)) => (dec(b)? + dec(a)?) / Decimal::TWO,
                (Some(one), None) | (None, Some(one)) => dec(one)?,
                (None, None) => Decimal::ZERO,
            };
            let grid = crate::depth::grid_at(item, mid);
            Some((grid, *ticks, grid * Decimal::from(*ticks)))
        }
    };
    let row = |p: i128| -> Result<Decimal, String> {
        let price = dec(p)?;
        Ok(fold.map_or(price, |(grid, ticks, step)| {
            crate::depth::row_of(price, grid, ticks, step)
        }))
    };
    for bid in [true, false] {
        let side = if bid { &book.bids } else { &book.asks };
        let mut levels = side.iter();
        let mut best_first = || {
            if bid {
                levels.next_back()
            } else {
                levels.next()
            }
        };
        let mut live: Vec<(i128, i128, Option<i64>)> = Vec::new();
        let (mut rows, mut last) = (0, None);
        while let Some((p, (s, c))) = best_first() {
            let r = row(*p)?;
            if last != Some(r) {
                if rows == n {
                    break;
                }
                rows += 1;
                last = Some(r);
            }
            live.push((*p, *s, *c));
        }
        let edge = last.filter(|_| n > 0 && rows == n);
        let mut pulled: Vec<(i128, i128)> = Vec::new();
        for ((b, p), (size, _, peak)) in seen {
            if *b != bid || *size != 0 {
                continue;
            }
            let among = match edge {
                None => true,
                Some(e) => {
                    let r = row(*p)?;
                    if bid { r >= e } else { r <= e }
                }
            };
            if among {
                pulled.push((*p, *peak));
            }
        }
        pulled.sort_unstable_by_key(|(p, _)| if bid { -*p } else { *p });
        let kept = live.into_iter().map(|(price, size, count)| {
            let peak = seen.get(&(bid, price)).map_or(size, |s| s.2);
            (price, size, count, peak)
        });
        let emptied = pulled
            .into_iter()
            .map(|(price, peak)| (price, 0, None, peak));
        for (level, (price, size, count, peak)) in kept.chain(emptied).enumerate() {
            out.push(depth::Row {
                symbol: symbol.to_owned(),
                ts_event: at,
                ts_init: at,
                side: Some(if bid { "bid" } else { "ask" }.to_owned()),
                level: i64::try_from(level).unwrap_or(i64::MAX),
                price: Some(dec(price)?),
                size: Some(dec(size)?),
                count,
                peak: Some(dec(peak)?),
                ..Default::default()
            });
        }
    }
    Ok(())
}

/// Each print received in `[from_ms, to_ms)`, in order, and the runs read, cut to `[from, to)`.
///
/// # Errors
/// A body that does not decode, or the store's words.
pub fn prints(
    flow: &Flow,
    dataset: i64,
    from_ms: i64,
    to_ms: i64,
    pin: Option<ProviderId>,
) -> Result<(Vec<Print>, Vec<Span>), String> {
    let (from_ns, to_ns) = (
        from_ms.saturating_mul(1_000_000),
        to_ms.saturating_mul(1_000_000),
    );
    let mut out = Vec::new();
    for (_, body) in flow.segments(dataset, 0, from_ms, to_ms, pin)? {
        let Body::Prints(prints) = body else {
            return Err(format!("dataset {dataset} holds no prints"));
        };
        out.extend(
            prints
                .into_iter()
                .filter(|p| (from_ns..to_ns).contains(&p.ts_init)),
        );
    }
    let spans = flow
        .covered(dataset, from_ms, to_ms)?
        .into_iter()
        .filter(|s| pin.is_none_or(|p| s.provider == p))
        .collect();
    Ok((out, spans))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::sync::LazyLock;

    use arrow::record_batch::RecordBatch;
    use rust_decimal::Decimal;
    use taji_brokerage::DataProduct;
    use taji_brokerage::read::parse_item;

    use super::super::KEY_EVERY_MS;
    use super::super::codec::{Body, Delta};
    use super::super::db::tests::{T0, provider, recorded};
    use super::super::db::{Origin, Run, Segment};
    use super::super::fold::{Book, roll};
    use super::*;

    const MIN: i64 = 60_000;
    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 86_400_000;
    pub(crate) const SYMBOL: &str = "crypto:BTC/USD";
    pub(crate) const LEVELS: u16 = 3;

    /// A whole book: `(bid, price)` to size, every size above 0.
    pub(crate) type Levels = BTreeMap<(bool, i64), i64>;

    /// A run watched over `[start, end)` and the frames it took.
    pub(crate) struct Watched {
        pub(crate) provider: ProviderId,
        pub(crate) start: i64,
        pub(crate) end: i64,
        pub(crate) frames: Vec<(i64, Levels)>,
    }

    fn mix(a: i64, b: i64) -> i64 {
        let x = (a as u64 ^ (b as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
            .wrapping_mul(0xBF58_476D_1CE4_E5B9);
        ((x ^ (x >> 31)) % 1_000) as i64
    }

    /// Five bids (95 to 99) and five asks (101 to 105): the best of each side moves every
    /// frame, the rest every ~5 s; a size of 0 is a level absent.
    fn book_at(t: i64) -> Levels {
        (95..=105)
            .filter(|p| *p != 100)
            .filter_map(|p| {
                let best = p == 99 || p == 101;
                let size = mix(if best { t } else { t / 5_000 }, p) % 9;
                (size > 0).then_some(((p < 100, p), size))
            })
            .collect()
    }

    /// Frames every 1.9 s from `start`, every fourth with a second 40 ms after it.
    pub(crate) fn watched(provider: &str, start: i64, end: i64) -> Watched {
        let mut frames = Vec::new();
        let mut t = start;
        let mut k = 0;
        while t < end {
            frames.push((t, book_at(t)));
            if k % 4 == 0 && t + 40 < end {
                frames.push((t + 40, book_at(t + 40)));
            }
            k += 1;
            t += 1_900;
        }
        Watched {
            provider: super::super::db::tests::provider(provider),
            start,
            end,
            frames,
        }
    }

    fn batch(levels: &Levels) -> RecordBatch {
        let rows: Vec<depth::Row> = levels
            .iter()
            .map(|(&(bid, price), &size)| depth::Row {
                symbol: SYMBOL.into(),
                ts_event: 1,
                ts_init: 1,
                side: Some(if bid { "bid" } else { "ask" }.into()),
                price: Some(Decimal::from(price)),
                size: Some(Decimal::from(size)),
                count: Some(size % 3 + 1),
                ..Default::default()
            })
            .collect();
        depth::to_batch(&rows).unwrap()
    }

    /// `w` sealed as the recorder seals it: by the minute, its 100 ms rows, their 1 s and 15 s
    /// rolls, and a keyframe at the run's start and each `KEY_EVERY_MS` minute; `key` stands in
    /// for the run's first keyframe where given.
    pub(crate) fn seal(flow: &Flow, ds: i64, w: &Watched, key: Option<Vec<Delta>>) {
        let run = Run {
            provider: w.provider,
            origin: Origin::Recorded,
            pull: None,
        };
        let mut book = Book::new();
        let mut next = 0;
        let mut m = w.start.div_euclid(MIN) * MIN;
        let mut key = Some(key.unwrap_or_default());
        while m < w.end {
            let (from, to) = (m.max(w.start), (m + MIN).min(w.end));
            let mut segments = Vec::new();
            if let Some(rows) = key.take() {
                segments.push(Segment {
                    tier_ms: 0,
                    from_ms: from,
                    to_ms: from,
                    body: Body::Key(rows),
                });
            } else if from % KEY_EVERY_MS == 0 {
                segments.push(Segment {
                    tier_ms: 0,
                    from_ms: from,
                    to_ms: from,
                    body: Body::Key(book.standing(from)),
                });
            }
            let mut rows = Vec::new();
            let mut b = from.div_euclid(100) * 100;
            while b < to {
                let mut took = false;
                while next < w.frames.len() && w.frames[next].0 < b + 100 {
                    book.take(&batch(&w.frames[next].1)).unwrap();
                    next += 1;
                    took = true;
                }
                if took {
                    rows.extend(book.close(b));
                }
                b += 100;
            }
            for (tier_ms, body) in [
                (100, rows.clone()),
                (1_000, roll(&rows, 1_000)),
                (15_000, roll(&rows, 15_000)),
            ] {
                segments.push(Segment {
                    tier_ms,
                    from_ms: from,
                    to_ms: to,
                    body: Body::Book(body),
                });
            }
            flow.seal(ds, &run, &segments).unwrap();
            m += MIN;
        }
    }

    /// The frames of `runs` folded straight from what each watched: per bucket closing in
    /// `(from, to]`, the last run it meets; the book at the close, best `levels` a side, each
    /// level's peak the largest size it held in the bucket (its size at the bucket's start
    /// included), then each level emptied in the bucket at or inside the last kept row's price.
    pub(crate) fn direct(runs: &[&Watched], from: i64, to: i64, width: i64) -> Vec<depth::Row> {
        let mut out = Vec::new();
        let mut c = from.div_euclid(width) * width + width;
        while c <= to {
            let b = c - width;
            if let Some(w) = runs.iter().rev().find(|w| w.start < c && w.end > b) {
                let at = |t: i64| -> Levels {
                    w.frames
                        .iter()
                        .rev()
                        .find(|(ft, _)| *ft < t)
                        .map(|(_, l)| l.clone())
                        .unwrap_or_default()
                };
                let (open, close) = (at(b), at(c));
                let mut peaks = open.clone();
                for (_, levels) in w.frames.iter().filter(|(t, _)| (b..c).contains(t)) {
                    for (k, s) in levels {
                        let p = peaks.entry(*k).or_insert(0);
                        *p = (*p).max(*s);
                    }
                }
                for bid in [true, false] {
                    let mut live: Vec<(i64, i64)> = close
                        .iter()
                        .filter(|((b, _), _)| *b == bid)
                        .map(|((_, p), s)| (*p, *s))
                        .collect();
                    let mut pulled: Vec<i64> = peaks
                        .keys()
                        .filter(|(b, p)| *b == bid && !close.contains_key(&(bid, *p)))
                        .map(|(_, p)| *p)
                        .collect();
                    if bid {
                        live.reverse();
                        pulled.reverse();
                    }
                    live.truncate(usize::from(LEVELS));
                    let edge = (live.len() == usize::from(LEVELS)).then(|| live[live.len() - 1].0);
                    pulled.retain(|p| edge.is_none_or(|e| if bid { *p >= e } else { *p <= e }));
                    let row = |level: usize, price: i64, size: i64, count| depth::Row {
                        symbol: SYMBOL.into(),
                        ts_event: c * 1_000_000,
                        ts_init: c * 1_000_000,
                        side: Some(if bid { "bid" } else { "ask" }.into()),
                        level: level as i64,
                        price: Some(Decimal::from(price)),
                        size: Some(Decimal::from(size)),
                        count,
                        peak: Some(Decimal::from(peaks[&(bid, price)])),
                        ..Default::default()
                    };
                    let n = live.len();
                    for (i, (p, s)) in live.into_iter().enumerate() {
                        out.push(row(i, p, s, Some(s % 3 + 1)));
                    }
                    for (i, p) in pulled.into_iter().enumerate() {
                        out.push(row(n + i, p, 0, None));
                    }
                }
            }
            c += width;
        }
        out
    }

    /// Day `T0` 22:00:03.7 to the next day's 01:29:41.3 watched by one provider, then
    /// 01:31 to 01:35 by another; rolled at 01:40, so the next day's 01:00 hour is open.
    struct Seeded {
        flow: Flow,
        ds: i64,
        first: Watched,
        second: Watched,
    }

    const START: i64 = T0 + 22 * HOUR + 3_700;
    const END: i64 = T0 + DAY + HOUR + 29 * MIN + 41_300;
    const SECOND: i64 = T0 + DAY + HOUR + 31 * MIN;
    const NOW: i64 = T0 + DAY + HOUR + 40 * MIN;

    fn seeded(first_key: Option<Vec<Delta>>) -> Seeded {
        let flow = Flow::memory();
        let ds = flow
            .dataset(DataProduct::Depth, &parse_item(SYMBOL).unwrap())
            .unwrap();
        let first = watched("coinbase", START, END);
        let second = watched("kraken", SECOND, SECOND + 4 * MIN);
        seal(&flow, ds, &first, first_key);
        seal(&flow, ds, &second, None);
        flow.roll(NOW).unwrap();
        Seeded {
            flow,
            ds,
            first,
            second,
        }
    }

    static SEEDED: LazyLock<Seeded> = LazyLock::new(|| seeded(None));

    fn ask(ds: i64, from_ms: i64, to_ms: i64, width_ms: i64) -> Ask {
        Ask {
            dataset: ds,
            from_ms,
            to_ms,
            until_ms: None,
            width_ms,
            levels: LEVELS,
            fold: None,
            pin: None,
        }
    }

    fn read(s: &Seeded, from: i64, to: i64, width: i64) -> (Vec<depth::Row>, Vec<Span>) {
        frames(&s.flow, &ask(s.ds, from, to, width), SYMBOL).unwrap()
    }

    /// `frames` of the seeded store refolded frame by frame as `hub/tape.rs` refolds them.
    fn refolded(rows: &[depth::Row], ticks: u16, levels: u16) -> Vec<depth::Row> {
        let item = parse_item(SYMBOL).unwrap();
        rows.chunk_by(|a, b| a.ts_init == b.ts_init)
            .flat_map(|frame| {
                let batch = depth::to_batch(frame).unwrap();
                crate::depth::refold(&item, &batch, ticks, Some(levels), frame[0].ts_init)
            })
            .collect()
    }

    #[test]
    fn a_ticked_read_keeps_only_the_levels_of_its_best_rows() {
        let s = &*SEEDED;
        let item = parse_item(SYMBOL).unwrap();
        let (from, to) = (T0 + DAY + 10 * MIN, T0 + DAY + 20 * MIN);
        let whole = Ask {
            levels: u16::MAX,
            ..ask(s.ds, from, to, 1_000)
        };
        let (all, _) = frames(&s.flow, &whole, SYMBOL).unwrap();
        for (ticks, levels) in [(1, 2), (200, 1), (200, 2), (300, 1)] {
            let cut = Ask {
                levels,
                fold: Some((item.clone(), ticks)),
                ..ask(s.ds, from, to, 1_000)
            };
            let (rows, _) = frames(&s.flow, &cut, SYMBOL).unwrap();
            assert!(rows.len() < all.len(), "{ticks} {levels}");
            let grid = Decimal::new(1, 2);
            let step = grid * Decimal::from(ticks);
            for frame in rows.chunk_by(|a, b| a.ts_init == b.ts_init) {
                for bid in ["bid", "ask"] {
                    let row =
                        |r: &depth::Row| crate::depth::row_of(r.price.unwrap(), grid, ticks, step);
                    let side = frame.iter().filter(|r| r.side.as_deref() == Some(bid));
                    let live: Vec<Decimal> = side
                        .clone()
                        .filter(|r| !r.size.unwrap().is_zero())
                        .map(row)
                        .collect();
                    let mut rows = live.clone();
                    rows.dedup();
                    assert!(
                        rows.len() <= usize::from(levels),
                        "{ticks} {levels} {rows:?}"
                    );
                }
            }
            assert_eq!(
                refolded(&rows, ticks, levels),
                refolded(&all, ticks, levels),
                "{ticks} {levels}"
            );
        }
    }

    #[test]
    fn frames_at_each_width_equal_a_direct_fold_of_the_frames() {
        let s = &*SEEDED;
        let next = T0 + DAY;
        for (width, from, to) in [
            (100, next + HOUR + 10 * MIN, next + HOUR + 12 * MIN),
            (1_000, next - 2 * MIN, next + 3 * MIN),
            (5_000, next + 50 * MIN, next + HOUR + 5 * MIN),
            (60_000, T0 + 21 * HOUR + 59 * MIN, NOW),
            (3_600_000, T0 + 21 * HOUR, next + 2 * HOUR),
            (DAY, T0 - DAY, next + DAY),
        ] {
            let (rows, _) = read(s, from, to, width);
            assert!(!rows.is_empty(), "{width}");
            let want = direct(&[&s.first, &s.second], from, to, width);
            assert_eq!(rows.len(), want.len(), "{width}");
            for (got, want) in rows.iter().zip(&want) {
                assert_eq!(got, want, "{width}");
            }
        }
    }

    #[test]
    fn the_open_hour_is_read_through_the_tail() {
        let s = &*SEEDED;
        let open = T0 + DAY + HOUR;
        let unrolled = |tier| {
            s.flow
                .segments(s.ds, tier, open, open + HOUR, None)
                .unwrap()
        };
        assert_eq!(unrolled(60_000), Vec::new());
        assert_eq!(unrolled(900_000), Vec::new());
        let (rows, _) = read(s, open, NOW, 60_000);
        let want = direct(&[&s.first, &s.second], open, NOW, 60_000);
        assert!(
            want.iter()
                .any(|r| r.ts_init == (open + 20 * MIN) * 1_000_000)
        );
        assert_eq!(rows, want);
    }

    #[test]
    fn a_frames_first_state_comes_from_the_nearest_keyframe() {
        let bogus = vec![Delta {
            ts_ms: START,
            bid: true,
            price: 50 * 10_000_000_000,
            size: 10_000_000_000,
            peak: 10_000_000_000,
            count: None,
        }];
        let s = seeded(Some(bogus));
        let late = (T0 + DAY + HOUR + 10 * MIN, T0 + DAY + HOUR + 11 * MIN);
        let (rows, _) = read(&s, late.0, late.1, 100);
        assert_eq!(rows, direct(&[&s.first], late.0, late.1, 100));
        let (early, _) = read(&s, START, START + 2_000, 100);
        assert!(early.iter().any(|r| r.price == Some(Decimal::from(50))));
    }

    #[test]
    fn a_gap_yields_no_frame_and_both_providers_runs_return() {
        let s = &*SEEDED;
        let (from, to) = (END - 20_000, SECOND + 30_000);
        let (rows, spans) = read(s, from, to, 1_000);
        let closes: Vec<i64> = rows.iter().map(|r| r.ts_init / 1_000_000).collect();
        assert!(closes.contains(&(END + 700)));
        assert!(closes.contains(&(SECOND + 1_000)));
        assert!(
            closes.iter().all(|c| *c <= END + 700 || *c > SECOND),
            "{closes:?}"
        );
        let run = |from_ms, to_ms, id: &str| Span {
            from_ms,
            to_ms,
            origin: Origin::Recorded,
            provider: provider(id),
        };
        assert_eq!(
            spans,
            [run(from, END, "coinbase"), run(SECOND, to, "kraken")]
        );
        assert_eq!(rows, direct(&[&s.first, &s.second], from, to, 1_000));
        let pinned = Ask {
            pin: Some(provider("kraken")),
            ..ask(s.ds, from, to, 1_000)
        };
        let (rows, spans) = frames(&s.flow, &pinned, SYMBOL).unwrap();
        assert_eq!(spans, [run(SECOND, to, "kraken")]);
        assert_eq!(rows, direct(&[&s.second], from, to, 1_000));
    }

    /// A crash between two runs' rolls of one hour leaves the later run rolled and the earlier
    /// not; the next roll completes the hour, and the day's, and frames over both equal the fold.
    #[test]
    fn a_partly_rolled_window_is_completed_by_the_next_roll() {
        let flow = Flow::memory();
        let ds = flow
            .dataset(DataProduct::Depth, &parse_item(SYMBOL).unwrap())
            .unwrap();
        let hour = T0 + HOUR;
        let early = watched("coinbase", hour + 10 * MIN + 3_700, hour + 20 * MIN);
        let late = watched("coinbase", hour + 30 * MIN, hour + 40 * MIN);
        seal(&flow, ds, &late, None);
        flow.roll(hour + 2 * HOUR).unwrap();
        seal(&flow, ds, &early, None);
        flow.roll(hour + 2 * HOUR).unwrap();
        flow.roll(T0 + DAY).unwrap();
        let spans = |tier| -> Vec<(i64, i64)> {
            flow.segments(ds, tier, T0, T0 + DAY, None)
                .unwrap()
                .into_iter()
                .map(|(s, _)| (s.from_ms, s.to_ms))
                .collect()
        };
        let runs = vec![(early.start, early.end), (late.start, late.end)];
        for tier in [60_000, 900_000, 3_600_000, 86_400_000] {
            assert_eq!(spans(tier), runs, "{tier}");
        }
        for width in [60_000, 900_000, 3_600_000] {
            let (rows, _) = frames(&flow, &ask(ds, hour, hour + HOUR, width), SYMBOL).unwrap();
            assert_eq!(
                rows,
                direct(&[&early, &late], hour, hour + HOUR, width),
                "{width}"
            );
        }
    }

    #[test]
    fn a_pulled_level_frames_once_with_its_peak() {
        let flow = Flow::memory();
        let ds = flow
            .dataset(DataProduct::Depth, &parse_item(SYMBOL).unwrap())
            .unwrap();
        let both: Levels = [((true, 99), 5), ((true, 98), 2)].into();
        let one: Levels = [((true, 98), 2)].into();
        let w = Watched {
            provider: provider("coinbase"),
            start: T0,
            end: T0 + 4_000,
            frames: vec![(T0, both), (T0 + 1_500, one)],
        };
        seal(&flow, ds, &w, None);
        let (rows, _) = frames(&flow, &ask(ds, T0, T0 + 4_000, 1_000), SYMBOL).unwrap();
        let of_99: Vec<(i64, Option<Decimal>, Option<Decimal>)> = rows
            .iter()
            .filter(|r| r.price == Some(Decimal::from(99)))
            .map(|r| (r.ts_init / 1_000_000 - T0, r.size, r.peak))
            .collect();
        let d = |n| Some(Decimal::from(n));
        assert_eq!(of_99, [(1_000, d(5), d(5)), (2_000, d(0), d(5))]);
        assert_eq!(rows, direct(&[&w], T0, T0 + 4_000, 1_000));
    }

    #[test]
    fn prints_read_back_by_receipt_with_their_runs() {
        let flow = Flow::memory();
        let ds = flow
            .dataset(DataProduct::Trades, &parse_item(SYMBOL).unwrap())
            .unwrap();
        let print = |ms: i64| Print {
            ts_event: ms * 1_000_000 - 5,
            ts_init: ms * 1_000_000,
            price: 1,
            size: 2,
            side: 1,
        };
        let minute = |from: i64, at: &[i64]| Segment {
            tier_ms: 0,
            from_ms: from,
            to_ms: from + MIN,
            body: Body::Prints(at.iter().map(|ms| print(from + ms)).collect()),
        };
        flow.seal(
            ds,
            &recorded("coinbase"),
            &[minute(T0, &[10, 59_999]), minute(T0 + MIN, &[0, 30_000])],
        )
        .unwrap();
        flow.seal(ds, &recorded("kraken"), &[minute(T0 + 3 * MIN, &[1])])
            .unwrap();
        let (got, spans) = prints(&flow, ds, T0 + 20, T0 + 4 * MIN, None).unwrap();
        assert_eq!(
            got,
            [
                print(T0 + 59_999),
                print(T0 + MIN),
                print(T0 + MIN + 30_000),
                print(T0 + 3 * MIN + 1)
            ]
        );
        assert_eq!(spans.len(), 2);
        let (got, _) = prints(&flow, ds, T0, T0 + 4 * MIN, Some(provider("kraken"))).unwrap();
        assert_eq!(got, [print(T0 + 3 * MIN + 1)]);
    }
}
