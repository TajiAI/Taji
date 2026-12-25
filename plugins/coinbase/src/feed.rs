//! One socket's messages decoded (docs.cdp.coinbase.com/api-reference/advanced-trade-api/websocket/level2
//! and /market-trades, fetched 2026-12-10): `l2_data` folds into the whole [`PriceBook`], whose
//! best [`crate::LEVELS`] a side [`Feed::flush`] sends, `market_trades` updates are prints, a message's oldest first. Every message carries the connection's
//! `sequence_num`; a gap on the book drops it until a resubscribe's snapshot.

use serde_json::{Value, json};
use taji_plugin::vendor::TickEvent;
use taji_plugin::vendor::book::{BookSide, PriceBook};
use taji_plugin::vendor::brokerage::reference;
use taji_plugin::vendor::brokerage::{Aggressor, DataProduct, InstrumentClass, TradeTick};
use taji_plugin::vendor::ticks;
use taji_plugin::vendor::types::px;

/// The vendor channel a stream holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Level2,
    MarketTrades,
}

impl Channel {
    /// The channel that streams `product`, `None` for one Coinbase streams none of here.
    #[must_use]
    pub fn of(product: DataProduct) -> Option<Self> {
        match product {
            DataProduct::Depth => Some(Self::Level2),
            DataProduct::Trades => Some(Self::MarketTrades),
            _ => None,
        }
    }

    /// Its word in a subscribe.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Level2 => "level2",
            Self::MarketTrades => "market_trades",
        }
    }

    /// Its word on the messages it sends.
    fn sent_as(self) -> &'static str {
        match self {
            Self::Level2 => "l2_data",
            Self::MarketTrades => "market_trades",
        }
    }
}

/// What one message asks of the socket.
#[derive(Debug)]
pub enum Step {
    /// These events to the consumer.
    Send(Vec<TickEvent>),
    /// The book missed a message: unsubscribe and subscribe for a fresh snapshot.
    Resubscribe,
    /// The vendor's `error` message, in its words.
    Error(String),
    /// Nothing: a heartbeat, an acknowledgement, a stale or foreign message.
    Nothing,
}

/// One stream's state: `symbol` (Taji's `BTC/USD`) on `channel`.
pub struct Feed {
    channel: Channel,
    symbol: String,
    product_id: String,
    seq: Option<u64>,
    book: PriceBook,
    /// A snapshot is folded since the last subscribe.
    synced: bool,
    /// The book changed since the last [`Feed::flush`].
    changed: bool,
    ts_event: i64,
}

impl Feed {
    #[must_use]
    pub fn new(channel: Channel, symbol: &str) -> Self {
        Self {
            channel,
            symbol: symbol.to_string(),
            product_id: crate::product_id(symbol),
            seq: None,
            book: PriceBook::default(),
            synced: false,
            changed: false,
            ts_event: 0,
        }
    }

    /// A new connection: its sequence starts over and its book waits for a snapshot.
    pub fn reset(&mut self) {
        self.seq = None;
        self.unsync();
    }

    fn unsync(&mut self) {
        self.book.clear();
        self.synced = false;
        self.changed = false;
    }

    /// The `subscribe` or `unsubscribe` message of this stream's channel.
    #[must_use]
    pub fn control(&self, kind: &str) -> String {
        json!({"type": kind, "product_ids": [self.product_id], "channel": self.channel.word()})
            .to_string()
    }

    /// A snapshot is folded since the last subscribe: the book is in sync with the vendor.
    #[must_use]
    pub fn synced(&self) -> bool {
        self.synced
    }

    /// The whole book as folded so far.
    #[must_use]
    pub fn book(&self) -> &PriceBook {
        &self.book
    }

    /// One message taken at `now` (ns).
    pub fn take(&mut self, msg: &Value, now: i64) -> Step {
        if msg["type"] == "error" {
            return Step::Error(msg["message"].as_str().unwrap_or("an error").to_string());
        }
        if let Some(seq) = msg["sequence_num"].as_u64() {
            match self.seq {
                // The docs: a lower number "can be ignored".
                Some(last) if seq <= last => return Step::Nothing,
                Some(last) if seq > last + 1 => {
                    self.seq = Some(seq);
                    if self.channel == Channel::Level2 {
                        log::warn!(
                            "hub: coinbase {}: missed {} message(s); resubscribing for a snapshot",
                            self.symbol,
                            seq - last - 1
                        );
                        self.unsync();
                        return Step::Resubscribe;
                    }
                    log::warn!(
                        "hub: coinbase {}: missed {} message(s); their prints are lost",
                        self.symbol,
                        seq - last - 1
                    );
                }
                _ => self.seq = Some(seq),
            }
        }
        if msg["channel"] != self.channel.sent_as() {
            return Step::Nothing;
        }
        let events = msg["events"].as_array().into_iter().flatten();
        match self.channel {
            Channel::Level2 => {
                let product = self.product_id.clone();
                for event in events.filter(|e| e["product_id"] == product.as_str()) {
                    self.fold(event);
                }
                if let Some(at) = ticks::rfc3339_ns(&msg["timestamp"]) {
                    self.ts_event = at;
                }
                Step::Nothing
            }
            Channel::MarketTrades => {
                let mut trades: Vec<&Value> = events
                    .filter(|e| e["type"] == "update")
                    .flat_map(|e| e["trades"].as_array().into_iter().flatten())
                    .filter(|t| t["product_id"] == self.product_id.as_str())
                    .collect();
                // The socket lists them newest first, and the last print sent is the last price.
                trades.sort_by_key(|t| t["trade_id"].as_str()?.parse::<u64>().ok());
                Step::Send(
                    (trades.into_iter())
                        .filter_map(|t| self.print(t, now))
                        .map(TickEvent::Trade)
                        .collect(),
                )
            }
        }
    }

    /// A `level2` event folded: a snapshot replaces the book, an update before
    /// one is dropped.
    fn fold(&mut self, event: &Value) {
        match event["type"].as_str() {
            Some("snapshot") => {
                self.book.clear();
                self.synced = true;
            }
            Some("update") if self.synced => {}
            _ => return,
        }
        for update in event["updates"].as_array().into_iter().flatten() {
            let side = match update["side"].as_str() {
                Some("bid") => BookSide::Bid,
                Some("offer") => BookSide::Ask,
                _ => continue,
            };
            if let (Some(price), Some(size)) = (
                px::from_json(&update["price_level"]),
                px::from_json(&update["new_quantity"]),
            ) {
                self.book.set(side, price, size);
                self.changed = true;
            }
        }
    }

    /// The best [`crate::LEVELS`] of each side as one `depth` frame at the last
    /// message's time, taken at `now` (ns); `None` while it is unchanged or awaits a snapshot.
    pub fn flush(&mut self, now: i64) -> Option<TickEvent> {
        if !(self.synced && self.changed) {
            return None;
        }
        self.changed = false;
        let mut best = PriceBook::default();
        for side in [BookSide::Bid, BookSide::Ask] {
            for (price, size) in self.book.top(side, crate::LEVELS) {
                best.set(side, price, size);
            }
        }
        ticks::batched(
            "coinbase book",
            reference::depth::to_batch(&best.rows(&self.symbol, self.ts_event, now)),
        )
    }

    /// One `market_trades` trade as its print at its `time`, taken at `now` (ns).
    fn print(&self, trade: &Value, now: i64) -> Option<TradeTick> {
        let at = ticks::rfc3339_ns(&trade["time"])?;
        print(trade, &self.symbol, (at, now))
    }
}

/// A trade as `symbol`'s print at `ts_event`, taken at `ts_init` (ns): a socket
/// `market_trades` trade or a REST `trades` row ([`crate::rest`]), both `price`, `size`
/// and the maker's `side`.
pub(crate) fn print(
    trade: &Value,
    symbol: &str,
    (ts_event, ts_init): (i64, i64),
) -> Option<TradeTick> {
    let of = (symbol, InstrumentClass::Crypto, crate::provider());
    ticks::print(trade, of, ("price", "size", ""), (Some(ts_event), ts_init)).map(|tick| {
        TradeTick {
            delayed: Some(false),
            aggressor: aggressor(&trade["side"]),
            ..tick
        }
    })
}

/// A print's aggressor, the side opposite its `side`: "the maker's side of the trade"
/// (market-trades, fetched 2026-12-10), as the probe in `plugins/coinbase/README.md`
/// § Aggressor measured. The socket spells it `BUY`, the REST rows `buy`.
fn aggressor(side: &Value) -> Option<Aggressor> {
    match side.as_str().map(str::to_ascii_uppercase).as_deref() {
        Some("BUY") => Some(Aggressor::Sell),
        Some("SELL") => Some(Aggressor::Buy),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use arrow::array::AsArray as _;
    use serde_json::{Value, json};
    use taji_plugin::vendor::TickEvent;
    use taji_plugin::vendor::brokerage::read::{Filled, dec_at};
    use taji_plugin::vendor::brokerage::{Aggressor, DataProduct, InstrumentClass, TradeTick};

    use super::{Channel, Feed, Step};
    use crate::source::FACTS;

    fn holds<R: Filled>(product: DataProduct, rows: &[R]) {
        taji_plugin::vendor::assert_fills(
            &FACTS,
            InstrumentClass::Crypto,
            product,
            rows.iter().flat_map(R::filled),
        );
    }

    /// An `l2_data` message as the level2 schema lays it out, figures made up.
    fn l2(seq: u64, kind: &str, updates: &[(&str, &str, &str)]) -> Value {
        let updates: Vec<Value> = (updates.iter())
            .map(|(side, price, qty)| {
                json!({"side": side, "event_time": "2026-12-10T12:00:00.5Z",
                    "price_level": price, "new_quantity": qty})
            })
            .collect();
        json!({"channel": "l2_data", "timestamp": "2026-12-10T12:00:01.000000001Z",
            "sequence_num": seq,
            "events": [{"type": kind, "product_id": "BTC-USD", "updates": updates}]})
    }

    fn levels(event: Option<TickEvent>) -> Vec<String> {
        let Some(TickEvent::Batch(batch)) = event else {
            panic!("a depth frame");
        };
        let sides = batch.column_by_name("side").unwrap().as_string::<i32>();
        let prices = batch.column_by_name("price").unwrap();
        let sizes = batch.column_by_name("size").unwrap();
        (0..batch.num_rows())
            .map(|i| {
                let at = |c: &dyn arrow::array::Array| {
                    dec_at(c.as_any().downcast_ref().unwrap(), i).unwrap()
                };
                format!("{} {} {}", sides.value(i), at(prices), at(sizes))
            })
            .collect()
    }

    #[test]
    fn the_snapshot_and_its_updates_are_one_book_once_per_change() {
        let mut feed = Feed::new(Channel::Level2, "BTC/USD");
        feed.take(&l2(1, "update", &[("bid", "100", "1")]), 7);
        assert!(feed.flush(8).is_none(), "an update before any snapshot");
        assert!(feed.book().best_bid().is_none());
        let snapshot = l2(
            2,
            "snapshot",
            &[
                ("bid", "100.5", "2"),
                ("bid", "100", "1.25"),
                ("offer", "101", "3"),
            ],
        );
        assert!(matches!(feed.take(&snapshot, 7), Step::Nothing));
        assert_eq!(
            levels(feed.flush(9)),
            ["bid 100.5 2", "bid 100 1.25", "ask 101 3"]
        );
        assert!(feed.flush(10).is_none(), "unchanged: no frame");
        let update = l2(
            3,
            "update",
            &[("bid", "100.5", "0"), ("offer", "100.75", "0.5")],
        );
        feed.take(&update, 11);
        let rows = feed.book().rows("BTC/USD", 1, 11);
        holds(DataProduct::Depth, &rows);
        let Some(TickEvent::Batch(batch)) = feed.flush(12) else {
            panic!("a depth frame");
        };
        let ts_event = batch.column_by_name("ts_event").unwrap();
        assert_eq!(
            ts_event
                .as_primitive::<arrow::datatypes::Int64Type>()
                .value(0),
            1_796_904_001_000_000_001
        );
        assert_eq!(batch.num_rows(), 3);
    }

    #[test]
    fn a_deep_book_sends_its_best_levels_and_the_next_one_as_a_better_goes() {
        let deep: Vec<(&str, String)> = (0..20_000)
            .flat_map(|n| {
                [
                    ("bid", (100_000 - n).to_string()),
                    ("offer", (100_001 + n).to_string()),
                ]
            })
            .collect();
        let updates: Vec<_> = (deep.iter())
            .map(|(side, price)| (*side, price.as_str(), "1"))
            .collect();
        let mut feed = Feed::new(Channel::Level2, "BTC/USD");
        feed.take(&l2(1, "snapshot", &updates), 7);
        let sent = levels(feed.flush(8));
        assert_eq!(sent.len(), 2 * crate::LEVELS);
        let (bids, asks) = sent.split_at(crate::LEVELS);
        assert_eq!((&*bids[0], &*bids[999]), ("bid 100000 1", "bid 99001 1"));
        assert_eq!((&*asks[0], &*asks[999]), ("ask 100001 1", "ask 101000 1"));
        feed.take(&l2(2, "update", &[("bid", "99500", "0")]), 9);
        let sent = levels(feed.flush(10));
        assert_eq!(sent.len(), 2 * crate::LEVELS);
        assert_eq!(sent[999], "bid 99000 1");
    }

    /// A book's subscription names its product and channel. A sequence gap
    /// resubscribes and drops the book until a snapshot; a number already
    /// seen is ignored, and a heartbeat counts in the sequence. An error is
    /// its words.
    #[test]
    fn a_sequence_gap_resubscribes_and_drops_the_book_until_a_snapshot_a_heartbeat_none() {
        let mut feed = Feed::new(Channel::Level2, "BTC/USD");
        let sent: Value = serde_json::from_str(&feed.control("subscribe")).unwrap();
        assert_eq!(
            sent,
            json!({"type": "subscribe", "product_ids": ["BTC-USD"], "channel": "level2"})
        );

        feed.take(&l2(4, "snapshot", &[("bid", "100", "1")]), 7);
        feed.take(&l2(5, "update", &[("offer", "101", "1")]), 7);
        assert!(matches!(
            feed.take(&l2(4, "update", &[("offer", "102", "1")]), 7),
            Step::Nothing
        ));
        assert!(feed.book().best_ask().is_some_and(|(p, _)| p == 101.into()));
        assert!(matches!(
            feed.take(&l2(7, "update", &[("offer", "103", "1")]), 7),
            Step::Resubscribe
        ));
        assert!(feed.flush(8).is_none() && feed.book().best_bid().is_none());
        feed.take(&l2(8, "update", &[("bid", "99", "1")]), 7);
        assert!(feed.flush(8).is_none(), "an update before the new snapshot");
        feed.take(&l2(9, "snapshot", &[("bid", "98", "2")]), 7);
        assert_eq!(levels(feed.flush(9)), ["bid 98 2"]);

        let beat = json!({"channel": "heartbeats", "sequence_num": 10,
            "events": [{"current_time": "2026-12-10T12:00:02Z", "heartbeat_counter": 9}]});
        assert!(matches!(feed.take(&beat, 7), Step::Nothing));
        assert!(matches!(
            feed.take(&l2(11, "update", &[]), 7),
            Step::Nothing
        ));
        let error = json!({"type": "error", "message": "failure to subscribe"});
        assert!(matches!(feed.take(&error, 7), Step::Error(why) if why == "failure to subscribe"));
    }

    /// A `market_trades` message as its schema lays it out, figures made up.
    fn trades(seq: u64, kind: &str, product: &str, side: &str) -> Value {
        json!({"channel": "market_trades", "timestamp": "2026-12-10T12:00:01Z",
            "sequence_num": seq,
            "events": [{"type": kind, "trades": [{"trade_id": "1", "product_id": product,
                "price": "100.25", "size": "0.004", "side": side,
                "time": "2026-12-10T12:00:00.25Z"}]}]})
    }

    fn prints(step: Step) -> Vec<TradeTick> {
        let Step::Send(events) = step else {
            panic!("{step:?}")
        };
        (events.into_iter())
            .map(|e| match e {
                TickEvent::Trade(t) => t,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    /// A snapshot's prints came before the stream opened; another pair's are not this stream's.
    #[test]
    fn a_print_states_the_taker_opposite_the_makers_side_and_only_this_pairs_updates_are_prints_oldest_first()
     {
        let mut feed = Feed::new(Channel::MarketTrades, "BTC/USD");
        let snapshot = trades(1, "snapshot", "BTC-USD", "BUY");
        assert!(prints(feed.take(&snapshot, 7)).is_empty(), "a snapshot's");
        let other = trades(2, "update", "ETH-USD", "BUY");
        assert!(prints(feed.take(&other, 7)).is_empty(), "another pair's");
        let sold = prints(feed.take(&trades(3, "update", "BTC-USD", "BUY"), 7));
        holds(DataProduct::Trades, &sold);
        let [print] = sold.as_slice() else {
            panic!("{sold:?}")
        };
        assert_eq!(
            (
                print.symbol.as_str(),
                print.price,
                print.size,
                print.ts_event,
                print.ts_init
            ),
            (
                "BTC/USD",
                "100.25".parse().unwrap(),
                Some("0.004".parse().unwrap()),
                Some(1_796_904_000_250_000_000),
                7
            )
        );
        assert_eq!(print.aggressor, Some(Aggressor::Sell));
        let bought = prints(feed.take(&trades(4, "update", "BTC-USD", "SELL"), 7));
        assert_eq!(bought[0].aggressor, Some(Aggressor::Buy));

        // Newest first, as the socket lists them, over a digit more in the id.
        let mut batched = trades(5, "update", "BTC-USD", "BUY");
        let one = batched["events"][0]["trades"][0].clone();
        batched["events"][0]["trades"] = [("1000", "101"), ("999", "100.5"), ("998", "100")]
            .map(|(id, price)| {
                let mut trade = one.clone();
                (trade["trade_id"], trade["price"]) = (json!(id), json!(price));
                trade
            })
            .into();
        let sent = prints(feed.take(&batched, 7));
        let prices: Vec<_> = sent.iter().map(|p| p.price.to_string()).collect();
        assert_eq!(prices, ["100", "100.5", "101"], "a message's oldest first");
    }
}
