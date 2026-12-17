//! A price-level order book a vendor's deltas fold into, read out as
//! `depth` rows.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use taji_brokerage::reference::depth;

/// A side of the book.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookSide {
    /// Resting buy interest.
    Bid,
    /// Resting sell interest.
    Ask,
}

/// Size resting at each price, per side.
#[derive(Clone, Debug, Default)]
pub struct PriceBook {
    bids: BTreeMap<Decimal, Decimal>,
    asks: BTreeMap<Decimal, Decimal>,
}

impl PriceBook {
    /// Drops every level.
    pub fn clear(&mut self) {
        self.bids.clear();
        self.asks.clear();
    }

    /// Sets `price`'s size on `side`; a zero size removes the level.
    pub fn set(&mut self, side: BookSide, price: Decimal, size: Decimal) {
        let levels = match side {
            BookSide::Bid => &mut self.bids,
            BookSide::Ask => &mut self.asks,
        };
        if size.is_zero() {
            levels.remove(&price);
        } else {
            levels.insert(price, size);
        }
    }

    /// The highest bid as `(price, size)`.
    pub fn best_bid(&self) -> Option<(Decimal, Decimal)> {
        self.bids.iter().next_back().map(|(p, s)| (*p, *s))
    }

    /// The lowest ask as `(price, size)`.
    pub fn best_ask(&self) -> Option<(Decimal, Decimal)> {
        self.asks.iter().next().map(|(p, s)| (*p, *s))
    }

    /// The best `n` levels of `side` as `(price, size)`, best first.
    pub fn top(&self, side: BookSide, n: usize) -> Vec<(Decimal, Decimal)> {
        let pair = |(p, s): (&Decimal, &Decimal)| (*p, *s);
        match side {
            BookSide::Bid => self.bids.iter().rev().take(n).map(pair).collect(),
            BookSide::Ask => self.asks.iter().take(n).map(pair).collect(),
        }
    }

    /// Drops every level past the best `n` of each side.
    pub fn trim(&mut self, n: usize) {
        while self.bids.len() > n {
            self.bids.pop_first();
        }
        while self.asks.len() > n {
            self.asks.pop_last();
        }
    }

    /// One row per level, best first, level 0 the best.
    pub fn rows(&self, symbol: &str, ts_event: i64, ts_init: i64) -> Vec<depth::Row> {
        let bids = self.bids.iter().rev().zip(0..).map(|(l, n)| ("bid", l, n));
        let asks = self.asks.iter().zip(0..).map(|(l, n)| ("ask", l, n));
        bids.chain(asks)
            .map(|(side, (price, size), level)| depth::Row {
                symbol: symbol.to_string(),
                ts_event,
                ts_init,
                side: Some(side.to_string()),
                level,
                price: Some(*price),
                size: Some(*size),
                ..Default::default()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(n: i64) -> Decimal {
        Decimal::from(n)
    }

    fn book() -> PriceBook {
        let mut b = PriceBook::default();
        for (p, s) in [(99, 1), (100, 2), (98, 3)] {
            b.set(BookSide::Bid, d(p), d(s));
        }
        for (p, s) in [(102, 4), (101, 5)] {
            b.set(BookSide::Ask, d(p), d(s));
        }
        b
    }

    #[test]
    fn set_and_overwrite() {
        let mut b = book();
        b.set(BookSide::Bid, d(100), d(7));
        assert_eq!(b.best_bid(), Some((d(100), d(7))));
        assert_eq!(b.rows("X", 0, 0).len(), 5);
    }

    #[test]
    fn zero_size_removes() {
        let mut b = book();
        b.set(BookSide::Bid, d(100), d(0));
        b.set(BookSide::Ask, d(101), d(0));
        assert_eq!(b.best_bid(), Some((d(99), d(1))));
        assert_eq!(b.best_ask(), Some((d(102), d(4))));
    }

    #[test]
    fn clear_empties() {
        let mut b = book();
        b.clear();
        assert!(b.rows("X", 0, 0).is_empty());
        assert_eq!((b.best_bid(), b.best_ask()), (None, None));
    }

    #[test]
    fn rows_best_first_with_levels() {
        let rows = book().rows("X", 5, 6);
        let got: Vec<_> = rows
            .iter()
            .map(|r| (r.side.clone().unwrap(), r.level, r.price.unwrap()))
            .collect();
        let want = [
            ("bid", 0, 100),
            ("bid", 1, 99),
            ("bid", 2, 98),
            ("ask", 0, 101),
            ("ask", 1, 102),
        ];
        assert_eq!(got, want.map(|(s, l, p)| (s.to_string(), l, d(p))).to_vec());
        assert!(
            rows.iter()
                .all(|r| r.symbol == "X" && r.ts_event == 5 && r.ts_init == 6)
        );
    }

    #[test]
    fn top_is_the_best_levels_first() {
        let b = book();
        assert_eq!(b.top(BookSide::Bid, 2), [(d(100), d(2)), (d(99), d(1))]);
        assert_eq!(b.top(BookSide::Ask, 5), [(d(101), d(5)), (d(102), d(4))]);
    }

    #[test]
    fn trim_keeps_the_best_levels() {
        let mut b = book();
        b.trim(1);
        assert_eq!(b.top(BookSide::Bid, 9), [(d(100), d(2))]);
        assert_eq!(b.top(BookSide::Ask, 9), [(d(101), d(5))]);
    }

    #[test]
    fn best_bid_and_ask() {
        let b = book();
        assert_eq!(b.best_bid(), Some((d(100), d(2))));
        assert_eq!(b.best_ask(), Some((d(101), d(5))));
    }
}
