//! The stage ahead of every `depth` upstream's broadcast: it stamps each
//! book's `confirmed` (its receipt) and `feed` (`behind` past [`BEHIND_NS`]),
//! keeps the last one, and on a [`TICK`] re-sends it, stamped now, when a
//! consumer joined since the last send or the feed's judged state rose: `stale`
//! past [`STALE_NS`] since the provider last heard its vendor, `lost` past
//! [`LOST_NS`]. A held book states no pulled row, and its `peak` and
//! `refilled` are null: a slice must not count them twice. A source that
//! never hears ([`TickTx::hear`]) is never judged; a `Shut` drops the book.

use std::sync::Arc;
use std::time::Duration;

use arrow::array::{Array, ArrayRef, Decimal128Array, Int64Array, RecordBatch, StringArray};
use taji_brokerage::ProviderId;
use tokio::sync::broadcast;
use tokio::time::Instant;

use super::{Aborts, TICK_DEPTH, TickAsk, TickEvent, TickRx, TickTx, tick_channel};
use crate::depth::FeedState;
use crate::error::TradingError;
use crate::hub::{Hub, now_ns};

/// A book whose provider heard nothing this long is `stale`.
pub(super) const STALE_NS: i64 = 5_000_000_000;
/// A book whose provider heard nothing this long is `lost`.
pub(super) const LOST_NS: i64 = 15_000_000_000;
/// A book received this long after its vendor's newest stamp is `behind`.
pub(super) const BEHIND_NS: i64 = 2_000_000_000;

/// The stage's cadence: a join's replay and a rise of the judged state.
const TICK: Duration = Duration::from_secs(1);

impl Hub {
    /// `provider`'s depth of `ask` onto `tx` through the held stage, from a
    /// book of the upstream's own where it sends orders.
    pub(super) fn open_held(
        &self,
        ask: &TickAsk,
        provider: ProviderId,
        tx: TickTx,
    ) -> Result<tokio::task::AbortHandle, TradingError> {
        let (inner, rx) = tick_channel(TICK_DEPTH);
        let task = Aborts(if self.by_order(provider, ask.class) {
            self.open_book(ask, provider, inner)?
        } else {
            self.source_ticks(ask, provider, inner)?
        });
        Ok(self.runtime.spawn(held(task, rx, tx)).abort_handle())
    }
}

/// The last book sent live, and its feed then (`behind` or none).
struct Kept {
    book: RecordBatch,
    feed: Option<FeedState>,
}

/// The newest `heard`, and when the stage first saw it: silence is timed on
/// the stage's clock, at most one [`TICK`] short.
struct Heard {
    at: i64,
    seen: Instant,
}

/// Forwards `rx`'s events onto `tx`, each book stamped and the last kept,
/// ending after a terminal one; re-sends the kept book per the module's rule.
async fn held(_task: Aborts, mut rx: TickRx, tx: TickTx) {
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut joins = tx.subscribed();
    let (mut kept, mut heard): (Option<Kept>, Option<Heard>) = (None, None);
    // The feed of the last book sent: a judged state rises above it.
    let mut sent: Option<FeedState> = None;
    loop {
        tokio::select! {
            event = rx.recv() => {
                let event = match event {
                    Ok(end @ (TickEvent::Lapsed(_) | TickEvent::Refused { .. } | TickEvent::PlanRefused(_))) => {
                        let _ = tx.send(end);
                        return;
                    }
                    Ok(TickEvent::Batch(book)) => {
                        let feed = behind(&book);
                        let confirmed = newest(&book, "ts_init");
                        let stamped = stamp(&book, confirmed, feed, None);
                        kept = Some(Kept { book: stamped.clone(), feed });
                        sent = feed;
                        TickEvent::Batch(stamped)
                    }
                    Ok(shut @ TickEvent::Shut(_)) => {
                        (kept, sent) = (None, None);
                        shut
                    }
                    Ok(event) => event,
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        tx.lost(n);
                        continue;
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        let _ = tx.send(TickEvent::Lapsed("the book's upstream ended".into()));
                        return;
                    }
                };
                let now = tx.subscribed();
                if tx.send(event).is_err() {
                    return;
                }
                joins = now;
            }
            _ = tick.tick() => {
                if let Some(at) = rx.heard().filter(|&at| heard.as_ref().is_none_or(|h| at > h.at)) {
                    heard = Some(Heard { at, seen: Instant::now() });
                }
                let Some(kept) = &kept else { continue };
                let judged = heard.as_ref().and_then(|h| judged(h.seen.elapsed())).max(kept.feed);
                let now = tx.subscribed();
                if judged <= sent && now == joins {
                    continue;
                }
                let confirmed = newest(&kept.book, "confirmed").max(heard.as_ref().map(|h| h.at));
                if tx.send(TickEvent::Batch(held_book(&kept.book, confirmed, judged))).is_err() {
                    return;
                }
                (joins, sent) = (now, judged);
            }
        }
    }
}

/// The judged state of a feed silent `silent`: none while live.
fn judged(silent: Duration) -> Option<FeedState> {
    let silent = i64::try_from(silent.as_nanos()).unwrap_or(i64::MAX);
    match silent {
        s if s >= LOST_NS => Some(FeedState::Lost),
        s if s >= STALE_NS => Some(FeedState::Stale),
        _ => None,
    }
}

/// `Behind` where `book` was received over [`BEHIND_NS`] after its vendor's
/// newest stamp; none where the vendor stamps none.
fn behind(book: &RecordBatch) -> Option<FeedState> {
    let event = newest(book, "ts_event").filter(|&at| at > 0)?;
    let lag = newest(book, "ts_init")? - event;
    (lag > BEHIND_NS).then_some(FeedState::Behind)
}

/// The largest of `book`'s Int64 `column`.
fn newest(book: &RecordBatch, column: &str) -> Option<i64> {
    let column = book.column_by_name(column)?;
    arrow::compute::max(column.as_any().downcast_ref::<Int64Array>()?)
}

/// `book` with every row's `confirmed` and `feed` set, and, where `ts_init`,
/// stamped then; a batch on another schema as it came.
fn stamp(
    book: &RecordBatch,
    confirmed: Option<i64>,
    feed: Option<FeedState>,
    ts_init: Option<i64>,
) -> RecordBatch {
    let rows = book.num_rows();
    let mut set: Vec<(&str, ArrayRef)> = vec![
        (
            "confirmed",
            Arc::new(Int64Array::from(vec![confirmed; rows])),
        ),
        (
            "feed",
            Arc::new(StringArray::from(vec![feed.map(FeedState::word); rows])),
        ),
    ];
    if let Some(at) = ts_init {
        set.push(("ts_init", Arc::new(Int64Array::from(vec![at; rows]))));
    }
    replaced(book, set)
}

/// `book`'s columns named in `set` replaced; `book` itself where it lacks one.
fn replaced(book: &RecordBatch, set: Vec<(&str, ArrayRef)>) -> RecordBatch {
    let schema = book.schema();
    let mut columns = book.columns().to_vec();
    for (name, column) in set {
        let Ok(i) = schema.index_of(name) else {
            return book.clone();
        };
        columns[i] = column;
    }
    RecordBatch::try_new(schema, columns).unwrap_or_else(|_| book.clone())
}

/// The kept `book` restated now: no pulled row, `peak` and `refilled` null.
fn held_book(book: &RecordBatch, confirmed: Option<i64>, feed: Option<FeedState>) -> RecordBatch {
    let live = book
        .column_by_name("size")
        .and_then(|size| size.as_any().downcast_ref::<Decimal128Array>())
        .map(|size| {
            (0..size.len())
                .map(|i| Some(size.is_valid(i) && size.value(i) != 0))
                .collect::<arrow::array::BooleanArray>()
        });
    let book = live
        .and_then(|live| arrow::compute::filter_record_batch(book, &live).ok())
        .unwrap_or_else(|| book.clone());
    let nulls = |name: &'static str| {
        book.column_by_name(name).map(|column| {
            (
                name,
                arrow::array::new_null_array(column.data_type(), book.num_rows()),
            )
        })
    };
    let book = replaced(
        &book,
        [nulls("peak"), nulls("refilled")]
            .into_iter()
            .flatten()
            .collect(),
    );
    stamp(&book, confirmed, feed, Some(now_ns()))
}
