//! The order-flow rows: each is a pure function of the batches handed to it.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::mem;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use taji_sdk::hub::{Depth as Books, DepthLevel, Trades};
use taji_sdk::{Batch, Decimal, Item, Platform, Query, Refusal};

taji_sdk::products!();

pub mod book_studies;
pub mod studies;

/// The item's book a frame every `span`; `band` caps the rows a side, nearest the touch first.
pub fn books(item: &Item, band: Option<i64>, span: Duration) -> Query<Books> {
    let q = Books::of(item).every(span);
    match band {
        // The word's declared bounds (1 to 1000) fit a u16.
        Some(n) => q.levels(n as u16),
        None => q,
    }
}

/// The ticks of `grid` a row at least `row` wide in price spans: 1 to 1000, 1 where `row` is 0.
pub fn ticks_of(row: f64, grid: Decimal) -> u16 {
    if row <= 0.0 || grid <= Decimal::ZERO {
        return 1;
    }
    let ticks = Decimal::try_from(row).map_or(Decimal::MAX, |row| (row / grid).ceil());
    u16::try_from(ticks.clamp(Decimal::ONE, Decimal::from(1000))).unwrap_or(1)
}

pub(crate) fn size(d: Decimal) -> f64 {
    f64::try_from(d).unwrap_or(0.0)
}

/// A column of the book `span_ms` wide, stamped at its start: the peak size at each price, the larger of the sides' where a pulled level and a live one share it. `None` where the frame states no step.
/// A frame's `knowable_ms` is its slice's close (`depth` with `every`), so the span it sums is the one before that instant.
pub fn heat(batch: &Batch<Books>, span_ms: i64) -> Option<Depth> {
    let c = column(batch, span_ms, |r| r.peak.or(r.size).map(size))?;
    let (bid, ask) = touch(batch);
    Some(Depth {
        ts_utc: c.ts_ms / 1000,
        ts_ms: c.ts_ms,
        span_ms,
        step: c.step,
        price: c.price,
        value: c.value,
        bid,
        ask,
        levels: c.levels,
        venues: c.venues,
        missing: c.missing,
        feed: c.feed,
    })
}

/// A [`heat`] row of each frame of a book tape's answer (`depth` at `tape=<width>`), its rows split by `ts_init`, a frame's close.
pub fn heats(batch: &Batch<Books>, span_ms: i64) -> Vec<Depth> {
    batch
        .rows
        .chunk_by(|a, b| a.ts_init == b.ts_init)
        .filter_map(|rows| {
            let close_ms = rows[0].ts_init.div_euclid(1_000_000);
            let frame = Batch {
                rows: rows.to_vec(),
                knowable_utc: close_ms.div_euclid(1000),
                knowable_ms: close_ms,
                symbol: batch.symbol.clone(),
                shut: None,
                gap: None,
                spot: None,
                scope: batch.scope.clone(),
                cursor: None,
                provider: batch.provider.clone(),
                sampled: batch.sampled,
                delay_s: batch.delay_s,
            };
            heat(&frame, span_ms)
        })
        .collect()
}

/// A second's column of the largest single order resting at each price, stamped as [`heat`] is; a level with no `largest` is no cell.
pub fn largest(batch: &Batch<Books>) -> Option<Largest> {
    let c = column(batch, 1000, |r| r.largest.map(size))?;
    Some(Largest {
        ts_utc: c.ts_ms / 1000,
        ts_ms: c.ts_ms,
        span_ms: 1000,
        step: c.step,
        price: c.price,
        value: c.value,
        levels: c.levels,
        venues: c.venues,
        feed: c.feed,
    })
}

/// A second's column of how long each price's oldest order has rested, in seconds at the second's close (the batch's `knowable_ms`), stamped as [`heat`] is; a level with no `oldest` is no cell.
pub fn resting(batch: &Batch<Books>) -> Option<Resting> {
    let close_ns = batch.knowable_ms * 1_000_000;
    let c = column(batch, 1000, |r| {
        r.oldest.map(|ns| (close_ns - ns) as f64 / 1e9)
    })?;
    Some(Resting {
        ts_utc: c.ts_ms / 1000,
        ts_ms: c.ts_ms,
        span_ms: 1000,
        step: c.step,
        price: c.price,
        value: c.value,
        levels: c.levels,
        venues: c.venues,
        feed: c.feed,
    })
}

/// The parts every heat product's row shares.
struct Column {
    ts_ms: i64,
    step: Decimal,
    price: Vec<Decimal>,
    value: Vec<f64>,
    levels: Option<i64>,
    venues: Option<String>,
    missing: Option<String>,
    feed: Option<String>,
}

/// The largest `value` of the rows at each price; `None` where the frame states no step.
fn column(
    batch: &Batch<Books>,
    span_ms: i64,
    value: impl Fn(&DepthLevel) -> Option<f64>,
) -> Option<Column> {
    let step = batch.rows.iter().find_map(|r| r.step)?;
    let mut cells = BTreeMap::new();
    for r in &batch.rows {
        if let Some((price, v)) = r.price.zip(value(r)) {
            let cell: &mut f64 = cells.entry(price).or_insert(f64::MIN);
            *cell = cell.max(v);
        }
    }
    Some(Column {
        ts_ms: (batch.knowable_ms - 1).div_euclid(span_ms) * span_ms,
        step,
        price: cells.keys().copied().collect(),
        value: cells.values().copied().collect(),
        levels: batch.scope.as_ref().and_then(|s| s.levels).map(i64::from),
        // A composite's providers are frame facts on every row; one provider's venues are its scope's.
        venues: batch
            .rows
            .iter()
            .find_map(|r| r.venues.clone())
            .or_else(|| {
                let venues = batch.scope.as_ref()?.venues.as_ref()?;
                Some(venues.join(","))
            }),
        missing: batch.rows.iter().find_map(|r| r.missing.clone()),
        feed: worst_feed(batch),
    })
}

/// The worst `feed` any row carries: a composite's rows each carry their own venue's.
fn worst_feed(batch: &Batch<Books>) -> Option<String> {
    const WORSE: [&str; 3] = ["behind", "stale", "lost"];
    let rank = |f: &str| WORSE.iter().position(|w| *w == f);
    batch
        .rows
        .iter()
        .filter_map(|r| r.feed.as_deref())
        .max_by_key(|f| rank(f))
        .map(str::to_owned)
}

/// A second's iceberg refills, a mark at each price where the book's `refilled` is above zero, sized by the sum there.
/// Stamped at the second's start, as [`heat`] is.
pub fn icebergs(batch: &Batch<Books>) -> Vec<Icebergs> {
    let start_ms = (batch.knowable_ms - 1).div_euclid(1000) * 1000;
    let mut marks = BTreeMap::new();
    for r in &batch.rows {
        if let Some((price, refilled)) = r.price.zip(r.refilled).filter(|r| r.1 > Decimal::ZERO) {
            *marks.entry(price).or_default() += size(refilled);
        }
    }
    marks
        .into_iter()
        .map(|(price, size)| Icebergs {
            ts_utc: start_ms / 1000,
            ts_ms: start_ms,
            price,
            size,
        })
        .collect()
}

/// The best bid and ask among the resting rows (a pulled row has size 0).
pub fn bbo(batch: &Batch<Books>) -> Option<Bbo> {
    let (bid, ask) = touch(batch);
    (bid.is_some() || ask.is_some()).then(|| Bbo {
        ts_utc: batch.knowable_ms.div_euclid(1000),
        bid,
        ask,
    })
}

/// The best bid and ask among the resting rows.
pub(crate) fn touch(batch: &Batch<Books>) -> (Option<Decimal>, Option<Decimal>) {
    let resting = signed(batch);
    let bid = resting.iter().filter(|r| r.1 > 0.0).map(|r| r.0).max();
    let ask = resting.iter().filter(|r| r.1 < 0.0).map(|r| r.0).min();
    (bid, ask)
}

/// The resting book, bids positive and asks negative, by price.
pub fn book(batch: &Batch<Books>) -> Option<Book> {
    let mut resting = signed(batch);
    if resting.is_empty() {
        return None;
    }
    resting.sort_by_key(|&(price, _)| price);
    Some(Book {
        ts_utc: batch.knowable_ms.div_euclid(1000),
        price: resting.iter().map(|r| r.0).collect(),
        value: resting.iter().map(|r| r.1).collect(),
        size: resting.iter().map(|r| r.1.abs()).collect(),
    })
}

pub(crate) fn signed(batch: &Batch<Books>) -> Vec<(Decimal, f64)> {
    batch
        .rows
        .iter()
        .filter_map(|r| {
            let (price, size) = (r.price?, size(r.size?));
            match r.side.as_deref()? {
                _ if size <= 0.0 => None,
                "bid" => Some((price, size)),
                "ask" => Some((price, -size)),
                _ => None,
            }
        })
        .collect()
}

/// A batch's prints, each at the kernel's side of it (`trades.side`; 0 where none decides).
pub fn prints(batch: &Batch<Trades>) -> Vec<Prints> {
    batch
        .rows
        .iter()
        .filter_map(|t| {
            let ms = t.ts_event.unwrap_or(t.ts_init).div_euclid(1_000_000);
            Some(Prints {
                ts_utc: ms.div_euclid(1000),
                ts_ms: ms,
                price: t.price,
                size: size(t.size?),
                side: t.side.unwrap_or(0),
            })
        })
        .collect()
}

/// One second of the tape being summed into a row of `Self`.
pub trait Second {
    fn open(ts_utc: i64) -> Self;
    fn ts_utc(&self) -> i64;
    fn add(&mut self, p: &Prints);
    /// Rows the feed dropped since the last print.
    fn lost(&mut self, rows: i64);
    /// The provider whose prints are added, and whether its tape is a sample; `None` where the kernel names none.
    fn tape(&mut self, provider: Option<&str>, sampled: bool);
}

/// Sets a row's `tape` and `sampled` to a batch's, allocating only when the provider changes.
fn mark(
    tape: &mut Option<String>,
    marked: &mut Option<bool>,
    provider: Option<&str>,
    sampled: bool,
) {
    if tape.as_deref() != provider {
        *tape = provider.map(str::to_owned);
    }
    *marked = provider.map(|_| sampled);
}

impl Second for Delta {
    fn open(ts_utc: i64) -> Self {
        Delta {
            ts_utc,
            span_ms: 1000,
            buy: 0.0,
            sell: 0.0,
            unknown: 0.0,
            delta: 0.0,
            gap: 0,
            tape: None,
            sampled: None,
        }
    }

    fn ts_utc(&self) -> i64 {
        self.ts_utc
    }

    fn add(&mut self, p: &Prints) {
        match p.side {
            1 => self.buy += p.size,
            -1 => self.sell += p.size,
            _ => self.unknown += p.size,
        }
        self.delta = self.buy - self.sell;
    }

    fn lost(&mut self, rows: i64) {
        self.gap += rows;
    }

    fn tape(&mut self, provider: Option<&str>, sampled: bool) {
        mark(&mut self.tape, &mut self.sampled, provider, sampled);
    }
}

impl Second for Footprint {
    fn open(ts_utc: i64) -> Self {
        Footprint {
            ts_utc,
            span_ms: 1000,
            price: vec![],
            value: vec![],
            buy: vec![],
            sell: vec![],
            unknown: vec![],
            gap: 0,
            tape: None,
            sampled: None,
        }
    }

    fn ts_utc(&self) -> i64 {
        self.ts_utc
    }

    fn add(&mut self, p: &Prints) {
        let i = self.price.binary_search(&p.price).unwrap_or_else(|at| {
            self.price.insert(at, p.price);
            for column in [
                &mut self.value,
                &mut self.buy,
                &mut self.sell,
                &mut self.unknown,
            ] {
                column.insert(at, 0.0);
            }
            at
        });
        self.value[i] += p.size;
        match p.side {
            1 => self.buy[i] += p.size,
            -1 => self.sell[i] += p.size,
            _ => self.unknown[i] += p.size,
        }
    }

    fn lost(&mut self, rows: i64) {
        self.gap += rows;
    }

    fn tape(&mut self, provider: Option<&str>, sampled: bool) {
        mark(&mut self.tape, &mut self.sampled, provider, sampled);
    }
}

/// How long past a live second's end its late prints still land in it: a second's last prints reach the kernel after the exchange stamps them.
pub const GRACE_MS: i64 = 250;

/// The second being summed, and the rows the feed dropped since the last print. It closes when a print of a later second arrives, when the stream's clock passes its end ([`Tally::close`]), or at [`Tally::flush`].
pub struct Tally<S> {
    open: Option<S>,
    dropped: i64,
    /// The earliest second a print may still land in: those before it the stream's clock has passed.
    floor: i64,
}

impl<S> Default for Tally<S> {
    fn default() -> Self {
        Tally {
            open: None,
            dropped: 0,
            floor: i64::MIN,
        }
    }
}

impl<S: Second> Tally<S> {
    fn add(&mut self, p: &Prints, batch: &Batch<Trades>) -> Option<S> {
        if p.ts_utc < self.floor {
            return None;
        }
        let mut closed = None;
        if self.open.as_ref().is_some_and(|s| s.ts_utc() < p.ts_utc) {
            closed = self.open.take();
        }
        let s = self.open.get_or_insert_with(|| S::open(p.ts_utc));
        s.add(p);
        s.lost(mem::take(&mut self.dropped));
        s.tape(batch.provider.as_deref(), batch.sampled);
        closed
    }

    /// The seconds a batch's prints close; rows the feed dropped before it count in the second of the next print.
    fn feed(&mut self, batch: &Batch<Trades>) -> Vec<S> {
        self.dropped += batch.gap.map_or(0, |g| (g.to_seq - g.from_seq + 1) as i64);
        prints(batch)
            .iter()
            .filter_map(|p| self.add(p, batch))
            .collect()
    }

    /// The open second, once the stream's clock `now_ms` (epoch ms) has reached its end; a later print of a second the clock has passed lands in none.
    pub fn close(&mut self, now_ms: i64) -> Option<S> {
        self.floor = self.floor.max(now_ms.div_euclid(1000));
        if self.open.as_ref().is_some_and(|s| s.ts_utc() < self.floor) {
            self.open.take()
        } else {
            None
        }
    }

    /// The open second, at the end of a feed.
    pub fn flush(&mut self) -> Option<S> {
        self.open.take()
    }
}

/// The seconds a batch closes: those a later print ends, or the batch's own `knowable_ms` ends by [`GRACE_MS`]. Rows the feed dropped before it count in the second of the next print, this batch's or a later one's.
pub fn seconds<S: Second>(tally: &mut Tally<S>, batch: &Batch<Trades>) -> Vec<S> {
    let mut closed = tally.feed(batch);
    closed.extend(tally.close(batch.knowable_ms - GRACE_MS));
    closed
}

/// Every second of a span's pages, as a live feed of the same prints closes them; a page's `knowable_ms` closes nothing, since a later page may go on in its last second.
pub fn summed<S: Second>(pages: &[Batch<Trades>]) -> Vec<S> {
    let mut tally = Tally::default();
    let mut rows: Vec<S> = pages.iter().flat_map(|b| tally.feed(b)).collect();
    rows.extend(tally.flush());
    rows
}

/// Drops the prints of the first second a live feed delivers: that second is partial, so with no row pushed in it, `history` fills it whole.
#[derive(Default)]
pub struct Seam {
    first: Option<i64>,
}

impl Seam {
    pub fn trim(&mut self, batch: &mut Batch<Trades>) {
        let second =
            |t: &taji_sdk::hub::Trade| t.ts_event.unwrap_or(t.ts_init).div_euclid(1_000_000_000);
        let Some(first) = self.first.or_else(|| batch.rows.first().map(second)) else {
            return;
        };
        self.first = Some(first);
        batch.rows.retain(|t| second(t) != first);
    }
}

/// A span's pages: the first read, then each page its `cursor` names, every page stated as the first's provider's where the kernel names it once.
pub fn pages<P: Platform>(
    mut get: impl FnMut(Option<&str>) -> Result<Batch<P>, Refusal>,
) -> Result<Vec<Batch<P>>, Refusal> {
    let mut pages = vec![get(None)?];
    while let Some(cursor) = pages[pages.len() - 1].cursor.clone() {
        let mut page = get(Some(&cursor))?;
        if page.provider.is_none() {
            (page.provider, page.sampled) = (pages[0].provider.clone(), pages[0].sampled);
        }
        pages.push(page);
    }
    Ok(pages)
}

/// The pieces of trades each item kept.
const PIECES: usize = 8;

/// One fetched span of an item's trades.
struct Piece {
    from: i64,
    to: i64,
    pages: Vec<Batch<Trades>>,
}

/// Each item's last [`PIECES`] fetched spans of trades: `prints`, `delta` and `footprint` walk the same pieces, so one fetch serves all three. A fetch waits only on one in flight whose span overlaps its own, so a window's piece never queues behind another walk's.
#[derive(Default)]
pub struct Memo {
    items: Mutex<HashMap<String, Arc<Held>>>,
    grids: Mutex<HashMap<String, Decimal>>,
}

/// One item's pieces and the spans being fetched; `fetched` wakes a fetch waiting on one.
#[derive(Default)]
struct Held {
    state: Mutex<State>,
    fetched: Condvar,
}

#[derive(Default)]
struct State {
    pieces: VecDeque<Piece>,
    fetching: Vec<(i64, i64)>,
}

/// A span being fetched, no longer once dropped, a panicking fetch's too.
struct Fetching<'a> {
    held: &'a Held,
    span: (i64, i64),
}

impl Drop for Fetching<'_> {
    fn drop(&mut self) {
        let mut state = self
            .held
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.fetching.retain(|span| *span != self.span);
        self.held.fetched.notify_all();
    }
}

impl Memo {
    /// `item`'s tick, held once `probe` finds one.
    pub fn grid(
        &self,
        item: &str,
        probe: impl FnOnce() -> Result<Option<Decimal>, Refusal>,
    ) -> Result<Option<Decimal>, Refusal> {
        let held = self
            .grids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(item)
            .copied();
        if held.is_some() {
            return Ok(held);
        }
        let grid = probe()?;
        if let Some(g) = grid {
            (self.grids.lock().unwrap_or_else(PoisonError::into_inner)).insert(item.to_owned(), g);
        }
        Ok(grid)
    }

    /// `item`'s trades in `[from, to)`, UTC seconds: clipped from a held piece that covers them, else `fetch`ed and held.
    pub fn trades(
        &self,
        item: &str,
        from: i64,
        to: i64,
        fetch: impl FnOnce() -> Result<Vec<Batch<Trades>>, Refusal>,
    ) -> Result<Vec<Batch<Trades>>, Refusal> {
        let held = {
            let mut items = self.items.lock().unwrap_or_else(PoisonError::into_inner);
            items.entry(item.to_owned()).or_default().clone()
        };
        let mut state = held.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(piece) = state.pieces.iter().find(|p| p.from <= from && to <= p.to) {
                let span = from..to;
                return Ok(piece
                    .pages
                    .iter()
                    .map(|page| {
                        let mut page = page.clone();
                        page.rows.retain(|t| {
                            span.contains(
                                &t.ts_event.unwrap_or(t.ts_init).div_euclid(1_000_000_000),
                            )
                        });
                        page
                    })
                    .collect());
            }
            if !state.fetching.iter().any(|&(f, t)| f < to && from < t) {
                break;
            }
            state = held
                .fetched
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.fetching.push((from, to));
        drop(state);
        let fetching = Fetching {
            held: &held,
            span: (from, to),
        };
        let pages = fetch()?;
        let mut state = held.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.pieces.len() == PIECES {
            state.pieces.pop_front();
        }
        state.pieces.push_back(Piece {
            from,
            to,
            pages: pages.clone(),
        });
        drop(state);
        drop(fetching);
        Ok(pages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(rows: serde_json::Value, venues: Option<&[&str]>) -> Batch<Books> {
        Batch {
            rows: serde_json::from_value(rows).unwrap(),
            knowable_utc: 2,
            knowable_ms: 2_000,
            symbol: Some("BTC/USD".into()),
            shut: None,
            gap: None,
            spot: None,
            scope: venues.map(|v| taji_sdk::hub::Scope {
                levels: None,
                venues: Some(v.iter().map(|v| v.to_string()).collect()),
            }),
            cursor: None,
            provider: None,
            sampled: false,
            delay_s: None,
        }
    }

    fn level(side: &str, price: &str, extra: serde_json::Value) -> serde_json::Value {
        let mut v = serde_json::json!({"symbol": "BTC/USD", "ts_event": 1, "ts_init": 1,
            "side": side, "level": 0, "price": price, "size": "1", "step": "1"});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    }

    #[test]
    fn a_row_is_the_least_whole_ticks_at_least_its_price_1_to_1000() {
        let d = |s: &str| s.parse::<Decimal>().unwrap();
        assert_eq!(ticks_of(0.0, d("0.01")), 1);
        assert_eq!(ticks_of(5.0, d("0.01")), 500);
        assert_eq!(ticks_of(50.0, d("0.01")), 1000);
        assert_eq!(ticks_of(0.3, d("0.25")), 2);
    }

    #[test]
    fn a_row_carries_a_composites_venues_missing_and_worst_feed_or_one_providers_scopes_venues() {
        let facts = |feed: Option<&str>| serde_json::json!({"venues": "venue_a,venue_b", "missing": "venue_c", "feed": feed});
        for (case, rows, scope, stated) in [
            (
                "a composite",
                serde_json::json!([
                    level("bid", "100", facts(None)),
                    level("ask", "101", facts(Some("stale"))),
                    level("ask", "102", facts(Some("behind"))),
                ]),
                None,
                [Some("venue_a,venue_b"), Some("venue_c"), Some("stale")],
            ),
            (
                "one provider",
                serde_json::json!([level("bid", "100", serde_json::json!({}))]),
                Some(&["XNAS", "BATS"][..]),
                [Some("XNAS,BATS"), None, None],
            ),
        ] {
            let row = heat(&frame(rows, scope), 1000).unwrap();
            assert_eq!(
                [&row.venues, &row.missing, &row.feed].map(|s| s.as_deref()),
                stated,
                "{case}"
            );
        }
    }
}
