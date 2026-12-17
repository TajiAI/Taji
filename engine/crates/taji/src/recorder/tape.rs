//! The tape: one symbol's quotes or prints folded into a row a second while
//! the feed is live, written to the store under [`ProductKey::tape`]. The row
//! at second `s` is the state every update received at or before instant `s`
//! leaves standing; its presence is the proof the feed was watched at `s`.
//! The prints are also kept whole in `flow.db` ([`super::book`]).

use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::json;
use taji_brokerage::read::{TradeTick, Update};
use taji_brokerage::{DataProduct, ProviderId, Subject};
use taji_plugin::vendor::ProductKey;
use taji_trading::hub::products::metered;
use taji_trading::hub::store::Store;
use taji_trading::hub::{Feed, sampled};

use super::book::{Recording, Writer};

/// One stored row: the provider it is kept under, its second, its text.
pub type Row = (ProviderId, i64, String);

/// Seconds an advance may skip before the gap reads as unwatched (a sleep, a
/// clock jump) rather than late.
pub(super) const STALL_S: i64 = 5;

/// Rows buffered before a write.
const FLUSH_ROWS: usize = 15;

const NS: i64 = 1_000_000_000;

/// The second an update stamped `ts_init` (ns) is first part of the sample of.
fn sample_second(ts_init: i64) -> i64 {
    ts_init.div_euclid(NS) + i64::from(ts_init.rem_euclid(NS) != 0)
}

/// One second's prints.
#[derive(Debug, Default)]
struct Prints {
    n: u64,
    open: Option<Decimal>,
    high: Option<Decimal>,
    low: Option<Decimal>,
    close: Option<Decimal>,
    volume: Decimal,
    buy: Decimal,
    sell: Decimal,
    /// A print of the second came off a conflated sample of the tape.
    sampled: bool,
}

impl Prints {
    fn take(&mut self, print: &TradeTick) {
        let price = print.price;
        self.n += 1;
        self.open.get_or_insert(price);
        self.high = Some(self.high.map_or(price, |high| high.max(price)));
        self.low = Some(self.low.map_or(price, |low| low.min(price)));
        self.close = Some(price);
        self.sampled |= sampled(print.provider, print.class, DataProduct::Trades);
        let size = print.size.unwrap_or_default();
        self.volume += size;
        match print.side.map(|side| side.sign) {
            Some(1) => self.buy += size,
            Some(-1) => self.sell += size,
            _ => {}
        }
    }

    fn row(&self) -> String {
        let text = |d: Option<Decimal>| d.map(|d| d.to_string());
        if self.n == 0 {
            return json!({"n": 0}).to_string();
        }
        // A sample's sizes are not the tape's: null over wrong.
        let sized = |d: Decimal| (!self.sampled).then(|| d.to_string());
        json!({
            "n": self.n,
            "open": text(self.open),
            "high": text(self.high),
            "low": text(self.low),
            "close": text(self.close),
            "volume": sized(self.volume),
            "buy": sized(self.buy),
            "sell": sized(self.sell),
        })
        .to_string()
    }
}

/// What a product's fold holds standing.
#[derive(Debug)]
enum State {
    /// The newest quote as its row; `None` not live.
    Standing(Option<String>),
    /// The first second a row is written, `None` not live; this second's prints.
    Trades(Option<i64>, Prints),
}

/// One stream's fold into a row a second.
#[derive(Debug)]
pub struct Fold {
    product: DataProduct,
    item: Subject,
    /// The provider of the newest update: what a row is kept under.
    provider: ProviderId,
    /// The newest second sampled, written or not; `None` before the first event.
    through: Option<i64>,
    state: State,
}

impl Fold {
    /// `product` of `item` as `provider` opens serving it.
    #[must_use]
    pub fn new(product: DataProduct, item: Subject, provider: ProviderId) -> Self {
        let state = match product {
            DataProduct::Trades => State::Trades(None, Prints::default()),
            _ => State::Standing(None),
        };
        Self {
            product,
            item,
            provider,
            through: None,
            state,
        }
    }

    /// Where `provider`'s rows of this fold are kept.
    fn key(&self, provider: ProviderId) -> Option<ProductKey> {
        ProductKey::tape(provider, self.product, &self.item)
    }

    /// The rows of each second before `update`'s, then `update` taken in.
    pub fn apply(&mut self, update: &Update) -> Vec<Row> {
        let sampled = match update {
            Update::Quote(quote) if self.product == DataProduct::Quotes => quote.ts_init,
            Update::Trade(print) if self.product == DataProduct::Trades => print.ts_init,
            Update::Lost { .. } | Update::Shut { .. } => {
                self.drop_state();
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        let second = sample_second(sampled);
        let rows = match self.through {
            None => {
                self.through = Some(second - 1);
                Vec::new()
            }
            Some(_) => self.sample(second - 1),
        };
        self.take(update, second);
        rows
    }

    /// The rows of each second through `now_s − 1`, so an update still in
    /// flight at the boundary is not missed.
    pub fn advance(&mut self, now_s: i64) -> Vec<Row> {
        let to = now_s - 1;
        if self.through.is_none() {
            self.through = Some(to);
            // The open: seconds through `now_s + 1` may hold time before it.
            if let State::Trades(live_from, _) = &mut self.state {
                *live_from = Some(now_s + 2);
            }
            return Vec::new();
        }
        self.sample(to)
    }

    /// Not live: nothing standing, no row until the feed says again.
    fn drop_state(&mut self) {
        self.state = match self.state {
            State::Trades(..) => State::Trades(None, Prints::default()),
            State::Standing(_) => State::Standing(None),
        };
    }

    /// A row for each second past `through` up to `to`; none over a stall.
    fn sample(&mut self, to: i64) -> Vec<Row> {
        let Some(through) = self.through else {
            return Vec::new();
        };
        if to <= through {
            return Vec::new();
        }
        self.through = Some(to);
        if to - through > STALL_S {
            self.drop_state();
            return Vec::new();
        }
        let provider = self.provider;
        match &mut self.state {
            State::Standing(None) => Vec::new(),
            State::Standing(Some(row)) => (through + 1..=to)
                .map(|s| (provider, s, row.clone()))
                .collect(),
            State::Trades(live_from, prints) => {
                let mut rows = Vec::new();
                for s in through + 1..=to {
                    if live_from.is_some_and(|from| s >= from) {
                        rows.push((provider, s, prints.row()));
                    }
                    *prints = Prints::default();
                }
                rows
            }
        }
    }

    /// `update`, of sample second `second`, into the state.
    fn take(&mut self, update: &Update, second: i64) {
        match (update, &mut self.state) {
            (Update::Quote(quote), State::Standing(standing)) => {
                self.provider = quote.provider;
                *standing = serde_json::to_string(quote).ok();
            }
            (Update::Trade(print), State::Trades(live_from, prints)) => {
                self.provider = print.provider;
                // A print reviving the feed falls in a second watched in part.
                live_from.get_or_insert(second + 1);
                prints.take(print);
            }
            _ => {}
        }
    }
}

/// Whether `update` ends the task: the feed lapsed or was refused, or a
/// reroute moved it to a provider that bills for its stream.
pub(super) fn ends(update: &Update) -> bool {
    let provider = match update {
        Update::Lapsed { .. } | Update::Refused(_) => return true,
        Update::Quote(quote) => quote.provider,
        Update::Trade(print) => print.provider,
        Update::Batch { provider, .. } | Update::Shut { provider, .. } => *provider,
        _ => return false,
    };
    metered(provider)
}

/// `rows` kept, each provider's run under its own key.
fn keep(store: &Store, fold: &Fold, rows: &mut Vec<Row>) {
    let at = taji_types::clock::now().as_second();
    for run in rows.chunk_by(|a, b| a.0 == b.0) {
        let Some(key) = fold.key(run[0].0) else {
            continue;
        };
        let kept: Vec<(i64, String)> = run.iter().map(|(_, s, row)| (*s, row.clone())).collect();
        if let Err(why) = store.keep(&key, &kept, at) {
            log::warn!("recorder: the tape of {} not kept: {why}", fold.item);
        }
    }
    rows.clear();
}

/// `feed` folded into `store` a second at a time until it lapses, ends or
/// moves to a billing provider; what is buffered is kept at the end. Where
/// `prints` is given, each print is also recorded whole into its writer.
pub async fn run(mut feed: Feed, store: Store, mut fold: Fold, mut prints: Option<Printing>) {
    let mut rows = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        let sealed = tokio::select! {
            update = feed.recv() => match update {
                Some(update) if !ends(&update) => {
                    rows.extend(fold.apply(&update));
                    prints.as_mut().map(|(recording, _)| recording.apply(&update))
                }
                _ => break,
            },
            _ = tick.tick() => {
                let now = taji_types::clock::now();
                rows.extend(fold.advance(now.as_second()));
                prints.as_mut().map(|(recording, _)| recording.advance(now.as_millisecond()))
            }
        };
        if let (Some((_, writer)), Some(sealed)) = (&prints, sealed) {
            writer.seal(sealed).await;
        }
        if rows.len() >= FLUSH_ROWS {
            keep(&store, &fold, &mut rows);
        }
    }
    keep(&store, &fold, &mut rows);
    if let Some((recording, writer)) = &mut prints {
        writer.seal(recording.end()).await;
    }
}

/// A trades tape's prints: their recording and where it is sealed.
pub type Printing = (Recording, Writer);

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use taji_brokerage::read::QuoteTick;
    use taji_brokerage::side::{SideBy, TradeSide};
    use taji_brokerage::{EquitySession, InstrumentClass};
    use taji_plugin::vendor::TickEvent;

    fn spy() -> Subject {
        "equity:SPY".parse().unwrap()
    }

    fn alpaca() -> ProviderId {
        taji_alpaca::provider()
    }

    fn quote_at(ts_init: i64, bid: i64, provider: ProviderId) -> QuoteTick {
        QuoteTick {
            symbol: "SPY".into(),
            class: InstrumentClass::Equity,
            provider,
            bid_price: Some(bid.into()),
            ask_price: Some((bid + 1).into()),
            bid_size: Some(1.into()),
            ask_size: Some(1.into()),
            ts_event: Some(ts_init),
            ts_init,
            delayed: Some(false),
            halted: None,
            session: None,
        }
    }

    fn quote(ts_init: i64, bid: i64) -> Update {
        Update::Quote(quote_at(ts_init, bid, alpaca()))
    }

    fn print(ts_init: i64, price: i64, size: i64, sign: i64) -> Update {
        Update::Trade(TradeTick {
            symbol: "SPY".into(),
            class: InstrumentClass::Equity,
            provider: alpaca(),
            price: price.into(),
            size: Some(size.into()),
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(ts_init),
            ts_init,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: (sign != 0).then_some(TradeSide {
                sign,
                by: SideBy::Quote,
            }),
        })
    }

    fn shut() -> Update {
        Update::Shut {
            product: DataProduct::Quotes,
            symbol: spy(),
            timeframe: None,
            provider: alpaca(),
            reason: "closed".into(),
        }
    }

    fn fold(product: DataProduct) -> Fold {
        Fold::new(product, spy(), alpaca())
    }

    fn seconds(rows: &[Row]) -> Vec<i64> {
        rows.iter().map(|row| row.1).collect()
    }

    fn json(row: &Row) -> Value {
        serde_json::from_str(&row.2).unwrap()
    }

    /// An update stamped on a whole second is part of that second's sample;
    /// one a nanosecond past it, of the next.
    #[test]
    fn an_update_on_a_boundary_is_that_seconds() {
        assert_eq!(sample_second(100 * NS), 100);
        assert_eq!(sample_second(100 * NS + 1), 101);
        let mut fold = fold(DataProduct::Quotes);
        assert!(fold.apply(&quote(100 * NS, 1)).is_empty());
        let rows = fold.apply(&quote(101 * NS, 2));
        assert_eq!(seconds(&rows), [100]);
        assert_eq!(json(&rows[0])["bid_price"], json!("1"));
        let rows = fold.advance(103);
        assert_eq!(seconds(&rows), [101, 102]);
        assert_eq!(
            json(&rows[0])["bid_price"],
            json!("2"),
            "the quote at 101 is 101's"
        );
        let mut fold = self::fold(DataProduct::Quotes);
        fold.apply(&quote(100 * NS, 1));
        let rows = fold.apply(&quote(101 * NS + 1, 2));
        assert_eq!(seconds(&rows), [100, 101]);
        assert_eq!(
            json(&rows[1])["bid_price"],
            json!("1"),
            "a quote past 101 is not 101's"
        );
    }

    /// A quiet second repeats the standing quote, same `ts_init`.
    #[test]
    fn a_quiet_second_repeats_the_standing_row() {
        let mut fold = fold(DataProduct::Quotes);
        fold.apply(&quote(100 * NS - 5, 1));
        let rows = fold.advance(104);
        assert_eq!(seconds(&rows), [100, 101, 102, 103]);
        assert!(rows.iter().all(|row| row.2 == rows[0].2));
        assert_eq!(json(&rows[3])["ts_init"], json!((100 * NS - 5).to_string()));
    }

    /// Nothing is written before the first quote, and no second after a
    /// `Shut`, a `Lost` or a jump of the clock until a quote says again.
    #[test]
    fn quotes_leave_no_row_across_a_gap() {
        let mut fold = fold(DataProduct::Quotes);
        assert!(fold.advance(100).is_empty());
        assert!(fold.advance(101).is_empty(), "no quote yet");
        fold.apply(&quote(101 * NS - 3, 1));
        assert_eq!(seconds(&fold.advance(103)), [101, 102]);
        fold.apply(&shut());
        assert!(fold.advance(106).is_empty(), "shut");
        fold.apply(&quote(106 * NS - 3, 2));
        assert_eq!(seconds(&fold.advance(108)), [106, 107]);
        fold.apply(&Update::Lost {
            product: DataProduct::Quotes,
            symbol: spy(),
            n: 3,
        });
        assert!(fold.advance(110).is_empty(), "lost");
        fold.apply(&quote(110 * NS - 3, 3));
        assert_eq!(seconds(&fold.advance(111)), [110]);
        assert!(
            fold.advance(111 + STALL_S + 1).is_empty(),
            "a jump past the stall"
        );
        assert!(
            fold.advance(120).is_empty(),
            "the quote dropped at the jump"
        );
        fold.apply(&quote(120 * NS - 3, 4));
        assert_eq!(seconds(&fold.advance(121)), [120]);
        assert_eq!(
            seconds(&fold.advance(121 + STALL_S)),
            (121..121 + STALL_S).collect::<Vec<_>>(),
            "a jump of the stall itself is late, not unwatched"
        );
    }

    /// An update arriving after a jump writes none of the unwatched seconds.
    #[test]
    fn an_update_after_a_jump_writes_no_unwatched_second() {
        let mut fold = fold(DataProduct::Quotes);
        fold.apply(&quote(100 * NS - 3, 1));
        assert_eq!(seconds(&fold.advance(101)), [100]);
        assert!(fold.apply(&quote(200 * NS - 3, 2)).is_empty());
        assert_eq!(seconds(&fold.advance(201)), [200]);
    }

    /// A reroute's rows are kept under the new provider.
    #[test]
    fn rows_after_a_switch_are_the_new_providers() {
        let mut fold = fold(DataProduct::Quotes);
        let other = taji_tradestation::provider();
        fold.apply(&quote(100 * NS - 3, 1));
        let rows = fold.apply(&Update::Quote(quote_at(102 * NS - 3, 2, other)));
        assert_eq!(
            rows,
            [
                (alpaca(), 100, rows[0].2.clone()),
                (alpaca(), 101, rows[0].2.clone())
            ]
        );
        let rows = fold.advance(103);
        assert_eq!((rows[0].0, rows[0].1), (other, 102));
    }

    /// A second's prints fold to one row, sided; a quiet one is `n: 0`; the
    /// open's second and a revival's are partial and unwritten.
    #[test]
    fn trades_fold_a_second() {
        let mut fold = fold(DataProduct::Trades);
        assert!(fold.advance(100).is_empty(), "the open");
        assert!(
            fold.advance(102).is_empty(),
            "100 and 101 may predate the open"
        );
        assert_eq!(seconds(&fold.advance(103)), [102]);
        fold.apply(&print(103 * NS - 900, 10, 3, 1));
        fold.apply(&print(103 * NS - 500, 12, 2, -1));
        fold.apply(&print(103 * NS, 9, 1, 0));
        let rows = fold.apply(&print(103 * NS + 1, 11, 4, 1));
        assert_eq!(seconds(&rows), [103]);
        assert_eq!(
            json(&rows[0]),
            json!({"n": 3, "open": "10", "high": "12", "low": "9", "close": "9",
                   "volume": "6", "buy": "3", "sell": "2"})
        );
        let rows = fold.advance(106);
        assert_eq!(seconds(&rows), [104, 105]);
        assert_eq!(json(&rows[0])["n"], json!(1));
        assert_eq!(json(&rows[1]), json!({"n": 0}));
        fold.apply(&shut());
        assert!(fold.advance(108).is_empty(), "shut");
        fold.apply(&print(108 * NS - 3, 10, 1, 1));
        assert!(fold.advance(109).is_empty(), "108 is partial");
        assert_eq!(seconds(&fold.advance(110)), [109]);
    }

    /// A second fed by a sampled provider's sized prints keeps its price
    /// fields and writes `null` volume, buy and sell; a whole tape's second
    /// keeps its sizes.
    #[test]
    fn a_sampled_tapes_second_writes_no_size() {
        let registry = crate::wire::fixture::composed();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let _hub = taji_trading::hub::Hub::sourced(
            Vec::new(),
            registry.vendors().seat().0,
            runtime.handle().clone(),
            taji_trading::hub::store::Store::temp(),
        );
        let robinhood = taji_robinhood_web::provider();
        assert!(sampled(
            robinhood,
            InstrumentClass::Equity,
            DataProduct::Trades
        ));
        let sized = |provider| {
            let mut fold = Fold::new(DataProduct::Trades, spy(), provider);
            fold.advance(100);
            fold.advance(103);
            let Update::Trade(mut tick) = print(103 * NS - 900, 10, 3, 1) else {
                unreachable!()
            };
            tick.provider = provider;
            fold.apply(&Update::Trade(tick));
            fold.advance(105)
        };
        let rows = sized(robinhood);
        assert_eq!(
            json(&rows[0]),
            json!({"n": 1, "open": "10", "high": "10", "low": "10", "close": "10",
                   "volume": null, "buy": null, "sell": null})
        );
        assert_eq!(json(&sized(alpaca())[0])["volume"], json!("3"));
    }

    /// A quote on a trades stream, a print on a quotes stream, are not read.
    #[test]
    fn another_products_update_is_ignored() {
        let mut fold = fold(DataProduct::Trades);
        fold.advance(100);
        fold.apply(&quote(103 * NS - 3, 1));
        assert!(
            fold.advance(103)
                .iter()
                .all(|row| json(row) == json!({"n": 0}))
        );
        let mut fold = self::fold(DataProduct::Quotes);
        fold.apply(&print(100 * NS, 1, 1, 1));
        assert!(fold.advance(102).is_empty());
    }

    fn fed(product: DataProduct, provider: ProviderId) -> (taji_plugin::vendor::TickTx, Feed) {
        Feed::fed(product, &spy(), EquitySession::H24, provider)
    }

    fn held(store: &Store, provider: ProviderId) -> Vec<(i64, String)> {
        store.settled().expect("landed");
        let key = ProductKey::tape(provider, DataProduct::Quotes, &spy()).unwrap();
        store.load(&key, 0, i64::MAX).expect("loaded")
    }

    /// Stamped well past the clock, so the task's own ticks write nothing.
    fn ahead() -> i64 {
        taji_types::clock::now().as_second() + 30
    }

    /// Rows are written fifteen at a time.
    #[tokio::test]
    async fn fifteen_rows_are_written_at_once() {
        let store = Store::temp();
        let (tx, feed) = fed(DataProduct::Quotes, alpaca());
        let task = tokio::spawn(run(feed, store.clone(), fold(DataProduct::Quotes), None));
        let base = ahead();
        // Each quote writes the second before its own: 14 rows.
        for s in base..base + 15 {
            tx.send(TickEvent::Quote(quote_at(s * NS, 1, alpaca())))
                .expect("held");
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(held(&store, alpaca()).is_empty(), "14 rows wait");
        tx.send(TickEvent::Quote(quote_at((base + 15) * NS, 1, alpaca())))
            .expect("held");
        let mut got = Vec::new();
        for _ in 0..100 {
            got = held(&store, alpaca());
            if !got.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            got.iter().map(|row| row.0).collect::<Vec<_>>(),
            (base..base + 15).collect::<Vec<_>>()
        );
        task.abort();
    }

    /// A lapse ends the task with what it buffered kept.
    #[tokio::test]
    async fn a_lapse_keeps_the_buffer_and_ends() {
        let store = Store::temp();
        let (tx, feed) = fed(DataProduct::Quotes, alpaca());
        let task = tokio::spawn(run(feed, store.clone(), fold(DataProduct::Quotes), None));
        let base = ahead();
        for s in base..base + 4 {
            tx.send(TickEvent::Quote(quote_at(s * NS, 1, alpaca())))
                .expect("held");
        }
        tx.send(TickEvent::Lapsed("gone".into())).expect("held");
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("ended")
            .expect("ran");
        let got: Vec<_> = held(&store, alpaca())
            .into_iter()
            .map(|row| row.0)
            .collect();
        assert_eq!(got, (base..base + 3).collect::<Vec<_>>());
    }

    /// A trades tape keeps its row a second as before and seals its prints
    /// whole, the unclosed bucket's dropped at the end.
    #[tokio::test]
    async fn a_trades_tape_keeps_its_rows_and_seals_its_prints() {
        let store = Store::temp();
        let flow = std::sync::Arc::new(taji_trading::hub::flow::db::Flow::memory());
        let dataset = flow.dataset(DataProduct::Trades, &spy()).unwrap();
        let writer = Writer {
            flow: flow.clone(),
            dataset,
        };
        let prints = (Recording::new(DataProduct::Trades, alpaca()), writer);
        let (tx, feed) = fed(DataProduct::Trades, alpaca());
        let task = tokio::spawn(run(
            feed,
            store.clone(),
            fold(DataProduct::Trades),
            Some(prints),
        ));
        let base = ahead();
        for s in base..base + 4 {
            let Update::Trade(tick) = print(s * NS, 10, 1, 1) else {
                unreachable!()
            };
            tx.send(TickEvent::Trade(tick)).expect("held");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        tx.send(TickEvent::Lapsed("gone".into())).expect("held");
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("ended")
            .expect("ran");
        store.settled().expect("landed");
        let key = ProductKey::tape(alpaca(), DataProduct::Trades, &spy()).unwrap();
        let rows = store.load(&key, 0, i64::MAX).expect("loaded");
        assert_eq!(
            rows.iter().map(|row| row.0).collect::<Vec<_>>(),
            [base + 1, base + 2],
            "a revival's second is partial"
        );
        assert!(rows.iter().all(|row| {
            serde_json::from_str::<Value>(&row.1).unwrap()
                == json!({"n": 1, "open": "10", "high": "10", "low": "10", "close": "10",
                          "volume": "1", "buy": "0", "sell": "0"})
        }));
        let covered = flow.covered(dataset, 0, i64::MAX).unwrap();
        assert_eq!(
            covered
                .iter()
                .map(|s| (s.from_ms, s.to_ms))
                .collect::<Vec<_>>(),
            [(base * 1_000, (base + 3) * 1_000)]
        );
        let kept: usize = (flow.segments(dataset, 0, 0, i64::MAX, None).unwrap().iter())
            .map(|(_, body)| match body {
                taji_trading::hub::flow::codec::Body::Prints(p) => p.len(),
                _ => 0,
            })
            .sum();
        assert_eq!(kept, 3);
    }

    /// An update from a provider that bills for its stream ends the task,
    /// nothing of it kept.
    #[tokio::test]
    async fn a_billing_provider_ends_the_task() {
        taji_trading::hub::Vendors::default()
            .add(
                vec![std::sync::Arc::new(|| {
                    std::sync::Arc::new(taji_databento::source::Databento::default())
                })],
                Vec::new(),
                Vec::new(),
            )
            .unwrap();
        let billing = taji_databento::provider();
        assert!(metered(billing), "the premise: databento bills");
        let store = Store::temp();
        let (tx, feed) = fed(DataProduct::Quotes, alpaca());
        let task = tokio::spawn(run(feed, store.clone(), fold(DataProduct::Quotes), None));
        let base = ahead();
        tx.send(TickEvent::Quote(quote_at(base * NS, 1, alpaca())))
            .expect("held");
        tx.send(TickEvent::Quote(quote_at((base + 1) * NS, 1, alpaca())))
            .expect("held");
        tx.send(TickEvent::Quote(quote_at((base + 2) * NS, 1, billing)))
            .expect("held");
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("ended")
            .expect("ran");
        assert_eq!(held(&store, alpaca()).len(), 1);
        assert!(held(&store, billing).is_empty());
    }
}
