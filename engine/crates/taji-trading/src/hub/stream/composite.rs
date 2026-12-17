//! A crypto item's `composite` depth upstream: every provider [`Hub::source`]
//! routes its live `depth` to, each opened pinned and `live_only` (a delayed
//! book never joins) on its own held upstream, shared with any other reader;
//! one that does not list the item, is off or refuses is passed over. Crypto
//! alone: a crypto provider's book is its own venue's, while two providers of
//! one equity or future book overlap venues and their sum would count a level
//! twice.
//!
//! [`Joined`] sums the parts' books ([`crate::depth::join`]): no price is
//! converted, and a crossed pair stays crossed. The first frame waits until
//! every joined provider has answered (a book, shut, lapse, refusal or end) or
//! [`GATHER`] has elapsed, so staggered initial snapshots join before framing.
//! A part's update marks the composite dirty; a [`TICK`] sends its frame, and
//! the last frame again once a consumer joined since. The frame names its
//! in-frame providers in `venues`, the joined ones not in it in `missing`, each
//! in routing order. Every part ended lapses the upstream; an ended part is not
//! reopened.

use std::sync::Weak;
use std::time::Duration;

use arrow::record_batch::RecordBatch;
use taji_brokerage::{Policy, ProviderId, ReadError, StreamAsk, Update};
use tokio::sync::mpsc;

use super::{TickAsk, TickEvent, TickTx};
use crate::depth::{self, FeedState};
use crate::hub::Hub;
use crate::hub::products::Span;

/// At most one frame each this long: the heatmap's finest column.
const TICK: Duration = Duration::from_millis(100);

/// How long the first frame waits for every joined provider's initial answer
/// before framing those already heard, naming the rest `missing`.
const GATHER: Duration = Duration::from_secs(2);

/// The updates a part's feed may hold unread before it waits.
const PENDING: usize = 64;

/// One joined provider: its last book, emptied by a shut, a lapse or a refusal.
struct Part {
    provider: ProviderId,
    book: Option<RecordBatch>,
    /// Heard at least one book, shut, lapse, refusal or end.
    heard: bool,
    ended: bool,
}

/// The joined providers' last books, in routing order.
pub struct Joined {
    parts: Vec<Part>,
}

impl Joined {
    #[must_use]
    pub fn new(providers: &[ProviderId]) -> Self {
        Self {
            parts: (providers.iter())
                .map(|&provider| Part {
                    provider,
                    book: None,
                    heard: false,
                    ended: false,
                })
                .collect(),
        }
    }

    fn part(&mut self, provider: ProviderId) -> Option<&mut Part> {
        self.parts.iter_mut().find(|p| p.provider == provider)
    }

    /// A part's update: its book kept, or emptied by a shut, a lapse or a refusal.
    pub fn on(&mut self, provider: ProviderId, update: Update) {
        let Some(part) = self.part(provider) else {
            return;
        };
        match update {
            Update::Batch { batch, .. } => {
                part.book = Some(batch);
                part.heard = true;
            }
            Update::Shut { .. } | Update::Lapsed { .. } | Update::Refused(_) => {
                part.book = None;
                part.heard = true;
            }
            _ => {}
        }
    }

    pub fn ended(&mut self, provider: ProviderId) {
        if let Some(part) = self.part(provider) {
            (part.book, part.heard, part.ended) = (None, true, true);
        }
    }

    /// Every joined provider has sent a book, shut, lapsed, refused or ended.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.parts.iter().all(|p| p.heard)
    }

    /// Every part's book that is not `lost`; while none is, every held book.
    /// `venues` the providers summed, `missing` the rest; None while no part
    /// holds a book.
    #[must_use]
    pub fn frame(&self) -> Option<RecordBatch> {
        let held = || (self.parts.iter()).filter_map(|p| Some((p.provider, p.book.as_ref()?)));
        let mut summed: Vec<_> = held()
            .filter(|(_, book)| depth::feed_of(book) != Some(FeedState::Lost))
            .collect();
        if summed.is_empty() {
            summed = held().collect();
        }
        if summed.is_empty() {
            return None;
        }
        let ids = |of: &mut dyn Iterator<Item = ProviderId>| {
            of.map(ProviderId::wire).collect::<Vec<_>>().join(",")
        };
        let venues = ids(&mut summed.iter().map(|(p, _)| *p));
        let missing = ids(&mut (self.parts.iter())
            .map(|p| p.provider)
            .filter(|p| summed.iter().all(|(q, _)| q != p)));
        let books: Vec<&RecordBatch> = summed.iter().map(|(_, book)| *book).collect();
        Some(depth::join(
            &books,
            &venues,
            (!missing.is_empty()).then_some(missing.as_str()),
        ))
    }

    /// Every part ended.
    #[must_use]
    pub fn over(&self) -> bool {
        self.parts.iter().all(|p| p.ended)
    }
}

fn refused(tx: &TickTx, error: &ReadError) {
    let _ = tx.send(TickEvent::Refused {
        status: error.status(),
        why: crate::hub::reason(error).to_string(),
    });
}

/// `ask`'s composite onto `tx` per the module's rule, each part's feed read on
/// a task of its own; an abort drops every part's hold. No part joined is the
/// first part's refusal.
pub(crate) async fn composite(hub: Weak<Hub>, ask: TickAsk, tx: TickTx) {
    let policy = Policy {
        live_only: true,
        ..Policy::default()
    };
    let Some(strong) = hub.upgrade() else {
        return;
    };
    let candidates = match strong.source(&super::read(&ask), Span::Live, ask.class, &policy) {
        Ok(candidates) => candidates,
        Err(error) => return refused(&tx, &error),
    };
    let book = StreamAsk {
        product: ask.product,
        symbols: vec![ask.asked.clone()],
        timeframe: None,
        since_utc: None,
        session: Some(ask.session),
        words: ask.words.clone(),
    };
    let (sent, mut heard) = mpsc::channel(PENDING);
    let mut parts = tokio::task::JoinSet::new();
    let (mut providers, mut first) = (Vec::new(), None);
    for provider in candidates {
        let pinned = Policy {
            provider: Some(provider),
            ..policy
        };
        match strong.stream(&book, &pinned) {
            Ok(mut feed) => {
                providers.push(provider);
                let sent = sent.clone();
                parts.spawn(async move {
                    while let Some(update) = feed.recv().await {
                        if sent.send((provider, Some(update))).await.is_err() {
                            return;
                        }
                    }
                    let _ = sent.send((provider, None)).await;
                });
            }
            Err(error) => {
                first.get_or_insert(error);
            }
        }
    }
    drop((strong, sent));
    if providers.is_empty() {
        if let Some(error) = first {
            refused(&tx, &error);
        }
        return;
    }
    let mut joined = Joined::new(&providers);
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let gather_until = tokio::time::Instant::now() + GATHER;
    let (mut joins, mut dirty, mut gathered) = (tx.subscribed(), false, false);
    loop {
        tokio::select! {
            part = heard.recv() => {
                match part {
                    Some((provider, Some(update))) => joined.on(provider, update),
                    Some((provider, None)) => joined.ended(provider),
                    None => {}
                }
                if joined.over() {
                    let _ = tx.send(TickEvent::Lapsed("every venue's book ended".into()));
                    return;
                }
                dirty = true;
            }
            _ = tick.tick() => {
                if !gathered {
                    if !joined.ready() && tokio::time::Instant::now() < gather_until {
                        continue;
                    }
                    gathered = true;
                }
                let now = tx.subscribed();
                if !dirty && now == joins {
                    continue;
                }
                let Some(frame) = joined.frame() else { continue };
                if tx.send(TickEvent::Batch(frame)).is_err() {
                    return;
                }
                (joins, dirty) = (now, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use arrow::array::{Array, AsArray, RecordBatch};
    use rust_decimal::Decimal;
    use taji_brokerage::reference::depth;
    use taji_brokerage::{DataProduct, EquitySession, Policy, ProviderId, ReadError, StreamAsk};
    use taji_brokerage::{Update, traits::LiveStream};

    use super::super::{Feed, TickEvent, TickTx};
    use crate::hub::Hub;
    use crate::hub::tests::{FakeStream, settle};

    /// Each open's provider and sender, in order.
    type Opens = Arc<Mutex<Vec<(ProviderId, TickTx)>>>;

    /// The crypto book providers the test hub routes, in no asserted order.
    fn venues() -> [ProviderId; 3] {
        [
            taji_alpaca::provider(),
            taji_robinhood_web::provider(),
            taji_ibkr::provider(),
        ]
    }

    /// A hub linked to `providers` whose every source upstream is a task
    /// holding its sender, recorded in `Opens`, until aborted.
    fn faked(providers: &[ProviderId]) -> (Arc<Hub>, Opens) {
        let hub = Hub::new(
            (providers.iter())
                .map(|p| (*p, FakeStream::new() as Arc<dyn LiveStream>))
                .collect(),
            tokio::runtime::Handle::current(),
        );
        let opens: Opens = Arc::default();
        let held = opens.clone();
        *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(move |_, provider, tx| {
            held.lock().expect("the opens").push((provider, tx.clone()));
            Ok(tokio::spawn(async move {
                let _held = tx;
                std::future::pending::<()>().await;
            })
            .abort_handle())
        }));
        (hub, opens)
    }

    fn ask(item: &str) -> StreamAsk {
        StreamAsk {
            product: DataProduct::Depth,
            symbols: vec![item.parse().expect("an item")],
            timeframe: None,
            since_utc: None,
            session: Some(EquitySession::H24),
            words: BTreeMap::new(),
        }
    }

    fn open(hub: &Arc<Hub>, item: &str) -> Result<Feed, ReadError> {
        let policy = Policy {
            composite: true,
            ..Policy::default()
        };
        hub.stream(&ask(item), &policy)
    }

    /// A composite of BTC/USD, once its three parts opened, and the parts in routing order.
    async fn three(hub: &Arc<Hub>, opens: &Opens) -> (Feed, Vec<ProviderId>) {
        let feed = open(hub, "crypto:BTC/USD").expect("served");
        settle("every part opened", || opens.lock().unwrap().len() == 3).await;
        let order = opens.lock().unwrap().iter().map(|(p, _)| *p).collect();
        (feed, order)
    }

    fn tx(opens: &Opens, provider: ProviderId) -> TickTx {
        (opens.lock().unwrap().iter().rev())
            .find(|(p, _)| *p == provider)
            .map(|(_, tx)| tx.clone())
            .expect("the part opened")
    }

    /// `provider`'s book of `(side, price, size)`, as it sends it.
    fn send(opens: &Opens, provider: ProviderId, rows: &[(&str, i64, i64)]) {
        let rows: Vec<depth::Row> = (rows.iter().enumerate())
            .map(|(level, &(side, price, size))| depth::Row {
                symbol: "BTC/USD".into(),
                ts_event: 1,
                ts_init: 1,
                side: Some(side.into()),
                level: level as i64,
                price: Some(Decimal::from(price)),
                size: Some(Decimal::from(size)),
                ..Default::default()
            })
            .collect();
        let book = depth::to_batch(&rows).expect("depth rows");
        let _ = tx(opens, provider).send(TickEvent::Batch(book));
    }

    async fn sleep(ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    fn frames(feed: &mut Feed) -> Vec<RecordBatch> {
        (feed.drain().into_iter())
            .filter_map(|update| match update {
                Update::Batch { batch, .. } => Some(batch),
                _ => None,
            })
            .collect()
    }

    fn strings(b: &RecordBatch, column: &str) -> Vec<Option<String>> {
        let c = b
            .column_by_name(column)
            .expect("a column")
            .as_string::<i32>();
        (0..b.num_rows())
            .map(|i| c.is_valid(i).then(|| c.value(i).to_owned()))
            .collect()
    }

    /// A frame's `(side, price, size, feed)` rows.
    fn rows(b: &RecordBatch) -> Vec<(String, Decimal, Decimal, Option<String>)> {
        let dec = |name: &str, i| {
            let c = b.column_by_name(name).expect("a column");
            taji_brokerage::read::dec_at(c.as_any().downcast_ref().expect("decimal"), i)
                .expect("set")
        };
        let (side, feed) = (strings(b, "side"), strings(b, "feed"));
        (0..b.num_rows())
            .map(|i| {
                let side = side[i].clone().expect("a side");
                (side, dec("price", i), dec("size", i), feed[i].clone())
            })
            .collect()
    }

    /// A frame's `venues` and `missing`, the same on every row.
    fn named(b: &RecordBatch) -> (Option<String>, Option<String>) {
        let (venues, missing) = (strings(b, "venues"), strings(b, "missing"));
        assert!(venues.iter().all(|v| *v == venues[0]), "{venues:?}");
        assert!(missing.iter().all(|m| *m == missing[0]), "{missing:?}");
        (venues[0].clone(), missing[0].clone())
    }

    fn ids(of: &[ProviderId]) -> Option<String> {
        Some(of.iter().map(|p| p.wire()).collect::<Vec<_>>().join(","))
    }

    fn row(
        side: &str,
        price: i64,
        size: i64,
        feed: Option<&str>,
    ) -> (String, Decimal, Decimal, Option<String>) {
        (
            side.into(),
            Decimal::from(price),
            Decimal::from(size),
            feed.map(Into::into),
        )
    }

    #[tokio::test(start_paused = true)]
    async fn three_parts_sum_into_one_frame_naming_them() {
        let (hub, opens) = faked(&venues());
        let (mut feed, order) = three(&hub, &opens).await;
        assert_eq!(feed.provider(), ProviderId::COMPOSITE);
        send(&opens, order[0], &[("bid", 100, 1), ("ask", 101, 1)]);
        send(&opens, order[1], &[("bid", 100, 2)]);
        send(&opens, order[2], &[("bid", 99, 1), ("ask", 101, 3)]);
        sleep(150).await;
        let last = frames(&mut feed).pop().expect("a frame");
        assert_eq!(
            rows(&last),
            [
                row("bid", 100, 3, None),
                row("bid", 99, 1, None),
                row("ask", 101, 4, None)
            ]
        );
        assert_eq!(named(&last), (ids(&order), None));
    }

    #[tokio::test(start_paused = true)]
    async fn a_lost_part_leaves_the_frame_named_missing_while_a_stale_one_stays() {
        let (hub, opens) = faked(&venues());
        let (mut feed, order) = three(&hub, &opens).await;
        send(&opens, order[0], &[("bid", 100, 1)]);
        send(&opens, order[1], &[("bid", 100, 2)]);
        send(&opens, order[2], &[("bid", 98, 5)]);
        let hear = |at, of: &[ProviderId]| of.iter().for_each(|p| tx(&opens, *p).hear(at));
        hear(1, &order);
        for at in 2..=8 {
            sleep(1_000).await;
            hear(at, &order[..2]);
        }
        let stale = frames(&mut feed).pop().expect("a frame");
        assert_eq!(
            rows(&stale),
            [row("bid", 100, 3, None), row("bid", 98, 5, Some("stale"))],
            "a stale part stays in, its rows stale"
        );
        assert_eq!(named(&stale), (ids(&order), None));
        for at in 9..=18 {
            sleep(1_000).await;
            hear(at, &order[..2]);
        }
        let lost = frames(&mut feed).pop().expect("a frame");
        assert_eq!(rows(&lost), [row("bid", 100, 3, None)]);
        assert_eq!(named(&lost), (ids(&order[..2]), ids(&order[2..])));
    }

    #[tokio::test(start_paused = true)]
    async fn every_part_lost_frames_every_held_book_lost() {
        let (hub, opens) = faked(&venues());
        let (mut feed, order) = three(&hub, &opens).await;
        send(&opens, order[0], &[("bid", 100, 1)]);
        send(&opens, order[1], &[("bid", 100, 2)]);
        send(&opens, order[2], &[("ask", 101, 5)]);
        order.iter().for_each(|p| tx(&opens, *p).hear(1));
        sleep(17_000).await;
        let lost = frames(&mut feed).pop().expect("a frame");
        assert_eq!(
            rows(&lost),
            [
                row("bid", 100, 3, Some("lost")),
                row("ask", 101, 5, Some("lost"))
            ]
        );
        assert_eq!(named(&lost), (ids(&order), None));
    }

    #[tokio::test]
    async fn a_composite_of_another_class_than_crypto_is_a_bad_ask() {
        let (hub, opens) = faked(&venues());
        assert!(
            matches!(open(&hub, "equity:AAPL").err(), Some(ReadError::BadAsk { reason })
                if reason == "composite: a crypto book's word; providers of one equity book share venues"),
        );
        assert!(opens.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn every_part_ended_lapses_the_composite() {
        let (hub, opens) = faked(&venues());
        let (mut feed, order) = three(&hub, &opens).await;
        send(&opens, order[0], &[("bid", 100, 1)]);
        let lapsed = |updates: &[Update]| {
            (updates.iter()).find_map(|u| match u {
                Update::Lapsed { reason, .. } => Some(reason.clone()),
                _ => None,
            })
        };
        for p in &order[1..] {
            let _ = tx(&opens, *p).send(TickEvent::Lapsed("closed".into()));
        }
        sleep(500).await;
        let heard = feed.drain();
        assert_eq!(lapsed(&heard), None, "one part left");
        let last = (heard.iter().rev())
            .find_map(|u| match u {
                Update::Batch { batch, .. } => Some(named(batch)),
                _ => None,
            })
            .expect("a frame");
        assert_eq!(
            last,
            (ids(&order[..1]), ids(&order[1..])),
            "ended parts are missing"
        );
        let _ = tx(&opens, order[0]).send(TickEvent::Lapsed("closed".into()));
        sleep(500).await;
        assert_eq!(
            lapsed(&feed.drain()).as_deref(),
            Some("every venue's book ended")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_consumer_joins_the_one_upstream_and_hears_the_last_frame() {
        let (hub, opens) = faked(&venues());
        let (mut first, order) = three(&hub, &opens).await;
        send(&opens, order[0], &[("bid", 100, 1)]);
        sleep(2_100).await;
        assert_eq!(frames(&mut first).len(), 1);
        let mut second = open(&hub, "crypto:BTC/USD").expect("served");
        sleep(150).await;
        let joined = frames(&mut second);
        assert_eq!(joined.len(), 1, "the last frame, on the next tick");
        assert_eq!(rows(&joined[0]), [row("bid", 100, 1, None)]);
        assert_eq!(opens.lock().unwrap().len(), 3, "no part opened twice");
    }

    #[tokio::test(start_paused = true)]
    async fn at_most_one_frame_each_100_ms() {
        let (hub, opens) = faked(&venues());
        let (mut feed, order) = three(&hub, &opens).await;
        send(&opens, order[1], &[]);
        send(&opens, order[2], &[]);
        for size in 1..=100 {
            send(&opens, order[0], &[("bid", 100, size)]);
            sleep(10).await;
        }
        let sent = frames(&mut feed);
        assert!(
            (9..=11).contains(&sent.len()),
            "{} frames in 1 s",
            sent.len()
        );
        assert_eq!(rows(sent.last().unwrap()), [row("bid", 100, 100, None)]);
    }

    #[tokio::test(start_paused = true)]
    async fn staggered_parts_gather_before_the_first_frame() {
        let (hub, opens) = faked(&venues());
        let (mut feed, order) = three(&hub, &opens).await;
        send(&opens, order[0], &[("bid", 100, 1)]);
        sleep(250).await;
        assert!(
            frames(&mut feed).is_empty(),
            "no partial frame while other parts have not yet answered"
        );
        send(&opens, order[1], &[("bid", 100, 2)]);
        sleep(250).await;
        assert!(frames(&mut feed).is_empty());
        send(&opens, order[2], &[("ask", 101, 4)]);
        sleep(150).await;
        let sent = frames(&mut feed);
        assert_eq!(sent.len(), 1);
        assert_eq!(
            rows(&sent[0]),
            [row("bid", 100, 3, None), row("ask", 101, 4, None)]
        );
        assert_eq!(named(&sent[0]), (ids(&order), None));
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_part_is_named_missing_once_gather_elapses() {
        let (hub, opens) = faked(&venues());
        let (mut feed, order) = three(&hub, &opens).await;
        send(&opens, order[0], &[("bid", 100, 1)]);
        send(&opens, order[1], &[("bid", 100, 2)]);
        sleep(500).await;
        assert!(frames(&mut feed).is_empty());
        sleep(1_700).await;
        let last = frames(&mut feed).pop().expect("framed once gather elapsed");
        assert_eq!(rows(&last), [row("bid", 100, 3, None)]);
        assert_eq!(named(&last), (ids(&order[..2]), ids(&order[2..])));
    }
}
