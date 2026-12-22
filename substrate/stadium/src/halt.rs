//! Halt controller: journal event + JSONL history + atomic HALTED record.
//! Global and per-source scope. Auto-actions
//! scope to the specific failure mode (conservative-safety norm); NO blanket
//! wrappers, NO auto-flatten.
//!
//! Enforcement: `actor.rs` checks `blocking()` at admission and immediately pre-dispatch,
//! and escalates a journal-down error into a `Global` halt via `halt()`.
//! A halt outlives its controller: a new one over the same directory holds every halt `HALTED`
//! holds ([`HaltController::new`]), so a rebuilt root and a restarted process trade under them.
//! How one is discharged is on [`Sentinel`].
//!
//! A hold ([`HaltController::hold`]) is apart from the halts: each is its [`Holder`]'s, lifted
//! only by that holder's release, and lives in `holds.json`, which
//! [`HaltController::restore_holds`] reads back.

use crate::clock::Clock;
use crate::event::{EventKind, NewEvent};
use crate::journal::Journal;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub enum HaltScope {
    Global,
    Source(String),
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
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
    /// Runbook play: restore connectivity, let a pass complete, read its outcome, THEN discharge
    /// the halt (see [`Sentinel`]). The halt does not auto-clear when a later pass completes
    /// (decisions may have been computed against the stale book) and it does not block reconcile
    /// itself --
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
    /// then discharge it (see [`Sentinel`]). A clean actor exit (all senders dropped =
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
    /// feed recovered. Discharge it once data is flowing (see [`Sentinel`]).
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
    /// By the reconcile pass that no longer sees a confirmed break for it
    /// ([`crate::boot::lift_cleared`]), or by a person (see [`Sentinel`]); a boot re-latches it
    /// while the journal still justifies it. What makes that terminate rather than loop is that
    /// the CONDITION can become false. For the order face the rung is scoped to one session date,
    /// so it ages out with the session. For the position face the guard is bounded by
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
    /// text. Runbook: the panic is a bug; investigate it, then discharge it (see [`Sentinel`]).
    VenueRelayStopped,
    /// A hold on one source, asked for by its [`Holder`] ([`HaltController::hold`]): only
    /// `hold` appends a `Halted` row under it. A hold lives in `holds.json`, apart from the
    /// integrity halts, and never enters `HALTED`.
    Requested,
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
            HaltTaxonomy::Requested => "requested",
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
            "requested" => Some(HaltTaxonomy::Requested),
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

/// The on-disk `HALTED` body: EVERY scope currently halted, in scope-key order, and what the next
/// controller over its directory holds. At runtime [`HaltController::lift`] discharges one `Source`
/// halt, and [`HaltController::resume`], a person's act, the halts that stop their orders, `Global`
/// among them. A person discharges any other by removing its record while Taji is stopped:
/// a running controller rewrites the file whole from memory at its next latch or lift. A write
/// that fails leaves the file empty, which the next controller reads as a `Global` halt.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sentinel {
    pub halts: Vec<HaltRecord>,
}

/// Why [`HaltController::resume`] lifted nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unresumed {
    NotHalted,
    /// The reason in force, which is not the one the person was shown.
    Moved(String),
    /// Why the cause still stands.
    StillHalted(String),
}

/// Who holds a source ([`HaltController::hold`]); each release lifts only its own holder's
/// hold. Closed: `Kernel` is a hold the kernel makes when it cannot know, as for an
/// unreadable `holds.json`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Holder {
    Person,
    Agent,
    Source,
    Kernel,
}

/// `holds.json`: source key -> holder -> reason.
type Holds = BTreeMap<String, BTreeMap<Holder, String>>;

/// The file under the halt directory that holds every hold, rewritten whole on each change.
const HOLDS_FILE: &str = "holds.json";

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

    /// What the booked fills cost: each one's quantity at its price.
    fn cost(&self) -> rust_decimal::Decimal {
        (self.fills.iter())
            .filter_map(|(_, k)| match k {
                EventKind::LegFilled {
                    quantity, price, ..
                } => Some(*quantity * *price),
                _ => None,
            })
            .sum()
    }
}

/// The places a growth's price is rounded to, half to even.
const GROWTH_PLACES: u32 = 12;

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
///   quantity is the reported cumulative minus what the chain books, and whose
///   price is what that growth cost: the report's price is the average of the
///   whole, so (reported x average - [`Chain::cost`]) / growth, rounded to
///   [`GROWTH_PLACES`]. Not above zero, the venue re-averaged what is booked,
///   and the growth keeps the average. A working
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
            price: average,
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
                price,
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
                let each = (*quantity * *average - chain.cost()) / *q;
                if each > rust_decimal::Decimal::ZERO {
                    *price = each.round_dp(GROWTH_PLACES);
                }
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
    /// Serializes every write to the directory, `HALTED`'s snapshot-then-`rename` included, so
    /// the LAST rename carries the NEWEST snapshot.
    /// Without it two concurrent halts can each snapshot before the other inserts, and the loser's
    /// rename landing last would write a record missing a halt that is in memory.
    /// Every writer inserts into `halted` BEFORE contending for this lock, so whichever writer
    /// acquires it last necessarily snapshots a map that already contains all of them.
    /// `holds.json`'s snapshot-then-`rename` is serialized here too, for the same reason: each
    /// hold and release changes `holds` before it contends.
    /// Holds `true` once [`Self::retire`]d: no file is written again, `holds.json` included.
    writes: Mutex<bool>,
    /// Apart from `halted`, so first-writer-wins there neither masks nor is masked by a hold.
    holds: Mutex<Holds>,
    /// Set by a restore that found `holds.json` unreadable: its reason, and every seat given
    /// since, each held once ([`Self::hold_unrestored`]).
    unrestored: Mutex<Option<(String, BTreeSet<String>)>>,
    /// The first task of this controller's root that died, by its halt's reason: nothing starts
    /// one again but a new root, which has a new controller. Kept apart from `halted`, where a
    /// scope already halted keeps no second reason.
    died: Mutex<Option<String>>,
    changes: tokio::sync::watch::Sender<u64>,
}

fn scope_key(scope: &HaltScope) -> String {
    match scope {
        HaltScope::Global => "__global__".into(),
        HaltScope::Source(s) => s.clone(),
    }
}

/// Every halt in `halted` that refuses `scope`'s orders, the `Global` one first.
fn refusing(halted: &BTreeMap<String, HaltRecord>, scope: &HaltScope) -> Vec<HaltRecord> {
    let own = (*scope != HaltScope::Global).then(|| scope_key(scope));
    std::iter::once(scope_key(&HaltScope::Global))
        .chain(own)
        .filter_map(|key| halted.get(&key).cloned())
        .collect()
}

fn reasons(halts: &[HaltRecord]) -> String {
    let each: Vec<&str> = halts.iter().map(|r| r.reason.as_str()).collect();
    each.join("; ")
}

impl<J: Journal> HaltController<J> {
    /// A controller over a halt directory this process owns, holding from its first answer every
    /// halt the `HALTED` record there holds. It takes no exclusion: two controllers over one
    /// directory each write their own whole halt set to `HALTED`, so the record shows whichever
    /// wrote last, and that is what the next controller over the directory holds. `holds.json`
    /// is written whole by each alike, and [`Self::restore_holds`] reads it back.
    pub fn new(journal: Arc<J>, dir: impl Into<PathBuf>, clock: Clock) -> Self {
        let controller = Self {
            journal,
            dir: dir.into(),
            clock,
            halted: Mutex::new(BTreeMap::new()),
            writes: Mutex::new(false),
            holds: Mutex::new(BTreeMap::new()),
            unrestored: Mutex::new(None),
            died: Mutex::new(None),
            changes: tokio::sync::watch::Sender::new(0),
        };
        controller.restore();
        controller
    }

    /// Put back in force every halt `HALTED` holds, so a rebuilt root and a restarted process
    /// trade under the halts the last controller latched. They are not new halts: no history row,
    /// no journal event. A record that cannot be read back is moved aside and replaced by one
    /// `Global` halt naming where its bytes went, since which halts it held is unknown.
    fn restore(&self) {
        let path = self.dir.join("HALTED");
        let why = match std::fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => e.to_string(),
            Ok(body) => match serde_json::from_str::<Sentinel>(&body) {
                Ok(Sentinel { halts }) => {
                    let mut g = self.halted.lock().unwrap();
                    for r in halts {
                        tracing::warn!(
                            scope = ?r.scope,
                            taxonomy = r.taxonomy.as_str(),
                            reason = %r.reason,
                            "halt restored from HALTED"
                        );
                        g.insert(scope_key(&r.scope), r);
                    }
                    return;
                }
                Err(e) => e.to_string(),
            },
        };
        let aside = self.dir.join(unique_name("HALTED", "unreadable"));
        let kept = match std::fs::rename(&path, &aside) {
            Ok(()) => format!("its bytes are in {}", aside.display()),
            Err(e) => format!("its bytes could not be moved aside: {e}"),
        };
        self.latch(
            HaltScope::Global,
            HaltTaxonomy::Other,
            &format!("{} could not be read back ({why}); {kept}", path.display()),
        );
    }

    /// Stop writing `HALTED`, `holds.json` and the history, the write in flight landing first:
    /// what a root being replaced does once its journal is drained, so a halt, lift, hold or
    /// release it makes after (a command its actors still run, a change of rows still running)
    /// is held in memory alone, and the controller of the root that replaces it, which reads
    /// `HALTED` and `holds.json`, is the one writer of all three.
    pub fn retire(&self) {
        *self.writes.lock().unwrap() = true;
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

    /// The reason of every halt that refuses `scope`'s orders, the `Global` one's first; `None`
    /// while none does.
    pub fn halt_reason(&self, scope: &HaltScope) -> Option<String> {
        let on = refusing(&self.halted.lock().unwrap(), scope);
        (!on.is_empty()).then(|| reasons(&on))
    }

    /// The sync half of a halt: latches the scope in memory (first-writer-wins), appends the JSONL
    /// history row, writes the `HALTED` record, the last two unless [`Self::retire`]d. Returns
    /// `true` iff THIS call latched the scope; `false` means the scope was already halted and
    /// NOTHING else was done.
    ///
    /// It exists because a halt can have a caller that cannot await: a handler that is
    /// deliberately non-async so its loop provably keeps draining.
    /// Spawning the whole of
    /// [`Self::halt`] would land the latch at the spawned task's FIRST POLL, which is unbounded
    /// under load -- a race on the money path. Such a caller latches here, synchronously, and
    /// pairs this with a spawned [`Self::append_halt_event`].
    pub fn latch(&self, scope: HaltScope, taxonomy: HaltTaxonomy, reason: &str) -> bool {
        if matches!(
            taxonomy,
            HaltTaxonomy::ActorTaskDied | HaltTaxonomy::VenueRelayStopped
        ) {
            (self.died.lock().unwrap()).get_or_insert_with(|| reason.to_string());
        }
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
        self.changes.send_modify(|n| *n += 1);
        let now = self.clock.now();
        let writes = self.writes.lock().unwrap();
        if *writes {
            return true;
        }
        if let Err(e) = self.append_jsonl(&scope, taxonomy, reason, now) {
            tracing::error!(
                "halt JSONL append failed at {}: {e} -- the halt IS in force in memory; \
                 its history row is missing",
                self.dir.display()
            );
        }
        if let Err(e) = self.record(&writes) {
            tracing::error!("{e} -- the halt IS in force in memory");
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

    /// Release one `Source` halt: the entry leaves the map, and unless [`Self::retire`]d,
    /// `HALTED` is rewritten and a `"kind": "lift"` row joins the history. `false` when nothing
    /// was latched there, and for `Global`, which only [`Self::resume`] lifts.
    pub fn lift(&self, scope: &HaltScope) -> bool {
        if *scope == HaltScope::Global {
            return false;
        }
        let Some(rec) = self.halted.lock().unwrap().remove(&scope_key(scope)) else {
            return false;
        };
        self.lifted(&self.writes.lock().unwrap(), &[rec]);
        true
    }

    /// A person's act, and the only one that lifts a `Global` halt: lift every halt that refuses
    /// `scope`'s orders, as [`Self::lift`] does one. `shown` is the [`Self::halt_reason`] the
    /// person read, and `journal` answers `Ok` once the journal took a write and answered a read.
    ///
    /// # Errors
    /// Nothing was lifted: [`Unresumed`].
    pub async fn resume(
        &self,
        scope: &HaltScope,
        shown: &str,
        journal: impl Future<Output = Result<(), String>>,
    ) -> Result<(), Unresumed> {
        self.resumable(&self.halted.lock().unwrap(), scope, shown)?;
        journal.await.map_err(Unresumed::StillHalted)?;
        let writes = self.writes.lock().unwrap();
        if *writes {
            return Err(Unresumed::StillHalted(
                "Taji is connecting this account again; try once it has".into(),
            ));
        }
        let lifted = {
            // Asked again under the lock that removes: a halt or a death since the journal answered
            // refuses here, and one after it latches anew.
            let mut g = self.halted.lock().unwrap();
            let lifted = self.resumable(&g, scope, shown)?;
            for r in &lifted {
                g.remove(&scope_key(&r.scope));
            }
            lifted
        };
        self.lifted(&writes, &lifted);
        Ok(())
    }

    /// The halts [`Self::resume`] would lift out of `halted`.
    fn resumable(
        &self,
        halted: &BTreeMap<String, HaltRecord>,
        scope: &HaltScope,
        shown: &str,
    ) -> Result<Vec<HaltRecord>, Unresumed> {
        let on = refusing(halted, scope);
        if on.is_empty() {
            return Err(Unresumed::NotHalted);
        }
        let reason = reasons(&on);
        if reason != shown {
            return Err(Unresumed::Moved(reason));
        }
        if let Some(why) = &*self.died.lock().unwrap() {
            return Err(Unresumed::StillHalted(format!(
                "a task that trading needs stopped and starts again only with Taji. Restart Taji, then resume ({why})"
            )));
        }
        Ok(on)
    }

    /// What follows `halts` leaving the map: the wake, and unless [`Self::retire`]d a history row
    /// each and `HALTED` rewritten.
    fn lifted(&self, writes: &std::sync::MutexGuard<'_, bool>, halts: &[HaltRecord]) {
        self.changes.send_modify(|n| *n += 1);
        if **writes {
            return;
        }
        let now = self.clock.now().to_string();
        for r in halts {
            let row = serde_json::json!({
                "kind": "lift", "scope": r.scope, "taxonomy": r.taxonomy.as_str(),
                "reason": r.reason, "recorded_at": now,
            });
            if let Err(e) = self.append_history(&row) {
                tracing::error!(
                    "lift JSONL append failed at {}: {e} -- the lift IS in force; its history \
                     row is missing",
                    self.dir.display()
                );
            }
        }
        if let Err(e) = self.record(writes) {
            tracing::error!("{e} -- the lift IS in force");
        }
    }

    /// Hold `seat`'s source as `holder`. The key is `seat:<seat>`, built here so that no
    /// other source's key can be held. `true` iff this holder's hold on it is new; a repeat
    /// changes nothing but writes `holds.json` again. A new hold joins the history,
    /// `holds.json` and, as a [`HaltTaxonomy::Requested`] `Halted` row, the halt stream.
    ///
    /// # Errors
    /// `holds.json` could not be written, or this controller is [`Self::retire`]d and writes it
    /// no more: the hold is in force in memory, but a restart would not restore it until a later
    /// hold or release writes the file.
    pub async fn hold(&self, seat: &str, holder: Holder, reason: &str) -> std::io::Result<bool> {
        let key = seat_key(seat);
        let new = match (self.holds.lock().unwrap().entry(key.clone()))
            .or_default()
            .entry(holder)
        {
            std::collections::btree_map::Entry::Occupied(_) => false,
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(reason.to_string());
                true
            }
        };
        let written = {
            let writes = self.writes.lock().unwrap();
            if new {
                self.changes.send_modify(|n| *n += 1);
                self.hold_row(&writes, "hold", &key, holder, reason);
            }
            self.write_holds(&writes)
        };
        if new {
            self.append_halt_event(HaltScope::Source(key), HaltTaxonomy::Requested, reason)
                .await;
        }
        written.map(|()| new)
    }

    /// Lift `holder`'s own hold on `seat`, and nothing else: no other holder's hold and no
    /// halt. `false` when that holder held nothing there.
    pub async fn release(&self, seat: &str, holder: Holder) -> bool {
        let key = seat_key(seat);
        let reason = {
            let mut g = self.holds.lock().unwrap();
            let Some(by) = g.get_mut(&key) else {
                return false;
            };
            let Some(reason) = by.remove(&holder) else {
                return false;
            };
            if by.is_empty() {
                g.remove(&key);
            }
            reason
        };
        self.changes.send_modify(|n| *n += 1);
        let writes = self.writes.lock().unwrap();
        if *writes {
            return true;
        }
        self.hold_row(&writes, "release", &key, holder, &reason);
        // A release the file does not show leaves the hold on disk: a restart holds again.
        if let Err(e) = self.write_holds(&writes) {
            tracing::error!(
                "{}/{HOLDS_FILE} write failed: {e} -- the release IS in force in memory; \
                 the file still shows the hold",
                self.dir.display()
            );
        }
        true
    }

    /// Every hold on `source_key`, by holder; empty when it is not held.
    pub fn held(&self, source_key: &str) -> BTreeMap<Holder, String> {
        (self.holds.lock().unwrap().get(source_key))
            .cloned()
            .unwrap_or_default()
    }

    /// Read `holds.json` back. No file is no holds. A file that cannot be read or parsed holds
    /// each of `seats` as [`Holder::Kernel`], the error its reason (fail closed), and so each
    /// seat later given to [`Self::hold_unrestored`]. Its bytes are kept under a second name
    /// beside it, which the reason names, so the next hold or release that rewrites
    /// `holds.json` loses none of them.
    pub fn restore_holds(&self, seats: &[String]) {
        let path = self.dir.join(HOLDS_FILE);
        let on_file = match std::fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            read => read
                .map_err(|e| e.to_string())
                .and_then(|body| serde_json::from_str::<Holds>(&body).map_err(|e| e.to_string())),
        };
        match on_file {
            Ok(on_file) => {
                let mut g = self.holds.lock().unwrap();
                for (key, by) in on_file {
                    let held = g.entry(key).or_default();
                    for (holder, reason) in by {
                        held.entry(holder).or_insert(reason);
                    }
                }
            }
            Err(e) => {
                // A link, not a rename: `holds.json` stays where it is, so a restart before the
                // next write still finds it unreadable and holds that boot's seats.
                let kept = self.dir.join(unique_name(HOLDS_FILE, "unreadable"));
                let reason = match std::fs::hard_link(&path, &kept) {
                    Ok(()) => format!(
                        "{} is unreadable: {e}; its bytes are kept as {}",
                        path.display(),
                        kept.display()
                    ),
                    Err(k) => format!(
                        "{} is unreadable: {e}; it could not be kept aside: {k}",
                        path.display()
                    ),
                };
                *self.unrestored.lock().unwrap() = Some((reason, BTreeSet::new()));
                self.hold_unrestored(seats);
            }
        }
        self.changes.send_modify(|n| *n += 1);
    }

    /// After [`Self::restore_holds`] found `holds.json` unreadable, hold as [`Holder::Kernel`]
    /// each of `seats` not given before, for the same reason: the file may have held any seat,
    /// so each is held the first time its row is put in force. Otherwise nothing.
    pub fn hold_unrestored(&self, seats: &[String]) {
        let mut unrestored = self.unrestored.lock().unwrap();
        let Some((reason, given)) = unrestored.as_mut() else {
            return;
        };
        for seat in seats {
            if !given.insert(seat.clone()) {
                continue;
            }
            let key = seat_key(seat);
            let new = match (self.holds.lock().unwrap().entry(key.clone()))
                .or_default()
                .entry(Holder::Kernel)
            {
                std::collections::btree_map::Entry::Occupied(_) => false,
                std::collections::btree_map::Entry::Vacant(v) => {
                    v.insert(reason.clone());
                    true
                }
            };
            if new {
                self.changes.send_modify(|n| *n += 1);
                let writes = self.writes.lock().unwrap();
                self.hold_row(&writes, "hold", &key, Holder::Kernel, reason);
            }
        }
    }

    /// A counter bumped by every latch, lift, hold and release, and by a restore that found a
    /// holds file.
    pub fn changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// The history row of a hold or release, unless [`Self::retire`]d.
    fn hold_row(
        &self,
        writes: &std::sync::MutexGuard<'_, bool>,
        kind: &str,
        key: &str,
        holder: Holder,
        reason: &str,
    ) {
        if **writes {
            return;
        }
        let row = serde_json::json!({
            "kind": kind, "scope": HaltScope::Source(key.to_string()),
            "taxonomy": HaltTaxonomy::Requested.as_str(), "holder": holder, "reason": reason,
            "recorded_at": self.clock.now().to_string(),
        });
        if let Err(e) = self.append_history(&row) {
            tracing::error!(
                "{kind} JSONL append failed at {}: {e} -- the {kind} IS in force; its \
                 history row is missing",
                self.dir.display()
            );
        }
    }

    /// Write `holds.json` as the WHOLE current hold set, as [`Self::write_sentinel`] writes
    /// `HALTED`, the caller holding `writes` for the same reason; refused once
    /// [`Self::retire`]d, since the controller replacing this one is its one writer.
    fn write_holds(&self, writes: &std::sync::MutexGuard<'_, bool>) -> std::io::Result<()> {
        if **writes {
            return Err(std::io::Error::other(
                "this halt controller is retired: its root is being replaced",
            ));
        }
        let body = serde_json::to_string(&*self.holds.lock().unwrap())
            .expect("a hold set is infallibly serializable");
        write_whole(&self.dir, HOLDS_FILE, &body)
    }

    fn append_history(&self, row: &serde_json::Value) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("stadium_halts.jsonl"))?;
        writeln!(f, "{row}")
    }

    fn append_jsonl(
        &self,
        scope: &HaltScope,
        taxonomy: HaltTaxonomy,
        reason: &str,
        now: jiff::Timestamp,
    ) -> std::io::Result<()> {
        self.append_history(&serde_json::json!({
            "scope": scope, "taxonomy": taxonomy.as_str(), "reason": reason,
            "recorded_at": now.to_string(), "sha256": halt_sha256(scope, taxonomy, reason),
        }))
    }

    /// [`Self::write_sentinel`], or, when that fails, `HALTED` left empty: the next controller
    /// then holds a `Global` halt ([`Self::restore`]) where the record as it was would drop the
    /// halt this write was to add. Why it failed, and whether it was emptied, on `Err`.
    fn record(&self, writes: &std::sync::MutexGuard<'_, bool>) -> Result<(), String> {
        let path = self.dir.join("HALTED");
        let e = match self.write_sentinel(writes) {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        let emptied = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .and_then(|f| f.sync_all());
        Err(match emptied {
            Ok(()) => format!(
                "{} was not written ({e}); it is left empty, so the next start is halted",
                path.display()
            ),
            Err(empty) => format!(
                "{} was not written ({e}) nor emptied ({empty}); it holds what it held",
                path.display()
            ),
        })
    }

    /// Write `HALTED` as the WHOLE current halt set, durably: the file and then the directory
    /// holding its rename are synced. Takes no halt on purpose: a
    /// signature that accepted one halt is a signature that can write one halt, which is how the
    /// file would come to disagree with the map. The only thing this can write is
    /// everything the controller knows. The caller holds `writes` across snapshot AND rename, so
    /// the last rename carries the newest snapshot -- see the field for why a snapshot alone is
    /// not enough.
    fn write_sentinel(&self, _writes: &std::sync::MutexGuard<'_, bool>) -> std::io::Result<()> {
        let halts: Vec<HaltRecord> = {
            let g = self.halted.lock().unwrap();
            g.values().cloned().collect()
        };
        // `HaltRecord` has no map keys and no non-finite floats, so this cannot fail; the expect
        // documents that rather than hiding a swallowed error behind `unwrap_or_default`, which
        // would write an EMPTY halt set -- a fail-open dressed as robustness.
        let body = serde_json::to_string(&Sentinel { halts })
            .expect("a halt set is infallibly serializable");
        write_whole(&self.dir, "HALTED", &body)
    }
}

/// `seat`'s source key, `seat:<seat>` ([`crate::projection::source_key`]).
fn seat_key(seat: &str) -> String {
    crate::projection::source_key(&taji_brokerage::intent::OrderSource::Seat(seat.to_string()))
}

/// `<name>.<tag>.<pid>.<n>`, a name no other writer in any process takes.
fn unique_name(name: &str, tag: &str) -> String {
    use std::sync::atomic::AtomicU64;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{name}.{tag}.{}.{n}", std::process::id())
}

/// Write `<dir>/<name>` whole and durably: a temp file, synced, then an atomic `rename`, and the
/// directory holding it synced.
fn write_whole(dir: &std::path::Path, name: &str, body: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    // A fixed temp name races under concurrent writers (two can clobber each other's
    // in-flight temp file before either rename completes). A unique per-write name makes
    // each writer's temp file collision-proof.
    let tmp = dir.join(unique_name(name, "tmp"));
    let laid = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        writeln!(f, "{body}")?;
        f.sync_all()?;
        drop(f);
        // On Windows a scanner or indexer holding the target open refuses the rename for a moment.
        let tries = if cfg!(windows) { 5 } else { 1 };
        let mut renamed = std::fs::rename(&tmp, dir.join(name));
        for _ in 1..tries {
            if renamed.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            renamed = std::fs::rename(&tmp, dir.join(name));
        }
        renamed
    })();
    if laid.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    laid?;
    // The rename survives a power loss only once its directory is synced.
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    Ok(())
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

    /// An empty halt directory of this test's own.
    fn fresh(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "stadium_halt_{tag}_{}",
            taji_brokerage::ids::mint("test")
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const EVERY: [HaltTaxonomy; 16] = [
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
        HaltTaxonomy::Requested,
        HaltTaxonomy::Other,
    ];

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
        // A hand-maintained list cannot notice a variant nobody added to it, so a new
        // taxonomy would skip this round-trip in silence, and an unknown sentinel tag refuses
        // to parse. Two things close that, and both are needed: the wildcard-free
        // match below stops COMPILING when a variant appears, and the length assertion then
        // fails until it is added to `EVERY` as well.
        for t in EVERY {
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
                | HaltTaxonomy::Requested
                | HaltTaxonomy::Other => {}
            }
            assert_eq!(HaltTaxonomy::from_tag(t.as_str()), Some(t));
        }
        assert_eq!(
            EVERY.len(),
            16,
            "a taxonomy was added without extending `EVERY`"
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
        // `writes` lock exists for -- without it the loser's stale snapshot can land last.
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

    /// A controller built over a halt directory holds, from its first answer, every halt the
    /// `HALTED` record there holds, of every taxonomy and both scopes, and writes no history
    /// row for them: a rebuilt root and a restarted kernel are both such a controller.
    #[tokio::test]
    async fn a_new_controller_holds_every_halt_its_record_holds() {
        let dir = fresh("restore");
        let journal = Arc::new(MemJournal::new());
        let writer = HaltController::new(journal.clone(), dir.as_path(), Clock::Wall);
        writer
            .halt(
                HaltScope::Global,
                HaltTaxonomy::ProtocolContradiction,
                "two terminals",
            )
            .await;
        // A hold is `Requested`, and lives in `holds.json`, never in `HALTED`.
        let halts = EVERY.into_iter().filter(|t| *t != HaltTaxonomy::Requested);
        for t in halts.clone() {
            let scope = HaltScope::Source(format!("seat:desk/{}", t.as_str()));
            writer.halt(scope, t, t.as_str()).await;
        }
        let history = std::fs::read_to_string(dir.as_path().join("stadium_halts.jsonl")).unwrap();

        let restored = HaltController::new(journal, dir.as_path(), Clock::Wall);

        let held = |hc: &HaltController<MemJournal>| -> Vec<HaltRecord> {
            hc.halted.lock().unwrap().values().cloned().collect()
        };
        assert_eq!(held(&restored), held(&writer));
        assert_eq!(held(&restored).len(), halts.count() + 1);
        assert_eq!(
            restored.blocking(&HaltScope::Source("human".into())),
            Some((HaltScope::Global, HaltTaxonomy::ProtocolContradiction))
        );
        assert_eq!(
            restored
                .halt_of(&HaltScope::Source("seat:desk/settlement_overdue".into()))
                .map(|r| r.taxonomy),
            Some(HaltTaxonomy::SettlementOverdue)
        );
        assert_eq!(
            std::fs::read_to_string(dir.as_path().join("stadium_halts.jsonl")).unwrap(),
            history,
            "a restored halt is not a new one"
        );
    }

    fn human() -> HaltScope {
        HaltScope::Source("human".into())
    }

    /// The `"kind": "lift"` rows of the history under `dir`, each its scope and reason.
    fn lift_rows(dir: &Path) -> Vec<(serde_json::Value, String)> {
        std::fs::read_to_string(dir.join("stadium_halts.jsonl"))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
            .filter(|r| r["kind"] == "lift")
            .map(|r| (r["scope"].clone(), r["reason"].as_str().unwrap().into()))
            .collect()
    }

    #[tokio::test]
    async fn a_resume_lifts_what_stops_the_persons_orders_and_nothing_else() {
        let dir = fresh("resume");
        let journal = Arc::new(MemJournal::new());
        let hc = HaltController::new(journal.clone(), dir.clone(), Clock::Wall);
        let seat = HaltScope::Source("seat:beta".into());
        hc.latch(human(), HaltTaxonomy::Other, "mine");
        hc.latch(seat.clone(), HaltTaxonomy::HumanFlatten, "the seat's");
        hc.latch(
            HaltScope::Global,
            HaltTaxonomy::JournalUnavailable,
            "disk full",
        );
        hc.hold("beta", Holder::Person, "lunch").await.unwrap();
        assert_eq!(hc.halt_reason(&human()).as_deref(), Some("disk full; mine"));

        let resumed = hc
            .resume(&human(), "disk full; mine", async { Ok(()) })
            .await;
        assert_eq!(resumed, Ok(()));

        assert_eq!(hc.halt_reason(&human()), None);
        assert_eq!(hc.blocking(&human()), None);
        assert_eq!(hc.halt_of(&seat).unwrap().reason, "the seat's");
        assert_eq!(hc.held("seat:beta").len(), 1, "the hold stands");
        let rows = lift_rows(&dir);
        assert_eq!(
            rows,
            [
                (serde_json::json!("Global"), "disk full".to_string()),
                (serde_json::json!({"Source": "human"}), "mine".to_string()),
            ]
        );
        let next = HaltController::new(journal, dir.clone(), Clock::Wall);
        assert_eq!(next.halt_reason(&human()), None);
        assert!(next.halt_of(&seat).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_refused_resume_says_why_and_lifts_nothing() {
        let dir = fresh("resume_refused");
        let hc = HaltController::new(Arc::new(MemJournal::new()), dir.clone(), Clock::Wall);
        let asked = async || panic!("the journal is asked only for a halt that could lift");
        assert_eq!(
            hc.resume(&human(), "disk full", asked()).await,
            Err(Unresumed::NotHalted)
        );
        hc.latch(
            HaltScope::Global,
            HaltTaxonomy::JournalUnavailable,
            "disk full",
        );
        assert_eq!(
            hc.resume(&human(), "an older reason", asked()).await,
            Err(Unresumed::Moved("disk full".into()))
        );
        let full = async { Err("no space left".to_string()) };
        assert_eq!(
            hc.resume(&human(), "disk full", full).await,
            Err(Unresumed::StillHalted("no space left".into()))
        );
        // A halt the person never read, latched while the journal was asked.
        let late = async {
            hc.latch(human(), HaltTaxonomy::Other, "mine");
            Ok(())
        };
        assert_eq!(
            hc.resume(&human(), "disk full", late).await,
            Err(Unresumed::Moved("disk full; mine".into()))
        );
        assert_eq!(on_disk(&dir).halts.len(), 2);
        assert_eq!(lift_rows(&dir), []);

        hc.retire();
        let resumed = hc
            .resume(&human(), "disk full; mine", async { Ok(()) })
            .await;
        assert!(matches!(resumed, Err(Unresumed::StillHalted(_))));
        assert_eq!(hc.halt_reason(&human()).as_deref(), Some("disk full; mine"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A task that dies under a halt already in force latches nothing, so its death is asked
    /// apart from it; the next controller's root starts every task again.
    #[tokio::test]
    async fn no_resume_after_a_task_died_until_the_next_controller() {
        for died in [HaltTaxonomy::ActorTaskDied, HaltTaxonomy::VenueRelayStopped] {
            let dir = fresh("resume_died");
            let journal = Arc::new(MemJournal::new());
            let hc = HaltController::new(journal.clone(), dir.clone(), Clock::Wall);
            hc.latch(
                HaltScope::Global,
                HaltTaxonomy::JournalUnavailable,
                "disk full",
            );
            assert!(!hc.latch(HaltScope::Global, died, "the actor panicked"));

            let Err(Unresumed::StillHalted(why)) =
                hc.resume(&human(), "disk full", async { Ok(()) }).await
            else {
                panic!("resumed over a dead task")
            };
            assert!(why.contains("the actor panicked"), "{why}");
            assert!(why.contains("Restart Taji, then resume"), "{why}");

            let next = HaltController::new(journal, dir.clone(), Clock::Wall);
            let resumed = next.resume(&human(), "disk full", async { Ok(()) }).await;
            assert_eq!(resumed, Ok(()));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A lift rewrites the record, so the next controller holds what is left and no more.
    #[tokio::test]
    async fn a_lifted_halt_stays_lifted_on_the_next_controller() {
        let dir = fresh("lifted");
        let journal = Arc::new(MemJournal::new());
        let seat = HaltScope::Source("seat:alpha".into());
        let writer = HaltController::new(journal.clone(), dir.as_path(), Clock::Wall);
        writer
            .halt(HaltScope::Global, HaltTaxonomy::ActorTaskDied, "a panic")
            .await;
        writer
            .halt(seat.clone(), HaltTaxonomy::SettlementOverdue, "overdue")
            .await;

        let second = HaltController::new(journal.clone(), dir.as_path(), Clock::Wall);
        assert!(second.lift(&seat));
        let third = HaltController::new(journal, dir.as_path(), Clock::Wall);

        assert_eq!(third.halt_of(&seat), None);
        assert_eq!(
            third.blocking(&seat),
            Some((HaltScope::Global, HaltTaxonomy::ActorTaskDied))
        );
    }

    /// A retired controller (its root being replaced) holds what it latches or lifts after in
    /// memory alone: `HALTED` and the history stay as they were, so the controller replacing it
    /// is the one writer of both.
    #[tokio::test]
    async fn a_retired_controller_writes_no_file() {
        let dir = fresh("retired");
        let journal = Arc::new(MemJournal::new());
        let seat = HaltScope::Source("seat:alpha".into());
        let old = HaltController::new(journal, dir.as_path(), Clock::Wall);
        old.halt(seat.clone(), HaltTaxonomy::SettlementOverdue, "overdue")
            .await;
        let read = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap();
        let (record, history) = (read("HALTED"), read("stadium_halts.jsonl"));

        old.retire();
        old.halt(
            HaltScope::Global,
            HaltTaxonomy::JournalUnavailable,
            "the journal was drained",
        )
        .await;
        assert!(old.lift(&seat));

        assert_eq!(
            old.blocking(&seat),
            Some((HaltScope::Global, HaltTaxonomy::JournalUnavailable))
        );
        assert_eq!(read("HALTED"), record);
        assert_eq!(read("stadium_halts.jsonl"), history);
    }

    /// A retired controller holds and releases in memory alone, its hold answering that the file
    /// was not written: `holds.json` is the next controller's, and a late write from the old one
    /// would drop every hold the next one made.
    #[tokio::test]
    async fn a_retired_controller_writes_no_holds_file() {
        let dir = fresh("retired_holds");
        let old = controller(&dir);
        assert!(old.hold("alpha", Holder::Person, "mine").await.unwrap());
        old.retire();
        let next = controller(&dir);
        next.restore_holds(&[]);
        assert!(
            next.hold("beta", Holder::Agent, "the agent's")
                .await
                .unwrap()
        );
        let read = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap();
        let (holds, history) = (read("holds.json"), read("stadium_halts.jsonl"));

        assert!(old.hold("gamma", Holder::Kernel, "late").await.is_err());
        assert!(old.release("alpha", Holder::Person).await);

        assert_eq!(old.held("seat:gamma"), holding(&[(Holder::Kernel, "late")]));
        assert!(old.held("seat:alpha").is_empty());
        assert_eq!(read("holds.json"), holds);
        assert_eq!(read("stadium_halts.jsonl"), history);
        let third = controller(&dir);
        third.restore_holds(&[]);
        assert_eq!(
            third.held("seat:alpha"),
            holding(&[(Holder::Person, "mine")])
        );
        assert_eq!(
            third.held("seat:beta"),
            holding(&[(Holder::Agent, "the agent's")])
        );
        assert!(third.held("seat:gamma").is_empty());
    }

    /// A seat both halted and held keeps each across a restart, once: `HALTED` holds the halt
    /// alone and `holds.json` the hold alone, restoring writes no row, and a release then lifts
    /// the hold alone and a lift the halt alone.
    #[tokio::test]
    async fn a_restart_keeps_a_seats_halt_and_its_hold_apart() {
        let dir = fresh("halt_and_hold");
        let seat = HaltScope::Source("seat:a".into());
        let first = controller(&dir);
        first
            .halt(seat.clone(), HaltTaxonomy::SettlementOverdue, "overdue")
            .await;
        assert!(first.hold("a", Holder::Person, "paused").await.unwrap());
        let history = std::fs::read_to_string(dir.join("stadium_halts.jsonl")).unwrap();

        let second = controller(&dir);
        second.restore_holds(&["a".to_string()]);

        let halt = second.halt_of(&seat).expect("the halt is restored");
        assert_eq!(halt.taxonomy, HaltTaxonomy::SettlementOverdue);
        assert_eq!(on_disk(&dir).halts, vec![halt]);
        assert_eq!(
            second.held("seat:a"),
            holding(&[(Holder::Person, "paused")])
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("stadium_halts.jsonl")).unwrap(),
            history,
            "a restored halt or hold is not a new one"
        );
        assert!(second.release("a", Holder::Person).await);
        assert_eq!(
            second.blocking(&seat),
            Some((seat.clone(), HaltTaxonomy::SettlementOverdue))
        );

        let third = controller(&dir);
        third.restore_holds(&["a".to_string()]);
        assert!(third.held("seat:a").is_empty());
        assert!(third.lift(&seat));
        let fourth = controller(&dir);
        fourth.restore_holds(&["a".to_string()]);
        assert_eq!(fourth.blocking(&seat), None);
        assert!(fourth.held("seat:a").is_empty());
    }

    /// A `HALTED` write that fails leaves the record empty rather than as it was, so the next
    /// controller holds a `Global` halt instead of trading past the halt that write was to add.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_record_write_leaves_the_next_controller_halted() {
        use std::os::unix::fs::PermissionsExt;
        let dir = fresh("unwritable");
        let journal = Arc::new(MemJournal::new());
        let hc = HaltController::new(journal.clone(), dir.as_path(), Clock::Wall);
        hc.halt(
            HaltScope::Source("seat:alpha".into()),
            HaltTaxonomy::FeedStale,
            "stale",
        )
        .await;
        let mode = |mode| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode));
        mode(0o555).unwrap();
        hc.halt(
            HaltScope::Global,
            HaltTaxonomy::ProtocolContradiction,
            "two terminals",
        )
        .await;
        mode(0o755).unwrap();

        let next = HaltController::new(journal, dir.as_path(), Clock::Wall);
        assert_eq!(
            next.blocking(&HaltScope::Source("human".into()))
                .map(|(scope, _)| scope),
            Some(HaltScope::Global)
        );
    }

    /// A record that cannot be read back holds everything: a `Global` halt whose reason names
    /// the file its bytes were moved to.
    #[tokio::test]
    async fn an_unreadable_record_is_a_global_halt() {
        let dir = fresh("unreadable");
        std::fs::write(dir.as_path().join("HALTED"), "{\"halts\":[{\"scope\":").unwrap();

        let hc = HaltController::new(Arc::new(MemJournal::new()), dir.as_path(), Clock::Wall);

        let record = hc.halt_of(&HaltScope::Global).expect("a global halt");
        assert_eq!(record.taxonomy, HaltTaxonomy::Other);
        let aside: Vec<PathBuf> = std::fs::read_dir(dir.as_path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().contains("HALTED.unreadable."))
            .collect();
        let [aside] = aside.as_slice() else {
            panic!("one file aside, got {aside:?}")
        };
        assert_eq!(
            std::fs::read_to_string(aside).unwrap(),
            "{\"halts\":[{\"scope\":"
        );
        assert!(
            record.reason.contains(&aside.display().to_string()),
            "{}",
            record.reason
        );
        assert_eq!(on_disk(dir.as_path()).halts, vec![record]);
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

    fn controller(dir: &Path) -> HaltController<MemJournal> {
        HaltController::new(Arc::new(MemJournal::new()), dir, Clock::Wall)
    }

    /// Whether `changes` moved since the last look, and marks it seen.
    fn bumped(rx: &mut tokio::sync::watch::Receiver<u64>) -> bool {
        let moved = rx.has_changed().unwrap();
        rx.borrow_and_update();
        moved
    }

    fn holding(pairs: &[(Holder, &str)]) -> BTreeMap<Holder, String> {
        (pairs.iter())
            .map(|(h, r)| (*h, (*r).to_string()))
            .collect()
    }

    #[test]
    fn requested_round_trips_its_tag() {
        assert_eq!(HaltTaxonomy::Requested.as_str(), "requested");
        assert_eq!(
            HaltTaxonomy::from_tag("requested"),
            Some(HaltTaxonomy::Requested)
        );
        let rec = HaltRecord {
            scope: HaltScope::Source("seat:a".into()),
            taxonomy: HaltTaxonomy::Requested,
            reason: "paused".into(),
        };
        let json = serde_json::to_string(&rec).unwrap();
        assert!(json.contains(r#""taxonomy":"requested""#), "{json}");
        assert_eq!(serde_json::from_str::<HaltRecord>(&json).unwrap(), rec);
    }

    #[tokio::test]
    async fn a_hold_neither_masks_nor_lifts_a_latched_halt() {
        let dir = fresh("hold_over_latch");
        let hc = controller(&dir);
        let scope = HaltScope::Source("seat:a".into());
        let mut rx = hc.changes();

        assert!(hc.hold("a", Holder::Person, "paused").await.unwrap());
        assert!(bumped(&mut rx));
        assert!(
            hc.latch(
                scope.clone(),
                HaltTaxonomy::ReconcileIrreconcilable,
                "per-leg mismatch on 1 leg"
            ),
            "a hold must not occupy the integrity halt's place"
        );
        assert!(bumped(&mut rx));
        assert!(hc.hold("a", Holder::Agent, "paused too").await.unwrap());
        assert_eq!(
            hc.blocking(&scope),
            Some((scope.clone(), HaltTaxonomy::ReconcileIrreconcilable))
        );
        let latched = hc.halt_of(&scope).unwrap();
        assert_eq!(latched.reason, "per-leg mismatch on 1 leg");
        assert_eq!(on_disk(&dir).halts, vec![latched]);

        assert!(hc.lift(&scope));
        assert!(bumped(&mut rx));
        assert_eq!(hc.halt_of(&scope), None);
        assert_eq!(
            hc.held("seat:a"),
            holding(&[(Holder::Person, "paused"), (Holder::Agent, "paused too")]),
            "a lift lifts the halt alone"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_release_leaves_an_integrity_halt() {
        let dir = fresh("release_under_latch");
        let hc = controller(&dir);
        let scope = HaltScope::Source("seat:a".into());
        hc.halt(
            scope.clone(),
            HaltTaxonomy::HumanFlatten,
            "broker is flat while the journal holds one share",
        )
        .await;
        assert!(hc.hold("a", Holder::Source, "paused").await.unwrap());

        assert!(hc.release("a", Holder::Source).await);
        assert!(hc.held("seat:a").is_empty());
        let latched = hc.halt_of(&scope).expect("a release never lifts a halt");
        assert_eq!(latched.taxonomy, HaltTaxonomy::HumanFlatten);
        assert_eq!(on_disk(&dir).halts, vec![latched]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_hold_appends_one_halted_row() {
        let dir = fresh("hold_row");
        let journal = Arc::new(MemJournal::new());
        let hc = HaltController::new(journal.clone(), dir.clone(), Clock::Wall);
        let mut rx = hc.changes();
        let history = || -> Vec<serde_json::Value> {
            (std::fs::read_to_string(dir.join("stadium_halts.jsonl")).unwrap())
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect()
        };

        assert!(hc.hold("a", Holder::Person, "paused").await.unwrap());
        assert!(bumped(&mut rx));
        assert!(!hc.hold("a", Holder::Person, "paused again").await.unwrap());
        assert!(!bumped(&mut rx), "a repeat hold changes nothing");
        assert_eq!(hc.held("seat:a"), holding(&[(Holder::Person, "paused")]));

        assert!(hc.release("a", Holder::Person).await);
        assert!(bumped(&mut rx));
        let rows: Vec<EventKind> = (journal.events_since(HALT_STREAM, None).await.unwrap())
            .into_iter()
            .map(|e| e.kind)
            .collect();
        assert_eq!(
            rows,
            vec![EventKind::Halted {
                scope: HaltScope::Source("seat:a".into()),
                taxonomy: HaltTaxonomy::Requested,
                reason: "paused".into(),
            }]
        );
        let rows = history();
        let field =
            |f: &str| -> Vec<&str> { rows.iter().map(|r| r[f].as_str().unwrap()).collect() };
        assert_eq!(field("kind"), ["hold", "release"]);
        assert_eq!(field("holder"), ["person", "person"]);
        assert_eq!(field("taxonomy"), ["requested", "requested"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_sources_release_leaves_a_persons_hold() {
        let dir = fresh("source_release");
        let hc = controller(&dir);
        assert!(hc.hold("a", Holder::Person, "mine").await.unwrap());
        assert!(hc.hold("a", Holder::Source, "its own").await.unwrap());

        assert!(hc.release("a", Holder::Source).await);
        assert_eq!(hc.held("seat:a"), holding(&[(Holder::Person, "mine")]));
        assert!(
            !hc.release("a", Holder::Source).await,
            "a holder with no hold releases nothing"
        );
        assert_eq!(hc.held("seat:a"), holding(&[(Holder::Person, "mine")]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_release_by_one_holder_leaves_anothers() {
        let dir = fresh("one_release");
        let hc = controller(&dir);
        assert!(hc.hold("a", Holder::Agent, "agent's").await.unwrap());
        assert!(hc.hold("a", Holder::Kernel, "kernel's").await.unwrap());
        assert!(hc.hold("b", Holder::Agent, "agent's on b").await.unwrap());

        assert!(hc.release("a", Holder::Agent).await);
        assert_eq!(hc.held("seat:a"), holding(&[(Holder::Kernel, "kernel's")]));
        assert_eq!(
            hc.held("seat:b"),
            holding(&[(Holder::Agent, "agent's on b")])
        );
        assert!(hc.release("a", Holder::Kernel).await);
        assert!(hc.held("seat:a").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_new_controller_on_the_dir_restores_its_holds() {
        let dir = fresh("holds_restored");
        {
            let first = controller(&dir);
            assert!(first.hold("a", Holder::Person, "mine").await.unwrap());
            assert!(first.hold("a", Holder::Agent, "the agent's").await.unwrap());
            assert!(first.hold("b", Holder::Source, "its own").await.unwrap());
            assert!(first.release("a", Holder::Agent).await);
        }
        let second = controller(&dir);
        let mut rx = second.changes();
        second.restore_holds(&[]);
        assert!(bumped(&mut rx));
        assert_eq!(second.held("seat:a"), holding(&[(Holder::Person, "mine")]));
        assert_eq!(
            second.held("seat:b"),
            holding(&[(Holder::Source, "its own")])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hold `holds.json` cannot show stands in memory, and its holder is told so; holding
    /// again writes the file once the directory takes it.
    #[tokio::test]
    async fn a_hold_the_file_cannot_show_answers_the_write_error() {
        let dir = fresh("hold_unwritten");
        // A directory where the file goes: the rename onto it fails.
        std::fs::create_dir_all(dir.join("holds.json")).unwrap();
        let hc = controller(&dir);
        assert!(hc.hold("a", Holder::Person, "stop").await.is_err());
        assert_eq!(hc.held("seat:a"), holding(&[(Holder::Person, "stop")]));
        assert!(
            hc.hold("a", Holder::Person, "stop").await.is_err(),
            "a repeat writes again"
        );

        std::fs::remove_dir(dir.join("holds.json")).unwrap();
        assert!(!hc.hold("a", Holder::Person, "stop").await.unwrap());
        let second = controller(&dir);
        second.restore_holds(&[]);
        assert_eq!(second.held("seat:a"), holding(&[(Holder::Person, "stop")]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A release `holds.json` cannot show lifts the hold in memory and leaves it in the file: the
    /// next controller on the directory holds the seat again.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_release_the_file_cannot_show_is_held_again_after_a_restart() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = fresh("release_unwritten");
        let hc = controller(&dir);
        hc.hold("a", Holder::Person, "stop").await.unwrap();
        let mode = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o555);
        // Root writes a read-only directory: nothing to show there.
        if std::fs::File::create(dir.join("probe")).is_ok() {
            mode(0o755);
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        assert!(hc.release("a", Holder::Person).await);
        assert!(hc.held("seat:a").is_empty());
        mode(0o755);

        let second = controller(&dir);
        second.restore_holds(&[]);
        assert_eq!(second.held("seat:a"), holding(&[(Holder::Person, "stop")]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A write that fails leaves no temp file behind it.
    #[test]
    fn a_failed_write_leaves_no_temp_file() {
        let dir = fresh("write_failed");
        std::fs::create_dir_all(dir.join("holds.json")).unwrap();
        assert!(write_whole(&dir, "holds.json", "{}").is_err());
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["holds.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unreadable_holds_file_holds_every_given_seat() {
        let seats = ["a".to_string(), "b".to_string()];
        let dir = fresh("holds_unreadable");
        let hc = controller(&dir);
        hc.restore_holds(&seats);
        assert!(hc.held("seat:a").is_empty(), "no holds file is no holds");

        // Unparsable twice (not JSON, an unknown holder), then unreadable (a directory).
        for body in [Some("{not json"), Some(r#"{"seat:a":{"robot":"r"}}"#), None] {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("holds.json");
            match body {
                Some(body) => std::fs::write(&file, body).unwrap(),
                None => std::fs::create_dir(&file).unwrap(),
            }
            let hc = controller(&dir);
            hc.restore_holds(&seats);
            for key in ["seat:a", "seat:b"] {
                let held = hc.held(key);
                assert_eq!(held.keys().collect::<Vec<_>>(), [&Holder::Kernel], "{key}");
                assert!(held[&Holder::Kernel].contains("holds.json"), "{held:?}");
            }
            assert!(
                hc.held("seat:c").is_empty(),
                "only the given seats are held"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// After an unreadable holds file, a seat first given later is held as Kernel for the
    /// same reason, once: a seat whose Kernel hold was released is not held again.
    #[tokio::test]
    async fn a_seat_given_after_an_unreadable_holds_file_is_held() {
        let dir = fresh("holds_unreadable_later");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("holds.json"), r#"{"seat:c":{"robot":"x"}}"#).unwrap();
        let hc = controller(&dir);
        hc.restore_holds(&["a".to_string()]);
        let reason = (hc.held("seat:a").remove(&Holder::Kernel)).expect("held as Kernel");
        assert!(hc.release("a", Holder::Kernel).await);
        let mut rx = hc.changes();
        rx.borrow_and_update();

        hc.hold_unrestored(&["a".to_string(), "c".to_string()]);
        assert!(bumped(&mut rx));
        assert_eq!(hc.held("seat:c"), holding(&[(Holder::Kernel, &reason)]));
        assert!(
            hc.held("seat:a").is_empty(),
            "a seat given once is not held again"
        );

        let readable = controller(&fresh("holds_absent_later"));
        readable.restore_holds(&["a".to_string()]);
        readable.hold_unrestored(&["c".to_string()]);
        assert!(
            readable.held("seat:c").is_empty(),
            "no holds file is no holds"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_unreadable_holds_files_bytes_survive_a_later_hold() {
        let dir = fresh("holds_kept_aside");
        std::fs::create_dir_all(&dir).unwrap();
        // An unknown holder makes the file unparsable; seat:c, held by a person, is no given seat.
        let bad = r#"{"seat:c":{"person":"mine"},"seat:a":{"robot":"x"}}"#;
        std::fs::write(dir.join("holds.json"), bad).unwrap();
        let hc = controller(&dir);
        hc.restore_holds(&["a".to_string()]);
        let reason = (hc.held("seat:a").remove(&Holder::Kernel)).expect("held as Kernel");

        assert!(hc.hold("b", Holder::Agent, "the agent's").await.unwrap());
        let kept: Vec<PathBuf> = (std::fs::read_dir(&dir).unwrap())
            .map(|e| e.unwrap().path())
            .filter(|p| {
                let name = p.file_name().unwrap().to_string_lossy();
                name.starts_with("holds.json.unreadable.")
            })
            .collect();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(std::fs::read_to_string(&kept[0]).unwrap(), bad);
        assert!(
            reason.contains(&kept[0].display().to_string()),
            "the Kernel hold names where the bytes are kept: {reason}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn bare_fill(execution_id: &str, quantity: i64) -> NewEvent {
        NewEvent::new(
            "5RH00000",
            "2026-07-06T14:30:00Z".parse().unwrap(),
            EventKind::LegFilled {
                intent_id: taji_brokerage::ids::mint("intent"),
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

    /// A cumulative states its whole average, so the growth is priced at what it
    /// cost over what is booked: the chain's fills always sum to the report's money.
    #[test]
    fn a_cumulative_increment_is_priced_at_what_the_growth_cost() {
        let d = rust_decimal::Decimal::new;
        let at = |execution_id: &str, quantity: i64, average: rust_decimal::Decimal| {
            let mut row = bare_fill(execution_id, quantity);
            if let EventKind::LegFilled { price, .. } = &mut row.kind {
                *price = average;
            }
            row
        };
        let grown = |on_file: &[&NewEvent], report: NewEvent| {
            let rows = cumulative_increments(&[report], &chains(&filed(on_file)));
            match &rows[..] {
                [row] => row.clone(),
                _ => panic!("one growth: {rows:?}"),
            }
        };
        let priced = |row: &NewEvent| match &row.kind {
            EventKind::LegFilled {
                quantity, price, ..
            } => (*quantity, *price),
            other => panic!("{other:?}"),
        };

        // 100 at 10.00, then 200 at an average of 10.50: the second 100 cost 11.00.
        let first = at("O", 100, d(1000, 2));
        let second = grown(&[&first], at("O", 200, d(1050, 2)));
        assert_eq!(priced(&second), (d(100, 0), d(1100, 2)));
        // Then 400 at 10.75: 4,300 less the 2,100 booked, over 200.
        let third = grown(&[&first, &second], at("O", 400, d(1075, 2)));
        assert_eq!(priced(&third), (d(200, 0), d(1100, 2)));

        // 4 at 10.10 over 1 at 10.00 is 30.40 / 3, half to even at twelve places.
        let one = at("O", 1, d(1000, 2));
        let rest = grown(&[&one], at("O", 4, d(1010, 2)));
        assert_eq!(priced(&rest), (d(3, 0), d(10_133_333_333_333, 12)));

        // 110 at 9.00 over 100 at 10.00 would cost the 10 less than nothing.
        let lowered = grown(&[&first], at("O", 110, d(900, 2)));
        assert_eq!(priced(&lowered), (d(10, 0), d(900, 2)));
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
