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

    use taji_brokerage::traits::LiveStream;
    use taji_brokerage::{DataProduct, EquitySession, Policy, ProviderId, ReadError, StreamAsk};

    use super::super::{Feed, TickTx};
    use crate::hub::Hub;
    use crate::hub::tests::FakeStream;

    /// Each open's provider and sender, in order.
    type Opens = Arc<Mutex<Vec<(ProviderId, TickTx)>>>;

    /// The crypto book providers the test hub routes, in no asserted order.
    fn venues() -> [ProviderId; 2] {
        [taji_alpaca::provider(), taji_ibkr::provider()]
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

    #[tokio::test]
    async fn a_composite_of_another_class_than_crypto_is_a_bad_ask() {
        let (hub, opens) = faked(&venues());
        assert!(
            matches!(open(&hub, "equity:AAPL").err(), Some(ReadError::BadAsk { reason })
                if reason == "composite: a crypto book's word; providers of one equity book share venues"),
        );
        assert!(opens.lock().unwrap().is_empty());
    }
}
