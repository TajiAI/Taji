//! The book's display price for every held non-option symbol of every bound
//! account, whether or not a pane shows it, and of every symbol a view
//! watches ([`Marks::watch`]): one hub 1m subscription per symbol, opened while
//! some account's book holds it or a [`Watched`] lives and closed when it nets
//! to zero and the last drops. ONE per root ([`crate::TradingRoot::marks`]).
//!
//! It prices `book()` rows and a watching view's last. Beside the feeds it
//! holds the day P&L's prior close ([`crate::quotes::prior_close`]) of each
//! symbol a book holds or traded today, fixed once served per day (an ET
//! day, a coin's UTC one).
//! The order path's reference (`spots`, `ref_price`) never reads it, so what
//! an order is priced or gated against does not move with a tick here. An
//! option row is marked by [`crate::TradingModel::run`] off its contract's quote
//! stream, else keeps the refresh pass's mark.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rust_decimal::Decimal;
use taji_brokerage::{DataProduct, EquitySession, Get, Policy, Subject};
use taji_types::{LivenessState, Timeframe};
use tokio::sync::broadcast;
use tokio::task::AbortHandle;

use crate::hub::store::Paid;
use crate::hub::{FeedEvent, HistoryPlane, Hub};
use crate::read_model::ReadModel;
use taji_brokerage::intent::Instrument;

const FIRST_WAIT: Duration = Duration::from_millis(250);
/// A refused feed retries this often at most: a display price, not an exit.
const MAX_WAIT: Duration = Duration::from_secs(60);
/// How often a prior close's task checks the wall clock: tokio's sleep does
/// not advance while the Mac sleeps, so a new day is found by looking.
const DAY_CHECK: Duration = Duration::from_secs(60);
/// The longest wait before a prior close not served yet is read again.
const DAY_RETRY_MAX: Duration = Duration::from_secs(15 * 60);
/// How far a mark may trail its feed's stated lag before it is stale:
/// [`LivenessState::Stale`]'s five periods of a minute.
const STALE_S: i64 = 300;

/// One symbol's newest close and the second it is as of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub symbol: String,
    pub close: Decimal,
    pub as_of: i64,
    /// The store's newest closed minute, read with no live feed: possibly
    /// days old, so the venue's price beats it.
    pub stored: bool,
    /// How late its feed states its bars arrive ([`crate::hub::Feed::delay_s`]).
    pub delay_s: Option<i64>,
}

impl Mark {
    /// `stale` off the store or [`STALE_S`] past its feed's lag, else
    /// `delayed` off a feed that states a lag, else `live`.
    #[must_use]
    pub fn liveness(&self, now: i64) -> LivenessState {
        if self.stored || now - self.as_of > self.delay_s.unwrap_or(0) + STALE_S {
            LivenessState::Stale
        } else if self.delay_s.is_some() {
            LivenessState::Delayed
        } else {
            LivenessState::Live
        }
    }
}

/// Where one symbol's prior close task stands in its day.
struct DayRead {
    day: i64,
    retry: Duration,
    next_at: i64,
    /// The day's answer is held: no more reads.
    done: bool,
}

impl DayRead {
    const NEW: Self = Self {
        day: i64::MIN,
        retry: Duration::ZERO,
        next_at: i64::MIN,
        done: false,
    };
}

/// Each symbol's prior close task and its newest answer: the day start
/// (UTC seconds) it is for and the close.
type Days = BTreeMap<String, (AbortHandle, Option<(i64, Decimal)>)>;

struct Feed {
    task: AbortHandle,
    mark: Option<Mark>,
    /// The newest minute a bar was heard for, forming or closed.
    minute: i64,
    /// The open feed's stated lag.
    delay_s: Option<i64>,
}

pub struct Marks {
    accounts: BTreeSet<String>,
    read_model: Arc<ReadModel>,
    hub: Arc<Hub>,
    held: Mutex<BTreeMap<String, Feed>>,
    days: Mutex<Days>,
    watched: Mutex<Vec<(u64, String)>>,
    next_watch: AtomicU64,
    events: broadcast::Sender<Mark>,
    runtime: tokio::runtime::Handle,
    me: Weak<Marks>,
}

impl Marks {
    pub(crate) fn boot(
        accounts: BTreeSet<String>,
        read_model: Arc<ReadModel>,
        hub: Arc<Hub>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            accounts,
            read_model,
            hub,
            held: Mutex::default(),
            days: Mutex::default(),
            watched: Mutex::default(),
            next_watch: AtomicU64::new(0),
            events: broadcast::channel(1024).0,
            runtime: tokio::runtime::Handle::current(),
            me: me.clone(),
        })
    }

    /// `symbol`'s newest close, `None` before any bar.
    #[must_use]
    pub fn get(&self, symbol: &str) -> Option<Mark> {
        self.lock().get(symbol)?.mark.clone()
    }

    /// The close a lot of `instrument` held into its day at `now`
    /// ([`crate::quotes::day_start`]) is measured from, `None` before that
    /// day's read lands (a read of another day, as after a sleep, is never it)
    /// or where no free source serves one.
    #[must_use]
    pub fn prior_close(&self, instrument: &Instrument, now: jiff::Timestamp) -> Option<Decimal> {
        let (day, close) = self.days().get(&instrument.id())?.1?;
        (day == crate::quotes::day_start(instrument.class(), now)).then_some(close)
    }

    /// `symbol`'s prior close for its day starting at `midnight`, as a read lands.
    #[cfg(test)]
    pub(crate) fn dated(&self, symbol: &str, midnight: i64, close: Decimal) {
        let task = self.runtime.spawn(async {}).abort_handle();
        self.days()
            .insert(symbol.to_string(), (task, Some((midnight, close))));
    }

    /// Every tick, on any held symbol.
    pub fn subscribe(&self) -> broadcast::Receiver<Mark> {
        self.events.subscribe()
    }

    /// Feeds `symbol` while the returned guard lives, held or not.
    pub fn watch(&self, symbol: &str) -> Watched {
        let id = self.next_watch.fetch_add(1, Ordering::Relaxed);
        self.watching().push((id, symbol.to_string()));
        self.sync();
        Watched {
            marks: self.me.clone(),
            id,
        }
    }

    /// Opens a feed for each non-option symbol the books hold or a view
    /// watches and closes the rest, its mark with it; and a day read for each
    /// the books hold or traded today (a lot closed today needs its prior
    /// close too). The sets are read off the books and the live guards each
    /// call, never counted.
    pub fn sync(&self) {
        let not_option = |instrument: &Instrument| !matches!(instrument, Instrument::Option { .. });
        let now = taji_types::clock::now();
        let booked: Vec<Instrument> = self
            .accounts
            .iter()
            .flat_map(|account| self.read_model.book(account))
            .filter(|row| !row.net.is_zero())
            .map(|row| row.instrument)
            .filter(not_option)
            .collect();
        let dated: BTreeMap<String, Instrument> = self
            .accounts
            .iter()
            .filter_map(|account| {
                self.read_model.with(account, |view| {
                    (view.steps.iter())
                        .filter(|step| {
                            step.at >= crate::quotes::day_start(step.instrument.class(), now)
                        })
                        .map(|step| step.instrument.clone())
                        .collect::<Vec<_>>()
                })
            })
            .flatten()
            .chain(booked.iter().cloned())
            .filter(not_option)
            .map(|instrument| (instrument.id(), instrument))
            .collect();
        let wanted: BTreeSet<String> = self
            .watching()
            .iter()
            .map(|(_, s)| s.clone())
            .filter(|symbol| Instrument::of_symbol(symbol).is_none_or(|i| not_option(&i)))
            .chain(booked.iter().map(Instrument::id))
            .collect();
        let mut held = self.lock();
        held.retain(|symbol, feed| {
            let keep = wanted.contains(symbol);
            if !keep {
                feed.task.abort();
            }
            keep
        });
        for symbol in wanted {
            if let Entry::Vacant(slot) = held.entry(symbol) {
                let task = self.spawn_feed(slot.key());
                slot.insert(Feed {
                    task,
                    mark: None,
                    minute: i64::MIN,
                    delay_s: None,
                });
            }
        }
        drop(held);
        let mut days = self.days();
        days.retain(|symbol, (task, _)| {
            let keep = dated.contains_key(symbol);
            if !keep {
                task.abort();
            }
            keep
        });
        for (symbol, instrument) in dated {
            if let Entry::Vacant(slot) = days.entry(symbol) {
                slot.insert((self.spawn_day(instrument), None));
            }
        }
    }

    /// A bar's close on `symbol`, as a feed delivers it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn tick(&self, symbol: &str, close: Decimal, as_of: i64) {
        self.set(symbol, close, as_of, false);
    }

    pub(crate) fn set(&self, symbol: &str, close: Decimal, as_of: i64, stored: bool) {
        let mark = {
            let mut held = self.lock();
            let Some(feed) = held.get_mut(symbol) else {
                return;
            };
            let mark = Mark {
                symbol: symbol.to_string(),
                close,
                as_of,
                stored,
                delay_s: feed.delay_s,
            };
            feed.mark = Some(mark.clone());
            mark
        };
        let _ = self.events.send(mark);
    }

    /// `symbol`'s feed opened stating `delay_s`, which its marks carry.
    pub(crate) fn lagging(&self, symbol: &str, delay_s: Option<i64>) {
        if let Some(feed) = self.lock().get_mut(symbol) {
            feed.delay_s = delay_s;
        }
    }

    /// Each bar sets the mark, a delayed feed's too (admitted behind a
    /// real-time one, its marks `delayed`); a lapse leaves it (its `as_of`
    /// stays old) and reopens. A refused open takes the store's newest close
    /// once, then retries, waiting [`FIRST_WAIT`] doubling to [`MAX_WAIT`].
    fn spawn_feed(&self, symbol: &str) -> AbortHandle {
        let (me, symbol) = (self.me.clone(), symbol.to_string());
        let policy = Policy {
            lagged: true,
            ..Policy::default()
        };
        self.runtime
            .spawn(async move {
                let mut wait = Duration::ZERO;
                loop {
                    let Some(marks) = me.upgrade() else {
                        return;
                    };
                    let opened = match crate::hub::untyped_item(&symbol) {
                        Some(item) => marks.hub.stream(
                            &crate::hub::minutes(&item, EquitySession::Extended),
                            &policy,
                        ),
                        None => return,
                    };
                    if let Ok(feed) = &opened {
                        marks.lagging(&symbol, feed.delay_s());
                    }
                    drop(marks);
                    match opened {
                        Ok(mut feed) => {
                            let mut delivered = false;
                            while let Some(update) = feed.recv().await {
                                let Some(marks) = me.upgrade() else {
                                    return;
                                };
                                let events = crate::hub::bar_events(vec![update]);
                                delivered |= events
                                    .iter()
                                    .any(|event| !matches!(event, FeedEvent::Lapsed(_)));
                                if !marks.on_feed(&symbol, events) {
                                    break;
                                }
                            }
                            wait = backoff(wait, delivered);
                            tokio::time::sleep(wait).await;
                        }
                        Err(_) => {
                            if let Some(marks) = me.upgrade()
                                && marks.get(&symbol).is_none()
                                && let Some(bar) = stored(&marks.hub, &symbol).await
                            {
                                marks.set(&symbol, bar.close, bar.time + 60, true);
                            }
                            wait = backoff(wait, false);
                            tokio::time::sleep(wait).await;
                        }
                    }
                }
            })
            .abort_handle()
    }

    /// Reads `instrument`'s prior close for the wall clock's day, checking
    /// every [`DAY_CHECK`] ([`Self::read_day`]).
    fn spawn_day(&self, instrument: Instrument) -> AbortHandle {
        let me = self.me.clone();
        self.runtime
            .spawn(async move {
                let mut read = DayRead::NEW;
                loop {
                    let Some(marks) = me.upgrade() else {
                        return;
                    };
                    let hub = marks.hub.clone();
                    drop(marks);
                    Self::read_day(&me, &*hub, &instrument, &mut read, taji_types::clock::now())
                        .await;
                    drop(hub);
                    tokio::time::sleep(DAY_CHECK).await;
                }
            })
            .abort_handle()
    }

    /// One look at `instrument`'s prior close at `now`. An answer is held for
    /// the day; no answer is read again after 1, 2, 4 … minutes up to
    /// [`DAY_RETRY_MAX`], afresh on each new day of the instrument's
    /// ([`crate::quotes::day_start`]). A failed read leaves what is held.
    async fn read_day(
        me: &Weak<Self>,
        plane: &dyn HistoryPlane,
        instrument: &Instrument,
        read: &mut DayRead,
        now: jiff::Timestamp,
    ) {
        let symbol = instrument.id();
        let Ok(item) = Subject::of_row(instrument.class(), &symbol) else {
            return;
        };
        let midnight = crate::quotes::day_start(instrument.class(), now);
        if midnight != read.day {
            *read = DayRead {
                day: midnight,
                ..DayRead::NEW
            };
        }
        if read.done || now.as_second() < read.next_at {
            return;
        }
        if let Ok(Some(close)) = crate::quotes::prior_close(plane, &item, now).await {
            if let Some(marks) = me.upgrade()
                && let Some((_, held)) = marks.days().get_mut(&symbol)
            {
                *held = Some((midnight, close));
            }
            read.done = true;
        }
        if !read.done {
            read.retry = (read.retry * 2).clamp(DAY_CHECK, DAY_RETRY_MAX);
            read.next_at =
                now.as_second() + i64::try_from(read.retry.as_secs()).unwrap_or(i64::MAX);
        }
    }

    /// `false` on a lapse: the feed reopens.
    pub(crate) fn on_feed(&self, symbol: &str, events: Vec<FeedEvent>) -> bool {
        for event in events {
            match event {
                FeedEvent::Closed { bar, .. } if self.newest(symbol, bar.time) => {
                    self.set(symbol, bar.close, bar.time + 60, false);
                }
                // As `Exits` stamps it: the republish carries no print time.
                FeedEvent::Forming(bar) if self.newest(symbol, bar.time) => {
                    self.set(symbol, bar.close, bar.time, false);
                }
                // A close landing after the next minute formed (never held):
                // the newer minute's price stands.
                FeedEvent::Closed { .. } | FeedEvent::Forming(_) | FeedEvent::Refused(_) => {}
                FeedEvent::Lapsed(_) | FeedEvent::PlanRefused(_) => return false,
            }
        }
        true
    }

    /// Whether `minute` is `symbol`'s newest heard, which it then is.
    fn newest(&self, symbol: &str, minute: i64) -> bool {
        let mut held = self.lock();
        let Some(feed) = held.get_mut(symbol) else {
            return true;
        };
        if minute < feed.minute {
            return false;
        }
        feed.minute = minute;
        true
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Feed>> {
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn days(&self) -> std::sync::MutexGuard<'_, Days> {
        self.days
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn watching(&self) -> std::sync::MutexGuard<'_, Vec<(u64, String)>> {
        self.watched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// A view's hold on one symbol's feed ([`Marks::watch`]); dropping it lets
/// the feed close unless a book or another guard still wants it.
pub struct Watched {
    marks: Weak<Marks>,
    id: u64,
}

impl Drop for Watched {
    fn drop(&mut self) {
        if let Some(marks) = self.marks.upgrade() {
            marks.watching().retain(|(id, _)| *id != self.id);
            marks.sync();
        }
    }
}

impl Drop for Marks {
    fn drop(&mut self) {
        for feed in self.lock().values() {
            feed.task.abort();
        }
        for (task, _) in self.days().values() {
            task.abort();
        }
    }
}

/// The wait before the next open: back to [`FIRST_WAIT`] once a feed has
/// delivered a bar, else doubling to [`MAX_WAIT`], so a feed that opens and
/// at once lapses or ends backs off as a refusal does.
fn backoff(wait: Duration, delivered: bool) -> Duration {
    if delivered {
        FIRST_WAIT
    } else {
        (wait * 2).clamp(FIRST_WAIT, MAX_WAIT)
    }
}

/// The store's newest closed 1m bar on `symbol`, fetching nothing.
async fn stored(hub: &Hub, symbol: &str) -> Option<taji_types::OHLCV> {
    let now = hub.wall();
    let g = Get {
        timeframe: Some(Timeframe::OneMinute),
        limit: Some(1),
        at: Some(now),
        ..Get::new(
            DataProduct::Bars,
            crate::hub::untyped_item(symbol).into_iter().collect(),
            now,
        )
    };
    let policy = Policy {
        store_only: true,
        ..Policy::default()
    };
    crate::hub::sole_part(hub.fetch(&g, &policy, &Paid::default()).await)
        .ok()?
        .rows
        .batch()
        .map(taji_brokerage::read::ohlcv)?
        .pop()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feed_that_delivers_nothing_backs_off_to_the_cap() {
        let mut wait = Duration::ZERO;
        for _ in 0..12 {
            wait = backoff(wait, false);
        }
        assert_eq!(wait, MAX_WAIT);
        assert_eq!(
            backoff(MAX_WAIT, true),
            FIRST_WAIT,
            "a delivered bar resets it"
        );
    }

    /// The store's newest row is the minute still forming: the fallback takes
    /// the closed one before it, so `as_of` (its end) is never in the future.
    #[test]
    fn a_stored_mark_is_the_newest_closed_minute() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let tmp = tempfile::tempdir().expect("a temp cache");
        let store = crate::hub::store::Store::new(tmp.path().join("store"));
        let forming = crate::hub::fake::MINUTE;
        crate::hub::tests::stored_minutes(&store, "AAPL", &[forming - 60, forming]);
        let hub = Hub::stored(Vec::new(), rt.handle().clone(), store);
        crate::hub::tests::hold_in(&hub, forming);
        let stored = rt.block_on(stored(&hub, "AAPL"));
        assert_eq!(stored.map(|bar| bar.time), Some(forming - 60));
    }

    fn marks_over(dir: &std::path::Path, hub: Arc<Hub>) -> Arc<Marks> {
        let journal = Arc::new(crate::journal::NotifyingJournal::in_memory());
        let halt = Arc::new(stadium::halt::HaltController::new(
            journal.clone(),
            dir.to_path_buf(),
            stadium::clock::Clock::Wall,
        ));
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt,
            Vec::new(),
            Arc::default(),
        ));
        Marks::boot(BTreeSet::new(), read_model, hub)
    }

    /// Alpaca on Basic streams bars 15 min late: the book is still marked off
    /// them, `delayed`, not left on the venue's polled mark.
    #[tokio::test]
    async fn a_delayed_feed_marks_the_book() {
        let dir = tempfile::tempdir().expect("a state dir");
        let hub = crate::hub::tests::tiered(dir.path(), [taji_alpaca::provider()], None);
        crate::hub::tests::alpaca_tier(&hub, "basic");
        let marks = marks_over(dir.path(), hub);
        let _watched = marks.watch("AAPL");
        crate::hub::tests::settle("the feed opened stating its lag", || {
            marks
                .lock()
                .get("AAPL")
                .is_some_and(|feed| feed.delay_s.is_some())
        })
        .await;
        let now = taji_types::clock::now().as_second();
        marks.tick("AAPL", Decimal::ONE_HUNDRED, now);
        let mark = marks.get("AAPL").expect("fed");
        assert_eq!(
            (mark.delay_s, mark.liveness(now)),
            (Some(900), LivenessState::Delayed)
        );
    }

    /// ES's Tuesday daily close 6810, served where `daily`; `reads` counts
    /// daily reads.
    struct Tuesday {
        daily: bool,
        reads: AtomicU64,
    }

    impl Tuesday {
        fn new(daily: bool) -> Self {
            Self {
                daily,
                reads: AtomicU64::new(0),
            }
        }
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Tuesday {
        async fn fetch(
            &self,
            ask: &Get,
            _: &Policy,
            _: &Paid,
        ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            let bar = taji_types::OHLCV {
                time: "2026-10-20T00:00:00Z"
                    .parse::<jiff::Timestamp>()
                    .expect("an instant")
                    .as_second(),
                close: Decimal::from(6810),
                ..taji_types::OHLCV::default()
            };
            let rows = if self.daily { vec![bar] } else { Vec::new() };
            Ok(crate::hub::bars_answer(ask, None, &rows))
        }
    }

    const ES: &str = "ESZ26";

    fn es() -> Instrument {
        Instrument::of_symbol(ES).expect("ES")
    }

    fn wednesday(minutes: i64) -> jiff::Timestamp {
        "2026-10-21T15:00:00Z"
            .parse::<jiff::Timestamp>()
            .expect("an instant")
            + jiff::SignedDuration::from_mins(minutes)
    }

    fn holding_es(dir: &std::path::Path) -> Arc<Marks> {
        let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let marks = marks_over(dir, hub);
        let task = marks.runtime.spawn(async {}).abort_handle();
        marks.days().insert(ES.to_string(), (task, None));
        marks
    }

    /// The daily close is held and not read again that day; the next ET day
    /// reads afresh.
    #[tokio::test]
    async fn a_daily_close_is_held_for_its_et_day() {
        let dir = tempfile::tempdir().expect("a state dir");
        let marks = holding_es(dir.path());
        let me = Arc::downgrade(&marks);
        let plane = Tuesday::new(true);
        let mut read = DayRead::NEW;
        Marks::read_day(&me, &plane, &es(), &mut read, wednesday(0)).await;
        Marks::read_day(&me, &plane, &es(), &mut read, wednesday(60)).await;
        assert_eq!(plane.reads.load(Ordering::Relaxed), 1);
        assert_eq!(
            marks.prior_close(&es(), wednesday(60)),
            Some(Decimal::from(6810))
        );
        Marks::read_day(&me, &plane, &es(), &mut read, wednesday(1440)).await;
        assert_eq!(plane.reads.load(Ordering::Relaxed), 2, "a new ET day");
    }

    /// No daily close served: nothing held, read again on the retry's clock.
    #[tokio::test]
    async fn a_future_with_no_daily_close_stays_none_and_retries() {
        let dir = tempfile::tempdir().expect("a state dir");
        let marks = holding_es(dir.path());
        let me = Arc::downgrade(&marks);
        let plane = Tuesday::new(false);
        let mut read = DayRead::NEW;
        Marks::read_day(&me, &plane, &es(), &mut read, wednesday(0)).await;
        assert_eq!(marks.prior_close(&es(), wednesday(0)), None);
        Marks::read_day(&me, &plane, &es(), &mut read, wednesday(0)).await;
        assert_eq!(plane.reads.load(Ordering::Relaxed), 1, "inside the wait");
        Marks::read_day(&me, &plane, &es(), &mut read, wednesday(1)).await;
        assert_eq!(plane.reads.load(Ordering::Relaxed), 2, "past the wait");
        assert_eq!(marks.prior_close(&es(), wednesday(1)), None);
    }
}
