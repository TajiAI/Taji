//! Halt controller: journal event + JSONL history + atomic HALTED record.
//! Global and per-source scope. Auto-actions
//! scope to the specific failure mode (conservative-safety norm); NO blanket
//! wrappers, NO auto-flatten.
//!
//! Enforcement: `actor.rs` checks `blocking()` at admission and immediately pre-dispatch,
//! and escalates a journal-down error into a `Global` halt via `halt()`.
//! A halt lives in memory: no boot reads the `HALTED` record back, so a restart clears every halt
//! except one the journal still justifies, which the boot reconcile re-latches
//! ([`crate::boot::halt_confirmed`]).

use crate::clock::Clock;
use crate::event::{EventKind, NewEvent};
use crate::journal::Journal;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HaltScope {
    Global,
    Source(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HaltTaxonomy {
    /// The durable journal would not answer -- a read that failed, a write that failed, or a fold
    /// that timed out. Raised by the actor's durability escalation (`src/actor.rs`).
    ///
    /// Scoped `Global`, on a ground that is about the OBJECT rather than the process: every
    /// account folds through one storage handle, so a handle that cannot answer cannot answer for
    /// any of them. Every account's stream is in one database, so "the journal
    /// is down" is literally every book at once. Nothing here rests on how many seats a
    /// process carries.
    JournalUnavailable,
    /// Reconcile found a per-leg divergence beyond tolerance between the journal fold and venue
    /// truth. Divergence halts on the FIRST occurrence, with no retry window.
    ///
    /// Scoped `Source(seat:...)` latched by the pass that confirms it: at boot
    /// (`src/boot.rs`) and mid-session from the root's reconcile driver alike
    /// ([`crate::boot::halt_confirmed`]). It lifts on the first pass after the break is adopted
    /// ([`crate::boot::lift_cleared`]). The human and the agent are never its scope
    /// ([`crate::boot::break_scope`]). The ground was always per-account -- the
    /// halt's own justification is that a per-leg quantity mismatch "distrusts the book
    /// wholesale", and a book is one account's, which is one seat's. Under one venue carrying
    /// N seats `Global` would cost every other seat, which the rule "no more than is unsafe"
    /// forbids.
    ///
    /// What the narrowing does NOT relax: this halt still blocks every intent of that seat at
    /// admission (`src/actor.rs` gates on `source_key(&intent.source)`). What it never
    /// blocks is an intent on the SAME account from a different `OrderSource` (`human`, `agent:*`,
    /// `eod_flatten`, ...).
    ReconcileIrreconcilable,
    /// The periodic reconcile has not COMPLETED a pass for longer than the stall
    /// threshold while the venue's
    /// own journal fold shows EXPOSURE -- a nonzero filled net or an acked-not-terminated
    /// order -- or while the journal itself would not answer the flatness question
    /// (fail-closed: a venue that can read neither the broker nor its own journal has no basis
    /// to assert a flat book). Nothing in this tree raises it yet.
    ///
    /// The claim is "THIS book has gone unverified against the broker while it was exposed",
    /// which names one account's book, so the scope is `Source(seat:...)` -- the same key
    /// every other mid-session reconcile halt in that driver uses. `Global` would latch every
    /// seat for one book's finding, and the rule "no more than is unsafe" forbids stopping
    /// books the finding says nothing about.
    ///
    /// **The predicate is a DURATION, and must NEVER become a failure count.** An attempt
    /// budget (`RetryBudget { max_attempts: 4 }`) would fire after four ticks of a 5 s cadence,
    /// ~20 s, firing on network weather rather than on a book divergence. The argument lives
    /// on `stadium::reconcile::RetryPolicy`. A failure counter in its place is that defect
    /// returning.
    ///
    /// Distinct from [`Self::ReconcileIrreconcilable`], and deliberately not folded onto it,
    /// because the operator plays differ and a runbook reader must not be routed to the
    /// divergence play: `Irreconcilable` means a divergence is PROVEN and positions need
    /// manual reconciliation; this means NOTHING is proven -- the book is merely unverified.
    /// Runbook play: restore connectivity, let a pass complete, read its outcome, THEN restart
    /// to clear the halt. The halt does not auto-clear when a later pass completes (decisions may
    /// have been computed against the stale book) and it does not block reconcile itself --
    /// halts gate intent admission at the actor while the driver keeps ticking, so the
    /// operator's evidence arrives on its own once the network returns. Naming precedent:
    /// [`Self::FeedStale`] and [`Self::SettlementOverdue`] are the other time-based rails here.
    ReconcileStalled,
    /// No code raises this taxonomy; it is decode-only and stays.
    ///
    /// It meant: the actor's telemetry buffer overflowed. The buffer no longer exists, but a
    /// recorded sentinel may carry the tag, and an unknown tag refuses to parse.
    TelemetryBufferOverflow,
    AuthFailure,
    /// No code raises this taxonomy; it is decode-only and stays.
    ///
    /// It meant: the driver's per-event book check found the seat's expected
    /// net positions disagreed with the journal fold (e.g. an order the seat
    /// booked was broker-rejected, so no fill existed). `Source`-scoped, so the
    /// seam stopped trading a book the seat could no longer trust while
    /// other sources in the process kept running.
    ///
    /// The check no longer exists: a seat's claim about its own book was a second source of truth
    /// about a fact the journal already holds, and the two disagreed about WHEN rather than WHAT.
    ///
    /// # Why it stays
    ///
    /// A halt recorded under it carries `"taxonomy":"seat_book_desync"`. [`taxonomy_tag`]'s
    /// deserializer is fail-closed by design -- an unrecognised tag is a hard error, not a
    /// fallback arm -- so deleting this variant would make such a recorded row
    /// undecodable by every reader of that file. Keep the variant
    /// and its `as_str`/`from_tag` arms for as long as such records exist.
    ///
    /// This is not a compatibility shim between versions of our code:
    /// a halt tag is the durable vocabulary of a recorded halt.
    SeatBookDesync,
    /// Reconcile confirmed a seat leg flattened OUTSIDE stadium
    /// (a human or external system) -- a `PositionMissing` discrepancy
    /// (`crate::discrepancy::halt_taxonomy`). Under a `Halt` rule, no ledger write: the seat book keeps
    /// its net and the operator owns it. This halt STOPS the seat -- an
    /// out-of-band mutation of the real-world book is a stop-the-line event.
    /// `Source(seat:...)`-scoped, at boot and mid-session alike: the
    /// flatten is attributable to ONE named book on ONE account and carries no
    /// cross-book implication, so other sources keep running. Boot maps the
    /// account to its source through `stadium::boot::AccountSources`.
    HumanFlatten,
    /// Two writers asserted CONTRADICTORY protocol state
    /// -- e.g. a terminal append deduped against an existing terminal with a
    /// DIFFERENT `TerminalState` (a `Canceled` on file, a `Filled` attempted:
    /// the venue cannot have done both). The contradicting row was never
    /// journaled (the structural dedupe refused it); this halt is the loud
    /// escalation. Scoped `Global`: a money-truth contradiction
    /// is wholesale distrust of the account's journal coherence, and
    /// page-only is not fail-closed.
    ///
    /// A dedupe hit is same-stream by construction (the index is
    /// `UNIQUE (stream_id, broker, execution_id)`), so the contradicted row's
    /// account is `submitted[i].stream_id` and `AccountSources` maps it to a source key: a
    /// `Source(seat:…)` latch is expressible, and it is not sufficient.
    ///
    /// **Why `Global`: `Source` provably UNDER-covers, and the scope that
    /// would fit is not expressible.** What a terminal contradiction impugns is
    /// not a book, it is the venue-truth pipeline that produced two incompatible
    /// assertions about one order. Both candidate causes reach past the one
    /// account:
    ///
    /// - OUR writers disagreed. The two raise sites -- the actor's wire-reject
    ///   and `reconcile_pass`'s synthetic commit -- are ONE code path that every
    ///   account's actor and pass runs. A defect there is not
    ///   confined to the account that happened to trip it, and narrowing would
    ///   assume it respected an account boundary. That is the same argument
    ///   `ActorTaskDied` makes from process integrity.
    /// - THE VENUE contradicted itself (a broker reporting `Filled` then
    ///   `Canceled` for one order). That impugns the broker connection, and one
    ///   broker serves every account bound to it -- more than one account, fewer
    ///   than all of them.
    ///
    /// The second case names the scope that would actually fit: per-BROKER. It is
    /// not expressible. `HaltScope::Source` carries a source key, admission gates
    /// on source keys and never on venue tags, so the
    /// `Source(broker)` form is unusable: a broker-tag latch
    /// fail-closes nothing. So the choice is between a scope that provably
    /// under-covers and one that certainly covers, on a MONEY-TRUTH contradiction
    /// where the cost of over-covering is bounded (trading stops, a human is
    /// paged) and the cost of under-covering is not. `Global` is the smallest
    /// EXPRESSIBLE scope that is certainly sufficient. That is the stop-no-more-than-is-unsafe rule read
    /// honestly -- "no more than is unsafe" cannot mean "less than is unsafe".
    ///
    /// It cannot fire off `ux_events_intent_id`: `terminal_contradiction`
    /// returns `Some` only when the SUBMITTED event is a terminal,
    /// `event::dedupe_keys` derives an `intent_id` key only for
    /// `IntentReceived`, and that index is itself partial on
    /// `kind = 'IntentReceived'`.
    ///
    /// It matches the `Irreconcilable` precedent in FORM only, not in
    /// scope: mid-session `ReconcileIrreconcilable` is `Source`-scoped
    /// because a per-leg mismatch names ONE account's book, which this does not.
    /// The contradicted venue is named in the halt REASON text. Runbook play:
    /// touch nothing, operator inspects and completes/unwinds at the venue
    /// (distinct from `ReconcileIrreconcilable`, whose play assumes reconcile
    /// itself found the divergence). A contradiction found by walking a venue reuses
    /// this variant and inherits the Global scope.
    ProtocolContradiction,
    /// A due settlement is STILL unsettled at the next session open
    /// -- the venue never dropped the expired legs (timing unobserved),
    /// the foreign-close cross-check kept refusing, or the settlement
    /// step itself kept failing. An expired European option persisting past
    /// the deadline is a real anomaly, not a timing quirk -- stop the line.
    /// Scoped `Source(seat:...)` on its OWN grounds (not by
    /// analogy to a precedent): post-expiry short gamma is impossible, the
    /// anomaly is book-scoped, and it carries zero cross-book implication --
    /// Global would stop every OTHER book the process carries for a per-book
    /// anomaly. Runbook line: a SettlementOverdue whose cause is the
    /// cross-check refusing = un-acked filled orders on expiry legs -- treat
    /// as a human close; expect the HumanFlatten halt at next open; the
    /// operator owns the account state.
    SettlementOverdue,
    /// The per-account execution actor task (`AccountActor::spawn`) terminated
    /// UNEXPECTEDLY -- a panic (or task cancellation) unwound the `tokio::spawn`ed
    /// mailbox loop and dropped the receiver. Without a supervisor this death is
    /// invisible until the next caller `tx.send` hits the closed channel (a
    /// per-caller error, NOT a stop-the-line): no order/cancel can be processed
    /// for that account and in-flight walks cannot be canceled, yet the process
    /// believes it is live. The spawn-side supervisor latches this + pages the
    /// instant the actor's `JoinHandle` resolves to a `JoinError`. Scoped
    /// `Global`, and the ground is PROCESS INTEGRITY rather than book scope: a
    /// panic unwound a task in THIS process, so what is impugned is the process's
    /// ability to trade anything at all -- the task may be mid-unwind, and
    /// whatever invariant it broke on the way down it broke in memory every
    /// account shares. Narrowing to the dead account's own source would assume the
    /// panic respected an account boundary, which is the assumption an unexplained
    /// panic voids. Per-account reconcile findings are `Source`-scoped; this one is not.
    ///
    /// This halt stops
    /// every seat in the venue, which is the intended act. The dead account is
    /// named in the halt REASON text. Runbook: touch nothing; trading has stopped; the actor loop
    /// is fail-closed by design so a panic is a real bug -- investigate it, fix,
    /// then restart. A clean actor exit (all senders dropped =
    /// intended shutdown) does NOT latch this.
    ActorTaskDied,
    /// A seat broke the reply rule of the protocol it speaks to the venue. No code in this tree
    /// raises it; it is decode-only, like [`Self::SeatBookDesync`]. `Source`-scoped: the
    /// misbehaving seat's own book is what stops trading, not every seat on the venue.
    SeatProtocolViolation,
    /// The seat's market-data feed stopped advancing while the venue was open and
    /// the seat was inside its trading window -- the newest bar the engine holds
    /// is older than the instrument's measured print cadence allows.
    ///
    /// This is the rail for a failure with NO vendor signal behind it. A stream can
    /// die while both sockets stay open and nothing ever errors (measured: a client
    /// saw nothing for 161 s while 241 KB kept arriving upstream), and the bar
    /// record carries no delay flag to read. Absence of data is the only evidence
    /// available, so the rail is BUILT from wall-clock-vs-bar-stamp rather than
    /// consumed from the vendor.
    ///
    /// Scoped `Source(seat:...)` on its OWN grounds, not by analogy: a stale
    /// feed says nothing about the journal's coherence or the book's truth -- the
    /// positions on file remain exactly what the venue confirmed. What it impugns is
    /// every FUTURE decision, because the seat would be pricing a market it can
    /// no longer see. That is a per-book anomaly, so `Global` would stop unrelated
    /// books for it. Contrast `ProtocolContradiction` / `ActorTaskDied`, which are
    /// `Global` because they distrust the book wholesale.
    ///
    /// Runbook: the book is intact and needs no unwinding. Establish whether the
    /// venue was actually trading -- a venue holiday with no calendar entry produces
    /// this halt BY DESIGN, which is the fail-closed direction -- then whether the
    /// feed recovered. Discharge it by restarting once data is flowing (see [`Sentinel`]).
    FeedStale,
    /// ONE incident class: **the venue's state for something of ours cannot be
    /// confirmed, and the journal's silence is not evidence of absence.** It has
    /// two faces, and both latch this taxonomy so the sentinel tag, the page and
    /// the runbook play are the same wherever the process happens to catch it:
    ///
    /// | Face | Caught by | The unknown |
    /// |---|---|---|
    /// | an ORDER of ours may still be resting | a caller that could not establish an order's terminal (none in this tree yet) | did the order die? |
    /// | a POSITION of ours may be held unrecorded | reconcile Phase E, a confirmed `UnconfirmedQuantity` discrepancy | did the order fill? |
    ///
    /// Both descend from the same root cause: a lost ack on a venue whose adapter
    /// stakes no echoable ref (`ExecutionOps::expected_ref -> None`). Reconcile Phase A cannot adopt an unacked
    /// intent there, so it FABRICATES an `Unknown`/`ReconcilerLostIntent` terminal
    /// — which is an admission, not an observation. Everything downstream that
    /// reads that terminal as fact is the incident.
    ///
    /// Deliberately not `Other`: the taxonomy is the operator-facing routing key (it is
    /// what the `HALTED` sentinel carries and what the page leads with), and `Other` is
    /// shared with every unrelated integrity fault, so latching it would make this class
    /// unroutable. Nothing in CODE switches on the taxonomy, but its human consumers do.
    ///
    /// Distinct from [`HaltTaxonomy::SeatBookDesync`], whose comparands are
    /// the seat's expectation vs the journal fold; this one's comparands are
    /// the journal fold vs VENUE truth. Distinct from
    /// [`HaltTaxonomy::ReconcileIrreconcilable`], whose per-leg mismatch arm can
    /// only see legs the journal already has fills for, and which therefore
    /// STRUCTURALLY cannot fire for the position face.
    ///
    /// Scoped `Source(seat:...)` on its own grounds: the order or leg
    /// is attributable to a NAMED order/intent of one seat, so the anomaly is
    /// book-scoped and carries no cross-book implication. Boot and mid-session latch
    /// the same scope (`stadium::boot::AccountSources` maps the account to its source),
    /// as does `ReconcileIrreconcilable`, on the same per-account grounds.
    ///
    /// # Runbook
    /// The halt reason names the order/leg ids and what named them. Read it, then
    /// confirm at the venue by hand: for the order face, whether an order is
    /// resting (cancel it); for the position face, what is actually held. Do NOT
    /// assume a leg is foreign because stadium has no fill for it.
    ///
    /// # Discharge
    /// Like every stadium halt, by a restart (see [`Sentinel`]). What
    /// makes that terminate rather than loop is that the CONDITION can become
    /// false. For the order face the rung is scoped to one session date, so it
    /// ages out with the session. For the position face the guard is bounded by
    /// OPTION EXPIRY (`reconcile.rs` conjunct (iii)): once every declared expiry
    /// has passed its settlement deadline the intent stops owning legs, because
    /// an expired option is not a live position. An intent on a ref-STAKING
    /// adapter never reaches this halt at all — a LOST terminal there is genuine
    /// venue-backed evidence of absence and settles the intent.
    ///
    /// Honest limit: there is no in-tree tool that writes a corrective
    /// `PositionAdjusted`, so this branch converges NOTHING on its own. If the
    /// venue really did fill an order we never journaled, the ledger stays wrong
    /// about that fill until a human repairs it, and the guard stops firing at
    /// expiry rather than because the books agree.
    UnconfirmedVenueState,
    /// One of the venue's own relay tasks panicked.
    ///
    /// A venue relay is a long-lived task that carries truth between the venue, the journal and
    /// the book: a composition root's reconcile driver (venue into journal), its journal change
    /// forwarder (journal to the actors' waits) and its read-model loop (journal to the book).
    /// Each fails SILENTLY: nothing errors, nothing disconnects, orders go fine and nobody is told
    /// what they did. The book was correct when the relay stopped and drifts from that moment on.
    ///
    /// **Why this is not `ActorTaskDied`.** That one is scoped, in its own doc above, to the
    /// per-account execution actor's mailbox loop (`AccountActor::spawn`) — a different task, a
    /// different owner, and a different operator response (an actor death means orders have nowhere
    /// to go; a relay death means orders go fine and nobody is told). Reaching for it would be
    /// a citation that resolves to the wrong construct. Nor is it `JournalUnavailable`, which
    /// is right only when the cause happens to be a bad read and wrong on a panic, and which
    /// conflates "the venue's storage is down" (every account, page storage) with "one task
    /// exited" (page the venue).
    ///
    /// Scoped `Global` on `ActorTaskDied`'s process-integrity ground, per-account relay included:
    /// an unexplained panic voids any account boundary, and a `Source` halt never blocks the
    /// human, whose orders a dead relay stops booking. The dead relay is named in the halt REASON
    /// text. Runbook: the panic is a bug; investigate it, then restart.
    VenueRelayStopped,
    Other,
}

impl HaltTaxonomy {
    pub fn as_str(self) -> &'static str {
        match self {
            HaltTaxonomy::JournalUnavailable => "journal_unavailable",
            HaltTaxonomy::ReconcileIrreconcilable => "reconcile_irreconcilable",
            HaltTaxonomy::ReconcileStalled => "reconcile_stalled",
            HaltTaxonomy::TelemetryBufferOverflow => "telemetry_buffer_overflow",
            HaltTaxonomy::AuthFailure => "auth_failure",
            HaltTaxonomy::SeatBookDesync => "seat_book_desync",
            HaltTaxonomy::HumanFlatten => "human_flatten",
            HaltTaxonomy::ProtocolContradiction => "protocol_contradiction",
            HaltTaxonomy::SettlementOverdue => "settlement_overdue",
            HaltTaxonomy::ActorTaskDied => "actor_task_died",
            HaltTaxonomy::SeatProtocolViolation => "seat_protocol_violation",
            HaltTaxonomy::FeedStale => "feed_stale",
            HaltTaxonomy::UnconfirmedVenueState => "unconfirmed_venue_state",
            HaltTaxonomy::VenueRelayStopped => "venue_relay_stopped",
            HaltTaxonomy::Other => "other",
        }
    }

    /// Exact inverse of `as_str`.
    ///
    /// An unknown tag returns `None`, which `taxonomy_tag::deserialize` turns into a serde error:
    /// a [`Sentinel`] recorded by a NEWER stadium refuses to parse rather than reading as no
    /// halt. The single-version rule forbids an `#[serde(other)]`-style catch-all on a money-path enum.
    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "journal_unavailable" => Some(HaltTaxonomy::JournalUnavailable),
            "reconcile_irreconcilable" => Some(HaltTaxonomy::ReconcileIrreconcilable),
            "reconcile_stalled" => Some(HaltTaxonomy::ReconcileStalled),
            "telemetry_buffer_overflow" => Some(HaltTaxonomy::TelemetryBufferOverflow),
            "auth_failure" => Some(HaltTaxonomy::AuthFailure),
            "seat_book_desync" => Some(HaltTaxonomy::SeatBookDesync),
            "human_flatten" => Some(HaltTaxonomy::HumanFlatten),
            "protocol_contradiction" => Some(HaltTaxonomy::ProtocolContradiction),
            "settlement_overdue" => Some(HaltTaxonomy::SettlementOverdue),
            "actor_task_died" => Some(HaltTaxonomy::ActorTaskDied),
            "seat_protocol_violation" => Some(HaltTaxonomy::SeatProtocolViolation),
            "feed_stale" => Some(HaltTaxonomy::FeedStale),
            "unconfirmed_venue_state" => Some(HaltTaxonomy::UnconfirmedVenueState),
            "venue_relay_stopped" => Some(HaltTaxonomy::VenueRelayStopped),
            "other" => Some(HaltTaxonomy::Other),
            _ => None,
        }
    }
}

/// Serializes [`HaltTaxonomy`] as its stable `as_str` TAG (`"seat_book_desync"`), never the
/// Rust variant name. The tag is the vocabulary the runbooks, the JSONL
/// history and the venue all speak; `from_tag` is its exact inverse, and an
/// unknown tag is a hard deserialization error rather than a silent default.
///
/// Applied to [`HaltRecord`] only — `EventKind::Halted` keeps the derived encoding, because that
/// one is journal-durable and re-encoding it would rewrite the meaning of committed rows.
mod taxonomy_tag {
    use super::HaltTaxonomy;
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};

    pub fn serialize<S: Serializer>(t: &HaltTaxonomy, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(t.as_str())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<HaltTaxonomy, D::Error> {
        let tag = String::deserialize(d)?;
        HaltTaxonomy::from_tag(&tag)
            .ok_or_else(|| D::Error::custom(format!("unknown halt taxonomy tag {tag:?}")))
    }
}

/// One latched halt, and the unit of BOTH the in-memory map and the `HALTED` record.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HaltRecord {
    pub scope: HaltScope,
    #[serde(with = "taxonomy_tag")]
    pub taxonomy: HaltTaxonomy,
    pub reason: String,
}

/// The on-disk `HALTED` body: EVERY scope currently halted, in scope-key order. A record for
/// people to read, never read back: editing or deleting it discharges nothing. A restart
/// discharges every halt, and the boot reconcile re-latches the ones an open break still
/// justifies; at runtime only [`HaltController::lift`] of one `Source` discharges.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sentinel {
    pub halts: Vec<HaltRecord>,
}

pub fn halt_sha256(scope: &HaltScope, taxonomy: HaltTaxonomy, reason: &str) -> String {
    let scope_s = match scope {
        HaltScope::Global => "global".to_string(),
        HaltScope::Source(s) => format!("source:{s}"),
    };
    let mut h = Sha256::new();
    for part in [scope_s.as_str(), taxonomy.as_str(), reason] {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Journal stream carrying `Halted` events (distinct from any account stream).
pub const HALT_STREAM: &str = "__halt__";

/// The ONE writer-side escalation for terminal protocol
/// contradictions, called by every `OrderTerminated` writer (the actor's
/// wire-reject, `reconcile_pass`'s synthetic-event commit) right
/// after its `append_money_reporting` call. Zips submitted events against
/// their outcomes; any dedupe-hit whose existing row CONTRADICTS a submitted
/// terminal (`event::terminal_contradiction`: different `TerminalState`, or a
/// non-terminal row squatting a reserved `"terminal:"` key) latches a
/// GLOBAL `ProtocolContradiction` halt through the shared controller —
/// journaled + JSONL + `HALTED`.
///
/// Global. The full argument is on [`HaltTaxonomy::ProtocolContradiction`] and must be
/// read there before anyone narrows this. The short form: a dedupe hit is same-stream by
/// construction (the index is `UNIQUE (stream_id, broker, execution_id)`), so the account IS
/// `submitted[i].stream_id`; the scope stays wide because a terminal contradiction impugns
/// the venue-truth pipeline (one code path every account's actor runs) or the
/// broker connection (which serves every account bound to it), so
/// `Source(seat:A)` provably under-covers, and the per-BROKER scope that
/// would fit is not expressible: admission gates on
/// SOURCE keys, never venue tags, so a broker-tag latch fail-closes nothing --
/// and the contradicted venue stays named in the reason text
/// (`c.broker` is embedded there by the detector). Same-state dedupe hits
/// (the benign BrokerWire-vs-ReconcilerCorrection race the dedupe absorbs) and
/// non-terminal dedupe hits (idempotent fill re-polls) latch NOTHING. The
/// contradicting row was never journaled: the structural dedupe already
/// refused it, so this helper is pure escalation, never rollback.
pub async fn escalate_terminal_contradictions<J: Journal>(
    halt: &HaltController<J>,
    submitted: &[NewEvent],
    outcomes: &[crate::journal::AppendOutcome],
) {
    for (ne, out) in submitted.iter().zip(outcomes) {
        if let Some(existing) = &out.existing
            && let Some(c) = crate::event::terminal_contradiction(&ne.kind, existing)
        {
            halt.halt(
                HaltScope::Global,
                HaltTaxonomy::ProtocolContradiction,
                &c.reason,
            )
            .await;
        }
    }
}

/// One reported execution's rows on file: the fills whose id is its stem or
/// `{stem}@…`, as [`crate::event::corrected`] leaves them, beside the id each was
/// journaled under; every id the chain's rows name; how many rows, fills and
/// corrections, the chain holds; and where in the account's events its newest
/// row sits.
pub struct Chain<'a> {
    fills: Vec<(&'a str, &'a EventKind)>,
    ids: std::collections::BTreeSet<&'a str>,
    rows: usize,
    newest: usize,
}

impl Chain<'_> {
    pub fn booked(&self) -> rust_decimal::Decimal {
        (self.fills.iter())
            .filter_map(|(_, k)| match k {
                EventKind::LegFilled { quantity, .. } => Some(*quantity),
                _ => None,
            })
            .sum()
    }
}

fn stem(id: &str) -> &str {
    id.split_once('@').map_or(id, |(s, _)| s)
}

/// Every chain in an account's events, keyed `(broker, stem)`.
pub type Chains<'a> = BTreeMap<(&'a str, &'a str), Chain<'a>>;

/// Every chain in `on_file` (an account's events through
/// [`crate::event::corrected`]): built once per pass, its readers take it.
pub fn chains(on_file: &[crate::event::Event]) -> Chains<'_> {
    // The view renames a corrected fill to its correction's id; the id it was
    // journaled under is that correction's `replaces`.
    let journaled_as: BTreeMap<(&str, &str), &str> = (on_file.iter())
        .filter_map(|e| match &e.kind {
            EventKind::FillCorrected {
                broker,
                execution_id,
                replaces,
                ..
            } => Some(((broker.as_str(), execution_id.as_str()), replaces.as_str())),
            _ => None,
        })
        .collect();
    let mut out: BTreeMap<(&str, &str), Chain<'_>> = BTreeMap::new();
    for (at, e) in on_file.iter().enumerate() {
        let (broker, id, replaces) = match &e.kind {
            EventKind::LegFilled {
                broker,
                execution_id,
                ..
            } => (broker, execution_id, None),
            EventKind::FillCorrected {
                broker,
                execution_id,
                replaces,
                ..
            } => (broker, execution_id, Some(replaces.as_str())),
            _ => continue,
        };
        let chain = out
            .entry((broker.as_str(), stem(id)))
            .or_insert_with(|| Chain {
                fills: Vec::new(),
                ids: std::collections::BTreeSet::new(),
                rows: 0,
                newest: 0,
            });
        chain.rows += 1;
        chain.newest = at;
        chain.ids.insert(id);
        match replaces {
            Some(r) => {
                chain.ids.insert(r);
            }
            None => chain.fills.push((
                journaled_as
                    .get(&(broker.as_str(), id.as_str()))
                    .copied()
                    .unwrap_or(id),
                &e.kind,
            )),
        }
    }
    out
}

/// Rows owed for executions a cumulative venue re-reported at a quantity other
/// than what the journal books for them.
///
/// A `LegFilled` whose `(broker, execution_id)` has a chain on file -- the bare
/// row and every `"{execution_id}@…"` row -- is a cumulative re-report (a
/// cumulative venue: `execution_id` = order id, `quantity` = `filled_qty`), and
/// the journal's `(broker, execution_id)` key keeps the first row. `chains` is
/// [`chains`] over the account's events.
///
/// - Reported MORE than booked: the growth is a real fill nothing else will
///   write, journaled as its own execution, `"{execution_id}@{quantity}"` (with
///   `~{rows in the chain}` when a correction left that id on file), whose
///   quantity is the reported cumulative minus what the chain books. A working
///   order grows through several of these and its terminal adds only what is
///   left; a writer that re-derives a growth id already on file dedupes.
/// - Reported LESS (a bust or a correction, FIX ExecType H/G): `FillCorrected`
///   rows lower the chain's fills, newest first, until it books the report;
///   each is `"{execution_id}@{quantity}~{n}"`, `n` the chain's row count
///   before it, so no correction or later growth shares an id.
/// - Booked equal (an ordinary re-delivery, or a per-execution venue), or no
///   chain on file: no row.
pub fn cumulative_increments(submitted: &[NewEvent], chains: &Chains<'_>) -> Vec<NewEvent> {
    let mut rows = Vec::new();
    for ne in submitted {
        let EventKind::LegFilled {
            broker,
            quantity,
            fee_in_kind,
            execution_id,
            ..
        } = &ne.kind
        else {
            continue;
        };
        let Some(chain) = chains.get(&(broker.as_str(), execution_id.as_str())) else {
            continue;
        };
        let booked = chain.booked();
        if *quantity > booked {
            let booked_fee = (chain.fills.iter()).fold(None, |sum, (_, k)| match k {
                EventKind::LegFilled { fee_in_kind, .. } => add_fee(sum, *fee_in_kind),
                _ => sum,
            });
            let grown = format!("{execution_id}@{quantity}");
            let mut row = ne.clone();
            if let EventKind::LegFilled {
                quantity: q,
                fee_in_kind: f,
                execution_id: id,
                ..
            } = &mut row.kind
            {
                *id = if chain.ids.contains(grown.as_str()) {
                    format!("{grown}~{}", chain.rows)
                } else {
                    grown
                };
                *q = *quantity - booked;
                *f = match (fee_in_kind, booked_fee) {
                    (None, None) => None,
                    (total, on_file) => {
                        Some(total.unwrap_or_default() - on_file.unwrap_or_default())
                    }
                };
            }
            rows.push(row);
        } else if *quantity < booked {
            rows.extend(lowered(
                chain,
                broker,
                execution_id,
                *quantity,
                &ne.stream_id,
                ne.ts,
            ));
        }
    }
    rows
}

/// Rows owed for the chains an order's legs no longer carry. A leg's venue
/// `filled` less what its `executions` list is all its unlisted chains may book:
/// what they book beyond it was busted, and is corrected away newest chain
/// first, as [`lowered`] does within one (no price is needed: a lowered fill
/// keeps its own). A leg that states no `filled`, or lists more than it, draws
/// no inference. A chain is a cumulative venue's order id or a per-execution
/// venue's execution id; either is matched to its leg by its first fill's
/// order, instrument and side.
pub fn unlisted_busts(
    bo: &taji_brokerage::execution::OrderSnapshot,
    broker: &str,
    stream_id: &str,
    ts: jiff::Timestamp,
    chains: &Chains<'_>,
) -> Vec<NewEvent> {
    let listed: std::collections::BTreeSet<&str> = (bo.legs.iter())
        .flat_map(|leg| &leg.executions)
        .filter_map(|ex| ex.execution_id.as_deref())
        .map(stem)
        .collect();
    type Key<'a> = (&'a str, &'a str, taji_brokerage::intent::Side);
    let mut unlisted: BTreeMap<Key<'_>, Vec<(&str, &Chain<'_>)>> = BTreeMap::new();
    for (&(b, s), chain) in chains {
        if b != broker || listed.contains(s) || chain.booked() <= rust_decimal::Decimal::ZERO {
            continue;
        }
        if let Some((
            _,
            EventKind::LegFilled {
                order_id,
                instrument_id,
                side,
                ..
            },
        )) = chain.fills.first()
        {
            (unlisted.entry((order_id.as_str(), instrument_id.as_str(), *side)))
                .or_default()
                .push((s, chain));
        }
    }
    let mut rows = Vec::new();
    for ((order_id, instrument_id, side), mut held) in unlisted {
        let legs: Vec<_> = (bo.legs.iter())
            .filter(|leg| {
                (
                    leg.order_id.as_deref().unwrap_or(&bo.order_id),
                    leg.instrument_id.as_str(),
                    leg.side,
                ) == (order_id, instrument_id, side)
            })
            .collect();
        if legs.is_empty() {
            continue;
        }
        let left: Option<rust_decimal::Decimal> = (legs.iter())
            .map(|leg| {
                Some(
                    leg.filled?
                        - leg
                            .executions
                            .iter()
                            .map(|ex| ex.quantity)
                            .sum::<rust_decimal::Decimal>(),
                )
            })
            .sum();
        let Some(left) = left.filter(|left| *left >= rust_decimal::Decimal::ZERO) else {
            continue;
        };
        let mut excess = held
            .iter()
            .map(|(_, chain)| chain.booked())
            .sum::<rust_decimal::Decimal>()
            - left;
        held.sort_by_key(|(_, chain)| std::cmp::Reverse(chain.newest));
        for (s, chain) in held {
            if excess <= rust_decimal::Decimal::ZERO {
                break;
            }
            let cut = excess.min(chain.booked());
            rows.extend(lowered(
                chain,
                broker,
                s,
                chain.booked() - cut,
                stream_id,
                ts,
            ));
            excess -= cut;
        }
    }
    rows
}

/// `FillCorrected` rows lowering `chain`, newest fill first, until it books `to`.
fn lowered(
    chain: &Chain<'_>,
    broker: &str,
    stem: &str,
    to: rust_decimal::Decimal,
    stream_id: &str,
    ts: jiff::Timestamp,
) -> Vec<NewEvent> {
    let mut rows = Vec::new();
    let mut excess = chain.booked() - to;
    let mut n = chain.rows;
    for (replaces, fill) in chain.fills.iter().rev() {
        let EventKind::LegFilled {
            intent_id,
            order_id,
            price,
            quantity: q,
            fee,
            ..
        } = fill
        else {
            continue;
        };
        let cut = excess.min(*q);
        if cut.is_zero() {
            continue;
        }
        // The venue does not say which execution it busted, so a lowered
        // fill keeps its price and fee.
        rows.push(NewEvent::new(
            stream_id,
            ts,
            EventKind::FillCorrected {
                intent_id: *intent_id,
                broker: broker.to_string(),
                order_id: order_id.clone(),
                execution_id: format!("{stem}@{to}~{n}"),
                replaces: (*replaces).to_string(),
                price: *price,
                quantity: *q - cut,
                fee: *fee,
            },
        ));
        n += 1;
        excess -= cut;
        if excess.is_zero() {
            break;
        }
    }
    rows
}

fn add_fee(
    a: Option<rust_decimal::Decimal>,
    b: Option<rust_decimal::Decimal>,
) -> Option<rust_decimal::Decimal> {
    match (a, b) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or_default() + b.unwrap_or_default()),
    }
}

pub struct HaltController<J: Journal> {
    journal: Arc<J>,
    dir: PathBuf,
    clock: Clock,
    halted: Mutex<BTreeMap<String, HaltRecord>>, // scope key -> the halt that latched it
    /// Serializes snapshot-then-`rename`, so the LAST rename carries the NEWEST snapshot.
    /// Without it two concurrent halts can each snapshot before the other inserts, and the loser's
    /// rename landing last would write a record missing a halt that is in memory.
    /// Every writer inserts into `halted` BEFORE contending for this lock, so whichever writer
    /// acquires it last necessarily snapshots a map that already contains all of them.
    sentinel_write: Mutex<()>,
}

fn scope_key(scope: &HaltScope) -> String {
    match scope {
        HaltScope::Global => "__global__".into(),
        HaltScope::Source(s) => s.clone(),
    }
}

impl<J: Journal> HaltController<J> {
    /// A controller over a halt directory this process owns. It takes no exclusion: two
    /// controllers over one directory each write their own whole halt set to `HALTED`, so the
    /// record shows whichever wrote last. Neither reads it back, so neither loses a halt.
    pub fn new(journal: Arc<J>, dir: impl Into<PathBuf>, clock: Clock) -> Self {
        Self {
            journal,
            dir: dir.into(),
            clock,
            halted: Mutex::new(BTreeMap::new()),
            sentinel_write: Mutex::new(()),
        }
    }

    pub fn is_halted(&self, scope: &HaltScope) -> bool {
        let g = self.halted.lock().unwrap();
        g.contains_key(&scope_key(scope)) || g.contains_key("__global__")
    }

    /// Admission/pre-dispatch check: `Global` takes precedence over a
    /// `Source` scope (a global halt blocks every source); otherwise returns
    /// the given scope's own halt entry if present, else `None`.
    pub fn blocking(&self, scope: &HaltScope) -> Option<(HaltScope, HaltTaxonomy)> {
        let g = self.halted.lock().unwrap();
        if let Some(r) = g.get("__global__") {
            return Some((HaltScope::Global, r.taxonomy));
        }
        g.get(&scope_key(scope))
            .map(|r| (scope.clone(), r.taxonomy))
    }

    /// The halt latched on EXACTLY this scope, with NO `Global` fallback — the question neither
    /// [`Self::is_halted`] nor [`Self::blocking`] can answer, since both deliberately let a
    /// `Global` halt stand in for every source.
    ///
    /// A caller that must verify one SPECIFIC scope was put in force needs this: under
    /// `is_halted`, a `Global` halt masks a `Source` seed that never happened. That is precisely
    /// what a boot's re-latch check reads.
    pub fn halt_of(&self, scope: &HaltScope) -> Option<HaltRecord> {
        self.halted.lock().unwrap().get(&scope_key(scope)).cloned()
    }

    /// The sync half of a halt: latches the scope in memory (first-writer-wins), appends the JSONL
    /// history row, writes the `HALTED` record. Returns `true` iff THIS call latched the scope; `false` means the scope was
    /// already halted and NOTHING else was done.
    ///
    /// It exists because a halt can have a caller that cannot await: a handler that is
    /// deliberately non-async so its loop provably keeps draining.
    /// Spawning the whole of
    /// [`Self::halt`] would land the latch at the spawned task's FIRST POLL, which is unbounded
    /// under load -- a race on the money path. Such a caller latches here, synchronously, and
    /// pairs this with a spawned [`Self::append_halt_event`].
    pub fn latch(&self, scope: HaltScope, taxonomy: HaltTaxonomy, reason: &str) -> bool {
        // First-writer-wins per scope. A live reconcile
        // driver keeps ticking read-only and may re-halt an
        // already-halted scope with a DIFFERENT taxonomy (e.g.
        // UnconfirmedVenueState after Irreconcilable); overwriting would
        // mislabel the root cause the operator must chase. Check-and-insert
        // is atomic under the mutex so concurrent same-scope halts cannot
        // both proceed -- the guard is dropped (this block ends) before
        // anything else runs, so no lock is ever held across the caller's
        // `.await` of the journal half.
        {
            let mut g = self.halted.lock().unwrap();
            if g.contains_key(&scope_key(&scope)) {
                return false;
            }
            g.insert(
                scope_key(&scope),
                HaltRecord {
                    scope: scope.clone(),
                    taxonomy,
                    reason: reason.to_string(),
                },
            );
        }
        let now = self.clock.now();
        if let Err(e) = self.append_jsonl(&scope, taxonomy, reason, now) {
            eprintln!(
                "ERROR: halt JSONL append failed at {}: {e} -- the halt IS in force in memory; \
                 its history row is missing",
                self.dir.display()
            );
        }
        if let Err(e) = self.write_sentinel() {
            eprintln!(
                "ERROR: halt record write failed at {}/HALTED: {e} -- the halt IS in force in \
                 memory; the file does not show it",
                self.dir.display()
            );
        }
        true
    }

    /// The async half of a halt: the best-effort append of `EventKind::Halted` to the journal's
    /// halt stream. Failure is discarded exactly as it always was (`let _ =`) -- a halt raised on
    /// a journal that will not answer is already in force in memory and recorded in the JSONL
    /// history [`Self::latch`] wrote.
    ///
    /// Call it only when `latch` returned `true`: a repeat would put a second `Halted` on the
    /// stream for a scope only one call ever latched.
    pub async fn append_halt_event(&self, scope: HaltScope, taxonomy: HaltTaxonomy, reason: &str) {
        let now = self.clock.now();
        let _ = self
            .journal
            .append_money(&[NewEvent::new(
                HALT_STREAM,
                now,
                EventKind::Halted {
                    scope,
                    taxonomy,
                    reason: reason.to_string(),
                },
            )])
            .await;
    }

    /// Raise a halt: latch it, then -- only if this call latched it -- append the journal event.
    ///
    /// The `HALTED` record is written BEFORE the journal append, because the whole local half is in
    /// [`Self::latch`]. The append is best-effort, and nothing reads the order of the two.
    pub async fn halt(&self, scope: HaltScope, taxonomy: HaltTaxonomy, reason: &str) {
        if self.latch(scope.clone(), taxonomy, reason) {
            self.append_halt_event(scope, taxonomy, reason).await;
        }
    }

    /// Release one `Source` halt: the entry leaves the map, `HALTED` is rewritten, and a
    /// `"kind": "lift"` row joins the history. `false` when nothing was latched there, and for
    /// `Global`, which only a relaunch discharges.
    pub fn lift(&self, scope: &HaltScope) -> bool {
        if *scope == HaltScope::Global {
            return false;
        }
        let Some(rec) = self.halted.lock().unwrap().remove(&scope_key(scope)) else {
            return false;
        };
        let row = serde_json::json!({
            "kind": "lift", "scope": scope, "taxonomy": rec.taxonomy.as_str(),
            "reason": rec.reason, "recorded_at": self.clock.now().to_string(),
        });
        let appended = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("stadium_halts.jsonl"))
            .and_then(|mut f| writeln!(f, "{row}"));
        if let Err(e) = appended {
            eprintln!(
                "ERROR: lift JSONL append failed at {}: {e} -- the lift IS in force; its history \
                 row is missing",
                self.dir.display()
            );
        }
        if let Err(e) = self.write_sentinel() {
            eprintln!(
                "ERROR: {}/HALTED still names the lifted {scope:?}: {e} -- the lift IS in force",
                self.dir.display()
            );
        }
        true
    }

    fn append_jsonl(
        &self,
        scope: &HaltScope,
        taxonomy: HaltTaxonomy,
        reason: &str,
        now: jiff::Timestamp,
    ) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let row = serde_json::json!({
            "scope": scope, "taxonomy": taxonomy.as_str(), "reason": reason,
            "recorded_at": now.to_string(), "sha256": halt_sha256(scope, taxonomy, reason),
        });
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("stadium_halts.jsonl"))?;
        writeln!(f, "{row}")
    }

    /// Write `HALTED` as the WHOLE current halt set. Takes no arguments on purpose: a
    /// signature that accepted one halt is a signature that can write one halt, which is how the
    /// file would come to disagree with the map. The only thing this can write is
    /// everything the controller knows.
    fn write_sentinel(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let path = self.dir.join("HALTED");
        // Hold the write lock across snapshot AND rename, so the last rename carries the newest
        // snapshot -- see the `sentinel_write` field for why a snapshot alone is not enough.
        let _seq = self.sentinel_write.lock().unwrap();
        let halts: Vec<HaltRecord> = {
            let g = self.halted.lock().unwrap();
            g.values().cloned().collect()
        };
        // A fixed "HALTED.tmp" name races under concurrent halts (two
        // writers can clobber each other's in-flight temp file before either
        // atomic rename completes). Unique per-write name (pid + monotonic
        // counter) makes each writer's temp file collision-proof; the final
        // `rename` stays atomic.
        use std::sync::atomic::AtomicU64;
        static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
        let tmp = path.with_extension(format!(
            "tmp.{}.{}",
            std::process::id(),
            TMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        // `HaltRecord` has no map keys and no non-finite floats, so this cannot fail; the expect
        // documents that rather than hiding a swallowed error behind `unwrap_or_default`, which
        // would write an EMPTY halt set -- a fail-open dressed as robustness.
        let body = serde_json::to_string(&Sentinel { halts })
            .expect("a halt set is infallibly serializable");
        {
            let mut f = std::fs::File::create(&tmp)?;
            writeln!(f, "{body}")?;
            let _ = f.sync_all();
        }
        std::fs::rename(&tmp, &path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::mem::MemJournal;
    use std::path::Path;

    /// The `HALTED` sentinel under `dir`, parsed.
    fn on_disk(dir: &Path) -> Sentinel {
        serde_json::from_str(&std::fs::read_to_string(dir.join("HALTED")).unwrap()).unwrap()
    }

    #[tokio::test]
    async fn the_sentinel_round_trips_the_controllers_real_wire_shape() {
        let dir = std::env::temp_dir().join(format!(
            "stadium_read_sentinel_roundtrip_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let controller = HaltController::new(Arc::new(MemJournal::new()), dir.clone(), Clock::Wall);
        controller
            .halt(
                HaltScope::Source("seat:alpha".into()),
                HaltTaxonomy::HumanFlatten,
                "broker is flat while the journal holds one share",
            )
            .await;
        let expected = controller.halt_of(&HaltScope::Source("seat:alpha".into()));

        assert_eq!(on_disk(&dir).halts, vec![expected.unwrap()]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    use std::sync::Arc;

    #[tokio::test]
    async fn halt_journals_and_writes_atomic_sentinel() {
        let dir = std::env::temp_dir().join(format!("stadium_halt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let journal = Arc::new(MemJournal::new());
        let hc = HaltController::new(journal.clone(), dir.clone(), Clock::Wall);
        hc.halt(
            HaltScope::Source("seat:demo".into()),
            HaltTaxonomy::ReconcileIrreconcilable,
            "per-leg mismatch on 1 leg",
        )
        .await;
        // journaled
        let evs = journal.events_since(HALT_STREAM, None).await.unwrap();
        assert!(
            evs.iter()
                .any(|e| matches!(e.kind, EventKind::Halted { .. }))
        );
        // Sentinel written atomically -- no temp left behind. The check must be a PREFIX match:
        // the temp is `HALTED.tmp.<pid>.<n>`, so asserting `!HALTED.tmp.exists()` was
        // vacuous -- that exact name can no longer be produced by any behavior, passing or broken.
        let sentinel = dir.join("HALTED");
        assert!(sentinel.exists());
        let leftover: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("HALTED.tmp"))
            .collect();
        assert!(leftover.is_empty(), "temp files left behind: {leftover:?}");
        // per-source halt visible
        assert!(hc.is_halted(&HaltScope::Source("seat:demo".into())));
        assert!(!hc.is_halted(&HaltScope::Global));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The split: [`HaltController::latch`] is the WHOLE sync, durable-local half of a
    /// halt and [`HaltController::halt`] composes it with the best-effort journal append. Every
    /// assertion below names the mutation it kills.
    #[tokio::test]
    async fn latch_carries_the_durable_half_and_halt_appends_only_for_the_first_writer() {
        let dir = std::env::temp_dir().join(format!("stadium_halt_latch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let journal = Arc::new(MemJournal::new());
        let hc = HaltController::new(journal.clone(), dir.clone(), Clock::Wall);
        let scope = HaltScope::Source("seat:beta".into());

        // Kills: first-writer-wins broken by the refactor. A second latch returning `true`, or
        // overwriting the record, mislabels the root cause the operator chases for the life of
        // the halt.
        assert!(hc.latch(
            scope.clone(),
            HaltTaxonomy::SeatBookDesync,
            "claim states 2, journal holds nothing"
        ));
        assert!(!hc.latch(
            scope.clone(),
            HaltTaxonomy::HumanFlatten,
            "a later verdict on an already-halted scope"
        ));
        let record = hc
            .halt_of(&scope)
            .expect("the latch must have recorded the halt");
        assert_eq!(record.taxonomy, HaltTaxonomy::SeatBookDesync);
        assert_eq!(record.reason, "claim states 2, journal holds nothing");

        // Kills: moving the sentinel write into the async half. A sync-only caller's halt would
        // then not survive a restart -- the one durability guarantee `latch` owns.
        // HALTED must exist after `latch` ALONE, with no `halt()` and no await.
        assert_eq!(on_disk(&dir).halts, vec![record]);

        // `latch` journals nothing; the append is the other half by construction.
        assert!(
            journal
                .events_since(HALT_STREAM, None)
                .await
                .unwrap()
                .is_empty(),
            "`latch` must not append to the journal"
        );

        // Kills: `halt()` calling `append_halt_event` unconditionally, which would put a second
        // `Halted` on the stream for a scope only one call ever latched.
        hc.halt(
            scope.clone(),
            HaltTaxonomy::HumanFlatten,
            "a later verdict on an already-halted scope",
        )
        .await;
        assert!(
            journal
                .events_since(HALT_STREAM, None)
                .await
                .unwrap()
                .is_empty(),
            "`halt()` on an already-latched scope must append NOTHING"
        );

        // ...and `halt()` on a FRESH scope does append, so the emptiness above is a first-writer
        // check rather than an append path that never runs at all.
        hc.halt(
            HaltScope::Source("seat:alpha".into()),
            HaltTaxonomy::ReconcileIrreconcilable,
            "per-leg mismatch on 1 leg",
        )
        .await;
        let evs = journal.events_since(HALT_STREAM, None).await.unwrap();
        assert_eq!(
            evs.iter()
                .filter(|e| matches!(e.kind, EventKind::Halted { .. }))
                .count(),
            1
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn taxonomy_is_exhaustive_stable_tags() {
        assert_eq!(
            HaltTaxonomy::JournalUnavailable.as_str(),
            "journal_unavailable"
        );
        assert_eq!(
            HaltTaxonomy::ReconcileIrreconcilable.as_str(),
            "reconcile_irreconcilable"
        );
        // The two reconcile taxonomies are NEIGHBOURS in the enum and NOT synonyms:
        // the tag is what the runbook and the JSONL history read, so a
        // stall routed onto the divergence tag would send an operator to the wrong play.
        assert_eq!(HaltTaxonomy::ReconcileStalled.as_str(), "reconcile_stalled");
        assert_ne!(
            HaltTaxonomy::ReconcileStalled.as_str(),
            HaltTaxonomy::ReconcileIrreconcilable.as_str()
        );
    }

    #[test]
    fn from_tag_round_trips_every_variant() {
        let all = [
            HaltTaxonomy::JournalUnavailable,
            HaltTaxonomy::ReconcileIrreconcilable,
            HaltTaxonomy::ReconcileStalled,
            HaltTaxonomy::TelemetryBufferOverflow,
            HaltTaxonomy::AuthFailure,
            HaltTaxonomy::SeatBookDesync,
            HaltTaxonomy::HumanFlatten,
            HaltTaxonomy::ProtocolContradiction,
            HaltTaxonomy::SettlementOverdue,
            HaltTaxonomy::ActorTaskDied,
            HaltTaxonomy::SeatProtocolViolation,
            HaltTaxonomy::FeedStale,
            HaltTaxonomy::UnconfirmedVenueState,
            HaltTaxonomy::VenueRelayStopped,
            HaltTaxonomy::Other,
        ];
        // A hand-maintained list cannot notice a variant nobody added to it, so a new
        // taxonomy would skip this round-trip in silence, and an unknown sentinel tag refuses
        // to parse. Two things close that, and both are needed: the wildcard-free
        // match below stops COMPILING when a variant appears, and the length assertion then
        // fails until it is added to `all` as well.
        for t in all {
            match t {
                HaltTaxonomy::JournalUnavailable
                | HaltTaxonomy::ReconcileIrreconcilable
                | HaltTaxonomy::ReconcileStalled
                | HaltTaxonomy::TelemetryBufferOverflow
                | HaltTaxonomy::AuthFailure
                | HaltTaxonomy::SeatBookDesync
                | HaltTaxonomy::HumanFlatten
                | HaltTaxonomy::ProtocolContradiction
                | HaltTaxonomy::SettlementOverdue
                | HaltTaxonomy::ActorTaskDied
                | HaltTaxonomy::SeatProtocolViolation
                | HaltTaxonomy::FeedStale
                | HaltTaxonomy::UnconfirmedVenueState
                | HaltTaxonomy::VenueRelayStopped
                | HaltTaxonomy::Other => {}
            }
            assert_eq!(HaltTaxonomy::from_tag(t.as_str()), Some(t));
        }
        assert_eq!(
            all.len(),
            15,
            "a taxonomy was added without extending `all`"
        );
        assert_eq!(HaltTaxonomy::from_tag("not-a-real-tag"), None);
    }

    /// A Source-scoped `SettlementOverdue`
    /// halt round-trips through the atomic `HALTED` sentinel under its
    /// `settlement_overdue` tag, scope and reason intact.
    #[tokio::test]
    async fn settlement_overdue_sentinel_round_trips_source_scoped() {
        let dir = std::env::temp_dir().join(format!(
            "stadium_halt_settlement_overdue_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let journal = Arc::new(MemJournal::new());
        let scope = HaltScope::Source("seat:demo".into());
        {
            let writer = HaltController::new(journal.clone(), dir.clone(), Clock::Wall);
            writer
                .halt(
                    scope.clone(),
                    HaltTaxonomy::SettlementOverdue,
                    "XSP 2026-07-06 settlement still due at next session open",
                )
                .await;
        }
        let sentinel: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("HALTED")).unwrap()).unwrap();
        assert_eq!(sentinel["halts"][0]["taxonomy"], "settlement_overdue");

        assert_eq!(
            on_disk(&dir).halts,
            vec![HaltRecord {
                scope,
                taxonomy: HaltTaxonomy::SettlementOverdue,
                reason: "XSP 2026-07-06 settlement still due at next session open".into(),
            }]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A GLOBAL
    /// `ProtocolContradiction` halt round-trips through the atomic `HALTED`
    /// sentinel under its `protocol_contradiction` tag, reason intact.
    #[tokio::test]
    async fn protocol_contradiction_sentinel_round_trips() {
        let dir = std::env::temp_dir().join(format!(
            "stadium_halt_protocol_contradiction_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let journal = Arc::new(MemJournal::new());
        let scope = HaltScope::Global;
        {
            let writer = HaltController::new(journal.clone(), dir.clone(), Clock::Wall);
            writer
                .halt(
                    scope.clone(),
                    HaltTaxonomy::ProtocolContradiction,
                    "journaled Canceled, attempted Filled on order o1",
                )
                .await;
        }
        let sentinel: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("HALTED")).unwrap()).unwrap();
        assert_eq!(sentinel["halts"][0]["taxonomy"], "protocol_contradiction");

        assert_eq!(
            on_disk(&dir).halts,
            vec![HaltRecord {
                scope,
                taxonomy: HaltTaxonomy::ProtocolContradiction,
                reason: "journaled Canceled, attempted Filled on order o1".into(),
            }]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn blocking_prefers_global_over_source_and_none_when_clear() {
        let dir =
            std::env::temp_dir().join(format!("stadium_halt_blocking_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let journal = Arc::new(MemJournal::new());
        let hc = HaltController::new(journal, dir.clone(), Clock::Wall);
        // Nothing halted yet.
        assert_eq!(hc.blocking(&HaltScope::Source("seat:demo".into())), None);
        // Source-scoped halt is visible only for that scope.
        hc.halted.lock().unwrap().insert(
            "seat:demo".into(),
            HaltRecord {
                scope: HaltScope::Source("seat:demo".into()),
                taxonomy: HaltTaxonomy::ReconcileIrreconcilable,
                reason: "seeded directly".into(),
            },
        );
        assert_eq!(
            hc.blocking(&HaltScope::Source("seat:demo".into())),
            Some((
                HaltScope::Source("seat:demo".into()),
                HaltTaxonomy::ReconcileIrreconcilable
            ))
        );
        assert_eq!(hc.blocking(&HaltScope::Source("seat:other".into())), None);
        // A Global halt overrides -- blocking() returns Global regardless of
        // which source scope is asked.
        hc.halted.lock().unwrap().insert(
            "__global__".into(),
            HaltRecord {
                scope: HaltScope::Global,
                taxonomy: HaltTaxonomy::JournalUnavailable,
                reason: "seeded directly".into(),
            },
        );
        assert_eq!(
            hc.blocking(&HaltScope::Source("seat:demo".into())),
            Some((HaltScope::Global, HaltTaxonomy::JournalUnavailable))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two concurrent `halt()` calls on DIFFERENT scopes on the
    /// SAME controller must not race on a shared fixed "HALTED.tmp" temp name
    /// -- each writer now gets a unique per-write temp file, so neither's
    /// in-flight write can be clobbered by the other before its atomic
    /// rename. Asserts the final `HALTED` sentinel exists and NO
    /// `HALTED.tmp*` temp file is left behind.
    ///
    /// A same-scope second call no-ops before touching any IO (first-writer-wins),
    /// which would stop this test from exercising the concurrent-sentinel-write path the
    /// unique-tmp fix exists for, so the two writers use DIFFERENT scopes (`Global` +
    /// `Source("s")`): both genuinely proceed to IO and race on
    /// `rename(tmp, HALTED)`.
    #[tokio::test]
    async fn concurrent_halts_leave_no_tmp_files_behind() {
        let dir = std::env::temp_dir().join(format!("stadium_halt_race_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let journal = Arc::new(MemJournal::new());
        let hc = Arc::new(HaltController::new(journal, dir.clone(), Clock::Wall));

        let hc1 = hc.clone();
        let hc2 = hc.clone();
        let t1 = tokio::spawn(async move {
            hc1.halt(
                HaltScope::Global,
                HaltTaxonomy::JournalUnavailable,
                "race writer 1",
            )
            .await;
        });
        let t2 = tokio::spawn(async move {
            hc2.halt(
                HaltScope::Source("s".into()),
                HaltTaxonomy::Other,
                "race writer 2",
            )
            .await;
        });
        t1.await.unwrap();
        t2.await.unwrap();

        assert!(dir.join("HALTED").exists());
        let leftover_tmp: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("HALTED.tmp"))
            .collect();
        assert!(
            leftover_tmp.is_empty(),
            "leftover HALTED.tmp* files after concurrent halts: {leftover_tmp:?}"
        );
        assert!(hc.is_halted(&HaltScope::Global));
        assert!(hc.is_halted(&HaltScope::Source("s".into())));
        // Whichever writer renamed LAST, the file must carry BOTH halts. This is the race the
        // `sentinel_write` lock exists for -- without it the loser's stale snapshot can land last.
        let on_disk: Sentinel =
            serde_json::from_str(&std::fs::read_to_string(dir.join("HALTED")).unwrap()).unwrap();
        assert_eq!(
            on_disk.halts.len(),
            2,
            "a concurrent halt was lost from the sentinel: {on_disk:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Once a scope is halted, a LATER `halt()` call on
    /// the SAME scope with a DIFFERENT taxonomy must be a no-op that preserves
    /// the FIRST taxonomy -- both in the in-memory map and the durable
    /// sentinel -- and must not append a second JSONL line. Without this, a
    /// still-ticking reconcile driver re-halting an already-`Irreconcilable`
    /// scope with `UnconfirmedVenueState` would overwrite the root cause the
    /// operator needs to see.
    ///
    /// The property under test is first-writer-wins, not the specific pair, so the second
    /// taxonomy is simply another one the reconcile path can genuinely raise.
    #[tokio::test]
    async fn halt_is_first_writer_wins_per_scope() {
        let dir = std::env::temp_dir().join(format!(
            "stadium_halt_first_writer_wins_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let journal = Arc::new(MemJournal::new());
        let hc = HaltController::new(journal, dir.clone(), Clock::Wall);

        hc.halt(
            HaltScope::Global,
            HaltTaxonomy::ReconcileIrreconcilable,
            "root",
        )
        .await;
        hc.halt(
            HaltScope::Global,
            HaltTaxonomy::UnconfirmedVenueState,
            "later",
        )
        .await;

        assert_eq!(
            hc.blocking(&HaltScope::Global),
            Some((HaltScope::Global, HaltTaxonomy::ReconcileIrreconcilable)),
            "the SECOND halt() call must not overwrite the first scope's taxonomy"
        );

        let sentinel: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("HALTED")).unwrap()).unwrap();
        assert_eq!(sentinel["halts"][0]["taxonomy"], "reconcile_irreconcilable");
        assert_eq!(sentinel["halts"][0]["reason"], "root");
        assert_eq!(
            sentinel["halts"].as_array().unwrap().len(),
            1,
            "a no-op second halt on the same scope must not add a record"
        );

        let jsonl = std::fs::read_to_string(dir.join("stadium_halts.jsonl")).unwrap();
        assert_eq!(
            jsonl.lines().count(),
            1,
            "the second (no-op) halt() must not append a JSONL line"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// THE lost-halt regression, in the direction that loses money.
    ///
    /// A process halts `Global` (say a journal outage), then halts one seat's `Source` scope.
    /// Under a one-scope sentinel the second write would OVERWRITE the first, so the sentinel
    /// would name only the `Source` halt, with the operator-visible `Global` one silently gone.
    ///
    /// Ordering matters and is asserted BOTH ways: under a one-scope sentinel the reverse order
    /// (`Source` then `Global`) fails CLOSED (the global overwrites the narrower halt and blocks
    /// everything), so a test that only ran that direction would pass against the defect.
    #[tokio::test]
    async fn every_halt_survives_a_restart_not_just_the_last_one() {
        for (first, second) in [
            (HaltScope::Global, HaltScope::Source("seat:beta".into())),
            (HaltScope::Source("seat:beta".into()), HaltScope::Global),
        ] {
            let dir = std::env::temp_dir().join(format!(
                "stadium_halt_multi_{}_{}",
                std::process::id(),
                matches!(first, HaltScope::Global)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            let journal = Arc::new(MemJournal::new());
            {
                let writer = HaltController::new(journal.clone(), dir.clone(), Clock::Wall);
                writer
                    .halt(
                        first.clone(),
                        HaltTaxonomy::JournalUnavailable,
                        "first halt",
                    )
                    .await;
                writer
                    .halt(second.clone(), HaltTaxonomy::SeatBookDesync, "second halt")
                    .await;
            }

            let recovered = on_disk(&dir).halts;
            let taxonomy = |scope: &HaltScope| {
                recovered
                    .iter()
                    .find(|r| r.scope == *scope)
                    .map(|r| r.taxonomy)
            };
            // Both on disk, taxonomies not smeared together by the round trip.
            assert_eq!(recovered.len(), 2, "{recovered:?}");
            assert_eq!(taxonomy(&first), Some(HaltTaxonomy::JournalUnavailable));
            assert_eq!(taxonomy(&second), Some(HaltTaxonomy::SeatBookDesync));

            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// The sentinel is the SERIALIZATION OF THE MAP: a reader
    /// of the file and a reader of the controller must never be able to disagree.
    #[tokio::test]
    async fn the_sentinel_is_exactly_the_controllers_halt_set() {
        let dir = std::env::temp_dir().join(format!("stadium_halt_mirror_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let journal = Arc::new(MemJournal::new());
        let hc = HaltController::new(journal, dir.clone(), Clock::Wall);
        for (scope, tax) in [
            (HaltScope::Source("eod_flatten".into()), HaltTaxonomy::Other),
            (HaltScope::Global, HaltTaxonomy::ActorTaskDied),
            (
                HaltScope::Source("seat:alpha".into()),
                HaltTaxonomy::HumanFlatten,
            ),
        ] {
            hc.halt(scope, tax, "mirror probe").await;
        }

        let on_disk: Sentinel =
            serde_json::from_str(&std::fs::read_to_string(dir.join("HALTED")).unwrap()).unwrap();
        let in_memory: Vec<HaltRecord> = hc.halted.lock().unwrap().values().cloned().collect();
        assert_eq!(on_disk.halts, in_memory);
        assert_eq!(on_disk.halts.len(), 3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `halt_of` is EXACT-SCOPE and must never fall back to `Global` — the property the venue's
    /// rung-3 drift guard is built on.
    ///
    /// Pinned here rather than at the ladder because the difference is unreachable from any INPUT
    /// up there: telling `halt_of` from `is_halted` needs a `Global` seed to land while a `Source`
    /// seed does not, which only a broken seeder produces. So swapping the ladder's guard to
    /// `is_halted` is INERT against the ladder's own suite — recorded rather than papered over —
    /// and this test is what holds the primitive that makes the ladder's choice meaningful.
    #[test]
    fn halt_of_reports_only_the_scopes_own_entry_never_the_global_one() {
        let dir = std::env::temp_dir().join(format!("stadium_halt_of_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let journal = Arc::new(MemJournal::new());
        let hc = HaltController::new(journal, dir.clone(), Clock::Wall);
        let other = HaltScope::Source("seat:alpha".into());

        hc.halted.lock().unwrap().insert(
            "__global__".into(),
            HaltRecord {
                scope: HaltScope::Global,
                taxonomy: HaltTaxonomy::JournalUnavailable,
                reason: "everything is stopped".into(),
            },
        );

        // `is_halted` says yes -- correctly: a global halt DOES block this source.
        assert!(hc.is_halted(&other));
        // `halt_of` says no -- this scope has no halt of its OWN, the different question the
        // drift guard needs answered.
        assert!(hc.halt_of(&other).is_none());
        assert_eq!(
            hc.halt_of(&HaltScope::Global).unwrap().taxonomy,
            HaltTaxonomy::JournalUnavailable
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn bare_fill(execution_id: &str, quantity: i64) -> NewEvent {
        NewEvent::new(
            "5RH00000",
            "2026-07-06T14:30:00Z".parse().unwrap(),
            EventKind::LegFilled {
                intent_id: uuid::Uuid::now_v7(),
                broker: "first".into(),
                order_id: "O".into(),
                instrument_id: "NTAP".into(),
                side: taji_brokerage::intent::Side::Buy,
                price: rust_decimal::Decimal::new(19062, 2),
                quantity: rust_decimal::Decimal::new(quantity, 0),
                fee: None,
                fee_in_kind: None,
                execution_id: execution_id.into(),
                fill_source: taji_brokerage::FillSource::ReconcilerDiscovery,
                role: None,
                tranche: None,
            },
        )
    }

    fn filed(rows: &[&NewEvent]) -> Vec<crate::event::Event> {
        (rows.iter().zip(1..))
            .map(|(row, id)| crate::event::Event {
                id: crate::event::EventId(id),
                stream_id: row.stream_id.clone(),
                ts: row.ts,
                committed_at: row.ts,
                kind: row.kind.clone(),
            })
            .collect()
    }

    /// A cumulative's growth row carries only the fee withheld on the growth.
    #[test]
    fn a_cumulative_increment_carries_its_share_of_the_fee_in_kind() {
        let with_fee = |quantity: rust_decimal::Decimal, fee: rust_decimal::Decimal| {
            let mut row = bare_fill("O", 0);
            if let EventKind::LegFilled {
                quantity: q,
                fee_in_kind,
                ..
            } = &mut row.kind
            {
                *q = quantity;
                *fee_in_kind = Some(fee);
            }
            row
        };
        let bare = with_fee(
            rust_decimal::Decimal::new(23382, 8),
            rust_decimal::Decimal::new(585, 9),
        );
        let whole = with_fee(
            rust_decimal::Decimal::new(1, 3),
            rust_decimal::Decimal::new(25, 7),
        );
        let rows = cumulative_increments(std::slice::from_ref(&whole), &chains(&filed(&[&bare])));
        assert!(
            matches!(&rows[..], [r] if matches!(&r.kind, EventKind::LegFilled { quantity, fee_in_kind, .. }
                if *quantity == rust_decimal::Decimal::new(76618, 8)
                    && *fee_in_kind == Some(rust_decimal::Decimal::new(1915, 9)))),
            "{rows:?}"
        );
    }

    /// A cumulative leg whose executions sum to its `filled` busts every chain it
    /// no longer lists; one stating more than it lists lowers them to the rest.
    #[test]
    fn unlisted_busts_covers_its_cases() {
        let four = bare_fill("O", 4);
        let order = |instrument_id: &str, filled: Option<i64>, executions| {
            taji_brokerage::execution::OrderSnapshot {
                order_id: "O".into(),
                native_id: None,
                ref_id: None,
                state: "canceled".into(),
                cancelable: false,
                legs: vec![taji_brokerage::execution::LegState {
                    instrument_id: instrument_id.into(),
                    side: taji_brokerage::intent::Side::Buy,
                    executions,
                    role: None,
                    order_id: None,
                    state: None,
                    tranche: None,
                    price: None,
                    filled: filled.map(|q| rust_decimal::Decimal::new(q, 0)),
                    limit: None,
                }],
                asked: None,
                why: None,
            }
        };
        let busts = |bo, on_file: &[crate::event::Event]| {
            unlisted_busts(&bo, "first", "5RH00000", four.ts, &chains(on_file))
        };
        let on_file = filed(&[&four]);

        let rows = busts(order("NTAP", Some(0), vec![]), &on_file);
        assert!(
            matches!(&rows[..], [r] if matches!(&r.kind, EventKind::FillCorrected { execution_id, replaces, quantity, .. }
                if execution_id == "O@0~1" && replaces == "O" && quantity.is_zero())),
            "a whole bust corrects the bare row to 0: {rows:?}"
        );
        assert!(
            busts(order("NTAP", None, vec![]), &on_file).is_empty(),
            "a leg stating no cumulative draws no inference"
        );
        assert!(
            busts(order("NTAP", Some(4), vec![]), &on_file).is_empty(),
            "a withheld execution the cumulative still counts owes nothing"
        );
        let rows = busts(order("NTAP", Some(3), vec![]), &on_file);
        assert!(
            matches!(&rows[..], [r] if matches!(&r.kind, EventKind::FillCorrected { execution_id, replaces, quantity, .. }
                if execution_id == "O@3~1" && replaces == "O" && *quantity == rust_decimal::Decimal::new(3, 0))),
            "a lower cumulative over a withheld execution lowers it: {rows:?}"
        );
        assert!(
            busts(order("NTAP", Some(0), vec![]), &[]).is_empty(),
            "a never-filled order owes nothing"
        );
        assert!(
            busts(order("PFE", Some(0), vec![]), &on_file).is_empty(),
            "a leg of another instrument busts nothing"
        );
    }

    /// The cases, which are the whole contract: a fresh execution and an equal
    /// re-delivery owe nothing, a re-report over a SMALLER booked total owes the
    /// difference under a derived id, and one under a LARGER total lowers the
    /// chain's fills, newest first, by corrections.
    #[test]
    fn cumulative_increments_covers_its_cases() {
        let four = bare_fill("O", 4);
        let one = bare_fill("O", 1);

        assert!(
            cumulative_increments(std::slice::from_ref(&four), &chains(&[])).is_empty(),
            "a fresh execution owes no remainder"
        );
        assert!(
            cumulative_increments(std::slice::from_ref(&four), &chains(&filed(&[&four])))
                .is_empty(),
            "an equal re-delivery owes no remainder"
        );

        let rows = cumulative_increments(std::slice::from_ref(&four), &chains(&filed(&[&one])));
        assert_eq!(rows.len(), 1);
        match &rows[0].kind {
            EventKind::LegFilled {
                execution_id,
                quantity,
                order_id,
                ..
            } => {
                assert_eq!(execution_id, "O@4", "the id names the reported cumulative");
                assert_eq!(*quantity, rust_decimal::Decimal::new(3, 0));
                assert_eq!(order_id, "O", "every other field is the submitted row's");
            }
            other => panic!("{other:?}"),
        }

        // A working order grew to 2 earlier: the 4 owes only what `O` and `O@2` left.
        let on_file = filed(&[&one, &bare_fill("O@2", 1)]);
        let rows = cumulative_increments(std::slice::from_ref(&four), &chains(&on_file));
        assert!(
            matches!(&rows[..], [r] if matches!(&r.kind, EventKind::LegFilled { execution_id, quantity, .. }
                if execution_id == "O@4" && *quantity == rust_decimal::Decimal::new(2, 0))),
            "{rows:?}"
        );
        assert!(
            cumulative_increments(&[bare_fill("O", 2)], &chains(&on_file)).is_empty(),
            "a re-report of what is booked owes nothing"
        );

        let rows = cumulative_increments(std::slice::from_ref(&one), &chains(&filed(&[&four])));
        assert!(
            matches!(&rows[..], [r] if matches!(&r.kind, EventKind::FillCorrected { execution_id, replaces, quantity, .. }
                if execution_id == "O@1~1" && replaces == "O" && *quantity == rust_decimal::Decimal::ONE)),
            "a lower cumulative corrects the bare row: {rows:?}"
        );

        // Booked 1 + 1 + 2: a report of 1 zeroes `O@4`, then `O@2`.
        let on_file = filed(&[&one, &bare_fill("O@2", 1), &bare_fill("O@4", 2)]);
        let rows = cumulative_increments(std::slice::from_ref(&one), &chains(&on_file));
        let corrections: Vec<(&str, &str, rust_decimal::Decimal)> = (rows.iter())
            .filter_map(|r| match &r.kind {
                EventKind::FillCorrected {
                    execution_id,
                    replaces,
                    quantity,
                    ..
                } => Some((execution_id.as_str(), replaces.as_str(), *quantity)),
                _ => None,
            })
            .collect();
        assert_eq!(
            corrections,
            vec![
                ("O@1~3", "O@4", rust_decimal::Decimal::ZERO),
                ("O@1~4", "O@2", rust_decimal::Decimal::ZERO),
            ]
        );
    }
}
