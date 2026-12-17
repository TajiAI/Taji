//! One symbol's full-depth book built from its venue's order events: `apply`
//! folds each [`OrderEvent`] into its orders and price levels, and `frame`
//! states the whole book as `depth` rows, each level's `count` its orders and
//! `peak` its largest size since the last frame, `largest` its largest order
//! and `oldest` its orders' earliest add, `refilled` the size its orders showed
//! again by iceberg refills since the last frame, with the levels pulled since
//! then at size 0. Pure: the caller owns the clock and the cadence.

use std::collections::{BTreeMap, HashMap};

use arrow::record_batch::RecordBatch;
use rust_decimal::Decimal;
use taji_brokerage::reference::depth::{Row, to_batch};
use taji_plugin::vendor::{OrderAction, OrderEvent};

struct Resting {
    bid: bool,
    price: Decimal,
    size: Decimal,
    /// Its add's `ts_event`, kept until it moves price.
    since: i64,
    /// `Fill` size not yet matched by a reduction.
    filled: Decimal,
}

/// A spent order's side, price and the `ts_event` it went at.
type Spent = (bool, Decimal, i64);

/// How long a spent id may come back as a refill.
const SPENT_NS: i64 = 1_000_000_000;

#[derive(Default)]
struct Level {
    size: Decimal,
    count: i64,
    peak: Decimal,
    refilled: Decimal,
}

/// One symbol's book, built from its order events.
pub struct OrderBook {
    symbol: String,
    orders: HashMap<u64, Resting>,
    /// Orders that went with their visible size filled, by id.
    spent: HashMap<u64, Spent>,
    bids: BTreeMap<Decimal, Level>,
    asks: BTreeMap<Decimal, Level>,
    /// The newest applied event's.
    ts_event: i64,
    /// A `Clear` was seen; nothing before it is applied.
    opened: bool,
    /// The last applied event carried `last`.
    whole: bool,
    suspect: bool,
    /// The book changed since the last frame.
    dirty: bool,
}

impl OrderBook {
    #[must_use]
    pub fn new(symbol: String) -> Self {
        Self {
            symbol,
            orders: HashMap::new(),
            spent: HashMap::new(),
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            ts_event: 0,
            opened: false,
            whole: false,
            suspect: false,
            dirty: false,
        }
    }

    pub fn apply(&mut self, event: &OrderEvent) {
        if !self.opened && event.action != OrderAction::Clear {
            return;
        }
        self.opened = true;
        self.ts_event = event.ts_event;
        // A gap cannot complete a snapshot.
        if event.action != OrderAction::Gap {
            self.whole = event.last;
        }
        let id = event.order_id;
        match event.action {
            OrderAction::Clear => {
                self.orders.clear();
                self.spent.clear();
                self.bids.clear();
                self.asks.clear();
                self.suspect = false;
            }
            OrderAction::Gap => self.suspect = true,
            OrderAction::Add | OrderAction::Modify => {
                let here = |bid, price| bid == event.bid && price == event.price;
                let (since, filled, refill) = match self.lift(id) {
                    Some(o) => {
                        let at = here(o.bid, o.price);
                        // A shrink explains fills first: a venue may send
                        // several fills before the change they cause.
                        let explained = (o.size - event.size).max(Decimal::ZERO);
                        if at && explained.is_zero() && o.filled >= o.size {
                            (o.since, Decimal::ZERO, event.size)
                        } else {
                            (
                                if at { o.since } else { event.ts_event },
                                (o.filled - explained).max(Decimal::ZERO),
                                Decimal::ZERO,
                            )
                        }
                    }
                    None => match self.spent.remove(&id) {
                        Some((bid, price, at))
                            if here(bid, price) && event.ts_event - at <= SPENT_NS =>
                        {
                            (event.ts_event, Decimal::ZERO, event.size)
                        }
                        _ => (event.ts_event, Decimal::ZERO, Decimal::ZERO),
                    },
                };
                self.rest(
                    id,
                    Resting {
                        bid: event.bid,
                        price: event.price,
                        size: event.size,
                        since,
                        filled,
                    },
                );
                if refill > Decimal::ZERO
                    && let Some(l) = self.side(event.bid).get_mut(&event.price)
                {
                    l.refilled += refill;
                }
            }
            OrderAction::Reduce => {
                let Some(mut order) = self.lift(id) else {
                    return;
                };
                let removed = event.size.min(order.size);
                if removed == order.size && order.filled >= removed {
                    self.spent
                        .insert(id, (order.bid, order.price, event.ts_event));
                }
                order.filled = (order.filled - removed).max(Decimal::ZERO);
                order.size -= event.size;
                self.rest(id, order);
            }
            OrderAction::Remove => {
                let Some(order) = self.lift(id) else {
                    return;
                };
                if order.filled >= order.size {
                    self.spent
                        .insert(id, (order.bid, order.price, event.ts_event));
                }
            }
            OrderAction::Fill => {
                if let Some(o) = self.orders.get_mut(&id) {
                    o.filled += event.size;
                }
                return;
            }
            OrderAction::Nothing => return,
        }
        self.dirty = true;
    }

    /// Whether a frame would differ from the last and the book is whole.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.whole() && self.dirty
    }

    /// Whether a frame now would state a whole book, changed or not.
    #[must_use]
    pub fn whole(&self) -> bool {
        self.opened && self.whole
    }

    /// The whole book as `depth` rows stamped `ts_init`; then peaks and refills
    /// restart, pulled levels go, and spent ids older than 1 s are dropped.
    pub fn frame(&mut self, ts_init: i64) -> RecordBatch {
        // Each level's largest order and earliest add.
        let mut reads: HashMap<(bool, Decimal), (Decimal, i64)> =
            HashMap::with_capacity(self.bids.len() + self.asks.len());
        for o in self.orders.values() {
            reads
                .entry((o.bid, o.price))
                .and_modify(|(largest, oldest)| {
                    *largest = (*largest).max(o.size);
                    *oldest = (*oldest).min(o.since);
                })
                .or_insert((o.size, o.since));
        }
        let mut rows = Vec::with_capacity(self.bids.len() + self.asks.len());
        for (bid, levels) in [(true, &self.bids), (false, &self.asks)] {
            let best_first: Vec<(&Decimal, &Level)> = if bid {
                levels.iter().rev().collect()
            } else {
                levels.iter().collect()
            };
            let (live, pulled): (Vec<_>, Vec<_>) = best_first
                .into_iter()
                .partition(|(_, l)| l.size > Decimal::ZERO);
            for (level, (price, l)) in live.into_iter().chain(pulled).enumerate() {
                let read = reads.get(&(bid, *price));
                rows.push(Row {
                    symbol: self.symbol.clone(),
                    ts_event: self.ts_event,
                    ts_init,
                    side: Some(if bid { "bid" } else { "ask" }.to_owned()),
                    level: i64::try_from(level).unwrap_or(i64::MAX),
                    price: Some(*price),
                    size: Some(l.size),
                    count: Some(l.count),
                    peak: Some(l.peak),
                    step: None,
                    suspect: Some(self.suspect),
                    largest: read.map(|r| r.0),
                    oldest: read.map(|r| r.1),
                    // Null where nothing refilled, as the depth fold reads absent.
                    refilled: (l.refilled > Decimal::ZERO).then_some(l.refilled),
                    confirmed: None,
                    feed: None,
                    venues: None,
                    missing: None,
                });
            }
        }
        for levels in [&mut self.bids, &mut self.asks] {
            levels.retain(|_, l| l.size > Decimal::ZERO);
            levels.values_mut().for_each(|l| {
                l.peak = l.size;
                l.refilled = Decimal::ZERO;
            });
        }
        let ts = self.ts_event;
        self.spent.retain(|_, s| ts - s.2 <= SPENT_NS);
        self.dirty = false;
        to_batch(&rows).expect("a depth row keeps its keys")
    }

    fn side(&mut self, bid: bool) -> &mut BTreeMap<Decimal, Level> {
        if bid { &mut self.bids } else { &mut self.asks }
    }

    /// Takes order `id` off its level; a level emptied stays while its peak is above zero.
    fn lift(&mut self, id: u64) -> Option<Resting> {
        let order = self.orders.remove(&id)?;
        let levels = self.side(order.bid);
        if let Some(l) = levels.get_mut(&order.price) {
            l.size -= order.size;
            l.count -= 1;
            if l.size <= Decimal::ZERO && l.peak <= Decimal::ZERO {
                levels.remove(&order.price);
            }
        }
        Some(order)
    }

    /// Rests `order` as `id` at its level; at no size it is gone.
    fn rest(&mut self, id: u64, order: Resting) {
        if order.size <= Decimal::ZERO {
            return;
        }
        let l = self.side(order.bid).entry(order.price).or_default();
        l.size += order.size;
        l.count += 1;
        l.peak = l.peak.max(l.size);
        self.orders.insert(id, order);
    }
}

#[cfg(test)]
mod tests {
    use arrow::array::{Array, BooleanArray, Decimal128Array, Int64Array, StringArray};
    use taji_brokerage::read::dec_at;

    use super::*;

    const AT: i64 = 7_000;

    /// `(side, level, price, size, count, peak, suspect)`, as a frame states a row.
    type R = (&'static str, i64, Decimal, Decimal, i64, Decimal, bool);

    fn d(n: i64) -> Decimal {
        Decimal::from(n)
    }

    fn ev(
        action: OrderAction,
        id: u64,
        bid: bool,
        price: i64,
        size: i64,
        last: bool,
    ) -> OrderEvent {
        OrderEvent {
            ts_event: AT,
            action,
            order_id: id,
            bid,
            price: d(price),
            size: d(size),
            last,
        }
    }

    fn mark(action: OrderAction, last: bool) -> OrderEvent {
        ev(action, 0, false, 0, 0, last)
    }

    fn row(side: &'static str, level: i64, price: i64, size: i64, count: i64, peak: i64) -> R {
        (side, level, d(price), d(size), count, d(peak), false)
    }

    fn sus(rows: Vec<R>) -> Vec<R> {
        rows.into_iter()
            .map(|r| (r.0, r.1, r.2, r.3, r.4, r.5, true))
            .collect()
    }

    /// Applies `events`, checking the book is whole only after the final one.
    fn run(book: &mut OrderBook, events: &[OrderEvent]) {
        for (i, e) in events.iter().enumerate() {
            book.apply(e);
            assert_eq!(
                book.ready(),
                i + 1 == events.len(),
                "after event {i}: {e:?}"
            );
        }
    }

    /// The frame's rows, after checking its symbol, stamps and null `step`.
    fn framed(book: &mut OrderBook, ts_init: i64) -> Vec<R> {
        let b = book.frame(ts_init);
        assert!(!book.ready());
        let s = |n| b.column_by_name(n).unwrap().as_any();
        let symbol = s("symbol").downcast_ref::<StringArray>().unwrap();
        let ts_event = s("ts_event").downcast_ref::<Int64Array>().unwrap();
        let ts = s("ts_init").downcast_ref::<Int64Array>().unwrap();
        let side = s("side").downcast_ref::<StringArray>().unwrap();
        let level = s("level").downcast_ref::<Int64Array>().unwrap();
        let price = s("price").downcast_ref::<Decimal128Array>().unwrap();
        let size = s("size").downcast_ref::<Decimal128Array>().unwrap();
        let count = s("count").downcast_ref::<Int64Array>().unwrap();
        let peak = s("peak").downcast_ref::<Decimal128Array>().unwrap();
        let step = s("step").downcast_ref::<Decimal128Array>().unwrap();
        let suspect = s("suspect").downcast_ref::<BooleanArray>().unwrap();
        (0..b.num_rows())
            .map(|i| {
                assert_eq!(symbol.value(i), "ESZ6");
                assert_eq!(ts_event.value(i), AT);
                assert_eq!(ts.value(i), ts_init);
                assert!(step.is_null(i));
                let side = if side.value(i) == "bid" { "bid" } else { "ask" };
                (
                    side,
                    level.value(i),
                    dec_at(price, i).unwrap(),
                    dec_at(size, i).unwrap(),
                    count.value(i),
                    dec_at(peak, i).unwrap(),
                    suspect.value(i),
                )
            })
            .collect()
    }

    fn book() -> OrderBook {
        OrderBook::new("ESZ6".into())
    }

    #[test]
    fn the_fixture_frames_its_book_after_each_last() {
        use OrderAction::*;
        let mut b = book();
        b.apply(&ev(Add, 99, true, 100, 5, true));
        assert!(!b.ready(), "nothing before the first Clear");
        assert_eq!(framed(&mut b, 1), vec![]);

        run(
            &mut b,
            &[
                mark(Clear, false),
                ev(Add, 1, true, 100, 5, false),
                ev(Add, 2, true, 100, 3, false),
                ev(Add, 3, true, 99, 4, false),
                ev(Add, 4, false, 101, 2, false),
                ev(Add, 5, false, 102, 6, true),
            ],
        );
        assert_eq!(
            framed(&mut b, 2),
            vec![
                row("bid", 0, 100, 8, 2, 8),
                row("bid", 1, 99, 4, 1, 4),
                row("ask", 0, 101, 2, 1, 2),
                row("ask", 1, 102, 6, 1, 6),
            ]
        );

        run(&mut b, &[ev(Add, 6, false, 101, 1, true)]);
        assert_eq!(
            framed(&mut b, 3),
            vec![
                row("bid", 0, 100, 8, 2, 8),
                row("bid", 1, 99, 4, 1, 4),
                row("ask", 0, 101, 3, 2, 3),
                row("ask", 1, 102, 6, 1, 6),
            ]
        );

        run(
            &mut b,
            &[
                ev(Modify, 3, true, 98, 4, false),
                ev(Modify, 1, true, 100, 7, false),
                ev(Modify, 2, true, 100, 1, false),
                ev(Modify, 7, false, 103, 2, true),
            ],
        );
        assert_eq!(
            framed(&mut b, 4),
            vec![
                row("bid", 0, 100, 8, 2, 10),
                row("bid", 1, 98, 4, 1, 4),
                row("bid", 2, 99, 0, 0, 4),
                row("ask", 0, 101, 3, 2, 3),
                row("ask", 1, 102, 6, 1, 6),
                row("ask", 2, 103, 2, 1, 2),
            ]
        );

        run(
            &mut b,
            &[
                ev(Reduce, 5, false, 0, 2, false),
                ev(Reduce, 4, false, 0, 2, false),
                ev(Remove, 7, false, 0, 0, false),
                ev(Reduce, 42, false, 0, 1, false),
                ev(Add, 6, false, 101, 4, false),
                ev(Fill, 1, true, 0, 3, true),
            ],
        );
        assert_eq!(
            framed(&mut b, 5),
            vec![
                row("bid", 0, 100, 8, 2, 8),
                row("bid", 1, 98, 4, 1, 4),
                row("ask", 0, 101, 4, 1, 4),
                row("ask", 1, 102, 4, 1, 6),
                row("ask", 2, 103, 0, 0, 2),
            ]
        );

        run(&mut b, &[mark(Gap, true)]);
        assert_eq!(
            framed(&mut b, 6),
            sus(vec![
                row("bid", 0, 100, 8, 2, 8),
                row("bid", 1, 98, 4, 1, 4),
                row("ask", 0, 101, 4, 1, 4),
                row("ask", 1, 102, 4, 1, 4),
            ])
        );

        run(
            &mut b,
            &[
                mark(Clear, false),
                ev(Add, 10, true, 50, 1, false),
                ev(Add, 11, false, 51, 2, true),
            ],
        );
        assert_eq!(
            framed(&mut b, 7),
            vec![row("bid", 0, 50, 1, 1, 1), row("ask", 0, 51, 2, 1, 2)]
        );
    }

    #[test]
    fn a_level_up_and_gone_between_frames_frames_once_pulled() {
        use OrderAction::*;
        let mut b = book();
        run(&mut b, &[mark(Clear, true)]);
        assert_eq!(
            framed(&mut b, 1),
            vec![],
            "an empty whole book frames no rows"
        );
        run(
            &mut b,
            &[
                ev(Add, 1, true, 10, 5, false),
                ev(Remove, 1, true, 0, 0, true),
            ],
        );
        assert_eq!(framed(&mut b, 2), vec![row("bid", 0, 10, 0, 0, 5)]);
        b.apply(&mark(Nothing, true));
        assert!(!b.ready());
        assert_eq!(framed(&mut b, 3), vec![]);
    }

    #[test]
    fn gap_sets_suspect_and_clear_unsets_it() {
        use OrderAction::*;
        let mut b = book();
        run(&mut b, &[mark(Clear, false), ev(Add, 1, true, 10, 2, true)]);
        assert_eq!(framed(&mut b, 1), vec![row("bid", 0, 10, 2, 1, 2)]);
        run(&mut b, &[mark(Gap, true)]);
        assert_eq!(framed(&mut b, 2), sus(vec![row("bid", 0, 10, 2, 1, 2)]));
        run(&mut b, &[mark(Clear, false), ev(Add, 1, true, 10, 2, true)]);
        assert_eq!(framed(&mut b, 3), vec![row("bid", 0, 10, 2, 1, 2)]);
    }

    #[test]
    fn a_gap_mid_snapshot_leaves_the_book_unwhole() {
        use OrderAction::*;
        let mut b = book();
        for e in [
            mark(Clear, false),
            ev(Add, 1, true, 10, 2, false),
            ev(Add, 2, false, 11, 3, false),
            mark(Gap, true),
        ] {
            b.apply(&e);
        }
        assert!(!b.whole());
        assert!(!b.ready());
    }

    #[test]
    fn fifteen_hundred_levels_a_side_frame_three_thousand_rows() {
        let mut b = book();
        b.apply(&mark(OrderAction::Clear, false));
        for p in 1..=3_000 {
            b.apply(&ev(
                OrderAction::Add,
                p,
                p <= 1_500,
                i64::try_from(p).unwrap(),
                1,
                p == 3_000,
            ));
        }
        assert!(b.ready());
        let rows = framed(&mut b, 1);
        assert_eq!(rows.len(), 3_000);
        assert_eq!(rows[0], row("bid", 0, 1_500, 1, 1, 1));
        assert_eq!(rows[1_499], row("bid", 1_499, 1, 1, 1, 1));
        assert_eq!(rows[1_500], row("ask", 0, 1_501, 1, 1, 1));
        assert_eq!(rows[2_999], row("ask", 1_499, 3_000, 1, 1, 1));
    }

    /// `(price, largest, oldest)` of each framed row.
    fn reads(book: &mut OrderBook) -> Vec<(Decimal, Option<Decimal>, Option<i64>)> {
        let b = book.frame(1);
        let s = |n| b.column_by_name(n).unwrap().as_any();
        let price = s("price").downcast_ref::<Decimal128Array>().unwrap();
        let largest = s("largest").downcast_ref::<Decimal128Array>().unwrap();
        let oldest = s("oldest").downcast_ref::<Int64Array>().unwrap();
        (0..b.num_rows())
            .map(|i| {
                (
                    dec_at(price, i).unwrap(),
                    dec_at(largest, i),
                    (!oldest.is_null(i)).then(|| oldest.value(i)),
                )
            })
            .collect()
    }

    #[test]
    fn largest_and_oldest_follow_the_levels_orders() {
        use OrderAction::*;
        let at = |t, e: OrderEvent| OrderEvent { ts_event: t, ..e };
        let mut b = book();
        run(
            &mut b,
            &[
                mark(Clear, false),
                at(1, ev(Add, 1, true, 100, 2, false)),
                at(2, ev(Add, 2, true, 100, 5, false)),
                at(3, ev(Add, 3, true, 100, 3, true)),
            ],
        );
        assert_eq!(reads(&mut b), vec![(d(100), Some(d(5)), Some(1))]);

        run(&mut b, &[at(4, ev(Reduce, 2, true, 0, 4, true))]);
        assert_eq!(
            reads(&mut b),
            vec![(d(100), Some(d(3)), Some(1))],
            "the largest reduced"
        );

        run(&mut b, &[at(5, ev(Remove, 1, true, 0, 0, true))]);
        assert_eq!(
            reads(&mut b),
            vec![(d(100), Some(d(3)), Some(2))],
            "the oldest removed"
        );

        run(
            &mut b,
            &[
                at(6, ev(Modify, 3, true, 100, 4, false)),
                at(7, ev(Modify, 2, true, 99, 1, true)),
            ],
        );
        assert_eq!(
            reads(&mut b),
            vec![(d(100), Some(d(4)), Some(3)), (d(99), Some(d(1)), Some(7)),],
            "a modify in place keeps its add; one that moves price is a new add"
        );

        run(&mut b, &[at(8, ev(Remove, 3, true, 0, 0, true))]);
        assert_eq!(
            reads(&mut b),
            vec![(d(99), Some(d(1)), Some(7)), (d(100), None, None)],
            "a pulled level reads null"
        );
    }

    /// `(price, refilled)` of each framed row.
    fn refills(book: &mut OrderBook) -> Vec<(Decimal, Option<Decimal>)> {
        let b = book.frame(1);
        let s = |n| b.column_by_name(n).unwrap().as_any();
        let price = s("price").downcast_ref::<Decimal128Array>().unwrap();
        let refilled = s("refilled").downcast_ref::<Decimal128Array>().unwrap();
        (0..b.num_rows())
            .map(|i| (dec_at(price, i).unwrap(), dec_at(refilled, i)))
            .collect()
    }

    /// A whole book with order 1 resting 5 on the bid at 100, framed once.
    fn one_order() -> OrderBook {
        let mut b = book();
        run(
            &mut b,
            &[
                mark(OrderAction::Clear, false),
                ev(OrderAction::Add, 1, true, 100, 5, true),
            ],
        );
        assert_eq!(refills(&mut b), vec![(d(100), None)]);
        b
    }

    #[test]
    fn a_filled_order_shown_again_by_its_id_at_its_price_refills() {
        use OrderAction::*;
        let mut b = one_order();
        run(
            &mut b,
            &[
                ev(Fill, 1, true, 100, 5, false),
                ev(Remove, 1, true, 0, 0, false),
                ev(Add, 1, true, 100, 4, true),
            ],
        );
        assert_eq!(
            refills(&mut b),
            vec![(d(100), Some(d(4)))],
            "fill, remove, add"
        );
        run(&mut b, &[ev(Add, 2, true, 100, 1, true)]);
        assert_eq!(
            refills(&mut b),
            vec![(d(100), None)],
            "restarts at each frame"
        );

        run(
            &mut b,
            &[
                ev(Fill, 1, true, 100, 3, false),
                ev(Fill, 1, true, 100, 1, false),
                ev(Modify, 1, true, 100, 6, true),
            ],
        );
        assert_eq!(
            refills(&mut b),
            vec![(d(100), Some(d(6)))],
            "fill, same-price modify"
        );

        run(
            &mut b,
            &[
                ev(Fill, 1, true, 100, 6, false),
                ev(Reduce, 1, true, 0, 6, false),
                ev(Add, 1, true, 100, 2, false),
                ev(Fill, 2, true, 100, 1, false),
                ev(Remove, 2, true, 0, 0, false),
                ev(Add, 2, true, 100, 3, true),
            ],
        );
        assert_eq!(
            refills(&mut b),
            vec![(d(100), Some(d(5)))],
            "a reduce to zero spends; refills sum at the level"
        );
    }

    #[test]
    fn fills_explained_by_their_shrink_refill_nothing() {
        use OrderAction::*;
        let mut b = book();
        run(
            &mut b,
            &[mark(Clear, false), ev(Add, 1, true, 100, 10, true)],
        );
        refills(&mut b);
        run(
            &mut b,
            &[
                ev(Fill, 1, true, 100, 4, false),
                ev(Fill, 1, true, 100, 6, false),
                ev(Modify, 1, true, 100, 6, false),
                ev(Remove, 1, true, 0, 0, false),
                ev(Add, 2, true, 100, 1, true),
            ],
        );
        assert_eq!(
            refills(&mut b),
            vec![(d(100), None)],
            "fill, fill, modify down"
        );

        run(
            &mut b,
            &[
                ev(Add, 3, true, 100, 10, false),
                ev(Fill, 3, true, 100, 10, false),
                ev(Modify, 3, true, 100, 10, true),
            ],
        );
        assert_eq!(
            refills(&mut b),
            vec![(d(100), Some(d(10)))],
            "a whole fill, shown again at its size"
        );
    }

    #[test]
    fn no_refill_without_a_whole_fill_by_the_same_id_at_the_same_price_within_1_s() {
        use OrderAction::*;
        let at = |t, e: OrderEvent| OrderEvent { ts_event: t, ..e };
        let mut b = one_order();
        run(
            &mut b,
            &[
                ev(Remove, 1, true, 0, 0, false),
                ev(Add, 1, true, 100, 5, true),
            ],
        );
        assert_eq!(
            refills(&mut b),
            vec![(d(100), None)],
            "a cancel with no fill"
        );

        run(
            &mut b,
            &[
                ev(Fill, 1, true, 100, 2, false),
                ev(Reduce, 1, true, 0, 2, false),
                ev(Modify, 1, true, 100, 5, false),
                ev(Fill, 1, true, 100, 4, false),
                ev(Remove, 1, true, 0, 0, false),
                ev(Add, 1, true, 100, 5, true),
            ],
        );
        assert_eq!(refills(&mut b), vec![(d(100), None)], "part fills");

        run(
            &mut b,
            &[
                ev(Fill, 1, true, 100, 5, false),
                ev(Remove, 1, true, 0, 0, false),
                ev(Add, 2, true, 100, 5, true),
            ],
        );
        assert_eq!(
            refills(&mut b),
            vec![(d(100), None)],
            "a new id at the price"
        );

        run(
            &mut b,
            &[
                ev(Fill, 2, true, 100, 5, false),
                ev(Remove, 2, true, 0, 0, false),
                ev(Add, 2, true, 99, 5, true),
            ],
        );
        assert_eq!(
            refills(&mut b),
            vec![(d(99), None), (d(100), None)],
            "the same id at another price"
        );

        run(
            &mut b,
            &[
                ev(Fill, 2, true, 99, 5, false),
                ev(Remove, 2, true, 0, 0, true),
            ],
        );
        refills(&mut b);
        b.apply(&at(AT + SPENT_NS + 1, ev(Nothing, 0, true, 0, 0, true)));
        b.frame(1);
        run(
            &mut b,
            &[at(AT + SPENT_NS + 1, ev(Add, 2, true, 99, 5, true))],
        );
        assert_eq!(refills(&mut b), vec![(d(99), None)], "re-added after 1 s");
    }

    /// A fixture's event as `taji-plugin/1` states it, a key its action does not read absent.
    fn event(e: &serde_json::Value) -> OrderEvent {
        use OrderAction::*;
        let text = |k: &str| e[k].as_str();
        let dec = |k| text(k).map_or(Decimal::ZERO, |s| s.parse().unwrap());
        OrderEvent {
            ts_event: text("ts_event").unwrap().parse().unwrap(),
            action: match text("action").unwrap() {
                "clear" => Clear,
                "gap" => Gap,
                "add" => Add,
                "modify" => Modify,
                "reduce" => Reduce,
                "remove" => Remove,
                "fill" => Fill,
                "nothing" => Nothing,
                other => panic!("action {other}"),
            },
            order_id: text("order_id").map_or(0, |s| s.parse().unwrap()),
            bid: text("side") == Some("bid"),
            price: dec("price"),
            size: dec("size"),
            last: e["last"].as_bool().unwrap_or(false),
        }
    }

    /// `(side, level, price, size, count, peak, largest, oldest, refilled)`.
    type Cols = (
        String,
        i64,
        Decimal,
        Decimal,
        i64,
        Decimal,
        Option<Decimal>,
        Option<i64>,
        Option<Decimal>,
    );

    fn columns(b: &RecordBatch) -> Vec<Cols> {
        let s = |n| b.column_by_name(n).unwrap().as_any();
        let side = s("side").downcast_ref::<StringArray>().unwrap();
        let level = s("level").downcast_ref::<Int64Array>().unwrap();
        let dec = |n| s(n).downcast_ref::<Decimal128Array>().unwrap();
        let count = s("count").downcast_ref::<Int64Array>().unwrap();
        let oldest = s("oldest").downcast_ref::<Int64Array>().unwrap();
        (0..b.num_rows())
            .map(|i| {
                (
                    side.value(i).to_owned(),
                    level.value(i),
                    dec_at(dec("price"), i).unwrap(),
                    dec_at(dec("size"), i).unwrap(),
                    count.value(i),
                    dec_at(dec("peak"), i).unwrap(),
                    dec_at(dec("largest"), i),
                    (!oldest.is_null(i)).then(|| oldest.value(i)),
                    dec_at(dec("refilled"), i),
                )
            })
            .collect()
    }

    #[test]
    fn the_orderflow_fixtures_rows_are_this_books_frames() {
        const T0: i64 = 1_796_137_200;
        let text = std::fs::read_to_string(concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/taji-orderflow/fixtures/depth.jsonl"
        ))
        .unwrap();
        let dec = |v: &serde_json::Value| v.as_str().map(|s| s.parse::<Decimal>().unwrap());
        let mut b = OrderBook::new("ESZ26".into());
        let mut refills = 0;
        for (n, line) in text.lines().skip(1).enumerate() {
            let batch: serde_json::Value = serde_json::from_str(line).unwrap();
            for e in batch["orders"].as_array().unwrap() {
                b.apply(&event(e));
            }
            assert!(b.ready(), "batch {n}");
            let utc = batch["knowable_utc"].as_i64().unwrap();
            let got = columns(&b.frame(utc * 1_000_000_000));
            let want: Vec<Cols> = batch["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| {
                    (
                        r["side"].as_str().unwrap().to_owned(),
                        r["level"].as_i64().unwrap(),
                        dec(&r["price"]).unwrap(),
                        dec(&r["size"]).unwrap(),
                        r["count"].as_i64().unwrap(),
                        dec(&r["peak"]).unwrap(),
                        dec(&r["largest"]),
                        r["oldest"].as_i64(),
                        dec(&r["refilled"]),
                    )
                })
                .collect();
            for (i, (g, w)) in got.iter().zip(&want).enumerate() {
                assert_eq!(g, w, "batch {n} row {i}: the book's, then the fixture's");
            }
            assert_eq!(got.len(), want.len(), "batch {n}'s rows");
            if (T0 + 205..=T0 + 260).contains(&utc)
                && got.iter().any(|r| {
                    r.0 == "bid" && r.2 == Decimal::new(499_850, 2) && r.8 > Some(Decimal::ZERO)
                })
            {
                refills += 1;
            }
        }
        assert!(refills >= 2, "the iceberg refilled in {refills} batches");
    }

    #[test]
    #[ignore = "a throughput figure; run in release"]
    fn rate() {
        use OrderAction::*;
        let mut b = book();
        b.apply(&mark(Clear, false));
        // 1,000 price levels a side, two orders each: ids 0..4000, even ids bid.
        let price = |id: u64| {
            let tick = i64::try_from(id / 2 % 1_000).unwrap();
            let bid = id.is_multiple_of(2);
            (
                bid,
                Decimal::new(
                    if bid {
                        500_000 - tick * 25
                    } else {
                        500_025 + tick * 25
                    },
                    2,
                ),
            )
        };
        let at = |action, id: u64, size: i64| {
            let (bid, price) = price(id);
            OrderEvent {
                ts_event: AT,
                action,
                order_id: id,
                bid,
                price,
                size: Decimal::from(size),
                last: true,
            }
        };
        for id in 0..4_000 {
            b.apply(&at(Add, id, 5));
        }
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let events: Vec<OrderEvent> = (0..1_000_000)
            .map(|_| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let r = seed >> 33;
                let id = r % 4_000;
                match r % 5 {
                    0 => at(Add, id, 5),
                    1 => at(Modify, id, 1 + i64::try_from(r % 9).unwrap()),
                    2 => at(Reduce, id, 1),
                    3 => at(Fill, id, 1),
                    _ => at(Remove, id, 0),
                }
            })
            .collect();
        let start = std::time::Instant::now();
        for e in &events {
            b.apply(e);
        }
        let secs = start.elapsed().as_secs_f64();
        let levels = b.frame(AT).num_rows();
        println!(
            "{:.0} events/s ({} events in {secs:.3} s, {levels} rows framed)",
            events.len() as f64 / secs,
            events.len()
        );
    }
}
