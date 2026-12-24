//! The order book the kernel shapes for every depth reader: `fold` sums one
//! book's orders by price onto rows of `ticks` ticks (`levels` best rows a side),
//! and a `Slice` holds one symbol's book over a time slice, framing its last
//! state at the close with each row's peak and the levels pulled on the way;
//! capped, it keeps a level that left a full side's window, at its last size and
//! `confirmed`, until restated, crossed, `KEPT_NS` old or a lost book.

use std::collections::BTreeMap;

use arrow::array::{Array, BooleanArray, Decimal128Array, Int64Array, StringArray};
use arrow::record_batch::RecordBatch;
use rust_decimal::Decimal;
use taji_brokerage::Subject;
use taji_brokerage::read::dec_at;
use taji_brokerage::reference::depth::{Row as Out, to_batch};

use crate::instrument::tick_at;

/// The kernel's judgement of a book's feed where not live, ordered `Behind` < `Stale` < `Lost`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FeedState {
    Behind,
    Stale,
    Lost,
}

impl FeedState {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Behind => "behind",
            Self::Stale => "stale",
            Self::Lost => "lost",
        }
    }

    #[must_use]
    pub fn of_word(word: &str) -> Option<Self> {
        match word {
            "behind" => Some(Self::Behind),
            "stale" => Some(Self::Stale),
            "lost" => Some(Self::Lost),
            _ => None,
        }
    }
}

/// How long a kept level outlives the last book that stated it.
pub const KEPT_NS: i64 = 600_000_000_000;

/// A level a book states, a side and price kept (an order, or a row of orders).
struct Row {
    bid: bool,
    price: Decimal,
    size: Decimal,
    /// The largest size it held since the last book: at least `size`; above 0 at size 0 is a pulled row.
    peak: Decimal,
    count: Option<i64>,
    ts_event: i64,
    ts_init: i64,
    suspect: Option<bool>,
    largest: Option<Decimal>,
    oldest: Option<i64>,
    refilled: Option<Decimal>,
    confirmed: Option<i64>,
    feed: Option<FeedState>,
}

impl Row {
    fn pulled(&self) -> bool {
        self.size.is_zero()
    }
}

/// A row of the fold: a price's orders summed.
struct Lv {
    price: Decimal,
    size: Decimal,
    peak: Decimal,
    count: Option<i64>,
    ts_event: i64,
    ts_init: i64,
    suspect: Option<bool>,
    largest: Option<Decimal>,
    oldest: Option<i64>,
    refilled: Option<Decimal>,
    confirmed: Option<i64>,
    feed: Option<FeedState>,
}

impl Lv {
    fn of(price: Decimal, r: &Row) -> Self {
        Self {
            price,
            size: r.size,
            peak: r.peak,
            count: r.count,
            ts_event: r.ts_event,
            ts_init: r.ts_init,
            suspect: r.suspect,
            largest: r.largest,
            oldest: r.oldest,
            refilled: r.refilled,
            confirmed: r.confirmed,
            feed: r.feed,
        }
    }

    /// The fold's merge: `r` summed into the row.
    fn add(&mut self, r: &Row) {
        self.size += r.size;
        self.peak = self.peak.max(r.peak).max(self.size);
        self.count = self.count.zip(r.count).map(|(a, b)| a + b);
        self.ts_event = self.ts_event.max(r.ts_event);
        self.ts_init = self.ts_init.max(r.ts_init);
        self.suspect = either(self.suspect, r.suspect);
        self.largest = both(self.largest, r.largest, Decimal::max);
        self.oldest = both(self.oldest, r.oldest, i64::min);
        self.refilled = both(self.refilled, r.refilled, |a, b| a + b);
        self.confirmed = both(self.confirmed, r.confirmed, i64::max);
        self.feed = self.feed.max(r.feed);
    }
}

/// A book's `venues` and `missing`, frame facts every row repeats.
#[derive(Clone, Default)]
struct Named {
    venues: Option<String>,
    missing: Option<String>,
}

/// Two integrity flags merged: true if either is, else false if either is, else null.
fn either(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    both(a, b, |a, b| a || b)
}

/// `f` of both where both are stated, else whichever is.
fn both<V>(a: Option<V>, b: Option<V>, f: impl FnOnce(V, V) -> V) -> Option<V> {
    match (a, b) {
        (Some(a), Some(b)) => Some(f(a, b)),
        (a, b) => a.or(b),
    }
}

struct Folded {
    step: Decimal,
    bids: Vec<Lv>,
    asks: Vec<Lv>,
}

fn col<'a, T: 'static>(book: &'a RecordBatch, name: &str) -> Option<&'a T> {
    book.column_by_name(name)?.as_any().downcast_ref()
}

/// The book's symbol, its levels and its first row's `venues` and `missing`: a null side, price
/// or size, or a size not over 0 with no `peak` over 0, is no level.
fn read(book: &RecordBatch) -> (Option<String>, Vec<Row>, Named) {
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
        return (None, Vec::new(), Named::default());
    };
    let suspect = col::<BooleanArray>(book, "suspect");
    let largest = col::<Decimal128Array>(book, "largest");
    let oldest = col::<Int64Array>(book, "oldest");
    let refilled = col::<Decimal128Array>(book, "refilled");
    let peak = col::<Decimal128Array>(book, "peak");
    let confirmed = col::<Int64Array>(book, "confirmed");
    let feed = col::<StringArray>(book, "feed");
    let rows = (0..book.num_rows())
        .filter_map(|i| {
            let bid = match side.is_valid(i).then(|| side.value(i))? {
                "bid" => true,
                "ask" => false,
                _ => return None,
            };
            let size = dec_at(size, i).filter(|s| *s >= Decimal::ZERO)?;
            let peak = peak
                .and_then(|p| dec_at(p, i))
                .map_or(size, |p| p.max(size));
            if peak <= Decimal::ZERO {
                return None;
            }
            Some(Row {
                bid,
                price: dec_at(price, i)?,
                size,
                peak,
                count: count.is_valid(i).then(|| count.value(i)),
                ts_event: ts_event.value(i),
                ts_init: ts_init.value(i),
                suspect: suspect.filter(|c| c.is_valid(i)).map(|c| c.value(i)),
                largest: largest.and_then(|c| dec_at(c, i)),
                oldest: oldest.filter(|c| c.is_valid(i)).map(|c| c.value(i)),
                refilled: refilled.and_then(|c| dec_at(c, i)),
                confirmed: confirmed.filter(|c| c.is_valid(i)).map(|c| c.value(i)),
                feed: feed
                    .filter(|c| c.is_valid(i))
                    .and_then(|c| FeedState::of_word(c.value(i))),
            })
        })
        .collect();
    let symbol = (book.num_rows() > 0).then(|| symbol.value(0).to_owned());
    let first = |name: &str| {
        col::<StringArray>(book, name)
            .filter(|c| !c.is_empty() && c.is_valid(0))
            .map(|c| c.value(0).to_owned())
    };
    let named = Named {
        venues: first("venues"),
        missing: first("missing"),
    };
    (symbol, rows, named)
}

/// The grid a book's rows round to: the item's tick at the mid (the present
/// side's best), else a cent at 1 and over and four significant figures under.
fn grid(item: &Subject, rows: &[Row]) -> Option<Decimal> {
    let live = || rows.iter().filter(|r| !r.pulled());
    let bid = live().filter(|r| r.bid).map(|r| r.price).max();
    let ask = live().filter(|r| !r.bid).map(|r| r.price).min();
    let at = match (bid, ask) {
        (Some(b), Some(a)) => (b + a) / Decimal::TWO,
        (one, other) => one.or(other)?,
    };
    Some(grid_at(item, at))
}

/// The grid at a mid of `at`: the item's tick there, else a cent at 1 and over and four significant figures under.
pub(crate) fn grid_at(item: &Subject, at: Decimal) -> Decimal {
    tick_at(item, at).unwrap_or_else(|| {
        let cent = Decimal::new(1, 2);
        if at >= Decimal::ONE || at <= Decimal::ZERO {
            return cent;
        }
        let mut place = Decimal::ONE;
        while place > at {
            place /= Decimal::TEN;
        }
        place / Decimal::ONE_THOUSAND
    })
}

/// The row holding `price`: rounded to the grid, floored to `ticks` of it, a multiple of `step` from zero.
pub(crate) fn row_of(price: Decimal, grid: Decimal, ticks: u16, step: Decimal) -> Decimal {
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
            .and_modify(|lv| lv.add(r))
            .or_insert_with(|| Lv::of(at, r));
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
    step: Option<Decimal>,
    named: &Named,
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
        step,
        suspect: lv.suspect,
        largest: lv.largest,
        oldest: lv.oldest,
        refilled: lv.refilled,
        confirmed: lv.confirmed,
        feed: lv.feed.map(|f| f.word().to_owned()),
        venues: named.venues.clone(),
        missing: named.missing.clone(),
    }
}

fn batch(rows: &[Out]) -> RecordBatch {
    to_batch(rows).expect("a depth row keeps its keys")
}

/// `book` summed by row of `ticks` ticks, and cut to the `levels` best rows a side where given.
#[must_use]
pub fn fold(item: &Subject, book: &RecordBatch, ticks: u16, levels: Option<u16>) -> RecordBatch {
    let (symbol, mut rows, named) = read(book);
    rows.retain(|r| !r.pulled());
    let (Some(symbol), Some(folded)) = (symbol, shape(item, &rows, ticks)) else {
        return batch(&[]);
    };
    let keep = levels.map_or(usize::MAX, usize::from);
    let side = |bid: bool, lvs: &[Lv]| {
        lvs.iter()
            .take(keep)
            .enumerate()
            .map(|(level, lv)| out(&symbol, bid, level, lv, None, Some(folded.step), &named))
            .collect::<Vec<_>>()
    };
    let rows: Vec<Out> = [side(true, &folded.bids), side(false, &folded.asks)].concat();
    batch(&rows)
}

/// A frame already sliced (each side's live rows, then the levels emptied in its slice, each
/// with its peak) folded onto rows of `ticks` ticks as a live slice of `ticks` frames it,
/// stamped `close_ns`: on the item's grid with `step`, each row's peak kept, `levels` a side
/// cut after the fold.
#[must_use]
pub(crate) fn refold(
    item: &Subject,
    frame: &RecordBatch,
    ticks: u16,
    levels: Option<u16>,
    close_ns: i64,
) -> Vec<Out> {
    let mut slice = Slice::new(item.clone(), Some(ticks), levels);
    slice.take(frame);
    slice.folded(close_ns)
}

/// The worst `feed` any row of `book` carries; None for a live book.
#[must_use]
pub fn feed_of(book: &RecordBatch) -> Option<FeedState> {
    let feed = col::<StringArray>(book, "feed")?;
    feed.iter().flatten().filter_map(FeedState::of_word).max()
}

/// `books` as one: rows summed where side and price agree (the fold's merge), each side best first,
/// `level` renumbered, `peak` and `step` null, every row's `ts_init` the newest across `books`
/// (the composite frame's knowable instant), and `venues` and `missing` as given.
#[must_use]
pub fn join(books: &[&RecordBatch], venues: &str, missing: Option<&str>) -> RecordBatch {
    let mut symbol = None;
    let mut ts_init = i64::MIN;
    let mut sides = [BTreeMap::<Decimal, Lv>::new(), BTreeMap::new()];
    for book in books {
        let (named, rows, _) = read(book);
        symbol = symbol.or(named);
        for r in rows.iter().filter(|r| !r.pulled()) {
            ts_init = ts_init.max(r.ts_init);
            sides[usize::from(!r.bid)]
                .entry(r.price)
                .and_modify(|lv| lv.add(r))
                .or_insert_with(|| Lv::of(r.price, r));
        }
    }
    let Some(symbol) = symbol else {
        return batch(&[]);
    };
    let named = Named {
        venues: Some(venues.to_owned()),
        missing: missing.map(str::to_owned),
    };
    let [bids, asks] = sides;
    let side = |bid: bool, lvs: Vec<&Lv>| {
        lvs.into_iter()
            .enumerate()
            .map(|(level, lv)| Out {
                ts_init,
                ..out(&symbol, bid, level, lv, None, None, &named)
            })
            .collect::<Vec<_>>()
    };
    let rows = [
        side(true, bids.values().rev().collect()),
        side(false, asks.values().collect()),
    ]
    .concat();
    batch(&rows)
}

/// A row seen in the slice: the last book's `size` (0 once pulled), `count`, `largest` and
/// `oldest`, the largest `peak`, `refilled` summed over its books, and `confirmed` of the last
/// book that stated it.
struct Seen {
    /// Left a capped side's window unstated: held at its last state rather than pulled.
    kept: bool,
    size: Decimal,
    peak: Decimal,
    count: Option<i64>,
    largest: Option<Decimal>,
    oldest: Option<i64>,
    refilled: Option<Decimal>,
    confirmed: Option<i64>,
}

/// One symbol's book over a slice of time.
pub struct Slice {
    item: Subject,
    ticks: Option<u16>,
    levels: Option<u16>,
    /// The provider's levels a side: a full side keeps the levels that leave its window.
    cap: Option<u16>,
    symbol: Option<String>,
    step: Option<Decimal>,
    ts_event: i64,
    bids: BTreeMap<Decimal, Seen>,
    asks: BTreeMap<Decimal, Seen>,
    /// Any book taken since the last frame was suspect (null: none said).
    suspect: Option<bool>,
    /// The last book's feed, framed until the next book.
    feed: Option<FeedState>,
    /// The last book's `venues` and `missing`, framed until the next book.
    named: Named,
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
            cap: None,
            symbol: None,
            step: None,
            ts_event: 0,
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            suspect: None,
            feed: None,
            named: Named::default(),
            raw: None,
            dirty: false,
        }
    }

    /// `Some`: keep a level that left a full side's window (`cap` live vendor rows) beyond its worst row.
    pub fn capped(&mut self, cap: Option<u16>) {
        self.cap = cap;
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
        let (symbol, rows, named) = read(book);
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
            self.suspect = None;
            self.bids.clear();
            self.asks.clear();
        }
        self.suspect = rows.iter().fold(self.suspect, |a, r| either(a, r.suspect));
        if let Some(r) = rows.iter().map(|r| r.ts_event).max() {
            self.ts_event = r;
        }
        self.feed = rows.iter().filter_map(|r| r.feed).max();
        self.named = named;
        let (bids, asks) = folded
            .as_ref()
            .map_or((&[][..], &[][..]), |f| (&f.bids[..], &f.asks[..]));
        let lost = self.feed == Some(FeedState::Lost);
        let full = |bid: bool| {
            self.cap.is_some_and(|cap| {
                rows.iter().filter(|r| r.bid == bid && !r.pulled()).count() >= usize::from(cap)
            })
        };
        let full = [full(true), full(false)];
        let best = |lvs: &[Lv]| lvs.iter().find(|lv| !lv.size.is_zero()).map(|lv| lv.price);
        let (best_bid, best_ask) = (best(bids), best(asks));
        for (bid, seen, lvs) in [(true, &mut self.bids, bids), (false, &mut self.asks, asks)] {
            if lost {
                seen.retain(|_, s| !s.kept);
            }
            let worst = (full[usize::from(!bid)] && !lost)
                .then(|| lvs.iter().rev().find(|lv| !lv.size.is_zero()))
                .flatten()
                .map(|lv| lv.price);
            for (price, s) in seen.iter_mut() {
                let beyond = worst.is_some_and(|w| if bid { *price < w } else { *price > w });
                s.kept = beyond && !s.size.is_zero() && s.confirmed.is_some();
                if !s.kept {
                    s.size = Decimal::ZERO;
                    s.count = None;
                    s.largest = None;
                    s.oldest = None;
                }
            }
            for lv in lvs {
                let s = seen.entry(lv.price).or_insert(Seen {
                    kept: false,
                    size: lv.size,
                    peak: lv.peak,
                    count: lv.count,
                    largest: None,
                    oldest: None,
                    refilled: None,
                    confirmed: None,
                });
                s.size = lv.size;
                s.peak = s.peak.max(lv.peak);
                s.count = lv.count;
                s.largest = lv.largest;
                s.oldest = lv.oldest;
                s.refilled = both(s.refilled, lv.refilled, |a, b| a + b);
                s.confirmed = lv.confirmed;
                s.kept = false;
            }
        }
        if let Some(ask) = best_ask {
            self.bids.retain(|price, s| !s.kept || *price < ask);
        }
        if let Some(bid) = best_bid {
            self.asks.retain(|price, s| !s.kept || *price > bid);
        }
        if let Some(f) = folded {
            self.step = Some(f.step);
        }
        self.dirty = true;
        closed
    }

    /// The slice's last state stamped at `close_ns`, then the next slice opens on it.
    pub fn close(&mut self, close_ns: i64) -> RecordBatch {
        let fresh = |_: &Decimal, s: &mut Seen| {
            !s.kept || s.confirmed.is_some_and(|c| close_ns - c < KEPT_NS)
        };
        self.bids.retain(fresh);
        self.asks.retain(fresh);
        let frame = self.frame(close_ns);
        self.bids.retain(|_, s| s.size > Decimal::ZERO);
        self.asks.retain(|_, s| s.size > Decimal::ZERO);
        for s in self.bids.values_mut().chain(self.asks.values_mut()) {
            s.peak = s.size;
            s.refilled = s.refilled.map(|_| Decimal::ZERO);
        }
        self.dirty = false;
        self.suspect = None;
        frame
    }

    fn frame(&self, close_ns: i64) -> RecordBatch {
        if self.ticks.is_none() {
            return self
                .raw
                .as_ref()
                .map_or_else(|| batch(&[]), |raw| self.restamp(raw, close_ns));
        }
        batch(&self.folded(close_ns))
    }

    /// A ticked slice's rows at `close_ns`: each side's best `levels` live rows, then the pulled
    /// rows priced among them, each with its peak and `step`.
    fn folded(&self, close_ns: i64) -> Vec<Out> {
        let (Some(symbol), Some(step)) = (&self.symbol, self.step) else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for (bid, seen) in [(true, &self.bids), (false, &self.asks)] {
            let best_first: Vec<(&Decimal, &Seen)> = if bid {
                seen.iter().rev().collect()
            } else {
                seen.iter().collect()
            };
            let (stated, pulled): (Vec<_>, Vec<_>) = best_first
                .into_iter()
                .partition(|(_, s)| s.size > Decimal::ZERO);
            let (kept, mut live): (Vec<_>, Vec<_>) = stated.into_iter().partition(|(_, s)| s.kept);
            live.extend(kept);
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
                    peak: s.peak,
                    count: s.count,
                    ts_event: self.ts_event,
                    ts_init: close_ns,
                    suspect: self.suspect,
                    largest: s.largest,
                    oldest: s.oldest,
                    refilled: s.refilled,
                    confirmed: s.confirmed,
                    feed: self.feed,
                };
                rows.push(out(
                    symbol,
                    bid,
                    level,
                    &lv,
                    Some(s.peak),
                    Some(step),
                    &self.named,
                ));
            }
        }
        rows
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

    /// `book` with every row's `suspect` set.
    fn suspect(book: &RecordBatch, flag: Option<bool>) -> RecordBatch {
        let mut cols = book.columns().to_vec();
        let i = book.schema().index_of("suspect").unwrap();
        cols[i] = std::sync::Arc::new(BooleanArray::from(vec![flag; book.num_rows()]));
        RecordBatch::try_new(book.schema(), cols).unwrap()
    }

    fn flags(b: &RecordBatch) -> Vec<Option<bool>> {
        let c = col::<BooleanArray>(b, "suspect").unwrap();
        (0..b.num_rows())
            .map(|i| c.is_valid(i).then(|| c.value(i)))
            .collect()
    }

    /// A slice is suspect where any book in it was, each level keeps its own confirmed, and its
    /// feed, venues and missing are the last book's until the next.
    #[test]
    fn a_slice_frames_any_suspect_each_levels_confirmed_and_the_last_books_feed_and_venues() {
        let one = |at| {
            let rows = [("bid", "5000.00", "3", None), ("ask", "5000.50", "5", None)];
            book("ESZ26", at, &rows)
        };
        let first = book(
            "ESZ26",
            10,
            &[
                ("bid", "5000.00", "1", None),
                ("bid", "4999.75", "2", None),
                ("ask", "5000.50", "5", None),
            ],
        );
        let first = marked(&suspect(&first, Some(false)), &[(Some(10), None); 3]);
        let second = |flag| {
            let stale = marked(&one(20), &[(Some(20), Some("stale")); 2]);
            named(&suspect(&stale, Some(flag)), Some("a,b"), Some("c"))
        };
        let stale = |at| mark(Some(at), Some("stale"));
        let mut slice = Slice::new(it("future:ESZ26"), Some(1), None);
        slice.take(&first);
        slice.take(&second(true));
        slice.take(&second(false));
        let frame = slice.close(100);
        assert_eq!(flags(&frame), [Some(true); 3], "one of its three books");
        assert_eq!(
            marks(&frame),
            [stale(20), stale(10), stale(20)],
            "each level its own confirmed"
        );
        assert_eq!(names(&frame), vec![name("a,b", Some("c")); 3]);

        let frame = slice.close(200);
        assert_eq!(flags(&frame), [None, None], "no book since");
        let last = "no book since: still the last book's";
        assert_eq!(marks(&frame), [stale(20), stale(20)], "{last} feed");
        assert_eq!(names(&frame), vec![name("a,b", Some("c")); 2], "{last}");

        let live = marked(&one(210), &[(Some(210), None); 2]);
        slice.take(&named(&suspect(&live, Some(false)), Some("a,b,c"), None));
        let frame = slice.close(300);
        assert_eq!(flags(&frame), [Some(false), Some(false)]);
        assert_eq!(marks(&frame), vec![mark(Some(210), None); 2]);
        assert_eq!(names(&frame), vec![name("a,b,c", None); 2]);

        slice.take(&one(310));
        let frame = slice.close(400);
        assert_eq!(flags(&frame), [None, None], "a book that says nothing");
        assert_eq!(marks(&frame), vec![mark(None, None); 2]);
        assert_eq!(names(&frame), [(None, None), (None, None)]);
    }

    /// `book` with each row's `(confirmed, feed)` set.
    fn marked(book: &RecordBatch, each: &[(Option<i64>, Option<&str>)]) -> RecordBatch {
        let mut cols = book.columns().to_vec();
        let schema = book.schema();
        cols[schema.index_of("confirmed").unwrap()] =
            std::sync::Arc::new(each.iter().map(|m| m.0).collect::<Int64Array>());
        cols[schema.index_of("feed").unwrap()] =
            std::sync::Arc::new(each.iter().map(|m| m.1).collect::<StringArray>());
        RecordBatch::try_new(schema, cols).unwrap()
    }

    fn marks(b: &RecordBatch) -> Vec<(Option<i64>, Option<String>)> {
        let confirmed = col::<Int64Array>(b, "confirmed").unwrap();
        let feed = col::<StringArray>(b, "feed").unwrap();
        (0..b.num_rows())
            .map(|i| {
                (
                    confirmed.is_valid(i).then(|| confirmed.value(i)),
                    feed.is_valid(i).then(|| feed.value(i).to_owned()),
                )
            })
            .collect()
    }

    fn mark(confirmed: Option<i64>, feed: Option<&str>) -> (Option<i64>, Option<String>) {
        (confirmed, feed.map(Into::into))
    }

    /// `book` with every row's `venues` and `missing` set.
    fn named(book: &RecordBatch, venues: Option<&str>, missing: Option<&str>) -> RecordBatch {
        let mut cols = book.columns().to_vec();
        let schema = book.schema();
        let n = book.num_rows();
        cols[schema.index_of("venues").unwrap()] =
            std::sync::Arc::new(StringArray::from(vec![venues; n]));
        cols[schema.index_of("missing").unwrap()] =
            std::sync::Arc::new(StringArray::from(vec![missing; n]));
        RecordBatch::try_new(schema, cols).unwrap()
    }

    fn names(b: &RecordBatch) -> Vec<(Option<String>, Option<String>)> {
        let at = |name: &str, i: usize| {
            let c = col::<StringArray>(b, name).unwrap();
            c.is_valid(i).then(|| c.value(i).to_owned())
        };
        (0..b.num_rows())
            .map(|i| (at("venues", i), at("missing", i)))
            .collect()
    }

    fn name(venues: &str, missing: Option<&str>) -> (Option<String>, Option<String>) {
        (Some(venues.into()), missing.map(Into::into))
    }

    /// A row's `(side, level, price, size, count, largest, oldest, refilled, ts_event, ts_init)`.
    type Joint = (
        String,
        i64,
        Decimal,
        Decimal,
        Option<i64>,
        Option<Decimal>,
        Option<i64>,
        Option<Decimal>,
        i64,
        i64,
    );

    fn joints(b: &RecordBatch) -> Vec<Joint> {
        let s = |n: &str, i: usize| col::<StringArray>(b, n).unwrap().value(i).to_owned();
        let dc = |n: &str, i: usize| dec_at(col::<Decimal128Array>(b, n).unwrap(), i);
        let int = |n: &str, i: usize| {
            let c = col::<Int64Array>(b, n).unwrap();
            c.is_valid(i).then(|| c.value(i))
        };
        (0..b.num_rows())
            .map(|i| {
                (
                    s("side", i),
                    int("level", i).unwrap(),
                    dc("price", i).unwrap(),
                    dc("size", i).unwrap(),
                    int("count", i),
                    dc("largest", i),
                    int("oldest", i),
                    dc("refilled", i),
                    int("ts_event", i).unwrap(),
                    int("ts_init", i).unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn joined_books_sum_where_side_and_price_agree_by_the_folds_merge() {
        let one = derived(
            10,
            [
                (Some("2"), Some(4), Some("1")),
                (None, None, None),
                (Some("2"), Some(4), None),
            ],
        );
        let one = marked(
            &suspect(&one, Some(false)),
            &[(Some(7), None), (Some(7), None), (Some(7), None)],
        );
        let mut two = derived(
            20,
            [
                (Some("3"), Some(6), Some("2")),
                (None, None, None),
                (Some("1"), Some(2), None),
            ],
        );
        two = marked(
            &suspect(&two, Some(true)),
            &[
                (Some(9), Some("stale")),
                (Some(9), Some("stale")),
                (Some(9), Some("stale")),
            ],
        );
        let counted = book("ESZ26", 5, &[("bid", "4999.00", "4", Some(2))]);
        let counted2 = book(
            "ESZ26",
            6,
            &[
                ("bid", "4999.00", "1", Some(3)),
                ("ask", "5001.00", "1", Some(1)),
            ],
        );
        let j = join(&[&one, &two, &counted, &counted2], "a,b", Some("c"));
        let row = |side: &str,
                   level,
                   price: &str,
                   size: &str,
                   count,
                   largest: Option<&str>,
                   oldest,
                   refilled: Option<&str>,
                   event,
                   init| {
            (
                side.to_owned(),
                level,
                d(price),
                d(size),
                count,
                largest.map(d),
                oldest,
                refilled.map(d),
                event,
                init,
            )
        };
        assert_eq!(
            joints(&j),
            [
                row(
                    "bid",
                    0,
                    "5000.25",
                    "6",
                    None,
                    Some("3"),
                    Some(4),
                    Some("3"),
                    20,
                    20
                ),
                row("bid", 1, "5000.00", "10", None, None, None, None, 20, 20),
                row("bid", 2, "4999.00", "5", Some(5), None, None, None, 6, 20),
                row(
                    "ask",
                    0,
                    "5001.00",
                    "5",
                    None,
                    Some("2"),
                    Some(2),
                    None,
                    20,
                    20
                ),
            ],
            "sizes add; count only where every row states one; largest max, oldest min, refilled adds, ts_event newest per price, ts_init newest across the frame"
        );
        assert_eq!(flags(&j)[..2], [Some(true), Some(true)]);
        assert_eq!(
            marks(&j)[0],
            mark(Some(9), Some("stale")),
            "confirmed newest, feed worst"
        );
        assert_eq!(names(&j), vec![name("a,b", Some("c")); 4]);
        for c in ["peak", "step"] {
            assert_eq!(j.column_by_name(c).unwrap().null_count(), 4, "{c}");
        }
        assert_eq!(feed_of(&j), Some(FeedState::Stale));
        assert_eq!(feed_of(&one), None, "a live book");
    }

    #[test]
    fn a_crossed_join_keeps_both_rows() {
        let a = book(
            "BTC/USD",
            1,
            &[("bid", "100.5", "1", None), ("ask", "101", "1", None)],
        );
        let b = book(
            "BTC/USD",
            2,
            &[("bid", "99", "2", None), ("ask", "100", "2", None)],
        );
        let j = join(&[&a, &b], "a,b", None);
        let rows: Vec<_> = joints(&j).into_iter().map(|r| (r.0, r.1, r.2)).collect();
        assert_eq!(
            rows,
            [
                ("bid".to_owned(), 0, d("100.5")),
                ("bid".to_owned(), 1, d("99")),
                ("ask".to_owned(), 0, d("100")),
                ("ask".to_owned(), 1, d("101")),
            ]
        );
        assert_eq!(names(&j), vec![name("a,b", None); 4]);
        let mut slice = Slice::new(it("crypto:BTC/USD"), Some(1), None);
        slice.take(&j);
        assert_eq!(
            slice.close(3).num_rows(),
            4,
            "a crossed composite passes a slice whole"
        );
    }

    type Derived = (Option<&'static str>, Option<i64>, Option<&'static str>);

    /// ES bids at 5000.25 and 5000.00 (one row at 4 ticks) and an ask at 5001.00, at `at`, with
    /// each row's `(largest, oldest, refilled)`.
    fn derived(at: i64, each: [Derived; 3]) -> RecordBatch {
        let sides = [
            ("bid", "5000.25", "3"),
            ("bid", "5000.00", "5"),
            ("ask", "5001.00", "2"),
        ];
        let rows: Vec<Out> = sides
            .iter()
            .zip(each)
            .enumerate()
            .map(
                |(level, ((side, price, size), (largest, oldest, refilled)))| Out {
                    symbol: "ESZ26".into(),
                    ts_event: at,
                    ts_init: at,
                    side: Some((*side).into()),
                    level: i64::try_from(level).unwrap(),
                    price: Some(d(price)),
                    size: Some(d(size)),
                    largest: largest.map(d),
                    oldest,
                    refilled: refilled.map(d),
                    ..Out::default()
                },
            )
            .collect();
        to_batch(&rows).unwrap()
    }

    /// Each row's `(largest, oldest, refilled)` as text.
    fn reads(b: &RecordBatch) -> Vec<(Option<String>, Option<i64>, Option<String>)> {
        let text = |name: &str, i: usize| {
            dec_at(col::<Decimal128Array>(b, name).unwrap(), i).map(|v| v.normalize().to_string())
        };
        let oldest = col::<Int64Array>(b, "oldest").unwrap();
        (0..b.num_rows())
            .map(|i| {
                (
                    text("largest", i),
                    oldest.is_valid(i).then(|| oldest.value(i)),
                    text("refilled", i),
                )
            })
            .collect()
    }

    fn read_of(
        largest: Option<&str>,
        oldest: Option<i64>,
        refilled: Option<&str>,
    ) -> (Option<String>, Option<i64>, Option<String>) {
        (largest.map(Into::into), oldest, refilled.map(Into::into))
    }

    #[test]
    fn a_fold_keeps_its_rows_suspect_venues_confirmed_feed_and_order_reads() {
        let es = it("future:ESZ26");
        let b = book(
            "ESZ26",
            10,
            &[("bid", "5000.25", "3", None), ("ask", "5000.50", "5", None)],
        );
        assert_eq!(flags(&fold(&es, &b, 4, None)), [None, None]);
        for flag in [Some(true), Some(false)] {
            assert_eq!(
                flags(&fold(&es, &suspect(&b, flag), 4, None)),
                [flag, flag],
                "{flag:?}"
            );
        }
        assert_eq!(
            names(&fold(&es, &b, 4, None)),
            [(None, None), (None, None)],
            "one provider's book"
        );
        let two = named(&b, Some("a,b"), Some("c"));
        assert_eq!(
            names(&fold(&es, &two, 4, None)),
            vec![name("a,b", Some("c")); 2]
        );

        let b = book(
            "ESZ26",
            10,
            &[
                ("bid", "5000.25", "3", None),
                ("bid", "5000.00", "2", None),
                ("ask", "5001.00", "5", None),
            ],
        );
        let b = marked(
            &b,
            &[
                (Some(7), Some("behind")),
                (Some(9), Some("stale")),
                (None, Some("lost")),
            ],
        );
        assert_eq!(
            marks(&fold(&es, &b, 4, None)),
            [mark(Some(9), Some("stale")), mark(None, Some("lost"))],
            "a row's newest confirmed and highest feed"
        );
        assert_eq!(
            marks(&cut(&b, Some(1))),
            [mark(Some(7), Some("behind")), mark(None, Some("lost"))],
            "a cut joins nothing"
        );

        let b = derived(
            10,
            [
                (Some("2"), Some(7), Some("1")),
                (Some("4"), Some(3), Some("2")),
                (Some("2"), Some(9), Some("0")),
            ],
        );
        assert_eq!(
            reads(&fold(&es, &b, 4, None)),
            [
                read_of(Some("4"), Some(3), Some("3")),
                read_of(Some("2"), Some(9), Some("0"))
            ],
            "the largest's max, the oldest's min, refilled's sum"
        );
        let b = derived(10, [(None, None, None); 3]);
        assert_eq!(
            reads(&fold(&es, &b, 4, None)),
            [read_of(None, None, None), read_of(None, None, None)],
            "a book not built from orders"
        );
    }

    #[test]
    fn a_slice_frames_its_last_books_largest_and_oldest_and_sums_refilled_to_the_close() {
        let last = |l: &'static str, o: i64| {
            [
                (Some(l), Some(o), None),
                (Some(l), Some(o), None),
                (Some("2"), Some(1), None),
            ]
        };
        let refilled = |r: &'static str| {
            [
                (None, None, Some(r)),
                (None, None, Some("0")),
                (None, None, None),
            ]
        };
        let none = read_of(None, None, None);
        for (case, books, closes) in [
            (
                "the last book's largest and oldest",
                vec![derived(10, last("5", 2)), derived(20, last("3", 8))],
                vec![(
                    100,
                    [
                        read_of(Some("3"), Some(8), None),
                        read_of(Some("2"), Some(1), None),
                    ],
                )],
            ),
            (
                "refilled over its books, none with no book since",
                vec![derived(10, refilled("2")), derived(20, refilled("3"))],
                vec![
                    (100, [read_of(None, None, Some("5")), none.clone()]),
                    (200, [read_of(None, None, Some("0")), none.clone()]),
                ],
            ),
            (
                "a book not built from orders",
                vec![derived(10, [(None, None, None); 3])],
                vec![
                    (100, [none.clone(), none.clone()]),
                    (200, [none.clone(), none.clone()]),
                ],
            ),
        ] {
            let mut slice = Slice::new(it("future:ESZ26"), Some(4), None);
            for book in &books {
                slice.take(book);
            }
            for (at, framed) in closes {
                assert_eq!(reads(&slice.close(at)), framed, "{case}, closed at {at}");
            }
        }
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
    fn a_fold_floors_to_multiples_of_its_step_from_zero_and_sums_the_live_rows() {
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
        assert_eq!(
            read_frame(&folded),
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

        for (case, item, book, ticks, levels, rows) in [
            (
                "the two best rows a side",
                "future:ESZ26",
                book(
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
                ),
                4,
                Some(2),
                vec![
                    row("bid", 0, "5000", "1", None),
                    row("bid", 1, "4999", "2", None),
                    row("ask", 0, "5000", "1", None),
                    row("ask", 1, "5001", "2", None),
                ],
            ),
            (
                "a coin at 60000, on a cent grid",
                "crypto:BTC/USD",
                book(
                    "BTC/USD",
                    10,
                    &[
                        ("bid", "60000.004", "1", None),
                        ("ask", "60000.016", "2", None),
                    ],
                ),
                1,
                None,
                vec![
                    row("bid", 0, "60000", "1", None),
                    row("ask", 0, "60000.02", "2", None),
                ],
            ),
            (
                "a coin at 0.5, four figures under: 0.1 / 1000",
                "crypto:X/USD",
                book("X/USD", 10, &[("bid", "0.50001", "1", None)]),
                10,
                None,
                vec![row("bid", 0, "0.5", "1", None)],
            ),
            (
                "a pulled row dropped, and no peak answered",
                "future:ESZ26",
                peaked(
                    10,
                    &[
                        ("bid", "5000.00", "3", Some("9")),
                        ("bid", "4999.00", "0", Some("5")),
                        ("ask", "5001.00", "2", None),
                    ],
                ),
                4,
                None,
                vec![
                    row("bid", 0, "5000", "3", None),
                    row("ask", 0, "5001", "2", None),
                ],
            ),
        ] {
            assert_eq!(
                read_frame(&fold(&it(item), &book, ticks, levels)),
                rows,
                "{case}"
            );
        }
    }

    /// A slice frames its live rows, `levels` of them a side, then each level pulled in it, priced
    /// among those kept, as a zero row with its peak.
    #[test]
    fn a_pulled_level_is_a_zero_row_with_its_peak_after_the_live_rows_levels_keeps() {
        for (case, levels, books, framed) in [
            (
                "4999.75 is pulled, 5000.00 grows then shrinks, 5000.50 appears",
                None,
                vec![
                    vec![
                        ("bid", "5000.00", "4", None),
                        ("bid", "4999.75", "9", None),
                        ("ask", "5000.25", "2", None),
                    ],
                    vec![("bid", "5000.00", "7", None), ("ask", "5000.25", "2", None)],
                    vec![
                        ("bid", "5000.00", "3", None),
                        ("ask", "5000.25", "1", None),
                        ("ask", "5000.50", "6", None),
                    ],
                ],
                vec![
                    row("bid", 0, "5000", "3", Some("7")),
                    row("bid", 1, "4999.75", "0", Some("9")),
                    row("ask", 0, "5000.25", "1", Some("2")),
                    row("ask", 1, "5000.5", "6", Some("6")),
                ],
            ),
            (
                "two levels: 4999.75 is pulled among them, 4990.00 below the worst kept",
                Some(2),
                vec![
                    vec![
                        ("bid", "5000.00", "1", None),
                        ("bid", "4999.75", "1", None),
                        ("bid", "4999.50", "1", None),
                        ("bid", "4990.00", "8", None),
                        ("ask", "5000.25", "1", None),
                    ],
                    vec![
                        ("bid", "5000.00", "2", None),
                        ("bid", "4999.50", "3", None),
                        ("bid", "4999.25", "4", None),
                        ("ask", "5000.25", "1", None),
                    ],
                ],
                vec![
                    row("bid", 0, "5000", "2", Some("2")),
                    row("bid", 1, "4999.5", "3", Some("3")),
                    row("bid", 2, "4999.75", "0", Some("1")),
                    row("ask", 0, "5000.25", "1", Some("1")),
                ],
            ),
        ] {
            let mut slice = Slice::new(it("future:ESZ26"), Some(1), levels);
            let mut at = 0;
            for rows in &books {
                at += 10;
                assert!(slice.take(&book("ESZ26", at, rows)).is_none(), "{case}");
            }
            let frame = slice.close(1_000);
            assert_eq!(read_frame(&frame), framed, "{case}");
            assert!(
                read_frame(&frame)
                    .iter()
                    .all(|r| r.4.as_deref().map(d) >= Some(d(&r.3))),
                "{case}: peak >= size"
            );
            for (stamp, of) in [("ts_init", 1_000), ("ts_event", at)] {
                let stamped = col::<Int64Array>(&frame, stamp).unwrap();
                let all = (0..4).all(|i| stamped.value(i) == of);
                assert!(all, "{case}: {stamp}");
            }
        }
    }

    /// Each step is the books taken, the close, and the frame it answers.
    #[test]
    fn a_slice_frames_each_rows_size_and_its_peak_since_the_last_close() {
        let one = |at, size| book("ESZ26", at, &[("bid", "5000.00", size, None)]);
        let bid = |size, peak| vec![row("bid", 0, "5000", size, Some(peak))];
        for (case, ticks, steps) in [
            (
                "an unchanged slice frames its state again, its peak reset",
                1,
                vec![
                    (vec![one(10, "9"), one(20, "2")], 100, bid("2", "9")),
                    (vec![], 200, bid("2", "2")),
                ],
            ),
            (
                "an unseen slice frames none; an empty book pulls every row, gone after its frame",
                1,
                vec![
                    (vec![], 100, vec![]),
                    (
                        vec![one(10, "2"), book("ESZ26", 20, &[])],
                        100,
                        bid("0", "2"),
                    ),
                    (vec![], 200, vec![]),
                ],
            ),
            (
                "a pulled row seen once, with its peak",
                4,
                vec![(
                    vec![peaked(
                        10,
                        &[
                            ("bid", "5000.00", "3", None),
                            ("bid", "4999.00", "0", Some("5")),
                            ("ask", "5001.00", "2", None),
                        ],
                    )],
                    20,
                    vec![
                        row("bid", 0, "5000", "3", Some("3")),
                        row("bid", 1, "4999", "0", Some("5")),
                        row("ask", 0, "5001", "2", Some("2")),
                    ],
                )],
            ),
            (
                "a row's incoming peak above its size",
                4,
                vec![(
                    vec![
                        peaked(
                            10,
                            &[
                                ("bid", "5000.00", "3", Some("9")),
                                ("ask", "5001.00", "2", None),
                            ],
                        ),
                        peaked(
                            11,
                            &[
                                ("bid", "5000.00", "4", Some("4")),
                                ("ask", "5001.00", "2", None),
                            ],
                        ),
                    ],
                    20,
                    vec![
                        row("bid", 0, "5000", "4", Some("9")),
                        row("ask", 0, "5001", "2", Some("2")),
                    ],
                )],
            ),
            (
                "a folded row's incoming peak, its sum or a member's peak",
                4,
                vec![(
                    vec![peaked(
                        10,
                        &[
                            ("bid", "5000.25", "1", Some("6")),
                            ("bid", "5000.00", "2", None),
                            ("ask", "5001.00", "2", None),
                            ("ask", "5001.25", "3", None),
                        ],
                    )],
                    20,
                    vec![
                        row("bid", 0, "5000", "3", Some("6")),
                        row("ask", 0, "5001", "5", Some("5")),
                    ],
                )],
            ),
        ] {
            let mut slice = Slice::new(it("future:ESZ26"), Some(ticks), None);
            for (step, (books, at, rows)) in steps.into_iter().enumerate() {
                for book in &books {
                    slice.take(book);
                }
                assert_eq!(read_frame(&slice.close(at)), rows, "{case}: step {step}");
            }
        }
    }

    #[test]
    fn a_grid_change_closes_a_slice_that_took_a_book_since_its_last_frame() {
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

        let mut slice = Slice::new(it("equity:AAPL"), Some(1), None);
        slice.take(&book("AAPL", 10, &[("bid", "200.00", "5", None)]));
        slice.close(100);
        assert!(
            slice
                .take(&book("AAPL", 110, &[("bid", "0.50", "7", None)]))
                .is_none(),
            "no book since the frame at 100"
        );
        assert_eq!(
            read_frame(&slice.close(200)),
            vec![row("bid", 0, "0.5", "7", Some("7"))]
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

    /// A book of `(side, price, size, peak)` at `at` for ES.
    fn peaked(at: i64, rows: &[(&str, &str, &str, Option<&str>)]) -> RecordBatch {
        let rows: Vec<Out> = rows
            .iter()
            .enumerate()
            .map(|(level, (side, price, size, peak))| Out {
                symbol: "ESZ26".into(),
                ts_event: at,
                ts_init: at,
                side: Some((*side).into()),
                level: i64::try_from(level).unwrap(),
                price: Some(d(price)),
                size: Some(d(size)),
                peak: peak.map(d),
                ..Out::default()
            })
            .collect();
        to_batch(&rows).unwrap()
    }

    /// An ES book of `(side, price, size)` at `at`, each row confirmed at `at`, its feed `feed`.
    fn confirmed(at: i64, feed: Option<&str>, rows: &[(&str, &str, &str)]) -> RecordBatch {
        let rows: Vec<_> = rows.iter().map(|(s, p, z)| (*s, *p, *z, None)).collect();
        let b = book("ESZ26", at, &rows);
        marked(&b, &vec![(Some(at), feed); b.num_rows()])
    }

    /// A slice capped at 2 that took [`moving_up`]: 4999.75 left the window.
    fn moved() -> Slice {
        let mut slice = Slice::new(it("future:ESZ26"), Some(1), None);
        slice.capped(Some(2));
        for book in moving_up() {
            slice.take(&book);
        }
        slice
    }

    /// Bids 5000.00 and 4999.75, asks 5000.50 and 5000.75 at 10, then the bids up a tick at 20.
    fn moving_up() -> [RecordBatch; 2] {
        let asks = [("ask", "5000.50", "1"), ("ask", "5000.75", "1")];
        let first = [("bid", "5000.00", "1"), ("bid", "4999.75", "2")];
        let second = [("bid", "5000.25", "3"), ("bid", "5000.00", "4")];
        [(10, first), (20, second)]
            .map(|(at, bids)| confirmed(at, None, &[&bids[..], &asks].concat()))
    }

    #[test]
    fn a_capped_slice_keeps_a_level_that_left_its_window_at_its_last_size_and_instant() {
        let mut slice = moved();
        let rows = vec![
            row("bid", 0, "5000.25", "3", Some("3")),
            row("bid", 1, "5000", "4", Some("4")),
            row("bid", 2, "4999.75", "2", Some("2")),
            row("ask", 0, "5000.5", "1", Some("1")),
            row("ask", 1, "5000.75", "1", Some("1")),
        ];
        let instants = [20, 20, 10, 20, 20].map(|c| mark(Some(c), None));
        let frame = slice.close(100);
        assert_eq!(read_frame(&frame), rows);
        assert_eq!(
            marks(&frame),
            instants,
            "the kept level at its last book's instant"
        );
        let again = slice.close(200);
        assert_eq!(read_frame(&again), rows, "kept across closes");
        assert_eq!(marks(&again), instants);
        let back = [
            ("bid", "5000.00", "5"),
            ("bid", "4999.75", "6"),
            ("ask", "5000.50", "1"),
            ("ask", "5000.75", "1"),
        ];
        slice.take(&confirmed(210, None, &back));
        let frame = slice.close(300);
        assert_eq!(
            read_frame(&frame)[..3],
            [
                row("bid", 0, "5000", "5", Some("5")),
                row("bid", 1, "4999.75", "6", Some("6")),
                row("bid", 2, "5000.25", "0", Some("3")),
            ],
            "restated, it is live again"
        );
        assert!(marks(&frame)[..2].iter().all(|m| m.0 == Some(210)));
    }

    /// A level its book no longer states is pulled, not kept, inside a full side's window, on a
    /// side stating under its cap and on a slice never capped.
    #[test]
    fn a_level_absent_inside_the_window_under_the_cap_or_from_an_uncapped_slice_is_pulled() {
        let three = [
            ("bid", "5000.00", "1"),
            ("bid", "4999.75", "2"),
            ("bid", "4999.50", "3"),
        ];
        let then = |two| [confirmed(10, None, &three), confirmed(20, None, two)];
        let uncapped = vec![
            row("bid", 0, "5000.25", "3", Some("3")),
            row("bid", 1, "5000", "4", Some("4")),
            row("bid", 2, "4999.75", "0", Some("2")),
            row("ask", 0, "5000.5", "1", Some("1")),
            row("ask", 1, "5000.75", "1", Some("1")),
        ];
        for (case, cap, books, framed) in [
            (
                "inside the window",
                Some(Some(2)),
                then(&[("bid", "5000.00", "1"), ("bid", "4999.50", "3")]),
                vec![
                    row("bid", 0, "5000", "1", Some("1")),
                    row("bid", 1, "4999.5", "3", Some("3")),
                    row("bid", 2, "4999.75", "0", Some("2")),
                ],
            ),
            (
                "a side under its cap",
                Some(Some(3)),
                then(&[("bid", "5000.25", "4"), ("bid", "5000.00", "1")]),
                vec![
                    row("bid", 0, "5000.25", "4", Some("4")),
                    row("bid", 1, "5000", "1", Some("1")),
                    row("bid", 2, "4999.75", "0", Some("2")),
                    row("bid", 3, "4999.5", "0", Some("3")),
                ],
            ),
            ("never capped", None, moving_up(), uncapped.clone()),
            ("capped(None)", Some(None), moving_up(), uncapped),
        ] {
            let mut slice = Slice::new(it("future:ESZ26"), Some(1), None);
            if let Some(cap) = cap {
                slice.capped(cap);
            }
            for book in &books {
                slice.take(book);
            }
            assert_eq!(read_frame(&slice.close(100)), framed, "{case}");
            let stated: Vec<_> = framed.into_iter().filter(|r| r.3 != "0").collect();
            let next = read_frame(&slice.close(200));
            assert_eq!(next, stated, "{case}: the pulled gone");
        }
    }

    #[test]
    fn a_kept_level_the_other_side_reaches_is_dropped() {
        let mut slice = Slice::new(it("future:ESZ26"), Some(1), None);
        slice.capped(Some(2));
        let bids = [("bid", "5000.00", "1"), ("bid", "4999.75", "1")];
        let high = [("ask", "5001.25", "2"), ("ask", "5001.50", "3")];
        slice.take(&confirmed(10, None, &[&bids[..], &high].concat()));
        let low = [("ask", "5000.50", "1"), ("ask", "5000.75", "1")];
        slice.take(&confirmed(20, None, &[&bids[..], &low].concat()));
        // A crossed book: the best bid reaches the kept ask 5001.25, not 5001.50.
        let crossing = [("bid", "5001.25", "5"), ("bid", "5001.00", "5")];
        slice.take(&confirmed(30, None, &[&crossing[..], &low].concat()));
        let asks: Vec<_> = read_frame(&slice.close(100))
            .into_iter()
            .filter(|r| r.0 == "ask")
            .collect();
        assert_eq!(
            asks,
            vec![
                row("ask", 0, "5000.5", "1", Some("1")),
                row("ask", 1, "5000.75", "1", Some("1")),
                row("ask", 2, "5001.5", "3", Some("3")),
            ],
            "dropped, not pulled"
        );
    }

    #[test]
    fn kept_levels_go_after_ten_minutes_and_on_a_lost_book() {
        let mut slice = moved();
        assert_eq!(slice.close(10 + KEPT_NS - 1).num_rows(), 5);
        let frame = read_frame(&slice.close(10 + KEPT_NS));
        assert_eq!(frame.len(), 4, "4999.75 confirmed at 10 is gone");
        assert!(frame.iter().all(|r| r.2 != "4999.75"));

        let mut slice = moved();
        let window = [
            ("bid", "5000.25", "3"),
            ("bid", "5000.00", "4"),
            ("ask", "5000.50", "1"),
            ("ask", "5000.75", "1"),
        ];
        slice.take(&confirmed(30, Some("lost"), &window));
        assert_eq!(
            slice.close(100).num_rows(),
            4,
            "a lost book clears the kept"
        );
        let up = [
            ("bid", "5000.50", "1"),
            ("bid", "5000.25", "3"),
            ("ask", "5000.75", "1"),
            ("ask", "5001.00", "1"),
        ];
        slice.take(&confirmed(110, Some("lost"), &up));
        let frame = read_frame(&slice.close(200));
        assert!(
            frame.contains(&row("bid", 2, "5000", "0", Some("4"))),
            "a lost book keeps nothing new: 5000.00 is pulled"
        );
        assert_eq!(slice.close(300).num_rows(), 4);
    }
}
