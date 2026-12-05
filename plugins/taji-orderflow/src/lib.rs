//! The order-flow rows: each is a pure function of the batches handed to it.

use std::mem;

use taji_sdk::hub::{Depth as Books, Trades};
use taji_sdk::{Batch, Decimal};

taji_sdk::products!();

fn size(d: Decimal) -> f64 {
    f64::try_from(d).unwrap_or(0.0)
}

/// A second's column of the book, stamped at the second's start: the peak size at each price. `None` where the frame states no step.
/// A frame's `knowable_ms` is its slice's close (`depth` with `every`), so the second it sums is the one before that instant.
pub fn heat(batch: &Batch<Books>) -> Option<Depth> {
    let step = batch.rows.iter().find_map(|r| r.step)?;
    let start_ms = (batch.knowable_ms - 1).div_euclid(1000) * 1000;
    let mut cells: Vec<_> = batch
        .rows
        .iter()
        .filter_map(|r| Some((r.price?, size(r.peak.or(r.size)?))))
        .collect();
    cells.sort_by_key(|&(price, _)| price);
    Some(Depth {
        ts_utc: start_ms / 1000,
        ts_ms: start_ms,
        span_ms: 1000,
        step,
        price: cells.iter().map(|c| c.0).collect(),
        value: cells.iter().map(|c| c.1).collect(),
        levels: batch.scope.as_ref().and_then(|s| s.levels).map(i64::from),
        venues: batch
            .scope
            .as_ref()
            .and_then(|s| s.venues.as_ref())
            .map(|v| v.join(",")),
    })
}

/// The best bid and ask among the resting rows (a pulled row has size 0).
pub fn bbo(batch: &Batch<Books>) -> Option<Bbo> {
    let resting = resting(batch);
    let bid = resting.iter().filter(|r| r.1 > 0.0).map(|r| r.0).max();
    let ask = resting.iter().filter(|r| r.1 < 0.0).map(|r| r.0).min();
    (bid.is_some() || ask.is_some()).then(|| Bbo {
        ts_utc: batch.knowable_ms.div_euclid(1000),
        bid,
        ask,
    })
}

/// The resting book, bids positive and asks negative, by price.
pub fn book(batch: &Batch<Books>) -> Option<Book> {
    let mut resting = resting(batch);
    if resting.is_empty() {
        return None;
    }
    resting.sort_by_key(|&(price, _)| price);
    Some(Book {
        ts_utc: batch.knowable_ms.div_euclid(1000),
        price: resting.iter().map(|r| r.0).collect(),
        value: resting.iter().map(|r| r.1).collect(),
    })
}

fn resting(batch: &Batch<Books>) -> Vec<(Decimal, f64)> {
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
}

impl Second for Delta {
    fn open(ts_utc: i64) -> Self {
        Delta {
            ts_utc,
            buy: 0.0,
            sell: 0.0,
            unknown: 0.0,
            delta: 0.0,
            gap: 0,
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
}

/// The second being summed, and the rows the feed dropped since the last print. It closes when a print of a later second arrives, when the stream's clock passes its end ([`Tally::close`]), or at [`Tally::flush`].
pub struct Tally<S> {
    open: Option<S>,
    dropped: i64,
}

impl<S> Default for Tally<S> {
    fn default() -> Self {
        Tally {
            open: None,
            dropped: 0,
        }
    }
}

impl<S: Second> Tally<S> {
    fn add(&mut self, p: &Prints) -> Option<S> {
        let mut closed = None;
        if self.open.as_ref().is_some_and(|s| s.ts_utc() < p.ts_utc) {
            closed = self.open.take();
        }
        let s = self.open.get_or_insert_with(|| S::open(p.ts_utc));
        s.add(p);
        s.lost(mem::take(&mut self.dropped));
        closed
    }

    /// The open second, once the stream's clock `now_ms` (epoch ms) has reached its end.
    pub fn close(&mut self, now_ms: i64) -> Option<S> {
        let ended = self
            .open
            .as_ref()
            .is_some_and(|s| (s.ts_utc() + 1) * 1000 <= now_ms);
        if ended { self.open.take() } else { None }
    }

    /// The open second, at the end of a feed.
    pub fn flush(&mut self) -> Option<S> {
        self.open.take()
    }
}

/// The seconds a batch closes: those a later print or the batch's own `knowable_ms` ends. Rows the feed dropped before it count in the second of the next print, this batch's or a later one's.
pub fn seconds<S: Second>(tally: &mut Tally<S>, batch: &Batch<Trades>) -> Vec<S> {
    tally.dropped += batch.gap.map_or(0, |g| (g.to_seq - g.from_seq + 1) as i64);
    let mut closed: Vec<_> = prints(batch).iter().filter_map(|p| tally.add(p)).collect();
    closed.extend(tally.close(batch.knowable_ms));
    closed
}
