//! One symbol's Level 2 book off one source's `Order` rows, folded a frame at a time (E3b: ~165 rows/s, so a
//! batch a frame, not a row). A snapshot (begins … ends) replaces the book; afterwards a removal or a zero size
//! deletes an order by its index and any other row sets it. Nothing is served before the first snapshot ends.

use std::collections::{BTreeMap, HashMap};

use rust_decimal::Decimal;
use taji_plugin::vendor::book::{BookSide, PriceBook};
use taji_plugin::vendor::brokerage::reference::depth;
use taji_plugin::vendor::ticks;

use super::OrderRow;

type Orders = HashMap<i64, OrderRow>;

/// A snapshot being collected, and whether its last row has come (a transaction may still be pending).
#[derive(Debug, Default)]
struct Snapshot {
    orders: Orders,
    closed: bool,
}

#[derive(Debug)]
pub struct Book {
    symbol: String,
    orders: Orders,
    snapshot: Option<Snapshot>,
    whole: bool,
    at_ms: Option<i64>,
}

impl Book {
    #[must_use]
    pub fn new(symbol: &str) -> Self {
        Self {
            symbol: symbol.to_string(),
            orders: Orders::new(),
            snapshot: None,
            whole: false,
            at_ms: None,
        }
    }

    /// Folds one frame's rows; the whole book, a row per price level best first, where it is whole and the frame
    /// changed it, else `None`.
    pub fn frame(&mut self, rows: &[OrderRow]) -> Option<Vec<depth::Row>> {
        let mut changed = false;
        for row in rows {
            self.at_ms = self.at_ms.max(row.at_ms);
            if row.flags.begins() {
                self.snapshot = Some(Snapshot::default());
            }
            if let Some(snapshot) = &mut self.snapshot {
                fold(&mut snapshot.orders, row);
                snapshot.closed |= row.flags.closes();
                if snapshot.closed && !row.flags.pending() {
                    self.orders = std::mem::take(&mut snapshot.orders);
                    self.snapshot = None;
                    self.whole = true;
                    changed = true;
                }
            } else if self.whole {
                fold(&mut self.orders, row);
                changed = true;
            }
        }
        (self.whole && changed).then(|| self.rows())
    }

    fn rows(&self) -> Vec<depth::Row> {
        let mut levels: BTreeMap<(bool, Decimal), Decimal> = BTreeMap::new();
        for order in self.orders.values() {
            if let (Some(side), Some(price), Some(size)) = (order.side, order.price, order.size) {
                *levels.entry((side == BookSide::Bid, price)).or_default() += size;
            }
        }
        let mut book = PriceBook::default();
        for ((bid, price), size) in levels {
            book.set(if bid { BookSide::Bid } else { BookSide::Ask }, price, size);
        }
        let ts_init = ticks::now_ns();
        let ts_event = self
            .at_ms
            .map_or(ts_init, |ms| ms.saturating_mul(1_000_000));
        book.rows(&self.symbol, ts_event, ts_init)
    }
}

fn fold(orders: &mut Orders, row: &OrderRow) {
    if row.rests() {
        orders.insert(row.index, row.clone());
    } else {
        orders.remove(&row.index);
    }
}
