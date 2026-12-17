//! Storage-agnostic journal seam; `MemJournal` is the one impl here.
//! Projections + reconcile are pure folds over the `Event`s a journal returns
//! (`tests/journal_contract.rs` is the contract any impl must meet).
//!
//! Timestamp resolution: stadium event `ts` is MICROSECOND-resolution.
//! `canonicalize_ts` below is applied on every `append_money` call. Harmless
//! for business logic: staleness bounds (`gate.rs`) are seconds-scale and
//! replay ordering is by `id`, never by `ts`.

use crate::error::JournalError;
use crate::event::{Event, EventId, EventKind, NewEvent};
use std::future::Future;
use std::pin::Pin;

pub mod claim;
pub mod mem;

/// Per-event append outcome. The journal's dedupe is silent by
/// design (replay), but a TERMINAL writer must be able to see that its
/// append deduped against an existing row whose `TerminalState` differs — a
/// protocol contradiction it escalates (`event::terminal_contradiction`).
/// `existing` carries the EXISTING row's kind exactly when the append deduped
/// (`id` is then that row's id); `None` means a new row was inserted.
#[derive(Debug, Clone, PartialEq)]
pub struct AppendOutcome {
    pub id: EventId,
    pub existing: Option<EventKind>,
}

/// Truncate a business timestamp to microsecond resolution, so a journal stores
/// the same `ts` regardless of the caller's precision.
pub fn canonicalize_ts(t: jiff::Timestamp) -> jiff::Timestamp {
    jiff::Timestamp::from_microsecond(t.as_microsecond())
        .expect("microsecond-truncated timestamp is always in range")
}

pub trait Journal: Send + Sync {
    /// Whether events survive process death. Boot guard #4 refuses to
    /// bind a live (non-sim) broker over a NON-durable journal — such a
    /// composition cannot recover its own orders/positions across a restart
    /// `MemJournal` returns `false`; decorators delegate. NO default impl (single-version:
    /// every impl states its own truth).
    fn durable(&self) -> bool;

    /// Money lane: synchronous, transactional durable batch append. Dedupe on
    /// `intent_id` and `(broker, execution_id)` — a duplicate is a no-op that
    /// returns the EXISTING row's `EventId` in its slot (the
    /// `allow_overfills` bug class made structurally impossible). An
    /// `IntentReceived` whose `intent_id` ANOTHER stream holds is no duplicate:
    /// the batch is refused, `JournalError::IntentIdOnAnotherStream`. Default
    /// impl delegates to [`append_money_reporting`](Self::append_money_reporting)
    /// and drops the dedupe report — PURE projection, so the two methods can
    /// never diverge; replay semantics (silent dedupe, same ids, same
    /// rows) are byte-identical to the earlier contract.
    fn append_money<'a>(
        &'a self,
        events: &'a [NewEvent],
    ) -> Pin<Box<dyn Future<Output = Result<Vec<EventId>, JournalError>> + Send + 'a>> {
        Box::pin(async move {
            Ok(self
                .append_money_reporting(events)
                .await?
                .into_iter()
                .map(|o| o.id)
                .collect())
        })
    }

    /// `append_money` with a per-event dedupe report: each slot
    /// carries the committed/existing row id AND, on a dedupe hit, the
    /// EXISTING row's `EventKind` so a terminal writer can compare
    /// `TerminalState` and escalate a contradiction. Same transactional +
    /// dedupe semantics as `append_money` in every other respect.
    fn append_money_reporting<'a>(
        &'a self,
        events: &'a [NewEvent],
    ) -> Pin<Box<dyn Future<Output = Result<Vec<AppendOutcome>, JournalError>> + Send + 'a>>;

    /// Read a stream since a cursor, ordered by commit `id` ASC.
    fn events_since<'a>(
        &'a self,
        stream_id: &'a str,
        after: Option<EventId>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>>;

    /// The stream whose `IntentReceived` holds `intent_id`, the one stream an
    /// intent is placed on, or `None` when no stream holds it. NO default impl.
    fn intent_stream<'a>(
        &'a self,
        intent_id: uuid::Uuid,
    ) -> Pin<Box<dyn Future<Output = Result<Option<String>, JournalError>> + Send + 'a>>;

    /// Business-time range read for reconcile, half-open `[start, end)`, id ASC.
    fn events_in_range<'a>(
        &'a self,
        stream_id: &'a str,
        start: jiff::Timestamp,
        end: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>>;

    /// Every stream this journal holds at least one row for, sorted, deduped.
    ///
    /// The ONE read on this trait that is not stream-scoped, and the only one that
    /// should ever be: it exists so a venue can ask its database which streams are
    /// in it and compare that against the registry that claims to describe it
    /// (a host's surplus-stream refusal at boot). Every other read here
    /// takes the stream as an input precisely because the caller is supposed to
    /// know it; this one answers the question "what do I NOT know I have".
    ///
    /// # It is a MISCONFIGURATION detector, not a dedupe mechanism
    ///
    /// `stadium/src/boot.rs`'s scope note rejects widening the boot SEED SCAN to
    /// other streams, on the ground that it "would still race a concurrent writer".
    /// That objection is sound and it does not transfer here, because the two acts
    /// need different things to be true. A seed scan must be COMPLETE AND CURRENT
    /// -- it derives an order-id high-water mark, and a row committed one
    /// microsecond after the read makes the mark wrong. This read only has to
    /// observe that a surplus stream EXISTS, and existence is monotone over an
    /// append-only table with no delete path: a stream present at boot is still
    /// present afterwards, so nothing a concurrent writer does can turn a true
    /// finding false. The residual is the opposite direction -- a stream created
    /// AFTER the check is missed -- which is a false negative that leaves the
    /// caller exactly where it stood with no check at all, and which adds no
    /// hazard because `ux_events_broker_exec` is stream-scoped regardless.
    ///
    /// Correctness of the caller's refusal therefore does not rest on this being
    /// race-free, which is the whole reason it is buildable and the seed-scan
    /// widening is not.
    fn stream_ids<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<String>, JournalError>> + Send + 'a>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalize_ts_truncates_nanoseconds() {
        let with_nanos: jiff::Timestamp = "2026-07-06T14:30:00.123456789Z".parse().unwrap();
        let canon = canonicalize_ts(with_nanos);
        assert_eq!(canon.as_microsecond(), 1_783_348_200_123_456);
        // Idempotent: canonicalizing twice is a no-op.
        assert_eq!(canonicalize_ts(canon), canon);
    }

    #[test]
    fn canonicalize_ts_is_noop_on_whole_second() {
        let whole: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
        assert_eq!(canonicalize_ts(whole), whole);
    }
}
