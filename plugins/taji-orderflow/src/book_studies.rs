//! The book studies: figures read from the resting book, a row each second stamped at its start. A stale or lost frame still yields its second's row, every figure null.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use taji_sdk::hub::{Depth as Books, Trades};
use taji_sdk::{Batch, Decimal};

use crate::studies::Auto;
use crate::{
    BookImbalance, BookLots, BookLotsWords, BookOutside, BookStrength, BookStrengthWords,
    BookWalls, BookWallsWords, Prints, signed, size, touch,
};

/// Whether `batch` is a book the studies read: false where its rows carry `feed` `stale` or `lost`.
pub fn computes(batch: &Batch<Books>) -> bool {
    !batch
        .rows
        .iter()
        .any(|r| matches!(r.feed.as_deref(), Some("stale" | "lost")))
}

/// The second a frame closes, UTC seconds: a frame's `knowable_ms` is its slice's close.
fn second(batch: &Batch<Books>) -> i64 {
    (batch.knowable_ms - 1).div_euclid(1000)
}

/// The resting size of the best levels a side (the read's `band`), and how far it leans.
pub fn imbalance(batch: &Batch<Books>) -> Option<BookImbalance> {
    let mut row = BookImbalance {
        ts_utc: second(batch),
        span_ms: 1000,
        bid: None,
        ask: None,
        imbalance: None,
    };
    if computes(batch) {
        let resting = signed(batch);
        let bid: f64 = resting.iter().filter(|r| r.1 > 0.0).map(|r| r.1).sum();
        let ask: f64 = resting.iter().filter(|r| r.1 < 0.0).map(|r| -r.1).sum();
        row.bid = Some(bid);
        row.ask = Some(ask);
        row.imbalance = (bid + ask > 0.0).then_some((bid - ask) / (bid + ask));
    }
    Some(row)
}

/// The resting size further than `range_pct` percent from the mid, each side, and the furthest prices read.
pub fn outside(batch: &Batch<Books>, range_pct: f64) -> Option<BookOutside> {
    let mut row = BookOutside {
        ts_utc: second(batch),
        span_ms: 1000,
        bid_outside: None,
        ask_outside: None,
        bid_reach: None,
        ask_reach: None,
    };
    if let (true, (Some(bid), Some(ask))) = (computes(batch), touch(batch)) {
        let mid = (size(bid) + size(ask)) / 2.0;
        let (under, over) = (
            mid * (1.0 - range_pct / 100.0),
            mid * (1.0 + range_pct / 100.0),
        );
        let resting = signed(batch);
        let bids = || resting.iter().filter(|r| r.1 > 0.0);
        let asks = || resting.iter().filter(|r| r.1 < 0.0);
        row.bid_outside = Some(bids().filter(|r| size(r.0) < under).map(|r| r.1).sum());
        row.ask_outside = Some(asks().filter(|r| size(r.0) > over).map(|r| -r.1).sum());
        row.bid_reach = bids().map(|r| r.0).min();
        row.ask_reach = asks().map(|r| r.0).max();
    }
    Some(row)
}

/// A side's outlier size: `min_size` where above 0, else the mean plus `sd_mult` population standard deviations of `sizes`; none under 10 sizes or at 0 or under.
pub fn outlier(sizes: &[f64], sd_mult: f64, min_size: f64) -> Option<f64> {
    if min_size > 0.0 {
        return Some(min_size);
    }
    if sizes.len() < 10 {
        return None;
    }
    let n = sizes.len() as f64;
    let mean = sizes.iter().sum::<f64>() / n;
    let var = sizes.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / n;
    Some(mean + sd_mult * var.sqrt()).filter(|&t| t > 0.0)
}

/// `levels` nearest the touch first: bids (side 0) from the highest price, asks from the lowest.
fn nearest<T>(side: usize, levels: impl DoubleEndedIterator<Item = T>) -> Vec<T> {
    if side == 0 {
        levels.rev().collect()
    } else {
        levels.collect()
    }
}

/// One side's resting sizes by price.
type Levels = BTreeMap<Decimal, f64>;

/// A frame's resting sizes, bids then asks.
fn sides(batch: &Batch<Books>) -> [Levels; 2] {
    let mut sides = [Levels::new(), Levels::new()];
    for (price, signed) in signed(batch) {
        *sides[usize::from(signed < 0.0)].entry(price).or_default() += signed.abs();
    }
    sides
}

/// Liquidity walls: each side's largest outlying level, and the outlying size added to or pulled from one price against `window_s` seconds back.
#[derive(Debug)]
pub struct Walls {
    window_s: i64,
    sd_mult: f64,
    min_size: f64,
    /// The frames of the window, oldest first.
    past: VecDeque<Seen>,
}

/// One second's book as the walls saw it.
#[derive(Debug)]
struct Seen {
    second: i64,
    sides: [Levels; 2],
    /// Each side's outlier size.
    t: [Option<f64>; 2],
}

/// One side's figures of a walls row: the wall, then where size was added and pulled (0 where none).
#[derive(Debug, Default)]
struct WallSide {
    wall: Option<(Decimal, f64)>,
    added: (Option<Decimal>, f64),
    pulled: (Option<Decimal>, f64),
}

impl Walls {
    pub fn new(w: &BookWallsWords) -> Self {
        Walls {
            window_s: w.window_s,
            sd_mult: w.sd_mult,
            min_size: w.min_volume,
            past: VecDeque::new(),
        }
    }

    /// The second's row of a frame a second.
    pub fn take(&mut self, b: &Batch<Books>) -> Option<BookWalls> {
        let k = second(b);
        let mut row = BookWalls {
            ts_utc: k,
            span_ms: 1000,
            bid: None,
            ask: None,
            bid_size: None,
            ask_size: None,
            bid_added_at: None,
            ask_added_at: None,
            bid_pulled_at: None,
            ask_pulled_at: None,
            bid_added: None,
            ask_added: None,
            bid_pulled: None,
            ask_pulled: None,
        };
        if !computes(b) {
            return Some(row);
        }
        let now = sides(b);
        let t = [0, 1].map(|i| {
            let sizes: Vec<f64> = now[i].values().copied().collect();
            outlier(&sizes, self.sd_mult, self.min_size)
        });
        let back = k - self.window_s;
        while self.past.len() > 1 && self.past[1].second <= back {
            self.past.pop_front();
        }
        let [bid, ask] = [0, 1].map(|i| self.side(i, &now[i], t[i], back));
        (row.bid, row.bid_size) = (bid.wall.map(|w| w.0), bid.wall.map(|w| w.1));
        (row.ask, row.ask_size) = (ask.wall.map(|w| w.0), ask.wall.map(|w| w.1));
        (row.bid_added_at, row.bid_added) = (bid.added.0, Some(bid.added.1));
        (row.ask_added_at, row.ask_added) = (ask.added.0, Some(ask.added.1));
        (row.bid_pulled_at, row.bid_pulled) = (bid.pulled.0, Some(bid.pulled.1));
        (row.ask_pulled_at, row.ask_pulled) = (ask.pulled.0, Some(ask.pulled.1));
        self.past.push_back(Seen {
            second: k,
            sides: now,
            t,
        });
        Some(row)
    }

    /// Side `i`'s figures against the frame `back` seconds ago, if held; an event's price then takes its size now through the window.
    fn side(&mut self, i: usize, now: &Levels, t: Option<f64>, back: i64) -> WallSide {
        let mut out = WallSide::default();
        for (&price, &size) in nearest(i, now.iter()) {
            if t.is_some_and(|t| size >= t) && out.wall.is_none_or(|w| size > w.1) {
                out.wall = Some((price, size));
            }
        }
        let Some(then) = self.past.front().filter(|s| s.second <= back) else {
            return out;
        };
        let prices: BTreeSet<Decimal> = now.keys().chain(then.sides[i].keys()).copied().collect();
        let at = |levels: &Levels, p: &Decimal| levels.get(p).copied().unwrap_or(0.0);
        for p in nearest(i, prices.iter()) {
            let rise = at(now, p) - at(&then.sides[i], p);
            if t.is_some_and(|t| rise >= t) && rise > out.added.1 {
                out.added = (Some(*p), rise);
            }
            if then.t[i].is_some_and(|t| -rise >= t) && -rise > out.pulled.1 {
                out.pulled = (Some(*p), -rise);
            }
        }
        for p in [out.added.0, out.pulled.0].into_iter().flatten() {
            for seen in &mut self.past {
                match now.get(&p) {
                    Some(&size) => seen.sides[i].insert(p, size),
                    None => seen.sides[i].remove(&p),
                };
            }
        }
        out
    }
}

/// Large lots: a jump in one level's size between two frames, tracked until the level falls back or leaves the band.
#[derive(Debug)]
pub struct Lots {
    sd_mult: f64,
    min_size: f64,
    /// The last frame read, bids then asks.
    last: Option<[Levels; 2]>,
    /// Each side's tracked lots by price.
    lots: [BTreeMap<Decimal, Lot>; 2],
}

/// One tracked lot.
#[derive(Debug)]
struct Lot {
    /// The frame it was placed at, epoch ms.
    at_ms: i64,
    /// Its size: the jumps at its price summed.
    size: f64,
    /// The price's size after its latest jump.
    placed: f64,
}

impl Lots {
    pub fn new(w: &BookLotsWords) -> Self {
        Lots {
            sd_mult: w.sd_mult,
            min_size: w.min_volume,
            last: None,
            lots: Default::default(),
        }
    }

    /// Tracks a frame each 100 ms; the second's row at its last frame.
    pub fn take(&mut self, b: &Batch<Books>) -> Option<BookLots> {
        let computes = computes(b);
        if computes {
            let now = sides(b);
            for (i, lots) in self.lots.iter_mut().enumerate() {
                let sizes: Vec<f64> = now[i].values().copied().collect();
                let t = outlier(&sizes, self.sd_mult, self.min_size);
                if let (Some(t), Some(last)) = (t, &self.last) {
                    for (&price, &size) in &now[i] {
                        let rise = size - last[i].get(&price).copied().unwrap_or(0.0);
                        if rise >= t {
                            let lot = lots.entry(price).or_insert(Lot {
                                at_ms: b.knowable_ms,
                                size: 0.0,
                                placed: 0.0,
                            });
                            lot.size += rise;
                            lot.placed = size;
                        }
                    }
                }
                lots.retain(|p, lot| {
                    now[i]
                        .get(p)
                        .is_some_and(|&size| size >= lot.placed - lot.size / 2.0)
                });
            }
            self.last = Some(now);
        }
        if b.knowable_ms.rem_euclid(1000) != 0 {
            return None;
        }
        let mut row = BookLots {
            ts_utc: second(b),
            span_ms: 1000,
            bid: None,
            ask: None,
            bid_lot: None,
            ask_lot: None,
            bid_age_s: None,
            ask_age_s: None,
            bid_lots: None,
            ask_lots: None,
        };
        if computes {
            let [bid, ask] = [0, 1].map(|i| {
                let mut largest: Option<(Decimal, &Lot)> = None;
                for (&price, lot) in nearest(i, self.lots[i].iter()) {
                    if largest.is_none_or(|l| lot.size > l.1.size) {
                        largest = Some((price, lot));
                    }
                }
                let age = |l: &Lot| (b.knowable_ms - l.at_ms) as f64 / 1000.0;
                (
                    largest.map(|l| (l.0, l.1.size, age(l.1))),
                    self.lots[i].len() as i64,
                )
            });
            (row.bid, row.bid_lot, row.bid_age_s) =
                (bid.0.map(|l| l.0), bid.0.map(|l| l.1), bid.0.map(|l| l.2));
            (row.ask, row.ask_lot, row.ask_age_s) =
                (ask.0.map(|l| l.0), ask.0.map(|l| l.1), ask.0.map(|l| l.2));
            (row.bid_lots, row.ask_lots) = (Some(bid.1), Some(ask.1));
        }
        Some(row)
    }
}

/// A frame as [`Strength`] reads it: each side's sizes, and the frame's step.
type Read = ([Levels; 2], Decimal);

/// Level strength: size that traded at a price without its shown size falling as much.
#[derive(Debug)]
pub struct Strength {
    auto: Auto,
    /// The last two frames by second, oldest first; `None` for a stale or lost one.
    frames: VecDeque<(i64, Option<Read>)>,
    /// Sided prints by second: price, side, size, and the instant of the tape batch that handed it.
    prints: BTreeMap<i64, Vec<(Decimal, i64, f64, i64)>>,
    /// The newest tape batch's instant, epoch ms.
    tape_ms: Option<i64>,
    /// The tape's feed ended.
    tape_over: bool,
}

impl Strength {
    pub fn new(w: &BookStrengthWords) -> Self {
        Strength {
            auto: Auto::new(w.sd_minutes, w.sd_mult, w.min_volume),
            frames: VecDeque::new(),
            prints: BTreeMap::new(),
            tape_ms: None,
            tape_over: false,
        }
    }

    /// A tape batch: its sided prints, and the tape's clock.
    pub fn tape(&mut self, batch: &Batch<Trades>) {
        for p in crate::prints(batch) {
            self.print(&p, batch.knowable_ms);
        }
        self.tape_ms = self.tape_ms.max(Some(batch.knowable_ms));
    }

    /// The tape's feed ended: no batch will pass a frame's instant.
    pub fn tape_over(&mut self) {
        self.tape_over = true;
    }

    /// Whether every tape batch knowable at or before `b`'s instant is in: a later one came, or the tape ended.
    pub fn ready(&self, b: &Batch<Books>) -> bool {
        self.tape_over || self.tape_ms.is_some_and(|t| t > b.knowable_ms)
    }

    /// A sided print of the tape, handed in a batch knowable at `knowable_ms`; one of unknown side is in no study.
    pub fn print(&mut self, p: &Prints, knowable_ms: i64) {
        if p.side != 0 {
            let at = self.prints.entry(p.ts_ms.div_euclid(1000)).or_default();
            at.push((p.price, p.side, p.size, knowable_ms));
        }
    }

    /// Reads a frame a second; frame `k + 1` gives second `k`'s row.
    pub fn take(&mut self, b: &Batch<Books>) -> Option<BookStrength> {
        let n = second(b);
        let step = b.rows.iter().find_map(|r| r.step).unwrap_or(Decimal::ONE);
        let read = computes(b).then(|| (sides(b), step));
        let row = match (self.frames.front(), self.frames.back()) {
            (Some(open), Some(close)) if open.0 == n - 2 && close.0 == n - 1 => {
                Some(self.second(n - 1, b.knowable_ms))
            }
            _ => None,
        };
        self.frames.push_back((n, read));
        while self.frames.len() > 2 {
            self.frames.pop_front();
        }
        self.prints.retain(|&k, _| k >= n);
        row
    }

    /// Second `k`'s row, from the two frames held (its open, then its close) and its prints the tape handed by `upto_ms`, the next frame's instant.
    fn second(&mut self, k: i64, upto_ms: i64) -> BookStrength {
        let mut row = BookStrength {
            ts_utc: k,
            span_ms: 1000,
            bid: None,
            ask: None,
            bid_traded: None,
            ask_traded: None,
            bid_refilled: None,
            ask_refilled: None,
        };
        let (Some((open, _)), Some((close, step))) = (&self.frames[0].1, &self.frames[1].1) else {
            return row;
        };
        let prints = self.prints.get(&k).map_or(&[][..], Vec::as_slice);
        // Bids rest against seller-initiated prints, asks against buyer-initiated.
        let [bid, ask] = [(0, -1), (1, 1)].map(|(i, aggressor)| {
            let mut traded = Levels::new();
            for &(price, _, size, _) in prints.iter().filter(|p| p.1 == aggressor && p.3 <= upto_ms)
            {
                *traded.entry((price / step).round() * step).or_default() += size;
            }
            let at = |levels: &Levels, p: &Decimal| levels.get(p).copied().unwrap_or(0.0);
            let mut best: Option<(Decimal, f64, f64)> = None;
            for (p, &traded) in nearest(i, traded.iter()) {
                let fell = (at(&open[i], p) - at(&close[i], p)).max(0.0);
                let refilled = (traded - fell).max(0.0);
                if best.is_none_or(|b| refilled > b.2) {
                    best = Some((*p, traded, refilled));
                }
            }
            best
        });
        let end_ms = (k + 1) * 1000;
        let threshold = self.auto.threshold(end_ms);
        for side in [bid, ask] {
            self.auto.sample(end_ms, side.map_or(0.0, |b| b.2));
        }
        let held = |side: Option<(Decimal, f64, f64)>| {
            side.filter(|b| threshold.is_some_and(|t| b.2 >= t))
        };
        let (bid, ask) = (held(bid), held(ask));
        (row.bid, row.bid_traded, row.bid_refilled) = (
            bid.map(|b| b.0),
            Some(bid.map_or(0.0, |b| b.1)),
            Some(bid.map_or(0.0, |b| b.2)),
        );
        (row.ask, row.ask_traded, row.ask_refilled) = (
            ask.map(|b| b.0),
            Some(ask.map_or(0.0, |b| b.1)),
            Some(ask.map_or(0.0, |b| b.2)),
        );
        row
    }
}

/// The study once the tape has passed `b`'s instant. The two feeds race, so a frame waits for its second's prints; a
/// quiet tape holds it `grace` at most, or with none until the tape passes or ends.
pub fn caught_up<'a>(
    (strength, heard): &'a (Mutex<Strength>, Condvar),
    b: &Batch<Books>,
    grace: Option<Duration>,
) -> MutexGuard<'a, Strength> {
    let held = strength.lock().unwrap();
    let behind = |s: &mut Strength| !s.ready(b);
    match grace {
        Some(grace) => heard.wait_timeout_while(held, grace, behind).unwrap().0,
        None => heard.wait_while(held, behind).unwrap(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_sdk::Decimal;
    use taji_sdk::hub::DepthLevel;

    fn level(side: &str, price: i64, size: f64, feed: Option<&str>) -> DepthLevel {
        serde_json::from_value(serde_json::json!({
            "symbol": "crypto:BTC/USD", "ts_event": 0, "ts_init": 0, "side": side, "level": 0,
            "price": price, "size": size, "step": 1, "feed": feed,
        }))
        .unwrap()
    }

    /// A frame closing at `ms`; each entry is `(price, size)`, bids then asks.
    fn frame(
        ms: i64,
        bids: &[(i64, f64)],
        asks: &[(i64, f64)],
        feed: Option<&str>,
    ) -> Batch<Books> {
        let rows = bids
            .iter()
            .map(|&(p, s)| level("bid", p, s, feed))
            .chain(asks.iter().map(|&(p, s)| level("ask", p, s, feed)))
            .collect();
        Batch {
            rows,
            knowable_utc: ms.div_euclid(1000),
            knowable_ms: ms,
            symbol: Some("crypto:BTC/USD".into()),
            shut: None,
            gap: None,
            spot: None,
            scope: None,
            cursor: None,
            provider: None,
            sampled: false,
            delay_s: None,
        }
    }

    #[test]
    fn imbalance_sums_each_side_and_leans() {
        let b = frame(5_000, &[(99, 3.0), (98, 2.0)], &[(101, 1.0)], None);
        let r = imbalance(&b).unwrap();
        assert_eq!((r.ts_utc, r.span_ms), (4, 1000));
        assert_eq!((r.bid, r.ask), (Some(5.0), Some(1.0)));
        assert_eq!(r.imbalance, Some(4.0 / 6.0));
    }

    #[test]
    fn outside_sums_past_the_range_and_states_its_reach() {
        let b = frame(
            5_000,
            &[(99, 1.0), (98, 2.0), (90, 3.0)],
            &[(101, 1.0), (102, 2.0), (110, 4.0)],
            None,
        );
        let r = outside(&b, 5.0).unwrap();
        assert_eq!((r.bid_outside, r.ask_outside), (Some(3.0), Some(4.0)));
        assert_eq!(
            (r.bid_reach, r.ask_reach),
            (Some(Decimal::from(90)), Some(Decimal::from(110)))
        );
    }

    #[test]
    fn a_stale_or_lost_frame_yields_a_null_row() {
        for feed in ["stale", "lost"] {
            let b = frame(5_000, &[(99, 3.0)], &[(101, 1.0)], Some(feed));
            assert!(!computes(&b));
            let i = imbalance(&b).unwrap();
            assert_eq!((i.ts_utc, i.bid, i.ask, i.imbalance), (4, None, None, None));
            let o = outside(&b, 1.0).unwrap();
            assert_eq!((o.bid_outside, o.bid_reach), (None, None));
        }
        assert!(computes(&frame(5_000, &[(99, 3.0)], &[], Some("behind"))));
    }

    #[test]
    fn one_empty_side() {
        let b = frame(5_000, &[(99, 3.0), (90, 1.0)], &[], None);
        let i = imbalance(&b).unwrap();
        assert_eq!(
            (i.bid, i.ask, i.imbalance),
            (Some(4.0), Some(0.0), Some(1.0))
        );
        let o = outside(&b, 1.0).unwrap();
        assert_eq!(
            (o.bid_outside, o.ask_outside, o.bid_reach, o.ask_reach),
            (None, None, None, None)
        );
        let empty = imbalance(&frame(5_000, &[], &[], None)).unwrap();
        assert_eq!(empty.imbalance, None);
    }

    fn walls(window_s: i64, sd_mult: f64, min_volume: f64) -> Walls {
        Walls::new(&BookWallsWords {
            band: 200,
            window_s,
            sd_mult,
            min_volume,
        })
    }

    /// Ten bid levels of size 1 from 99 down, `at` set over them.
    fn bids_with(at: &[(i64, f64)]) -> Vec<(i64, f64)> {
        (90..100)
            .rev()
            .map(|p| (p, at.iter().find(|a| a.0 == p).map_or(1.0, |a| a.1)))
            .collect()
    }

    #[test]
    fn the_wall_is_the_largest_outlier_nearest_the_touch_on_a_tie() {
        let mut w = walls(5, 1.0, 0.0);
        let b = frame(5_000, &bids_with(&[(97, 50.0), (93, 50.0)]), &[], None);
        let r = w.take(&b).unwrap();
        assert_eq!((r.bid, r.bid_size), (Some(Decimal::from(97)), Some(50.0)));
        assert_eq!((r.ask, r.ask_size), (None, None));
        assert_eq!((r.bid_added_at, r.bid_added), (None, Some(0.0)));
    }

    #[test]
    fn under_ten_levels_there_is_no_outlier() {
        assert_eq!(outlier(&[1.0; 9], 1.0, 0.0), None);
        assert_eq!(outlier(&[1.0; 9], 1.0, 4.0), Some(4.0));
        assert_eq!(outlier(&[0.0; 10], 1.0, 0.0), None);
        let mut w = walls(5, 1.0, 0.0);
        let nine: Vec<_> = (91..100)
            .map(|p| (p, if p == 95 { 80.0 } else { 1.0 }))
            .collect();
        assert_eq!(w.take(&frame(5_000, &nine, &[], None)).unwrap().bid, None);
    }

    #[test]
    fn an_add_and_a_pull_are_each_reported_once() {
        let mut w = walls(2, 3.0, 10.0);
        let sizes = [1.0, 1.0, 30.0, 30.0, 30.0, 0.0, 0.0];
        let rows: Vec<_> = sizes
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                let bids = if s > 0.0 {
                    vec![(99, s), (98, 1.0)]
                } else {
                    vec![(98, 1.0)]
                };
                w.take(&frame((i as i64 + 2) * 1000, &bids, &[], None))
                    .unwrap()
            })
            .collect();
        let added: Vec<_> = rows.iter().map(|r| (r.bid_added_at, r.bid_added)).collect();
        let pulled: Vec<_> = rows
            .iter()
            .map(|r| (r.bid_pulled_at, r.bid_pulled))
            .collect();
        let none = (None, Some(0.0));
        let at = |s| (Some(Decimal::from(99)), Some(s));
        assert_eq!(added, [none, none, at(29.0), none, none, none, none]);
        assert_eq!(pulled, [none, none, none, none, none, at(30.0), none]);
    }

    #[test]
    fn a_pull_is_judged_by_the_earlier_seconds_outlier() {
        let mut w = walls(2, 1.0, 0.0);
        let before = bids_with(&[(95, 10.0)]);
        w.take(&frame(2_000, &before, &[], None));
        w.take(&frame(3_000, &before, &[], None));
        let r = w
            .take(&frame(4_000, &bids_with(&[(90, 100.0)]), &[], None))
            .unwrap();
        assert_eq!(
            (r.bid_pulled_at, r.bid_pulled),
            (Some(Decimal::from(95)), Some(9.0))
        );
        assert_eq!(
            (r.bid_added_at, r.bid_added),
            (Some(Decimal::from(90)), Some(99.0))
        );
    }

    #[test]
    fn a_stale_frame_gives_a_null_walls_row() {
        let mut w = walls(2, 1.0, 5.0);
        let r = w
            .take(&frame(2_000, &bids_with(&[(95, 10.0)]), &[], Some("stale")))
            .unwrap();
        assert_eq!(
            (r.ts_utc, r.bid, r.bid_added, r.bid_pulled),
            (1, None, None, None)
        );
    }

    fn lots() -> Lots {
        Lots::new(&BookLotsWords {
            band: 200,
            sd_mult: 3.0,
            min_volume: 5.0,
        })
    }

    /// The rows of bid sizes at 99 (beside 98 at 1), a frame each 100 ms from `from_ms`.
    fn lot_rows(l: &mut Lots, from_ms: i64, sizes: &[f64]) -> Vec<Option<BookLots>> {
        sizes
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                let bids = if s > 0.0 {
                    vec![(99, s), (98, 1.0)]
                } else {
                    vec![(98, 1.0)]
                };
                l.take(&frame(from_ms + 100 * i as i64, &bids, &[], None))
            })
            .collect()
    }

    #[test]
    fn a_row_comes_only_at_a_seconds_last_frame() {
        let rows = lot_rows(&mut lots(), 1_100, &[1.0; 10]);
        assert!(rows[..9].iter().all(Option::is_none));
        let r = rows[9].as_ref().unwrap();
        assert_eq!(
            (r.ts_utc, r.span_ms, r.bid, r.bid_lots),
            (1, 1000, None, Some(0))
        );
    }

    #[test]
    fn a_jump_is_tracked_aged_and_gone_at_half() {
        let mut l = lots();
        let mut sizes = vec![1.0, 11.0];
        sizes.extend([11.0; 7]);
        sizes.push(11.0); // 2.000 s: the second's last frame
        sizes.extend([6.0, 5.9]);
        sizes.extend([5.9; 7]);
        sizes.push(5.9); // 3.000 s
        let rows: Vec<_> = lot_rows(&mut l, 1_100, &sizes)
            .into_iter()
            .flatten()
            .collect();
        assert_eq!(rows.len(), 2);
        let (r, gone) = (&rows[0], &rows[1]);
        assert_eq!(
            (r.bid, r.bid_lot, r.bid_lots),
            (Some(Decimal::from(99)), Some(10.0), Some(1))
        );
        assert!((r.bid_age_s.unwrap() - 0.8).abs() < 1e-9);
        assert_eq!(
            (r.ask, r.ask_lot, r.ask_age_s, r.ask_lots),
            (None, None, None, Some(0))
        );
        assert_eq!(
            (gone.bid, gone.bid_lot, gone.bid_lots),
            (None, None, Some(0))
        );
    }

    #[test]
    fn a_lot_grows_by_a_second_jump_and_ends_when_its_price_leaves_the_band() {
        let after = |then: f64| {
            let mut sizes = vec![1.0, 11.0, then];
            sizes.extend([then; 7]);
            lot_rows(&mut lots(), 1_100, &sizes)
                .pop()
                .flatten()
                .unwrap()
        };
        let r = after(21.0);
        assert_eq!(
            (r.bid_lot, r.bid_lots),
            (Some(20.0), Some(1)),
            "two jumps at one price are one lot"
        );
        let age = r.bid_age_s.unwrap();
        assert!((age - 0.8).abs() < 1e-9, "aged from the first jump: {age}");
        let r = after(0.0);
        assert_eq!((r.bid_lot, r.bid_lots), (None, Some(0)), "its price left");
    }

    fn strength(min_volume: f64, sd_mult: f64) -> Strength {
        Strength::new(&BookStrengthWords {
            band: 50,
            min_volume,
            sd_minutes: 10,
            sd_mult,
        })
    }

    fn print_at(ms: i64, price: i64, size: f64, side: i64) -> Prints {
        Prints {
            ts_utc: ms.div_euclid(1000),
            ts_ms: ms,
            price: Decimal::from(price),
            size,
            side,
        }
    }

    #[test]
    fn refilled_is_what_traded_past_the_fall() {
        let mut s = strength(1.0, 2.0);
        let open = frame(5_000, &[(99, 10.0), (98, 10.0)], &[(101, 5.0)], None);
        assert!(s.take(&open).is_none());
        // Second 5: 99 falls 2 under 6 sold, 98 falls all 10 under 10 sold, 101 holds under 3 bought.
        for p in [
            print_at(5_100, 99, 6.0, -1),
            print_at(5_200, 98, 10.0, -1),
            print_at(5_300, 101, 3.0, 1),
        ] {
            s.print(&p, p.ts_ms);
        }
        assert!(
            s.take(&frame(6_000, &[(99, 8.0)], &[(101, 5.0)], None))
                .is_none()
        );
        let r = s
            .take(&frame(7_000, &[(99, 8.0)], &[(101, 5.0)], None))
            .unwrap();
        assert_eq!(r.ts_utc, 5);
        assert_eq!(
            (r.bid, r.bid_traded, r.bid_refilled),
            (Some(Decimal::from(99)), Some(6.0), Some(4.0))
        );
        assert_eq!(
            (r.ask, r.ask_traded, r.ask_refilled),
            (Some(Decimal::from(101)), Some(3.0), Some(3.0))
        );
    }

    #[test]
    fn a_level_that_fell_as_much_as_traded_refilled_nothing() {
        let mut s = strength(1.0, 2.0);
        s.take(&frame(5_000, &[(98, 10.0)], &[], None));
        {
            let p = print_at(5_200, 98, 10.0, -1);
            s.print(&p, p.ts_ms);
        }
        s.take(&frame(6_000, &[(97, 1.0)], &[], None));
        let r = s.take(&frame(7_000, &[(97, 1.0)], &[], None)).unwrap();
        assert_eq!(
            (r.bid, r.bid_traded, r.bid_refilled),
            (None, Some(0.0), Some(0.0))
        );
    }

    #[test]
    fn a_print_of_unknown_side_is_ignored() {
        let mut s = strength(1.0, 2.0);
        s.take(&frame(5_000, &[(99, 10.0)], &[(101, 5.0)], None));
        {
            let p = print_at(5_100, 99, 50.0, 0);
            s.print(&p, p.ts_ms);
        }
        {
            let p = print_at(5_100, 101, 50.0, 0);
            s.print(&p, p.ts_ms);
        }
        s.take(&frame(6_000, &[(99, 10.0)], &[(101, 5.0)], None));
        let r = s
            .take(&frame(7_000, &[(99, 10.0)], &[(101, 5.0)], None))
            .unwrap();
        assert_eq!(
            (r.bid, r.bid_traded, r.ask, r.ask_traded),
            (None, Some(0.0), None, Some(0.0))
        );
    }

    #[test]
    fn second_k_is_computed_at_frame_k_plus_one_with_its_late_prints() {
        let mut s = strength(1.0, 2.0);
        assert!(s.take(&frame(5_000, &[(99, 10.0)], &[], None)).is_none());
        {
            let p = print_at(5_100, 99, 2.0, -1);
            s.print(&p, p.ts_ms);
        }
        assert!(s.take(&frame(6_000, &[(99, 10.0)], &[], None)).is_none());
        // A print of second 5 arriving after its closing frame.
        {
            let p = print_at(5_900, 99, 3.0, -1);
            s.print(&p, p.ts_ms);
        }
        {
            let p = print_at(6_100, 99, 7.0, -1);
            s.print(&p, p.ts_ms);
        }
        let r = s.take(&frame(7_000, &[(99, 10.0)], &[], None)).unwrap();
        assert_eq!((r.ts_utc, r.bid_traded), (5, Some(5.0)));
        let r = s.take(&frame(8_000, &[(99, 10.0)], &[], None)).unwrap();
        assert_eq!((r.ts_utc, r.bid_traded), (6, Some(7.0)));
    }

    #[test]
    fn the_automatic_threshold_is_silent_under_30_samples() {
        let mut s = strength(0.0, 1.0);
        let bids = [(99, 10.0)];
        s.take(&frame(1_000, &bids, &[], None));
        let mut rows = vec![];
        for k in 1..=17 {
            {
                let p = print_at(k * 1000 + 500, 99, 5.0, -1);
                s.print(&p, p.ts_ms);
            }
            rows.extend(s.take(&frame((k + 1) * 1000, &bids, &[], None)));
        }
        // Each second samples two: the bid's 5 and the ask's 0; the 16th second's row is judged on 30.
        let refilled: Vec<_> = rows.iter().map(|r| r.bid_refilled.unwrap()).collect();
        assert_eq!(refilled[..15], [0.0; 15]);
        assert_eq!(refilled[15], 5.0);
    }

    #[test]
    fn a_stale_second_gives_a_null_strength_row() {
        let mut s = strength(1.0, 2.0);
        s.take(&frame(5_000, &[(99, 10.0)], &[], None));
        {
            let p = print_at(5_100, 99, 6.0, -1);
            s.print(&p, p.ts_ms);
        }
        s.take(&frame(6_000, &[(99, 10.0)], &[], Some("stale")));
        let r = s.take(&frame(7_000, &[(99, 10.0)], &[], None)).unwrap();
        assert_eq!(
            (r.ts_utc, r.bid, r.bid_traded, r.bid_refilled),
            (5, None, None, None)
        );
    }

    /// The two feeds race: a print can reach `Strength` before or after the frame that closes its second.
    /// The row must be the same either way: a print counts toward a frame only from a tape batch knowable by then.
    #[test]
    fn a_row_is_the_same_however_the_tape_and_book_interleave() {
        let row = |print_first: bool| {
            let mut s = strength(1.0, 2.0);
            s.take(&frame(5_000, &[(99, 10.0)], &[], None));
            s.print(&print_at(5_100, 99, 2.0, -1), 5_100);
            s.take(&frame(6_000, &[(99, 10.0)], &[], None));
            // Second 5's print, handed in a batch knowable after frame 7000 closes second 6.
            let late = print_at(5_900, 99, 3.0, -1);
            if print_first {
                s.print(&late, 7_200);
            }
            let r = s.take(&frame(7_000, &[(99, 10.0)], &[], None)).unwrap();
            if !print_first {
                s.print(&late, 7_200);
            }
            r
        };
        assert_eq!(row(true), row(false));
        assert_eq!(row(true).bid_traded, Some(2.0));
    }

    #[test]
    fn a_frame_is_ready_once_the_tape_passes_its_instant_or_ends() {
        let tape = |ms: i64| Batch::<Trades> {
            rows: vec![],
            knowable_utc: ms.div_euclid(1000),
            knowable_ms: ms,
            symbol: None,
            shut: None,
            gap: None,
            spot: None,
            scope: None,
            cursor: None,
            provider: None,
            sampled: false,
            delay_s: None,
        };
        let mut s = strength(1.0, 2.0);
        let f = frame(7_000, &[(99, 10.0)], &[], None);
        assert!(!s.ready(&f));
        s.tape(&tape(7_000));
        assert!(
            !s.ready(&f),
            "a batch at the frame's instant may have more beside it"
        );
        s.tape(&tape(7_001));
        assert!(s.ready(&f));
        let mut quiet = strength(1.0, 2.0);
        quiet.tape_over();
        assert!(quiet.ready(&f));
    }

    #[test]
    fn a_live_frame_waits_out_its_grace_and_a_played_one_waits_for_its_tape() {
        let f = frame(7_000, &[(99, 10.0)], &[], None);
        let joint = (Mutex::new(strength(1.0, 2.0)), Condvar::new());
        assert!(!caught_up(&joint, &f, Some(Duration::ZERO)).ready(&f));
        std::thread::scope(|s| {
            s.spawn(|| {
                joint.0.lock().unwrap().tape_over();
                joint.1.notify_all();
            });
            assert!(caught_up(&joint, &f, None).ready(&f));
        });
    }
}
