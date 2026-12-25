//! Per-account writer actor. One tokio task owns the whole money
//! path for its stream: mailbox -> gate -> journal(intent-before-wire) ->
//! dispatch -> the venue's answer. Single-writer-per-stream (BIGSERIAL ordering
//! invariant). A command replies on the venue's answer to its one request and
//! never polls: fills and terminals are the refresh pass's to book, and
//! [`StadiumHandle::submit`] and [`StadiumHandle::cancel_and_resolve`] wait on
//! the record for them.
//! Fallback (if actors prove heavy): one serialized writer behind this same
//! `StadiumHandle` API — callers cannot tell.
//!
//! # At most one command in flight
//!
//! [`StadiumHandle::batch`] allows **at most one COMMAND in flight per account, and within it at most one wire
//! call per intent**.
//!
//! Still serialized, per account:
//!
//! - the mailbox — one command at a time, processed to completion;
//! - within a batch, the PRE-WIRE phase of every op in submission order: the admission halt
//!   check, the gate with its per-source rate counter, the dedupe/replay guards, and the pre-wire append
//!   (`IntentReceived` / `ReplaceRequested` / `CancelRequested`);
//! - the reply barrier — every durability failure escalates to a halt BEFORE the command
//!   replies, so a later command already sees `halt.is_halted()`.
//!
//! Concurrent, and only this: the wire calls (POST / PATCH / DELETE) and their
//! post-wire appends, across DISTINCT intent ids within ONE batch. Each POST re-checks the
//! halt just before it is sent, so a halt latched while a later op is admitted withdraws
//! every submit not yet POSTed. A batch naming one intent
//! twice is refused whole before anything is journaled; across commands the mailbox
//! serializes exactly as before.

use crate::clock::Clock;
use crate::error::{JournalError, StadiumError};
use crate::event::{Event, EventKind, NewEvent, TerminalSource, TerminalState};
use crate::gate::{GateConfig, RateState, RejectReason, RiskGate};
use crate::halt::{HaltController, HaltScope, HaltTaxonomy};
use crate::journal::Journal;
use crate::projection::Projections;
use futures_util::future::join_all;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use taji_brokerage::InstrumentClass;
use taji_brokerage::amend::ReplaceRequest;
use taji_brokerage::execution::LegRole;
use taji_brokerage::intent::{ConstraintWord, Exec, Instrument, OrderIntent, OrderKind, Side};
use taji_brokerage::order::tighter;
use taji_brokerage::traits::{ExecutionOps, VENUE_CALL_WAIT};
use tokio::sync::{Notify, broadcast, mpsc, oneshot};

/// How long [`StadiumHandle::submit`] waits for a placed order's terminal in the record.
const PLACE_WAIT: std::time::Duration = std::time::Duration::from_secs(12);
/// How long [`StadiumHandle::cancel_and_resolve`] waits for the cancelled order's terminal.
const CANCEL_WAIT: std::time::Duration = std::time::Duration::from_secs(8);
/// How long [`StadiumHandle::pause`] waits: past the longest command, a write's wait for its
/// turn and the venue's for it, and the append of its answer.
const PAUSE_WAIT: std::time::Duration = std::time::Duration::from_secs(22);
const _: () = assert!(2 * VENUE_CALL_WAIT.as_millis() < PAUSE_WAIT.as_millis());

/// `call`, or past `ops`' [`ExecutionOps::write_wait`] the error a sent-but-unconfirmed write
/// gets: the actor runs one command at a time, so a venue that never answers would otherwise
/// hold every later command on the account, a cancel included.
async fn venue_call<T>(
    ops: &dyn ExecutionOps,
    call: impl Future<Output = Result<T, taji_brokerage::error::BrokerageError>>,
) -> Result<T, taji_brokerage::error::BrokerageError> {
    let wait = ops.write_wait();
    tokio::time::timeout(wait, call).await.unwrap_or_else(|_| {
        Err(taji_brokerage::error::BrokerageError::AckedUnconfirmed(
            format!(
                "{} did not answer in {} s; reconcile will settle it",
                ops.broker_id(),
                wait.as_secs()
            ),
        ))
    })
}

/// One account's two signals between its actor and its refresh loop.
#[derive(Clone)]
pub struct AccountSignals {
    /// Announced after every append to the account's record; a waiter re-reads on it.
    pub changed: broadcast::Sender<()>,
    /// Notified on every write's venue answer: run a refresh pass now.
    pub refresh: Arc<Notify>,
}

impl AccountSignals {
    #[must_use]
    pub fn new() -> Self {
        Self {
            changed: broadcast::channel(64).0,
            refresh: Arc::new(Notify::new()),
        }
    }
}

impl Default for AccountSignals {
    fn default() -> Self {
        Self::new()
    }
}

/// What `handle` did with an intent. The three variants say three DIFFERENT
/// things about the venue, and every caller that cares about whether an order
/// exists must tell them apart:
///
/// | Variant | Was a POST guaranteed to happen? | Does an order exist? | Durable record |
/// |---|---|---|---|
/// | `Accepted` | yes (or the intent short-circuited to a replay guard) | yes, until its terminal | `OrderAcked` |
/// | `Rejected` | **no** -- refused above `ops.place_order` | no | `IntentRejected` |
/// | `WireRejected` | **not always** -- see below | no | `OrderTerminated{Rejected, BrokerWire}` |
#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub enum SubmitOutcome {
    Accepted {
        intent_id: uuid::Uuid,
    },
    /// NO ORDER EXISTS -- the property every consumer reads this variant for.
    /// Nine of its eleven returns refuse BEFORE the wire: the admission halt
    /// check, the replay guard's already-`Rejected` terminal, the pending block's
    /// fold error and refusal, the risk gate, the intent append's ownership
    /// conflict and contradiction, and, atop `place_admitted`, the pre-dispatch
    /// halt re-check and the declaration guard (a constraint word or session the
    /// adapter does not declare). All nine sit above `ops.place_order`.
    ///
    /// The tenth is minted BELOW the POST: a `BrokerageError::RateLimited`
    /// (a venue's 429, after its adapter exhausted its own backoff). It earns
    /// this variant on the PROPERTY rather than on position -- the venue
    /// answered and created nothing, so the id is closed and a fresh submit is
    /// safe. It is deliberately NOT `WireRejected`: that variant's contract is a venue
    /// refusal OF THE ORDER, which a 429 never made.
    ///
    /// The eleventh is the other below-POST arm that earns this variant on the
    /// property: `BrokerageError::Unsupported`, an adapter refusing a shape it does not
    /// send before any wire call, or `BrokerageError::NotSent`, a connection
    /// that failed before the request was written, so no order exists on the
    /// same property.
    Rejected(RejectReason),
    /// `BrokerageError::OrderRejected` or `BrokerageError::Refused`,
    /// minted BELOW `ops.place_order`. TWO producers reach this SAME
    /// variant: (1) a real venue wire refusal -- the POST reached the venue and
    /// the venue refused it (`OrderRejected`); (2) a determinate 4xx the adapter
    /// surfaces as `Refused { status, body }`, the venue having NOT acted.
    /// Both are "structurally distinct from `Rejected`" in
    /// the same sense: minted BELOW the `ops.place_order` call site, not above
    /// it. Read
    /// [`RejectReason::VenueRefused`]'s doc for the full producer account.
    /// Either way it carries the same consequence for a seat's speculative
    /// book: no position exists, so anything booked at emit time must be
    /// unwound.
    ///
    /// Answered `Accepted`, the dispatch seam would route a venue refusal to
    /// `on_submit_accepted`, which a seat may implement LOG-ONLY. A
    /// speculatively-booked mirror row would then survive an order that did not
    /// exist, and the next bar's safety net could emit a REAL flatten against a
    /// FLAT account -- opening a naked opposite-side position.
    ///
    /// The reason carried here is always
    /// [`RejectReason::VenueRefused`]; read that variant's doc for the
    /// precondition this routing depends on -- "no order exists", not
    /// "the venue answered".
    WireRejected {
        intent_id: uuid::Uuid,
        reason: RejectReason,
    },
}

/// The outcome of `cancel_and_resolve`. Every `Ok` but `Unresolved` and
/// `Refused` implies the corresponding terminal (and its fills) is DURABLY JOURNALED
/// before the caller observes the reply — the walk's synchronization barrier
/// ("journaled wire-confirmed terminal before rung N+1" is a property of the
/// command, not caller politeness).
#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub enum CancelOutcome {
    /// Wire-confirmed `Canceled` terminal JOURNALED before this reply.
    Canceled,
    /// The cancel raced a fill and lost: fills + `Filled` terminal JOURNALED,
    /// or, on a protected entry, the entry's fill journaled after the cancel
    /// with its exits resting; the group's terminal is then the pass's.
    FilledInstead,
    /// A protected entry whose entry filled: the venue took the cancel of its
    /// exits. Nothing beyond `CancelRequested` was journaled; the next pass
    /// writes the group's terminal (`Filled`, the parent's state) once every
    /// child is terminal, and an exit that filled instead is reconcile's.
    ExitsWithdrawn,
    /// The order was already terminal in the local fold (idempotent replay, no
    /// wire call) or reached a non-`Canceled`/non-`Filled` terminal during
    /// resolve (`Rejected`/`Expired`) — journaled either way.
    AlreadyTerminal(TerminalState),
    /// No terminal in the record within the cancel's wait. The order may be
    /// live. Caller MUST abort to reconcile. Nothing beyond the
    /// `CancelRequested` row was journaled by the cancel. `reason` says whether
    /// the cancel itself errored, and whether that row could not be saved.
    Unresolved { reason: String },
    /// The venue did not take the cancel (a 429, or it was never sent): the
    /// order works as before. Nothing beyond `CancelRequested` was journaled.
    Refused { reason: String },
}

/// The outcome of [`StadiumHandle::replace_and_resolve`], mirroring
/// [`CancelOutcome`]: every non-`Unresolved` `Ok` implies the row that states it
/// is DURABLY JOURNALED before the caller observes the reply.
#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub enum ReplaceOutcome {
    /// `OrderReplaced` JOURNALED before this reply (the barrier). The new
    /// order's fills and terminal are the refresh pass's to journal.
    Replaced { new_order_id: String },
    /// The order was already terminal in the local fold (idempotent replay, no
    /// wire call).
    ///
    /// For a bracket, only a NON-fill terminal on the parent counts as the group
    /// being done; a leg ask past a filled entry is admitted (see
    /// [`EventKind::OrderTerminated`]).
    AlreadyTerminal(TerminalState),
    /// Not replaced: the ADMISSION HALT CHECK, or a seat's own row, refused a
    /// non-tightening amend ABOVE the wire, the adapter refused the ask before sending it
    /// (`Unsupported`, `NotSent`), or the venue DETERMINATELY refused its new
    /// terms (`Refused`, a 4xx), which an order placed anew would meet too. The
    /// venue order rests at its old terms -- strictly the pre-request state,
    /// which is safe.
    NotReplaced { reason: String },
    /// The venue or the adapter cannot move it in place, by its shape or its
    /// state (`NotInPlace`): it did not act, so the old order rests at its OLD
    /// terms and a degraded cancel-then-place is not a second wire action on
    /// an ambiguous first one.
    ///
    /// The case that earns it a name: a venue cannot replace an order in status
    /// `accepted`, and `accepted` is where an order sits outside regular hours
    /// -- received, not yet routed. So native replace is unavailable by SESSION,
    /// while `supports_replace` is declared per venue and is timeless.
    NotReplaceable { detail: String },
    /// Outcome UNKNOWN: the PATCH errored other than by a determinate refusal,
    /// so the venue may have moved. Nothing beyond the `ReplaceRequested` row
    /// was journaled; the caller MUST abort to reconcile, and the next pass
    /// resolves it.
    Unresolved { reason: String },
}

/// What one op of a [`StadiumHandle::batch`] asks for.
///
/// `Submit` answers at the venue's ack, as `submit_working` does; a `Cancel` waits on the
/// record for its terminal, as `cancel_and_resolve` does.
#[derive(Debug)]
pub enum BatchOp {
    /// Boxed for the same reason `Command::Submit`'s intent is: without it every
    /// `Cancel` op in the vector would ride an `OrderIntent`-sized slot.
    Submit(Box<OrderIntent>),
    Replace {
        intent_id: uuid::Uuid,
        req: ReplaceRequest,
        reason: String,
    },
    Cancel {
        intent_id: uuid::Uuid,
        reason: String,
    },
}

impl BatchOp {
    /// The intent this op addresses. Two ops answering the same id refuse the whole batch.
    fn intent_id(&self) -> uuid::Uuid {
        match self {
            BatchOp::Submit(intent) => intent.intent_id,
            BatchOp::Replace { intent_id, .. } | BatchOp::Cancel { intent_id, .. } => *intent_id,
        }
    }
}

/// One op's answer, in the op's own vocabulary. Returned in SUBMISSION ORDER, one per op,
/// so a caller correlates by index without the batch carrying ids back.
#[derive(Debug)]
pub enum BatchOutcome {
    Submitted(Result<SubmitOutcome, StadiumError>),
    Replaced(Result<ReplaceOutcome, StadiumError>),
    Cancelled(Result<CancelOutcome, StadiumError>),
}

/// What the actor's cancel did: answered without the venue, or sent to it.
enum CancelReply {
    Decided(CancelOutcome),
    /// The DELETE reached the adapter; `Err` carries what it errored with. The
    /// outcome is the record's to say.
    Sent(Result<(), String>),
}

/// One batch op's answer as the actor gives it, before a sent cancel waits on the record.
enum OpReply {
    Submitted(Result<SubmitOutcome, StadiumError>),
    Replaced(Result<ReplaceOutcome, StadiumError>),
    Cancelled(uuid::Uuid, Result<CancelReply, StadiumError>),
}

impl OpReply {
    /// The error this answer carries, if any -- the batch's escalation hook.
    fn err(&self) -> Option<&StadiumError> {
        match self {
            OpReply::Submitted(r) => r.as_ref().err(),
            OpReply::Replaced(r) => r.as_ref().err(),
            OpReply::Cancelled(_, r) => r.as_ref().err(),
        }
    }
}

/// An op that cleared its pre-wire half and is waiting for the concurrent phase, or one
/// already answered above the wire.
enum PendingOp {
    Done(OpReply),
    Submit {
        intent: Box<OrderIntent>,
        now: jiff::Timestamp,
    },
    Replace {
        intent_id: uuid::Uuid,
        current: crate::event::CurrentOrder,
        entry_filled: bool,
        basis: usize,
        req: ReplaceRequest,
    },
    Cancel {
        intent_id: uuid::Uuid,
        order_id: String,
        exits: bool,
        unsaved: Option<String>,
    },
}

/// One op's wire half, boxed so the three op shapes join into ONE `join_all`.
/// The `usize` is the op's index, which is what puts the answers back in
/// submission order.
type BatchWire<'a> = Pin<Box<dyn Future<Output = (usize, OpReply)> + Send + 'a>>;

/// What a submit's pre-wire half decided: place, or answer without a wire call.
enum SubmitAdmission {
    Placeable {
        intent: Box<OrderIntent>,
        now: jiff::Timestamp,
    },
    Decided(SubmitOutcome),
}

/// What a cancel's pre-wire half decided. `Requested` means `CancelRequested` is durable.
enum CancelAdmission {
    Requested {
        order_id: String,
        /// A protected entry whose entry filled: withdraw its exits.
        exits: bool,
        /// Why the record does not hold the `CancelRequested` row.
        unsaved: Option<String>,
    },
    Decided(CancelOutcome),
}

/// What a replace's pre-wire half decided. `Requested` means `ReplaceRequested` is durable.
enum ReplaceAdmission {
    Requested {
        current: crate::event::CurrentOrder,
        entry_filled: bool,
        /// The request row's `basis`, which its `OrderReplaced` carries.
        basis: usize,
    },
    Decided(ReplaceOutcome),
}

/// The per-account mailbox message. `StadiumHandle` is the only public
/// surface; the enum is private to `actor.rs`. Every handler runs inside the SAME
/// sequential per-account task, so two COMMANDS can never interleave mid-wire for one
/// account. `Batch` is the one command whose OWN ops release concurrency, and only below
/// their pre-wire appends -- this module's doc states the invariant in full.
enum Command {
    Submit {
        /// Boxed so the mailbox message is not sized by the largest `OrderKind`
        /// (`clippy::large_enum_variant`): `Cancel` is ~48 bytes and every one of
        /// them would otherwise ride an `OrderIntent`-sized slot.
        intent: Box<OrderIntent>,
        /// The outcome, and whether this submit's own POST was acked.
        reply: oneshot::Sender<Result<(SubmitOutcome, bool), StadiumError>>,
    },
    Cancel {
        intent_id: uuid::Uuid,
        reason: String,
        /// Whether the cancel leaves though the record cannot take it.
        unsaved: bool,
        reply: oneshot::Sender<Result<CancelReply, StadiumError>>,
    },
    Replace {
        intent_id: uuid::Uuid,
        req: ReplaceRequest,
        reason: String,
        /// The seat asking, when a seat asks ([`StadiumHandle::replace_as_seat`]).
        seat: Option<String>,
        reply: oneshot::Sender<Result<ReplaceOutcome, StadiumError>>,
    },
    Batch {
        ops: Vec<BatchOp>,
        reply: oneshot::Sender<Result<Vec<OpReply>, StadiumError>>,
    },
    Gate {
        cfg: GateConfig,
        reply: oneshot::Sender<()>,
    },
}

/// One reserved place in an account's mailbox ([`StadiumHandle::reserve`]).
/// Its command is in the mailbox when `cancel` or `replace` returns; the
/// future they return only waits for the answer.
pub struct Slot<'a> {
    handle: &'a StadiumHandle,
    permit: mpsc::Permit<'a, Command>,
}

impl<'a> Slot<'a> {
    /// [`StadiumHandle::cancel_and_resolve`], sent now.
    pub fn cancel(
        self,
        intent_id: uuid::Uuid,
        reason: impl Into<String>,
    ) -> impl Future<Output = Result<CancelOutcome, StadiumError>> {
        self.send_cancel(intent_id, reason.into(), true)
    }

    fn send_cancel(
        self,
        intent_id: uuid::Uuid,
        reason: String,
        unsaved: bool,
    ) -> impl Future<Output = Result<CancelOutcome, StadiumError>> {
        let (reply, rx) = oneshot::channel();
        self.permit.send(Command::Cancel {
            intent_id,
            reason,
            unsaved,
            reply,
        });
        let handle = self.handle;
        async move {
            let sent = rx
                .await
                .map_err(|_| StadiumError::Brokerage("actor dropped reply".into()))??;
            handle.resolve_cancel(intent_id, sent).await
        }
    }

    /// [`StadiumHandle::replace_and_resolve`], sent now.
    pub fn replace(
        self,
        intent_id: uuid::Uuid,
        req: ReplaceRequest,
        reason: impl Into<String>,
    ) -> impl Future<Output = Result<ReplaceOutcome, StadiumError>> {
        self.send_replace(intent_id, req, reason.into(), None)
    }

    fn send_replace(
        self,
        intent_id: uuid::Uuid,
        req: ReplaceRequest,
        reason: String,
        seat: Option<String>,
    ) -> impl Future<Output = Result<ReplaceOutcome, StadiumError>> {
        let (reply, rx) = oneshot::channel();
        self.permit.send(Command::Replace {
            intent_id,
            req,
            reason,
            seat,
            reply,
        });
        async move {
            rx.await
                .map_err(|_| StadiumError::Brokerage("actor dropped reply".into()))?
        }
    }
}

#[derive(Clone)]
pub struct StadiumHandle {
    tx: mpsc::Sender<Command>,
    account: String,
    journal: Arc<dyn Journal>,
    changed: broadcast::Sender<()>,
    /// Held by the actor through each command, and by [`Self::pause`].
    running: Arc<tokio::sync::Mutex<()>>,
}

impl StadiumHandle {
    /// Submit, then wait up to 12 s for the order's terminal in the record. The
    /// outcome is the venue's answer either way: an order with no terminal by
    /// then is left open for the refresh pass. An equity auction order (Moc/Moo)
    /// cannot be terminal before its cross, so it answers at its ack.
    pub async fn submit(&self, intent: OrderIntent) -> Result<SubmitOutcome, StadiumError> {
        let auction = intent.kind.class() == taji_brokerage::InstrumentClass::Equity
            && matches!(intent.kind.entry(), Some(Exec::Moc | Exec::Moo));
        let intent_id = intent.intent_id;
        let (outcome, acked) = self.send_submit(intent).await?;
        if acked && !auction {
            self.await_terminal(intent_id, PLACE_WAIT).await?;
        }
        Ok(outcome)
    }

    /// Submit and reply at the venue's answer, the order left working.
    pub async fn submit_working(&self, intent: OrderIntent) -> Result<SubmitOutcome, StadiumError> {
        Ok(self.send_submit(intent).await?.0)
    }

    async fn send_submit(
        &self,
        intent: OrderIntent,
    ) -> Result<(SubmitOutcome, bool), StadiumError> {
        let (reply, rx) = oneshot::channel();
        let intent_id = intent.intent_id;
        let sent = self
            .tx
            .send(Command::Submit {
                intent: Box::new(intent),
                reply,
            })
            .await;
        if sent.is_err() {
            // This submit reached no task, but an earlier one of its id may have.
            return Err(match self.journal.intent_stream(intent_id).await {
                Ok(None) => StadiumError::NeverSent,
                _ => StadiumError::Brokerage("actor mailbox closed".into()),
            });
        }
        rx.await
            .map_err(|_| StadiumError::Brokerage("actor dropped reply".into()))?
    }

    /// Cancel the order for `intent_id`, then wait up to 8 s for its terminal
    /// in the record: the reply is the walk's synchronization barrier. `reason`
    /// is forensic (journaled on the `CancelRequested` row). A cancel the
    /// record cannot take still leaves, answered at once and so said.
    pub async fn cancel_and_resolve(
        &self,
        intent_id: uuid::Uuid,
        reason: impl Into<String>,
    ) -> Result<CancelOutcome, StadiumError> {
        self.reserve().await?.cancel(intent_id, reason).await
    }

    /// [`Self::cancel_and_resolve`] on the way to another order: one the record
    /// cannot take is an `Err` and stays unsent, since the other could not
    /// leave either and the position would lose its exit.
    pub async fn cancel_if_saved(
        &self,
        intent_id: uuid::Uuid,
        reason: impl Into<String>,
    ) -> Result<CancelOutcome, StadiumError> {
        (self.reserve().await?)
            .send_cancel(intent_id, reason.into(), false)
            .await
    }

    /// A place in the mailbox, for a caller that decides under its own lock
    /// whether a command goes at all: [`Slot`]'s send takes no await, so
    /// nothing can end the caller between its check and the send.
    pub async fn reserve(&self) -> Result<Slot<'_>, StadiumError> {
        let permit = self
            .tx
            .reserve()
            .await
            .map_err(|_| StadiumError::Brokerage("actor mailbox closed".into()))?;
        Ok(Slot {
            handle: self,
            permit,
        })
    }

    async fn resolve_cancel(
        &self,
        intent_id: uuid::Uuid,
        reply: CancelReply,
    ) -> Result<CancelOutcome, StadiumError> {
        let post = match reply {
            CancelReply::Decided(outcome) => return Ok(outcome),
            CancelReply::Sent(post) => post,
        };
        // A protected entry's fill (only those carry `Entry`) journaled after
        // the cancel is the race lost: its exits rest, and the group's terminal
        // is the pass's once they end.
        let settled = |events: &[Event]| {
            terminal_in(events, intent_id).or_else(|| {
                let asked = events.iter().rposition(|e| {
                    matches!(&e.kind, EventKind::CancelRequested { intent_id: i, .. } if *i == intent_id)
                })?;
                events[asked..]
                    .iter()
                    .any(|e| {
                        matches!(&e.kind, EventKind::LegFilled { intent_id: i, role: Some(LegRole::Entry), .. } if *i == intent_id)
                    })
                    .then_some(TerminalState::Filled)
            })
        };
        Ok(match self.await_record(Some(CANCEL_WAIT), settled).await? {
            Some(TerminalState::Canceled) => CancelOutcome::Canceled,
            Some(TerminalState::Filled) => CancelOutcome::FilledInstead,
            // The venue is DONE with the order, so the cancel had nothing left to
            // cancel. A terminal partial is NOT `FilledInstead`: a caller unwinding
            // on that would unwind the wrong quantity.
            Some(
                state @ (TerminalState::Rejected
                | TerminalState::Expired
                | TerminalState::PartiallyFilled),
            ) => CancelOutcome::AlreadyTerminal(state),
            Some(TerminalState::Unknown) => CancelOutcome::Unresolved {
                reason: "the record holds an Unknown terminal".into(),
            },
            None => CancelOutcome::Unresolved {
                reason: match post {
                    Err(e) => format!(
                        "the cancel request errored: {e}; the venue's record shows no final state"
                    ),
                    Ok(()) => {
                        "the venue has the request; its record shows no final state yet".into()
                    }
                },
            },
        })
    }

    /// The terminal the record holds for `intent_id`, waiting up to `wait` for
    /// one.
    async fn await_terminal(
        &self,
        intent_id: uuid::Uuid,
        wait: std::time::Duration,
    ) -> Result<Option<TerminalState>, StadiumError> {
        self.await_record(Some(wait), |events| terminal_in(events, intent_id))
            .await
    }

    /// Wait out the command the actor is running, then hold the actor before
    /// its next one until the guard drops; `None` when that command outlasts
    /// [`PAUSE_WAIT`].
    pub async fn pause(&self) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        tokio::time::timeout(PAUSE_WAIT, self.running.clone().lock_owned())
            .await
            .ok()
    }

    /// What the record holds for `id`: its intent, or a refusal before the wire, or nothing.
    pub async fn filed(&self, id: uuid::Uuid) -> Result<Option<Filed>, StadiumError> {
        Ok(filed_in(
            &self.journal.events_since(&self.account, None).await?,
            id,
        ))
    }

    /// Waits, with no deadline, until [`Self::filed`] is `Some`, and answers it: the intent
    /// is journaled (or refused) while the venue call is still to come.
    pub async fn await_filed(&self, id: uuid::Uuid) -> Result<Filed, StadiumError> {
        self.await_record(None, |events| filed_in(events, id))
            .await?
            .ok_or_else(|| StadiumError::Brokerage("journal feed closed".into()))
    }

    /// What `read` finds in the record, waiting up to `wait` for it (for ever when `None`).
    /// Subscribed before the first read, so a row booked in between still
    /// wakes it; a lagged wake re-reads rather than failing.
    async fn await_record<T>(
        &self,
        wait: Option<std::time::Duration>,
        read: impl Fn(&[Event]) -> Option<T>,
    ) -> Result<Option<T>, StadiumError> {
        let mut rx = self.changed.subscribe();
        let deadline = wait.map(|w| tokio::time::Instant::now() + w);
        loop {
            let events = self.journal.events_since(&self.account, None).await?;
            if let Some(found) = read(&events) {
                return Ok(Some(found));
            }
            let woke = match deadline {
                Some(at) => match tokio::time::timeout_at(at, rx.recv()).await {
                    Ok(woke) => woke,
                    Err(_) => return Ok(None),
                },
                None => rx.recv().await,
            };
            if matches!(woke, Err(broadcast::error::RecvError::Closed)) {
                return Ok(None);
            }
        }
    }

    /// Re-price the working order for `intent_id` -- or one protective child of
    /// its venue-minted group (`req.leg`). The reply comes on the venue's answer
    /// to the PATCH, after `OrderReplaced` is JOURNALED, so it is a
    /// synchronization barrier as the cancel's is; the old order's terminal is
    /// the next pass's.
    ///
    /// A replace is the SAME intent re-ordered at the venue: `intent_id` does
    /// not change, and no second intent is minted. `reason` is forensic
    /// (journaled on the `ReplaceRequested` row).
    pub async fn replace_and_resolve(
        &self,
        intent_id: uuid::Uuid,
        req: ReplaceRequest,
        reason: impl Into<String>,
    ) -> Result<ReplaceOutcome, StadiumError> {
        self.reserve().await?.replace(intent_id, req, reason).await
    }

    /// [`Self::replace_and_resolve`] asked by `seat` of its own order, judged by the gate
    /// ([`RiskGate::evaluate_replace`]) before anything is journaled.
    pub async fn replace_as_seat(
        &self,
        seat: &str,
        intent_id: uuid::Uuid,
        req: ReplaceRequest,
        reason: impl Into<String>,
    ) -> Result<ReplaceOutcome, StadiumError> {
        (self.reserve().await?)
            .send_replace(intent_id, req, reason.into(), Some(seat.to_string()))
            .await
    }

    /// Run `ops` as ONE command: their pre-wire halves serially in submission order, then
    /// their wire calls concurrently. See this module's doc for exactly what that gives up
    /// and what it keeps.
    ///
    /// The whole batch is refused, with nothing journaled, if two ops name the same intent.
    /// `Err` at the batch level means no op ran; `Ok` carries one outcome per op, in order,
    /// each with its own `Result`.
    pub async fn batch(&self, ops: Vec<BatchOp>) -> Result<Vec<BatchOutcome>, StadiumError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Batch { ops, reply })
            .await
            .map_err(|_| StadiumError::Brokerage("actor mailbox closed".into()))?;
        let replies = rx
            .await
            .map_err(|_| StadiumError::Brokerage("actor dropped reply".into()))??;
        Ok(join_all(replies.into_iter().map(|reply| async move {
            match reply {
                OpReply::Submitted(r) => BatchOutcome::Submitted(r),
                OpReply::Replaced(r) => BatchOutcome::Replaced(r),
                OpReply::Cancelled(intent_id, r) => BatchOutcome::Cancelled(match r {
                    Ok(sent) => self.resolve_cancel(intent_id, sent).await,
                    Err(e) => Err(e),
                }),
            }
        }))
        .await)
    }

    /// Replace the account's gate rows. The swap is a command like the rest: every command
    /// queued before it is judged by the old rows, and each source keeps its rate window.
    /// Returns once the actor has swapped. The rows are taken as given: what bounds a row,
    /// and what else keeps a copy of it, is the caller's, so one owner alone calls this.
    pub async fn set_gate(&self, cfg: GateConfig) -> Result<(), StadiumError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Gate { cfg, reply })
            .await
            .map_err(|_| StadiumError::Brokerage("actor mailbox closed".into()))?;
        rx.await
            .map_err(|_| StadiumError::Brokerage("actor dropped reply".into()))
    }
}

/// The terminal on file for `intent_id`, if any.
fn terminal_in(events: &[Event], intent_id: uuid::Uuid) -> Option<TerminalState> {
    events.iter().find_map(|e| match &e.kind {
        EventKind::OrderTerminated {
            intent_id: i,
            state,
            ..
        } if *i == intent_id => Some(*state),
        _ => None,
    })
}

/// What the record holds for an intent id: [`Filed::Received`] once `IntentReceived` is
/// journaled (a gate refusal follows it), else [`Filed::Rejected`] for an `IntentRejected`
/// alone, a refusal before the wire.
#[derive(Debug, Clone, PartialEq)]
pub enum Filed {
    Received(Box<OrderIntent>),
    Rejected,
}

fn filed_in(events: &[Event], id: uuid::Uuid) -> Option<Filed> {
    let received = events.iter().find_map(|e| match &e.kind {
        EventKind::IntentReceived { intent } if intent.intent_id == id => {
            Some(Filed::Received(Box::new(intent.clone())))
        }
        _ => None,
    });
    received.or_else(|| {
        events
            .iter()
            .any(|e| matches!(&e.kind, EventKind::IntentRejected { intent_id, .. } if *intent_id == id))
            .then_some(Filed::Rejected)
    })
}

/// What `intent` asks that `ops` does not declare for its class, named: a
/// constraint word, or a session off `Regular` (every declaration's floor).
/// `place_admitted` asks it before every POST, so every path — the router, a
/// named row, a seat — crosses this one guard.
fn undeclared(account: &str, ops: &dyn ExecutionOps, intent: &OrderIntent) -> Option<String> {
    let matrix = ops.capabilities();
    let orders = &matrix.get(intent.kind.class()).orders;
    let missing: Vec<&str> = orders
        .missing(&intent.kind)
        .into_iter()
        .map(ConstraintWord::wire)
        .collect();
    if !missing.is_empty() {
        return Some(format!("{account} does not hold {}", missing.join(", ")));
    }
    let session = intent.kind.session();
    (!session.is_regular() && !orders.sessions.contains(session))
        .then(|| format!("{account} does not hold the {} session", session.wire()))
}

/// The [`HaltTaxonomy::Requested`] refusal of a held seat's own order. A hold binds
/// `OrderSource::Seat` alone: its exits, a person's, an agent's and a flatten's orders pass it.
fn held_seat<J: Journal>(
    halt: &HaltController<J>,
    source: &taji_brokerage::intent::OrderSource,
) -> Option<(HaltScope, HaltTaxonomy)> {
    let taji_brokerage::intent::OrderSource::Seat(_) = source else {
        return None;
    };
    let key = crate::projection::source_key(source);
    (!halt.held(&key).is_empty()).then_some((HaltScope::Source(key), HaltTaxonomy::Requested))
}

/// An equity `Moc`/`Moo`/`Loc`/`Loo` in its auction's dead window, refused on every venue
/// as the backtest refuses it.
fn past_cutoff(intent: &OrderIntent, now: jiff::Timestamp) -> Option<RejectReason> {
    use crate::auction::{AuctionAssignment, AuctionSide, assign_auction};
    if intent.kind.class() != InstrumentClass::Equity {
        return None;
    }
    let side = match intent.kind.entry()? {
        Exec::Moc | Exec::Loc(_) => AuctionSide::Close,
        Exec::Moo | Exec::Loo(_) => AuctionSide::Open,
        _ => return None,
    };
    match assign_auction(side, now) {
        AuctionAssignment::Refused { reason } => Some(RejectReason::Cutoff { detail: reason }),
        AuctionAssignment::At(_) => None,
    }
}

pub struct AccountActor;

impl AccountActor {
    #[allow(clippy::too_many_arguments)] // 27 callers, each argument one seam of the account's run.
    pub fn spawn<J>(
        account: &str,
        journal: Arc<J>,
        gate: RiskGate,
        ops: Arc<dyn ExecutionOps>,
        token: &str,
        clock: Clock,
        halt: Arc<HaltController<J>>,
        signals: AccountSignals,
    ) -> StadiumHandle
    where
        J: Journal + 'static,
    {
        let (tx, mut rx) = mpsc::channel::<Command>(256);
        let (account, token) = (account.to_string(), token.to_string());
        let running = Arc::new(tokio::sync::Mutex::new(()));
        let handle = StadiumHandle {
            tx,
            account: account.clone(),
            journal: journal.clone(),
            changed: signals.changed.clone(),
            running: running.clone(),
        };
        let refresh = signals.refresh;
        // Supervise the mailbox task so a silent panic fails CLOSED immediately
        // rather than LAZILY on the next caller `tx.send` hitting the closed
        // channel. Clone the halt controller + account label for the supervisor
        // BEFORE the actor future moves them. Scoped narrowly to the
        // actor-death mode; see `HaltTaxonomy::ActorTaskDied`.
        let halt_sup = Arc::clone(&halt);
        let account_sup = account.clone();
        let actor_task = tokio::spawn(async move {
            let mut gate = gate;
            let mut rate = RateState::default();
            // One mailbox, one task, commands processed to completion:
            // two COMMANDS can never be mid-wire concurrently for this account,
            // and a `Batch`'s own ops release concurrency only below their
            // pre-wire appends (module doc). Each command escalates a durability
            // failure BEFORE replying, so the reply is a synchronization barrier
            // (a later command already sees `halt.is_halted()`).
            while let Some(cmd) = rx.recv().await {
                let _running = running.lock().await;
                // Whatever the venue answered (an ack, a refusal, a cancel sent), the record learns the rest
                // from a pass, asked for before the reply so a caller that reads after its answer finds it due.
                match cmd {
                    Command::Submit { intent, reply } => {
                        let res = Self::handle(
                            &account, &journal, &gate, &ops, &token, &mut rate, *intent, &clock,
                            &halt,
                        )
                        .await;
                        if let Err(ref e) = res {
                            Self::escalate_durability_failure(&halt, e).await;
                        }
                        refresh.notify_one();
                        let _ = reply.send(res);
                    }
                    Command::Cancel {
                        intent_id,
                        reason,
                        unsaved,
                        reply,
                    } => {
                        let res = Self::handle_cancel(
                            &account, &journal, &ops, &token, intent_id, reason, unsaved, &clock,
                            &halt,
                        )
                        .await;
                        if let Err(ref e) = res {
                            Self::escalate_durability_failure(&halt, e).await;
                        }
                        refresh.notify_one();
                        let _ = reply.send(res);
                    }
                    Command::Replace {
                        intent_id,
                        req,
                        reason,
                        seat,
                        reply,
                    } => {
                        let seat = seat.as_deref().map(|seat| (seat, &gate));
                        let res = Self::handle_replace(
                            &account, &journal, &ops, &token, intent_id, &req, reason, &clock,
                            &halt, seat,
                        )
                        .await;
                        if let Err(ref e) = res {
                            Self::escalate_durability_failure(&halt, e).await;
                        }
                        refresh.notify_one();
                        let _ = reply.send(res);
                    }
                    Command::Batch { ops: batch, reply } => {
                        // Per-op errors are escalated inside `handle_batch`, at the moment
                        // each is recorded; this arm covers the batch-level refusal only.
                        let res = Self::handle_batch(
                            &account, &journal, &gate, &ops, &token, &mut rate, batch, &clock,
                            &halt,
                        )
                        .await;
                        if let Err(ref e) = res {
                            Self::escalate_durability_failure(&halt, e).await;
                        }
                        refresh.notify_one();
                        let _ = reply.send(res);
                    }
                    Command::Gate { cfg, reply } => {
                        gate = RiskGate::new(cfg);
                        let _ = reply.send(());
                    }
                }
            }
        });
        // Spawn-side supervisor (closes the discarded-`JoinHandle` gap): a
        // `JoinError` means the actor task panicked or was canceled -- its mailbox
        // is gone, so no order/cancel can ever be processed for this account.
        // Fail closed: latch a Global halt + page the instant it dies, instead of
        // waiting for the next caller to discover the dead channel. `Global` on
        // PROCESS-INTEGRITY grounds and not because the process happens to carry
        // one seat -- see `HaltTaxonomy::ActorTaskDied`, whose doc gives the
        // reasoning. A
        // clean `Ok(())` exit means all senders dropped -- ASSUMED to be an
        // intended shutdown (the caller holds the handles until teardown), so no
        // halt. Audit-if-it-ever-fires: an ownership bug that dropped one
        // account's senders mid-run would exit `Ok(())` and stop that account
        // silently; this supervisor covers panics only.
        tokio::spawn(async move {
            if let Err(join_err) = actor_task.await {
                halt_sup
                    .halt(
                        HaltScope::Global,
                        HaltTaxonomy::ActorTaskDied,
                        &format!(
                            "account {account_sup}: execution actor task terminated unexpectedly ({join_err})"
                        ),
                    )
                    .await;
            }
        });
        handle
    }

    /// Loop escalation, shared by the submit and cancel arms: a journal-down
    /// error is a durability failure -> escalate to a Global halt BEFORE the
    /// reply is sent.
    ///
    /// The scope is `Global`, on grounds that name the OBJECT rather than the
    /// deployment: every account folds through one journal handle, so its failure
    /// says nothing about which book is unsafe and everything about this
    /// process's ability to keep an honest record of any of them. See
    /// `HaltTaxonomy::JournalUnavailable`. `Brokerage(_)` is NOT a durability
    /// failure (a rejected/failed broker POST is already journaled as a terminal;
    /// an ack-time refId mismatch or a network `Brokerage` leaves the order open
    /// for reconcile), so it does not halt. `Config(_)` is
    /// a boot-time-only error the money path never produces. Nor does a drained journal halt:
    /// its owner is being replaced, and the next one replays what it holds.
    async fn escalate_durability_failure<J: Journal>(halt: &HaltController<J>, err: &StadiumError) {
        match err {
            StadiumError::Journal(JournalError::Drained) => {}
            StadiumError::Journal(_) => {
                halt.halt(
                    HaltScope::Global,
                    HaltTaxonomy::JournalUnavailable,
                    &err.to_string(),
                )
                .await;
            }
            // `AmbiguousSubmit` joins the non-halt arm deliberately: it is a statement about
            // ONE intent, not about the account, the journal or the actor. Halting here would
            // block every LATER intent of the same decision at admission -- for an OPG flatten
            // that means the tail names ride unmanaged, which is a bigger exposure than the one
            // leg whose fate is unknown (scope the auto-action to the failure mode).
            StadiumError::Brokerage(_)
            | StadiumError::NeverSent
            | StadiumError::RateLimited { .. }
            | StadiumError::Config(_)
            | StadiumError::AmbiguousSubmit { .. } => {}
        }
    }

    /// `Some(reason)` when a seat's (or an exit for a seat's) `intent` opens on an instrument with
    /// an open break, else any source's on one an unconfirmed place of ours may hold
    /// (`unconfirmed`, [`unconfirmed`]'s). A break never refuses a person's or an agent's order. Pure.
    ///
    /// A multi-leg close is judged on its Close stamps, not `reduce_only_close`: that predicate's
    /// clause K refuses every multi-leg intent because a HALT must not trust the stamp, while this
    /// block is not a halt and must not strand a stop walk on a leg Pending for one poll after its
    /// own fill. The gate's rule 5 still governs all-Close structures on the same stamp.
    ///
    /// A single order with the side of an unconfirmed one on its instrument is refused before
    /// those skips: the reduce-only and close sizing count only acked orders, so a second close
    /// behind an unconfirmed one would fit the position and both could fill past it.
    fn pending_block(
        account: &str,
        skey: &str,
        intent: &OrderIntent,
        proj: &Projections,
        open: &BTreeMap<String, crate::discrepancy::OpenBreak>,
        unconfirmed: &BTreeMap<String, Vec<(uuid::Uuid, Option<Side>)>>,
    ) -> Option<RejectReason> {
        if is_held_for_break(&intent.source)
            && let Some(key) = Self::blocked_key(account, skey, intent, proj, open)
        {
            return Some(RejectReason::InstrumentPending {
                break_id: open[&key].current.break_id,
                instrument: key,
            });
        }
        if let OrderKind::Order {
            instrument, side, ..
        } = &intent.kind
        {
            let key = instrument.id();
            if let Some((intent_id, _)) = unconfirmed
                .get(&key)
                .and_then(|held| held.iter().find(|(_, s)| *s == Some(*side)))
            {
                return Some(RejectReason::IntentUnconfirmed {
                    intent_id: *intent_id,
                    instrument: key,
                });
            }
        }
        let key = Self::blocked_key(account, skey, intent, proj, unconfirmed)?;
        Some(RejectReason::IntentUnconfirmed {
            intent_id: unconfirmed[&key][0].0,
            instrument: key,
        })
    }

    /// The key of `held` that `intent` opens on, `None` for a reduce-only or all-Close one.
    fn blocked_key<V>(
        account: &str,
        skey: &str,
        intent: &OrderIntent,
        proj: &Projections,
        open: &BTreeMap<String, V>,
    ) -> Option<String> {
        use taji_brokerage::InstrumentClass as C;
        let contract = |instrument: &Instrument| match instrument {
            Instrument::Option { strike, right, .. } => Some((*right, strike.normalize())),
            _ => None,
        };
        match (&intent.kind, intent.kind.class()) {
            (OrderKind::Order { .. }, C::Equity | C::Future | C::FutureOption) => {
                if matches!(
                    proj.reduce_only_close(account, skey, &intent.kind),
                    crate::projection::ReduceOnlyVerdict::Qualifies { .. }
                ) {
                    return None;
                }
                let key = crate::projection::underlying_key(&intent.kind);
                open.contains_key(&key).then_some(key)
            }
            (OrderKind::Order { instrument, .. }, C::Option) => {
                if intent.kind.option_effect()
                    == taji_brokerage::intent::PositionIntentEffect::Close
                {
                    return None;
                }
                open.keys()
                    .find(|k| {
                        crate::projection::occ_right_strike(k)
                            .is_some_and(|rs| Some(rs) == contract(instrument))
                    })
                    .cloned()
            }
            // A crypto order on a pair with an open break waits for it to resolve.
            (OrderKind::Order { instrument, .. }, C::Crypto | C::Forex | C::Index) => {
                let pair = instrument.id();
                open.contains_key(&pair).then_some(pair)
            }
            (OrderKind::Spread { legs, .. }, C::Option) => {
                if crate::projection::is_all_close(&intent.kind) {
                    return None;
                }
                // Expiry is not compared (the OCC parser does not read it): the over-match
                // refuses more, never less.
                open.keys()
                    .find(|k| {
                        crate::projection::occ_right_strike(k).is_some_and(|rs| {
                            legs.iter().any(|leg| Some(rs) == contract(&leg.instrument))
                        })
                    })
                    .cloned()
            }
            (OrderKind::Spread { legs, .. }, _) => legs
                .iter()
                .map(|leg| leg.instrument.id())
                .find(|id| open.contains_key(id)),
        }
    }

    // Load-bearing money-path collaborators (journal, gate, ops, rate state,
    // clock, halt controller) passed explicitly rather than bundled into a
    // context struct, matching the rest of this crate's plain-argument style.
    #[allow(clippy::too_many_arguments)]
    async fn handle<J: Journal>(
        account: &str,
        journal: &Arc<J>,
        gate: &RiskGate,
        ops: &Arc<dyn ExecutionOps>,
        token: &str,
        rate: &mut RateState,
        intent: OrderIntent,
        clock: &Clock,
        halt: &HaltController<J>,
    ) -> Result<(SubmitOutcome, bool), StadiumError> {
        match Self::admit_submit(account, journal, gate, rate, intent, clock, halt).await? {
            SubmitAdmission::Decided(outcome) => Ok((outcome, false)),
            SubmitAdmission::Placeable { intent, now } => {
                Self::place_admitted(account, journal, ops, token, *intent, now, halt).await
            }
        }
    }

    /// A submit's PRE-WIRE half: the admission halt check, the replay/dedupe
    /// guards, a held seat's refusal of a new intent, the pending block, the gate (which spends this source's rate token), and the
    /// intent-before-wire commit. Nothing
    /// here touches the wire, and nothing here may run concurrently with
    /// another op of the same batch -- the guards are only fail-closed because
    /// they are ordered.
    ///
    /// `now` rides out with the admission so the wire half's `OrderAcked` and
    /// terminal rows carry the same instant the `IntentReceived` row does, as
    /// they did when this was one function.
    ///
    /// The pending block folds `discrepancy::open_breaks` from the same journal slice as the
    /// projection and refuses, as `InstrumentPending`, a seat's intent that is not a reduce-only close
    /// on an instrument with an open break, confirmed or not; a person's or an agent's is never
    /// refused for a break. It halts
    /// nothing and lifts when the break's `DiscrepancyResolved` row lands. A fold error refuses
    /// every intent as `ProjectionUnavailable`. There is no pre-dispatch re-check: a break opened
    /// inside the admission window was opened by a pass that read the journal before this
    /// intent's `IntentReceived` row, and the next pass sees that row as activity.
    async fn admit_submit<J: Journal>(
        account: &str,
        journal: &Arc<J>,
        gate: &RiskGate,
        rate: &mut RateState,
        mut intent: OrderIntent,
        clock: &Clock,
        halt: &HaltController<J>,
    ) -> Result<SubmitAdmission, StadiumError> {
        let now = clock.now();
        // An id another account's journal holds is that account's order: refused before any row
        // here names it, since `filed` would read a refusal row as this account's order. A
        // journal that cannot say is refused below, after the halt check, which answers anyway.
        let holder = journal.intent_stream(intent.intent_id).await;
        if let Ok(Some(holder)) = &holder
            && holder != account
        {
            let reason = RejectReason::IntentIdOnAnotherAccount {
                intent_id: intent.intent_id,
                account: holder.clone(),
            };
            tracing::error!(
                target: "stadium_actor",
                account,
                intent_id = %intent.intent_id,
                "{reason}; placing nothing"
            );
            return Ok(SubmitAdmission::Decided(SubmitOutcome::Rejected(reason)));
        }
        // 0. ADMISSION halt check: refuse before doing ANY journal/gate
        // work if this source (or the whole account) is currently halted. An id this account
        // holds goes on to the replay guards instead: a halt outlives a restart, so its source's
        // resubmit of a journaled id is routine, and a refusal row under it would close an order
        // that may be live. Its halt is judged below, after them, as a hold is.
        let skey = crate::projection::source_key(&intent.source);
        if let Some((scope, taxonomy)) = halt.blocking(&HaltScope::Source(skey.clone()))
            && !matches!(&holder, Ok(Some(_)))
        {
            let reason = RejectReason::Halted { scope, taxonomy };
            // Best-effort journal write -- the journal may be the very thing
            // that is down, so this must not itself propagate an error.
            let _ = journal
                .append_money(&[NewEvent::new(
                    account,
                    now,
                    EventKind::IntentRejected {
                        intent_id: intent.intent_id,
                        reason: reason.clone(),
                    },
                )])
                .await;
            return Ok(SubmitAdmission::Decided(SubmitOutcome::Rejected(reason)));
        }
        holder?;
        // Rebuild projections from the journal (pure fold on the stream).
        let events = journal.events_since(account, None).await?;
        // Idempotency guard (scoped): a resubmission of an intent that
        // already reached the wire must NOT place a second live order. The
        // journal dedups the duplicate `IntentReceived` row at the storage
        // layer, but without this guard `handle` would still fall through to
        // a second `ops.place_option_order` call -- a second real broker
        // order.
        //
        // # This guard must not answer `Accepted` for EVERY terminal
        //
        // A re-derived decision produces the SAME id, so re-derivations REACH this guard: "already
        // acked or terminated" is not the complete submit-time case.
        //
        // The defect would be silent and money-shaped. Chain: intent committed -> crash mid-POST ->
        // restart -> reconcile Phase A finds no broker echo and writes
        // `OrderTerminated{Unknown, ReconcilerLostIntent}` under that SAME id (`reconcile.rs`'s
        // unadoptable arm) -> the alert re-dispatches -> the fresh seat re-derives the same id ->
        // this guard sees a terminal and answers `Accepted`. Nothing was POSTed and nothing paged.
        // An EOD flatten leg on that path would be confirmed `Accepted` while the
        // position stays open overnight.
        //
        // # The rule now applied: answer what the journal ESTABLISHES, never what it merely records
        //
        // | Journaled for this intent_id | What it establishes | Answer |
        // |---|---|---|
        // | `OrderAcked` | the order reached the venue; its fate is journaled and flows to the seat as a terminal/fill | `Accepted` |
        // | terminal, `state: Unknown` or `source: ReconcilerLostIntent` | **nothing** -- Phase A could not adopt, so the POST may or may not have landed | `AmbiguousSubmit` |
        // | terminal, `state: Rejected` | NO order exists -- a venue refusal | `WireRejected` |
        // | terminal, `Filled`/`Canceled`/`Expired`/`PartiallyFilled` | an order existed and reached a definite, journaled end | `Accepted` |
        //
        // This is the same doctrine applied one guard up, and it is the same sentence the other
        // branch already carries: answering `Accepted` "would tell a seat's speculative book
        // that a position definitely does ... exist, when neither is established." Here reconcile
        // has POSITIVELY established that it does not know.
        //
        // WHY NOT re-place under a fresh id (the third option, rejected): `Unknown` means the POST
        // may have landed. A fresh id evades the JOURNAL's dedupe and not the BROKER's, so a
        // flatten -- a reduce -- would double-reduce and open a real opposite-side
        // position. The cost of
        // refusing instead is that the position is unmanaged until an operator acts -- accepted deliberately, because
        // the rule is "halt when continuing could
        // lose money; page when stopping is already the safe answer", and here CONTINUING is what
        // could open a naked position. An unmanaged position is discoverable in the fold; a naked
        // opposite-side one is an action we took.
        //
        // # Every arm answers the journaled source's own order only
        //
        // The table above holds for the source that placed the order, re-deriving its own id (a
        // seat's deterministic id derivation after a restart or retry; a held exit re-placing its own
        // intent), and for that order. So before any arm, a resubmit is held to the journaled
        // `IntentReceived`, wherever the id stands (committed and unacked, acked, or any
        // terminal), each refusal pre-wire with nothing journaled, since every row under the id
        // describes the journaled order:
        //
        // | Resubmit against the journaled intent | Answer |
        // |---|---|
        // | another `OrderSource` (compared whole, so an exit is not its owner) | `IntentIdTaken` |
        // | the same source, another instrument or side ([`order_legs`]) | `IntentIdReused` |
        // | the same source and order (quantity, prices, `ref_price` free) | the table's row |
        // | no `IntentReceived` (incoherent), on an `Accepted` arm | `IntentIdTaken`, journaled source `None` |
        //
        // Quantity, prices and `ref_price` are free because a seat re-sizes off a fold that moved
        // and a person's or an agent's door re-states its prices: the same order. (A seat's
        // reference is the kernel's stamp, and a seat's replay keeps the journaled one.) The
        // instrument and side are not: a seat
        // derives the id from the order's POSITION in the seat's out list, so a seat that
        // emits a different order in the same slot after a restart re-derives the same id, and
        // `Accepted` would swallow it, never placed.
        //
        // Ahead of the `Rejected` and `Unknown` arms as well: a different order under an id whose
        // earlier one was refused or lost is still a reuse. Placing it under the id would attach
        // a second order to the first's rows (the journal dedupes its `IntentReceived` anyway),
        // and on `Unknown` the first may be live; refusing places nothing, which is fail-closed.
        // Ahead of the gate and the pending block too, so a foreign or reused submit on a
        // committed, unacked id is not gate-judged and `IntentRejected`-journaled under an id
        // that is the journaled order's; its own order there still reaches the dedupe below and
        // its `AmbiguousSubmit`.
        //
        // No derivation flips side under one id legitimately: a seat's derivation is the
        // one site, and its slot is the order's position, not its side;
        // a held exit's id is its own level's, whose side is the position's closing side.
        let journaled = events.iter().find_map(|e| match &e.kind {
            EventKind::IntentReceived { intent: j } if j.intent_id == intent.intent_id => Some(j),
            _ => None,
        });
        let collision =
            journaled.and_then(|j| reused(j, &intent.source, Some(&order_legs(&intent.kind))));
        let refuse = |reason: RejectReason| -> SubmitAdmission {
            tracing::error!(
                target: "stadium_actor",
                account,
                intent_id = %intent.intent_id,
                "{reason}; placing nothing"
            );
            SubmitAdmission::Decided(SubmitOutcome::Rejected(reason))
        };
        if let Some(reason) = collision {
            return Ok(refuse(reason));
        }
        let accepted = || match journaled {
            Some(_) => SubmitAdmission::Decided(SubmitOutcome::Accepted {
                intent_id: intent.intent_id,
            }),
            None => refuse(RejectReason::IntentIdTaken {
                intent_id: intent.intent_id,
                journaled_source: None,
                submitted_source: source_name(&intent.source),
            }),
        };
        if events.iter().any(|e| {
            matches!(&e.kind, EventKind::OrderAcked { intent_id, .. }
                if *intent_id == intent.intent_id)
        }) {
            return Ok(accepted());
        }
        if let Some((state, terminal_source, broker)) = events.iter().find_map(|e| match &e.kind {
            EventKind::OrderTerminated {
                intent_id,
                state,
                terminal_source,
                broker,
                ..
            } if *intent_id == intent.intent_id => Some((*state, *terminal_source, broker.clone())),
            _ => None,
        }) {
            // Keyed on the STATE as well as the source, not on the source alone. `Unknown`'s own
            // doc is "wire outcome indeterminate; the reconciler owns resolution" (`event.rs`), so
            // it is the property that matters; `ReconcilerLostIntent` is named beside it because
            // it is the source `dedupe_keys` already treats as the LOST partition, and a future
            // producer that LOSTs an intent under some other state must land here too.
            if matches!(state, TerminalState::Unknown)
                || matches!(terminal_source, TerminalSource::ReconcilerLostIntent)
            {
                return Err(StadiumError::AmbiguousSubmit {
                    intent_id: intent.intent_id,
                    detail: format!(
                        "a re-derived intent whose only journaled terminal is \
                         {state:?}/{terminal_source:?} from broker {broker} -- that terminal \
                         records that the earlier submit's fate could not be established, NOT \
                         that an order exists or that none does. Placing NOTHING (a re-POST under \
                         any id could double-fill an order that did land); reconcile Phase A owns \
                         the resolution and an operator must confirm the venue's book"
                    ),
                });
            }
            if matches!(state, TerminalState::Rejected) {
                // NO order exists -- the venue refused a POST that reached it
                // (`TerminalSource::BrokerWire`'s own doc). `Accepted` here would be a lie: it
                // routes the dispatch seam to `on_submit_accepted`, which a seat may
                // implement LOG-ONLY, leaving a speculatively-booked mirror row alive for an order
                // that does not exist. `WireRejected` routes to `on_intent_rejected` instead,
                // which is the hook written for exactly this precondition.
                // `Rejected`, NOT `WireRejected`: `WireRejected` carries the claim "the POST
                // happened and the venue definitively said no", and is minted only below the
                // POST. No POST happens on this path, so the honest variant is the pre-wire one,
                // `Rejected`. Both mean "no order exists" to a caller, so the
                // behaviour is identical -- only the claim about where it came from differs, and
                // that is the claim a consumer reasons from.
                return Ok(SubmitAdmission::Decided(SubmitOutcome::Rejected(
                    RejectReason::AlreadyTerminal {
                        state: format!("{state:?}"),
                        terminal_source: format!("{terminal_source:?}"),
                        broker,
                    },
                )));
            }
            // `Filled` / `Canceled` / `Expired` / `PartiallyFilled`: an order existed and reached
            // a definite end that is durably journaled, so the seat's own terminal/fill notices
            // already carry it. `PartiallyFilled` belongs here and NEVER on the `Rejected` arm
            // above: that arm's whole claim is "no order exists", and a terminal partial is the
            // one terminal that proves one did AND left a position behind.
            return Ok(accepted());
        }
        // Only a new id is judged. A journaled one here is its own source's committed, unacked
        // order (the guards above answer every other), left to the dedupe below: a halt, a hold,
        // a break or the gate would journal `IntentRejected` under an id whose order may be live,
        // and rule 4 refuses the resubmit's journaled `ref_price_asof` once it outlives the row's
        // age bound.
        if journaled.is_none() {
            // A halt refuses an id this account holds a refusal for alone, as step 0 refuses a
            // new one: no order stands under it.
            if let Some((scope, taxonomy)) = halt.blocking(&HaltScope::Source(skey.clone())) {
                let reason = RejectReason::Halted { scope, taxonomy };
                let _ = journal
                    .append_money(&[NewEvent::new(
                        account,
                        now,
                        EventKind::IntentRejected {
                            intent_id: intent.intent_id,
                            reason: reason.clone(),
                        },
                    )])
                    .await;
                return Ok(SubmitAdmission::Decided(SubmitOutcome::Rejected(reason)));
            }
            // A hold refuses a held seat's NEW order, after the replay guards: a hold outlives a
            // restart, so its seat's resubmit of a journaled id is routine.
            if let Some((scope, taxonomy)) = held_seat(halt, &intent.source) {
                let reason = RejectReason::Halted { scope, taxonomy };
                journal
                    .append_money(&[NewEvent::new(
                        account,
                        now,
                        EventKind::IntentRejected {
                            intent_id: intent.intent_id,
                            reason: reason.clone(),
                        },
                    )])
                    .await?;
                return Ok(SubmitAdmission::Decided(SubmitOutcome::Rejected(reason)));
            }
            let proj = Projections::from_events(&events);
            // PENDING BLOCK: the same slice's break fold. After the idempotency guards so an
            // acked resubmit still answers `Accepted`; before the gate so a refusal spends no
            // rate token.
            let open = match crate::discrepancy::open_breaks(&events) {
                Ok(open) => open,
                Err(e) => {
                    tracing::error!(
                        target: "stadium_actor",
                        account,
                        intent_id = %intent.intent_id,
                        "discrepancy fold: {e}; refusing every intent until the lifecycle rows are repaired"
                    );
                    let reason = RejectReason::ProjectionUnavailable;
                    journal
                        .append_money(&[NewEvent::new(
                            account,
                            now,
                            EventKind::IntentRejected {
                                intent_id: intent.intent_id,
                                reason: reason.clone(),
                            },
                        )])
                        .await?;
                    return Ok(SubmitAdmission::Decided(SubmitOutcome::Rejected(reason)));
                }
            };
            if let Some(reason) = Self::pending_block(
                account,
                &skey,
                &intent,
                &proj,
                &open,
                &unconfirmed(&events, intent.intent_id),
            ) {
                journal
                    .append_money(&[NewEvent::new(
                        account,
                        now,
                        EventKind::IntentRejected {
                            intent_id: intent.intent_id,
                            reason: reason.clone(),
                        },
                    )])
                    .await?;
                return Ok(SubmitAdmission::Decided(SubmitOutcome::Rejected(reason)));
            }
            // A lone option order that left its effect out, by this book's net. A spread's legs
            // stay as sent: rule 4a exempts one whose every leg says `Close`.
            if matches!(intent.kind, OrderKind::Order { .. }) {
                let Ok(()) = (intent.kind)
                    .name_closes(|on| Ok::<_, Infallible>(proj.expected_qty(account, on)));
            }
            // 1. GATE (fail-closed). Reject => journal IntentRejected, no wire.
            if let Err(reason) = gate.evaluate(&intent, now, Some(&proj), rate) {
                // A close-cap attribution contradiction is a
                // projection-corruption (journal-coherence) doubt, not an ordinary
                // per-intent reject. Latch a GLOBAL `ProtocolContradiction` halt
                // BEFORE journaling the reject, so the fail-closed state is set even
                // if the reject append itself fails (halt() is first-writer-wins and
                // records independently of the account stream). Every
                // subsequent intent -- any source -- then blocks at admission.
                if let RejectReason::AttributionContradiction {
                    account: a,
                    leg,
                    underlyings,
                } = &reason
                {
                    halt.halt(
                        HaltScope::Global,
                        HaltTaxonomy::ProtocolContradiction,
                        &format!(
                            "close_capacity attribution contradiction on {a}: leg {leg} attributed to \
                             multiple underlyings {underlyings:?} -- the journal fold is internally \
                             inconsistent; refusing to size a close cap and distrusting the account's \
                             journal coherence"
                        ),
                    )
                    .await;
                }
                journal
                    .append_money(&[NewEvent::new(
                        account,
                        now,
                        EventKind::IntentRejected {
                            intent_id: intent.intent_id,
                            reason: reason.clone(),
                        },
                    )])
                    .await?;
                return Ok(SubmitAdmission::Decided(SubmitOutcome::Rejected(reason)));
            }
        }
        // 2. INTENT-BEFORE-WIRE: durably commit BEFORE any POST (non-negotiable).
        //
        // `append_money_reporting` rather than `append_money`, and the difference is
        // load-bearing. The journal dedupes a repeated `intent_id` at the
        // storage layer (`event::dedupe_keys`, `IntentReceived -> intent_id`), and `append_money`
        // DISCARDS that report (`journal/mod.rs`'s default impl maps `|o| o.id`). So
        // a duplicate would journal ONCE and fall straight through to a second `ops.place_order` —
        // one row, TWO REAL ORDERS. Reading the report is what turns the storage-layer dedupe
        // into an actual guard.
        //
        // Why it is checked HERE and not by re-reading `events` above: this is the atomic answer.
        // The read at the top of `handle` is a separate transaction, so a row committed between
        // it and this append would be invisible to it; the append's own outcome cannot be.
        //
        // The append also claims the intent's keys across every account of the venue
        // (`journal::claim`). The gate above saw only this account; a key another seat holds
        // in another account is refused here, and that refusal is a reject, not an error.
        let outcome = match journal
            .append_money_reporting(&[NewEvent::new(
                account,
                now,
                EventKind::IntentReceived {
                    intent: intent.clone(),
                },
            )])
            .await
        {
            Ok(o) => o,
            Err(JournalError::OwnershipConflict { claim_key, owner }) => {
                let reason = RejectReason::OwnershipConflict { claim_key, owner };
                journal
                    .append_money(&[NewEvent::new(
                        account,
                        now,
                        EventKind::IntentRejected {
                            intent_id: intent.intent_id,
                            reason: reason.clone(),
                        },
                    )])
                    .await?;
                return Ok(SubmitAdmission::Decided(SubmitOutcome::Rejected(reason)));
            }
            Err(JournalError::OwnershipContradiction {
                claim_key,
                row_owner,
                fold_owner,
            }) => {
                // Halt first, then the row: the `AttributionContradiction` arm's order.
                halt.halt(
                    HaltScope::Global,
                    HaltTaxonomy::ProtocolContradiction,
                    &format!(
                        "claims row for {claim_key} names {row_owner} while {account}'s fold \
                         names {fold_owner}: ownership was recorded outside the claiming \
                         transaction; refusing every intent until an operator reconciles the \
                         claims table with the journal"
                    ),
                )
                .await;
                let reason = RejectReason::OwnershipConflict {
                    claim_key,
                    owner: Some(row_owner),
                };
                journal
                    .append_money(&[NewEvent::new(
                        account,
                        now,
                        EventKind::IntentRejected {
                            intent_id: intent.intent_id,
                            reason: reason.clone(),
                        },
                    )])
                    .await?;
                return Ok(SubmitAdmission::Decided(SubmitOutcome::Rejected(reason)));
            }
            // Another account journaled the id after the holder check at the top: refused
            // unjournaled, as there.
            Err(JournalError::IntentIdOnAnotherStream {
                intent_id,
                stream_id,
            }) => {
                return Ok(refuse(RejectReason::IntentIdOnAnotherAccount {
                    intent_id,
                    account: stream_id,
                }));
            }
            Err(e) => return Err(e.into()),
        };
        let deduped = outcome
            .first()
            .ok_or_else(|| {
                // One event in, one slot out. A journal that returned none broke the contract
                // `append_money_reporting` states, and the money-safe reading of "I cannot tell
                // whether this intent was already committed" is the same as a dedupe hit: do not
                // POST.
                StadiumError::AmbiguousSubmit {
                    intent_id: intent.intent_id,
                    detail: "the journal returned no append outcome, so it cannot be told whether \
                             this intent was already committed"
                        .to_string(),
                }
            })?
            .existing
            .is_some();
        if deduped {
            // A DUPLICATE `intent_id` whose earlier submit reached neither `OrderAcked` nor
            // `OrderTerminated` -- the guard above already short-circuits every intent that did,
            // so by construction this is the committed-but-unacked window: the crash-mid-POST
            // class the pre-dispatch comment below already names, arriving as a resubmit instead
            // of at boot.
            //
            // The POST is SKIPPED. Whether an order exists is UNKNOWN, and both other answers are
            // money-path defects: re-POSTing places a second real order,
            // and answering `Accepted`/`Rejected` would tell a seat's speculative book that a
            // position definitely does or definitely does not exist, when neither is established.
            //
            // `AmbiguousSubmit` is the vocabulary for exactly this state, not a convenience: the
            // submit's own ambiguous arms (`AckedUnconfirmed`, `Provider`, `Network`) answer the
            // same variant. It does NOT latch a halt in the actor loop (the non-halt arm of
            // `escalate_durability_failure`), so a duplicate does not wedge the account.
            // Reconcile Phase A then adopts it or terminalizes it LOST.
            //
            // Nothing further is journaled: an `IntentRejected` here would be a claim that no
            // order exists, which is the one thing this branch does not know.
            return Err(StadiumError::AmbiguousSubmit {
                intent_id: intent.intent_id,
                detail: "its IntentReceived row was already committed and it has neither acked \
                         nor terminated, so the earlier submit's POST outcome is UNKNOWN. Placing \
                         NO order (a second POST here is a second real order); reconcile \
                         Phase A adopts it or terminalizes it LOST"
                    .to_string(),
            });
        }
        #[cfg(test)]
        intent_before_wire_probe::mark_committed(intent.intent_id);
        Ok(SubmitAdmission::Placeable {
            intent: Box::new(intent),
            now,
        })
    }

    /// A submit's WIRE half: the POST and the row its answer books, answered
    /// with whether the POST was acked. Every journal guard has already run in
    /// `admit_submit`, which is what licenses a batch to run this concurrently
    /// across DISTINCT intent ids.
    async fn place_admitted<J: Journal>(
        account: &str,
        journal: &Arc<J>,
        ops: &Arc<dyn ExecutionOps>,
        token: &str,
        intent: OrderIntent,
        now: jiff::Timestamp,
        halt: &HaltController<J>,
    ) -> Result<(SubmitOutcome, bool), StadiumError> {
        // PRE-DISPATCH re-check: a halt can latch after admission -- mid-handle, or while a
        // later op of the same batch is admitted. A reject here leaves a committed-but-never-
        // POSTed intent -- exactly the crash-mid-POST class the reconciler Phase A already
        // handles, so this is safe by construction, not a new recovery case.
        let skey = crate::projection::source_key(&intent.source);
        if let Some((scope, taxonomy)) = halt
            .blocking(&HaltScope::Source(skey))
            .or_else(|| held_seat(halt, &intent.source))
        {
            let reason = RejectReason::Halted { scope, taxonomy };
            let _ = journal
                .append_money(&[NewEvent::new(
                    account,
                    now,
                    EventKind::IntentRejected {
                        intent_id: intent.intent_id,
                        reason: reason.clone(),
                    },
                )])
                .await;
            return Ok((SubmitOutcome::Rejected(reason), false));
        }
        if let Some(reason) = undeclared(account, ops.as_ref(), &intent)
            .map(|detail| RejectReason::VenueRefused {
                broker: ops.broker_id().to_string(),
                detail,
            })
            .or_else(|| past_cutoff(&intent, now))
        {
            journal
                .append_money(&[NewEvent::new(
                    account,
                    now,
                    EventKind::IntentRejected {
                        intent_id: intent.intent_id,
                        reason: reason.clone(),
                    },
                )])
                .await?;
            return Ok((SubmitOutcome::Rejected(reason), false));
        }
        // 3. DISPATCH (POST) — only now.
        let mut acked = false;
        let outcome = {
            match venue_call(&**ops, ops.place_order(token, &intent)).await {
                Ok(state) => {
                    // ACK-TIME echo assert: the broker must echo the ref
                    // this adapter STAKED on this intent (`expected_ref`). Either side
                    // `None` -> proceed (not forgeable / no expectation -- today's
                    // semantics). A genuine mismatch journals NOTHING (no OrderAcked)
                    // and fails loudly: disowning is the money-safe direction -- never
                    // silently own an order whose identity check failed. The intent is
                    // left as IntentReceived-without-ack; if the POST actually landed
                    // with a matching echo at the venue, reconcile Phase A adopts it.
                    // `Brokerage(_)` does not halt the actor loop: the non-halt arm
                    // in `escalate_durability_failure`
                    // (`StadiumError::Brokerage(_) | StadiumError::Config(_) => {}`)
                    // leaves this returned error un-escalated: the order is left
                    // for reconcile.
                    //
                    // Which venues this assert and Phase A's adoption protect:
                    // - a ref-echoing venue and the sim: stake a ref the venue
                    //   echoes; Phase A adopts a lost ack.
                    // - a venue (every adapter) that stakes a ref it is not
                    //   measured to echo; reads a lost ack back by attributes.
                    // - a venue that stakes none (its order request has no ref field);
                    //   reads a lost ack back by attributes.
                    // - a venue that stakes one, reads equity back by attributes,
                    //   answers `AckedUnconfirmed` on options and crypto.
                    // Where the echo is `None` this assert is inert and Phase A
                    // cannot adopt (the intent terminalizes `ReconcilerLostIntent`/
                    // `Unknown`); reconcile Phase E's `UnconfirmedQuantity` halt is
                    // the remaining control.
                    if let (Some(echoed), Some(want)) = (&state.ref_id, ops.expected_ref(&intent))
                        && echoed != &want
                    {
                        return Err(StadiumError::Brokerage(format!(
                            "ack-time refId mismatch on intent {}: broker echoed ref_id {echoed:?} but this adapter staked {want:?} -- journaling no OrderAcked, leaving the intent for reconcile",
                            intent.intent_id
                        )));
                    }
                    let broker = ops.broker_id().to_string();
                    journal
                        .append_money(&[NewEvent::new(
                            account,
                            now,
                            EventKind::OrderAcked {
                                intent_id: intent.intent_id,
                                broker,
                                order_id: state.order_id.clone(),
                                native_id: state.native_id.clone(),
                            },
                        )])
                        .await?;
                    acked = true;
                    Ok(SubmitOutcome::Accepted {
                        intent_id: intent.intent_id,
                    })
                }
                Err(taji_brokerage::error::BrokerageError::OrderRejected(detail))
                | Err(taji_brokerage::error::BrokerageError::Refused { body: detail, .. }) => {
                    let terminal = [NewEvent::new(
                        account,
                        now,
                        EventKind::OrderTerminated {
                            intent_id: intent.intent_id,
                            order_id: intent.intent_id.to_string(),
                            state: TerminalState::Rejected,
                            terminal_source: TerminalSource::BrokerWire,
                            broker: ops.broker_id().to_string(),
                            why: Some(detail.clone()),
                        },
                    )];
                    // Report-append + writer-side contradiction
                    // escalation (near-unreachable here -- the replay guard above
                    // short-circuits a re-submit once ANY terminal is on file --
                    // but every terminal writer carries the same defense).
                    let outcomes = journal.append_money_reporting(&terminal).await?;
                    crate::halt::escalate_terminal_contradictions(halt, &terminal, &outcomes).await;
                    // journaled terminal; caller sees fill/terminal via journal.
                    //
                    // This returns `WireRejected`, NOT `Accepted` and NOT `Rejected`.
                    // Not `Accepted`, because the dispatch seam would then route a
                    // venue refusal to `on_submit_accepted` -- which a seat may
                    // implement log-only -- and a speculatively-booked mirror row
                    // would outlive an order that does not exist, which the next
                    // bar's safety net could turn into a REAL flatten from a FLAT
                    // account. Not `Rejected`, because `Rejected` means "returned
                    // above the POST" (`remove_unplaced_by_id` relies on that);
                    // reusing it here would make that false.
                    //
                    // The `OrderTerminated{Rejected, BrokerWire}` append and the
                    // contradiction escalation above are the durable record; this
                    // reply is only what the caller is TOLD.
                    //
                    // Soundness precondition (producer-side, stated on the variant):
                    // `OrderRejected` and `Refused` must mean no order exists --
                    // the venue definitively refused a POST that reached it
                    // (`OrderRejected`, or `Refused`'s determinate 4xx). See
                    // [`RejectReason::VenueRefused`].
                    Ok(SubmitOutcome::WireRejected {
                        intent_id: intent.intent_id,
                        reason: RejectReason::VenueRefused {
                            broker: ops.broker_id().to_string(),
                            detail,
                        },
                    })
                }
                // The venue answered 429 and created NOTHING -- the adapter exhausted its own
                // backoff, so this id is closed and a fresh submit under a fresh id is safe. That
                // is the one thing the catch-all arm below cannot say, and the whole reason a
                // caller may retry this class and no other. Journaled as a reject rather than a
                // terminal because no order was ever minted to terminalize.
                Err(e @ taji_brokerage::error::BrokerageError::RateLimited { .. }) => {
                    let reason = RejectReason::VenueRefused {
                        broker: ops.broker_id().to_string(),
                        detail: format!("429 {e}"),
                    };
                    journal
                        .append_money(&[NewEvent::new(
                            account,
                            now,
                            EventKind::IntentRejected {
                                intent_id: intent.intent_id,
                                reason: reason.clone(),
                            },
                        )])
                        .await?;
                    Ok(SubmitOutcome::Rejected(reason))
                }
                // The adapter refused a shape it does not send, or the connection failed before
                // the request was written: no order exists, the property the 429 arm earns
                // `Rejected` on.
                Err(
                    err @ (taji_brokerage::error::BrokerageError::Unsupported(_)
                    | taji_brokerage::error::BrokerageError::NotSent(_)),
                ) => {
                    let detail = match err {
                        taji_brokerage::error::BrokerageError::Unsupported(detail) => detail,
                        unsent => unsent.to_string(),
                    };
                    let reason = RejectReason::VenueRefused {
                        broker: ops.broker_id().to_string(),
                        detail,
                    };
                    journal
                        .append_money(&[NewEvent::new(
                            account,
                            now,
                            EventKind::IntentRejected {
                                intent_id: intent.intent_id,
                                reason: reason.clone(),
                            },
                        )])
                        .await?;
                    Ok(SubmitOutcome::Rejected(reason))
                }
                // The venue may have acted (a `Network` failure can follow the request out):
                // journal nothing, so the intent stays IntentReceived-without-ack for reconcile
                // Phase A to adopt or end lost.
                Err(
                    e @ (taji_brokerage::error::BrokerageError::AckedUnconfirmed(_)
                    | taji_brokerage::error::BrokerageError::Provider(_)
                    | taji_brokerage::error::BrokerageError::Network(_)),
                ) => Err(StadiumError::AmbiguousSubmit {
                    intent_id: intent.intent_id,
                    detail: e.to_string(),
                }),
                Err(e) => Err(StadiumError::Brokerage(e.to_string())),
            }
        }?;
        Ok((outcome, acked))
    }

    /// Cancel the order for `intent_id`: the venue's answer to the DELETE, or an
    /// answer from the record without one. Runs in the same sequential task as
    /// `handle`, so a cancel and a submit never interleave mid-wire. Cancel
    /// BYPASSES the admission halt check AND the RiskGate: a working order
    /// is EXISTING exposure the operator may need reduced — a halt must not trap
    /// it , and the gate's five rules are all
    /// intent-shaped. A record that cannot be read stops it, and one that
    /// cannot be written unless `unsaved` lets it leave.
    #[allow(clippy::too_many_arguments)] // money-path collaborators passed plainly (handle precedent)
    async fn handle_cancel<J: Journal>(
        account: &str,
        journal: &Arc<J>,
        ops: &Arc<dyn ExecutionOps>,
        token: &str,
        intent_id: uuid::Uuid,
        reason: String,
        unsaved: bool,
        clock: &Clock,
        halt: &HaltController<J>,
    ) -> Result<CancelReply, StadiumError> {
        Ok(
            match Self::admit_cancel(account, journal, intent_id, reason, unsaved, clock, halt)
                .await?
            {
                CancelAdmission::Decided(outcome) => CancelReply::Decided(outcome),
                CancelAdmission::Requested {
                    order_id,
                    exits,
                    unsaved,
                } => Self::cancel_admitted(ops, token, &order_id, exits, unsaved).await,
            },
        )
    }

    /// A cancel's PRE-WIRE half: the fold, the replay guard, the current-lineage
    /// resolution and the `CancelRequested` commit. A commit that fails halts
    /// here, before the wire, and the cancel is `Requested` only if `unsaved`
    /// lets it leave.
    async fn admit_cancel<J: Journal>(
        account: &str,
        journal: &Arc<J>,
        intent_id: uuid::Uuid,
        reason: String,
        unsaved: bool,
        clock: &Clock,
        halt: &HaltController<J>,
    ) -> Result<CancelAdmission, StadiumError> {
        // 1. FOLD + admission (journal truth only, NO wire, NO halt/gate/rate).
        //    Same read the submit path does.
        let events = journal.events_since(account, None).await?;
        // No IntentReceived -> a caller bug; never a wire call.
        if !events.iter().any(|e| {
            matches!(&e.kind, EventKind::IntentReceived { intent } if intent.intent_id == intent_id)
        }) {
            return Err(StadiumError::Brokerage(format!(
                "cancel of unknown intent {intent_id}: no IntentReceived on file"
            )));
        }
        // Already terminal -> the cancel replay guard (mirrors the submit replay
        // guard): idempotent, no wire; a group's terminal says it is done. A
        // protected entry whose entry filled withdraws the exits the venue
        // still holds -- `admit_replace`'s group-parent rule.
        if let Some(state) = terminal_in(&events, intent_id) {
            return Ok(CancelAdmission::Decided(CancelOutcome::AlreadyTerminal(
                state,
            )));
        }
        let exits = crate::event::entry_filled(events.iter().map(|e| &e.kind), intent_id);
        // IntentReceived but no OrderAcked -> no venue order id to cancel; the
        // intent is Phase A's domain. The caller aborts to reconcile.
        //
        // Resolved through the shared `current_order` fold, not off the bare
        // `OrderAcked` row: after a replace the acked id no longer exists at the
        // venue, and cancelling it would cancel nothing while the replacement
        // rests.
        let Some(current) = crate::event::current_order(events.iter().map(|e| &e.kind), intent_id)
        else {
            return Ok(CancelAdmission::Decided(CancelOutcome::Unresolved {
                reason: "no ack on file".into(),
            }));
        };
        let (order_id, broker) = (current.order_id, current.broker);

        // 2. CancelRequested commit, BEFORE the wire. A drained journal is
        //    another owner's now, and the cancel is its to send.
        let now = clock.now();
        let saved = journal
            .append_money(&[NewEvent::new(
                account,
                now,
                EventKind::CancelRequested {
                    intent_id,
                    order_id: order_id.clone(),
                    broker: broker.clone(),
                    reason,
                },
            )])
            .await;
        let unsaved = match saved {
            Ok(_) => None,
            Err(e) if unsaved && !matches!(e, JournalError::Drained) => {
                let e = StadiumError::Journal(e);
                Self::escalate_durability_failure(halt, &e).await;
                Some(e.to_string())
            }
            Err(e) => return Err(e.into()),
        };
        Ok(CancelAdmission::Requested {
            order_id,
            exits,
            unsaved,
        })
    }

    /// A cancel's WIRE half: the DELETE, and nothing after it. The
    /// `CancelRequested` row is already durable, or `unsaved` says why not and
    /// the answer repeats it. Do NOT conclude on an `Err` but a cancel that
    /// never left (a venue may refuse a cancel of an already-terminal order; a
    /// network error may or may not have landed): the record decides.
    async fn cancel_admitted(
        ops: &Arc<dyn ExecutionOps>,
        token: &str,
        order_id: &str,
        exits: bool,
        unsaved: Option<String>,
    ) -> CancelReply {
        use taji_brokerage::error::BrokerageError;
        let post = venue_call(&**ops, ops.cancel_order(token, order_id)).await;
        if let Err(e @ (BrokerageError::RateLimited { .. } | BrokerageError::NotSent(_))) = &post {
            return CancelReply::Decided(CancelOutcome::Refused {
                reason: e.to_string(),
            });
        }
        // Answered now: a record that takes no row shows no terminal to wait for.
        if let Some(why) = unsaved {
            let sent = match post {
                Ok(()) => "the venue has the request".to_string(),
                Err(e) => format!("the cancel request errored: {e}"),
            };
            return CancelReply::Decided(CancelOutcome::Unresolved {
                reason: format!("{sent}; Taji could not record it: {why}"),
            });
        }
        // A protected entry whose entry filled: the parent's DELETE reaches its
        // children (the adapters cascade), and no terminal is journaled here;
        // the next pass writes the group's once every child is terminal.
        if exits {
            return CancelReply::Decided(match post {
                Ok(()) => CancelOutcome::ExitsWithdrawn,
                Err(e) => CancelOutcome::Unresolved {
                    reason: format!("exits cancel errored: {e}"),
                },
            });
        }
        CancelReply::Sent(post.map_err(|e| e.to_string()))
    }

    /// Re-price the working order for `intent_id`, answered by the venue's reply
    /// to the PATCH. Runs in the SAME sequential task as `handle` and `handle_cancel`, so a replace
    /// never interleaves with a submit or a cancel mid-wire.
    ///
    /// # Replace direction, in the operation rather than at the call site
    ///
    /// A replace is STRUCTURALLY never Class A: `ReplaceRequest` has no side, no
    /// symbol and no qty field, so the action cannot contain an opening leg or a
    /// size increase by construction. Direction still matters inside that: a
    /// TIGHTENING replace is risk-reducing and bypasses the admission halt check
    /// on cancel's precedent -- existing exposure the operator may need
    /// reduced must not be trapped by a halt. A WIDENING or underivable one
    /// respects the check, fail-closed.
    ///
    /// A person's, the agent's or an exit's replace consults no `RiskGate`: its
    /// rules are intent-shaped, and a replace can express no new position. A
    /// seat's own ([`StadiumHandle::replace_as_seat`]) is judged by
    /// [`RiskGate::evaluate_replace`] when it widens, so a killed, expired or
    /// rowless seat widens nothing and its row's notional cap still binds.
    ///
    /// # The group-parent rule
    ///
    /// A bracket's or OTO's `Filled`/`PartiallyFilled` terminal
    /// is the ENTRY's, not the group's, so a LEG-addressed ask is admitted past
    /// it and answered by the venue; every other terminal still retires the
    /// whole group.
    #[allow(clippy::too_many_arguments)] // money-path collaborators passed plainly (handle precedent)
    async fn handle_replace<J: Journal>(
        account: &str,
        journal: &Arc<J>,
        ops: &Arc<dyn ExecutionOps>,
        token: &str,
        intent_id: uuid::Uuid,
        req: &ReplaceRequest,
        reason: String,
        clock: &Clock,
        halt: &HaltController<J>,
        seat: Option<(&str, &RiskGate)>,
    ) -> Result<ReplaceOutcome, StadiumError> {
        match Self::admit_replace(account, journal, intent_id, req, reason, clock, halt, seat)
            .await?
        {
            ReplaceAdmission::Decided(outcome) => Ok(outcome),
            ReplaceAdmission::Requested {
                current,
                entry_filled,
                basis,
            } => {
                Self::replace_admitted(
                    account,
                    journal,
                    ops,
                    token,
                    intent_id,
                    current,
                    entry_filled,
                    basis,
                    req,
                    clock,
                )
                .await
            }
        }
    }

    /// A replace's PRE-WIRE half: the fold, the group-parent admission, the
    /// direction guard against a latched halt, a `seat`'s own replace judged
    /// by its row, and the `ReplaceRequested` commit.
    #[allow(clippy::too_many_arguments)] // money-path collaborators passed plainly (handle precedent)
    async fn admit_replace<J: Journal>(
        account: &str,
        journal: &Arc<J>,
        intent_id: uuid::Uuid,
        req: &ReplaceRequest,
        reason: String,
        clock: &Clock,
        halt: &HaltController<J>,
        seat: Option<(&str, &RiskGate)>,
    ) -> Result<ReplaceAdmission, StadiumError> {
        // 1. FOLD + admission (journal truth only, NO wire), step for step as
        //    `handle_cancel` does it.
        let events = journal.events_since(account, None).await?;
        let Some(intent) = events.iter().find_map(|e| match &e.kind {
            EventKind::IntentReceived { intent } if intent.intent_id == intent_id => {
                Some(intent.clone())
            }
            _ => None,
        }) else {
            return Err(StadiumError::Brokerage(format!(
                "replace of unknown intent {intent_id}: no IntentReceived on file"
            )));
        };
        // Any terminal on file answers as a done order. A leg-addressed ask on
        // a protected entry whose entry FILL is on file reaches its resting
        // exits. Read again at 4.
        if let Some(state) = terminal_in(&events, intent_id) {
            return Ok(ReplaceAdmission::Decided(ReplaceOutcome::AlreadyTerminal(
                state,
            )));
        }
        let entry_filled = req.leg.is_some()
            && crate::event::entry_filled(events.iter().map(|e| &e.kind), intent_id);
        // The CURRENT lineage, so a second replace addresses the order that
        // actually exists rather than the one the first one retired.
        let Some(current) = crate::event::current_order(events.iter().map(|e| &e.kind), intent_id)
        else {
            return Ok(ReplaceAdmission::Decided(ReplaceOutcome::Unresolved {
                reason: "no ack on file".into(),
            }));
        };

        // 2. Direction guard. Underivable reads as NOT tightening -- fail-closed.
        let tightening = amend_tightening(&intent, &events, req).unwrap_or(false);
        if !tightening {
            let skey = crate::projection::source_key(&intent.source);
            if let Some((scope, taxonomy)) = halt
                .blocking(&HaltScope::Source(skey))
                .or_else(|| held_seat(halt, &intent.source))
            {
                // ABOVE the wire: no PATCH happened, so the venue order rests at
                // its old terms -- strictly the pre-request state.
                return Ok(ReplaceAdmission::Decided(ReplaceOutcome::NotReplaced {
                    reason: format!(
                        "a non-tightening replace of intent {intent_id} was refused at admission \
                         by a {scope:?} halt ({taxonomy:?}); no PATCH was attempted and the order \
                         rests at its old terms"
                    ),
                }));
            }
        }

        if let Some((seat, gate)) = seat {
            let asking = taji_brokerage::intent::OrderSource::Seat(seat.to_string());
            let refused = if intent.source != asking {
                Some(format!(
                    "intent {intent_id} is not {}'s",
                    crate::projection::source_key(&asking)
                ))
            } else {
                let judged = gate.evaluate_replace(&intent, !tightening, clock.now());
                judged.err().map(|why| {
                    format!(
                        "{why}: a widening replace of intent {intent_id} was refused at admission"
                    )
                })
            };
            if let Some(why) = refused {
                return Ok(ReplaceAdmission::Decided(ReplaceOutcome::NotReplaced {
                    reason: format!(
                        "{why}; no PATCH was attempted and the order rests at its old terms"
                    ),
                }));
            }
        }

        // 3. `ReplaceRequested` commit, BEFORE the wire. A journal `Err`
        //    propagates -> the loop escalates a Global JournalUnavailable halt
        //    before the reply, and NO PATCH happened.
        let now = clock.now();
        let basis = crate::event::replace_basis(events.iter().map(|e| &e.kind), intent_id);
        journal
            .append_money(&[NewEvent::new(
                account,
                now,
                EventKind::ReplaceRequested {
                    intent_id,
                    order_id: current.order_id.clone(),
                    leg: req.leg,
                    tranche: req.tranche,
                    basis,
                    limit_price: req.limit_price,
                    stop_price: req.stop_price,
                    broker: current.broker.clone(),
                    reason,
                },
            )])
            .await?;
        Ok(ReplaceAdmission::Requested {
            current,
            entry_filled,
            basis,
        })
    }

    /// A replace's WIRE half: the PATCH and the row its answer books. The
    /// `ReplaceRequested` row is already durable.
    #[allow(clippy::too_many_arguments)] // money-path collaborators passed plainly (handle precedent)
    async fn replace_admitted<J: Journal>(
        account: &str,
        journal: &Arc<J>,
        ops: &Arc<dyn ExecutionOps>,
        token: &str,
        intent_id: uuid::Uuid,
        current: crate::event::CurrentOrder,
        entry_filled: bool,
        basis: usize,
        req: &ReplaceRequest,
        clock: &Clock,
    ) -> Result<ReplaceOutcome, StadiumError> {
        let wire_err =
            match venue_call(&**ops, ops.replace_order(token, &current.order_id, req)).await {
                Ok(ack) => {
                    // The prices are the ACCEPTED ask's: the venue took the PATCH,
                    // so what it acked is what was sent. `ReplaceAck` deliberately
                    // carries no prices of its own -- a second copy of them could
                    // only disagree with the request that produced them.
                    let new_order_id = ack.new_order_id.clone();
                    journal
                        .append_money(&[NewEvent::new(
                            account,
                            clock.now(),
                            EventKind::OrderReplaced {
                                intent_id,
                                old_order_id: ack.replaced_order_id,
                                new_order_id: ack.new_order_id,
                                new_ref: ack.new_ref,
                                basis,
                                limit_price: req.limit_price,
                                stop_price: req.stop_price,
                                broker: ops.broker_id().to_string(),
                            },
                        )])
                        .await?;
                    return Ok(ReplaceOutcome::Replaced { new_order_id });
                }
                Err(e) => e,
            };
        // The venue did nothing, so the leg rests at its old terms whether or
        // not the entry filled.
        if let taji_brokerage::error::BrokerageError::NotInPlace(_) = wire_err {
            return Ok(ReplaceOutcome::NotReplaceable {
                detail: format!(
                    "{wire_err}; the old order {} rests at its old terms",
                    current.order_id
                ),
            });
        }
        if entry_filled {
            // The leg's fate is the adapter's child id, not the journal's: the
            // parent's entry fill cannot name it.
            return Ok(ReplaceOutcome::Unresolved {
                reason: format!(
                    "replace PATCH errored: {wire_err}; the {:?} leg of group {} is not \
                     journal-resolvable (the group's entry filled) -- reconcile is the \
                     recovery",
                    req.leg, current.order_id
                ),
            });
        }
        Ok(match wire_err {
            // The new terms refused: placed anew they would be refused too.
            e @ taji_brokerage::error::BrokerageError::Refused { .. } => {
                ReplaceOutcome::NotReplaced {
                    reason: format!(
                        "replace refused: {e}; the old order {} rests at its old terms",
                        current.order_id
                    ),
                }
            }
            // Refused before the wire: nothing was sent, so nothing moved.
            e @ (taji_brokerage::error::BrokerageError::Unsupported(_)
            | taji_brokerage::error::BrokerageError::NotSent(_)) => ReplaceOutcome::NotReplaced {
                reason: format!(
                    "replace not sent: {e}; the old order {} rests at its old terms",
                    current.order_id
                ),
            },
            e => ReplaceOutcome::Unresolved {
                reason: format!("replace PATCH errored: {e}; the next pass resolves it"),
            },
        })
    }

    /// The batch command. What stays serialized and what is released is stated
    /// in full on this module's doc; this is where it happens.
    ///
    /// Two things worth saying at the code rather than in the doc:
    ///
    /// - the duplicate-id refusal runs BEFORE any pre-wire append, so a batch
    ///   that names one intent twice journals nothing at all. Two ops on one
    ///   id would race each other below the wire, which is exactly the
    ///   interleaving the mailbox exists to forbid;
    /// - a pre-wire durability failure escalates the INSTANT it is recorded,
    ///   not after the join. Ops are admitted in submission order, so
    ///   escalating early is what makes op k+1 see the halt op k raised --
    ///   precisely what it would have seen as the next command in the mailbox.
    #[allow(clippy::too_many_arguments)] // money-path collaborators passed plainly (handle precedent)
    async fn handle_batch<J: Journal>(
        account: &str,
        journal: &Arc<J>,
        gate: &RiskGate,
        ops: &Arc<dyn ExecutionOps>,
        token: &str,
        rate: &mut RateState,
        batch: Vec<BatchOp>,
        clock: &Clock,
        halt: &HaltController<J>,
    ) -> Result<Vec<OpReply>, StadiumError> {
        let mut named = std::collections::BTreeSet::new();
        for op in &batch {
            let id = op.intent_id();
            if !named.insert(id) {
                return Err(StadiumError::Brokerage(format!(
                    "batch names intent {id} twice"
                )));
            }
        }

        let mut pending = Vec::with_capacity(batch.len());
        for op in batch {
            pending.push(match op {
                BatchOp::Submit(intent) => {
                    match Self::admit_submit(account, journal, gate, rate, *intent, clock, halt)
                        .await
                    {
                        Ok(SubmitAdmission::Placeable { intent, now }) => {
                            PendingOp::Submit { intent, now }
                        }
                        Ok(SubmitAdmission::Decided(o)) => {
                            PendingOp::Done(OpReply::Submitted(Ok(o)))
                        }
                        Err(e) => {
                            Self::escalate_durability_failure(halt, &e).await;
                            PendingOp::Done(OpReply::Submitted(Err(e)))
                        }
                    }
                }
                BatchOp::Replace {
                    intent_id,
                    req,
                    reason,
                } => {
                    match Self::admit_replace(
                        account, journal, intent_id, &req, reason, clock, halt, None,
                    )
                    .await
                    {
                        Ok(ReplaceAdmission::Requested {
                            current,
                            entry_filled,
                            basis,
                        }) => PendingOp::Replace {
                            intent_id,
                            current,
                            entry_filled,
                            basis,
                            req,
                        },
                        Ok(ReplaceAdmission::Decided(o)) => {
                            PendingOp::Done(OpReply::Replaced(Ok(o)))
                        }
                        Err(e) => {
                            Self::escalate_durability_failure(halt, &e).await;
                            PendingOp::Done(OpReply::Replaced(Err(e)))
                        }
                    }
                }
                BatchOp::Cancel { intent_id, reason } => {
                    match Self::admit_cancel(account, journal, intent_id, reason, true, clock, halt)
                        .await
                    {
                        Ok(CancelAdmission::Requested {
                            order_id,
                            exits,
                            unsaved,
                        }) => PendingOp::Cancel {
                            intent_id,
                            order_id,
                            exits,
                            unsaved,
                        },
                        Ok(CancelAdmission::Decided(o)) => PendingOp::Done(OpReply::Cancelled(
                            intent_id,
                            Ok(CancelReply::Decided(o)),
                        )),
                        Err(e) => {
                            Self::escalate_durability_failure(halt, &e).await;
                            PendingOp::Done(OpReply::Cancelled(intent_id, Err(e)))
                        }
                    }
                }
            });
        }

        let mut out: Vec<Option<OpReply>> = Vec::with_capacity(pending.len());
        let mut wire: Vec<BatchWire<'_>> = Vec::new();
        for (i, p) in pending.into_iter().enumerate() {
            match p {
                PendingOp::Done(reply) => out.push(Some(reply)),
                PendingOp::Submit { intent, now } => {
                    out.push(None);
                    wire.push(Box::pin(async move {
                        let r =
                            Self::place_admitted(account, journal, ops, token, *intent, now, halt)
                                .await
                                .map(|(outcome, _)| outcome);
                        (i, OpReply::Submitted(r))
                    }));
                }
                PendingOp::Replace {
                    intent_id,
                    current,
                    entry_filled,
                    basis,
                    req,
                } => {
                    out.push(None);
                    wire.push(Box::pin(async move {
                        let r = Self::replace_admitted(
                            account,
                            journal,
                            ops,
                            token,
                            intent_id,
                            current,
                            entry_filled,
                            basis,
                            &req,
                            clock,
                        )
                        .await;
                        (i, OpReply::Replaced(r))
                    }));
                }
                PendingOp::Cancel {
                    intent_id,
                    order_id,
                    exits,
                    unsaved,
                } => {
                    out.push(None);
                    wire.push(Box::pin(async move {
                        let r = Self::cancel_admitted(ops, token, &order_id, exits, unsaved).await;
                        (i, OpReply::Cancelled(intent_id, Ok(r)))
                    }));
                }
            }
        }

        for (i, reply) in join_all(wire).await {
            if let Some(e) = reply.err() {
                Self::escalate_durability_failure(halt, e).await;
            }
            out[i] = Some(reply);
        }
        Ok(out
            .into_iter()
            .map(|o| o.expect("every batch slot is filled exactly once"))
            .collect())
    }
}

/// The risk direction of one amend, when the journal can derive it. `None` =
/// UNDERIVABLE, which every caller must read as "not tightening" -- fail-closed.
///
/// Three derivations, and nothing else:
/// - the POSITION's side, which is [`tighter`]'s convention: an
///   bracket's or OTO's own `side` IS the position's (the
///   ENTRY's),
///   while every other shape reachable here is an EXIT order whose side is the
///   opposite one.
/// - which price is moving: the STOP when the ask carries one, else the limit.
/// - `from`: the price this intent's order currently rests at -- the latest
///   `OrderReplaced` row's value for that axis if the intent has been repriced
///   before, else the intent's own declared price.
fn amend_tightening(
    intent: &OrderIntent,
    events: &[crate::event::Event],
    req: &ReplaceRequest,
) -> Option<bool> {
    let moving_stop = req.stop_price.is_some();
    let to = if moving_stop {
        req.stop_price?
    } else {
        req.limit_price?
    };
    let OrderKind::Order {
        instrument: Instrument::Equity { .. },
        side,
        entry,
        exits,
        ..
    } = &intent.kind
    else {
        return None;
    };
    let position_side = match (entry, exits.is_empty()) {
        (Some(_), false) => *side,
        _ => flip(*side),
    };
    let declared = match (entry, exits.as_slice(), moving_stop) {
        (Some(exec), [], true) => match exec {
            Exec::Stop(p) => Some(*p),
            Exec::StopLimit { stop, .. } => Some(*stop),
            _ => None,
        },
        (Some(exec), [], false) => match exec {
            Exec::Limit(p) => Some(*p),
            Exec::StopLimit { limit, .. } => Some(*limit),
            _ => None,
        },
        (_, [exit], true) => Some(exit.stop.price),
        // A group's limit axis is its TAKE-PROFIT leg's -- the only limit a
        // protective pair carries that a reprice addresses. An OTO has none.
        (_, [exit], false) => exit.take,
        _ => None,
    };
    let from = events
        .iter()
        .rev()
        .find_map(|e| match &e.kind {
            EventKind::OrderReplaced {
                intent_id,
                limit_price,
                stop_price,
                ..
            } if *intent_id == intent.intent_id => {
                if moving_stop {
                    *stop_price
                } else {
                    *limit_price
                }
            }
            _ => None,
        })
        .or(declared)?;
    Some(tighter(position_side, to, from))
}

/// The other side. A protective exit's side is the position's flipped, and this
/// is the only place that flip is spelled in this file.
fn flip(side: Side) -> Side {
    match side {
        Side::Buy => Side::Sell,
        Side::Sell => Side::Buy,
    }
}

/// What an order is for the replay guard: each instrument it trades and the side it trades it on,
/// sorted. An `Order` (equity, option, future, future option, crypto, forex, index; plain,
/// bracket, multibracket or OCO alike) is its one instrument and `side`, the entry's or, with no
/// entry, the closing side its exits share; its exits ride that instrument on the closing side,
/// so they add nothing. A `Spread` is its legs' pairs as a multiset: the venue places one combo,
/// so the legs' listed order is presentation, not the order, while a leg on another contract or
/// side is another order. `ratio`, `effect`, the net's debit or credit word and every price are
/// left out: they size and price the order, and a held spread exit re-prices its net's word
/// (`exits.rs`) under one id.
pub fn order_legs(kind: &OrderKind) -> Vec<(&Instrument, Side)> {
    let mut legs: Vec<_> = match kind {
        OrderKind::Order {
            instrument, side, ..
        } => vec![(instrument, *side)],
        OrderKind::Spread { legs, .. } => legs.iter().map(|l| (&l.instrument, l.side)).collect(),
    };
    legs.sort();
    legs
}

/// Why a submit under `journaled`'s id is not that order again: `IntentIdTaken` for another
/// source, `IntentIdReused` for other [`order_legs`] (skipped when `legs` is `None`).
pub fn reused(
    journaled: &OrderIntent,
    source: &taji_brokerage::intent::OrderSource,
    legs: Option<&[(&Instrument, Side)]>,
) -> Option<RejectReason> {
    if journaled.source != *source {
        return Some(RejectReason::IntentIdTaken {
            intent_id: journaled.intent_id,
            journaled_source: Some(source_name(&journaled.source)),
            submitted_source: source_name(source),
        });
    }
    let journaled_legs = order_legs(&journaled.kind);
    legs.filter(|l| *l != journaled_legs.as_slice())
        .map(|l| RejectReason::IntentIdReused {
            intent_id: journaled.intent_id,
            journaled: legs_words(&journaled_legs),
            submitted: legs_words(l),
        })
}

/// [`order_legs`] as `RejectReason::IntentIdReused` names it: `buy AAPL`, a spread's legs joined
/// by ` / `, each instrument by its id.
fn legs_words(legs: &[(&Instrument, Side)]) -> String {
    legs.iter()
        .map(|(instrument, side)| {
            let side = match side {
                Side::Buy => "buy",
                Side::Sell => "sell",
            };
            format!("{side} {}", instrument.id())
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

/// A source as `RejectReason::IntentIdTaken` names it: its key, an exit spelled apart from
/// its owner, whose key it shares.
fn source_name(source: &taji_brokerage::intent::OrderSource) -> String {
    match source {
        taji_brokerage::intent::OrderSource::Exit(owner) => {
            format!("exit of {}", source_name(owner))
        }
        other => crate::projection::source_key(other),
    }
}

/// Whether an open break holds `source`'s opening orders: a seat's and an exit's for a seat, not a
/// person's or an agent's.
fn is_held_for_break(source: &taji_brokerage::intent::OrderSource) -> bool {
    use taji_brokerage::intent::OrderSource as S;
    match source {
        S::Human | S::Agent(_) => false,
        S::Exit(owner) => is_held_for_break(owner),
        S::Seat(_) | S::EodFlatten | S::EmergencyFlatten | S::Reconciler => true,
    }
}

/// Every instrument key an unconfirmed place of ours may hold, with its intents and, for a
/// single order, its side: an `IntentReceived` with no `OrderAcked`, `IntentRejected` or
/// `OrderTerminated`, the set reconcile Phase A calls unacked. The actor is sequential, so at
/// admission these are the places the venue did not confirm. `except` is the intent being
/// admitted: its own resubmit reaches the dedupe guard, which answers it `AmbiguousSubmit`.
fn unconfirmed(
    events: &[Event],
    except: uuid::Uuid,
) -> BTreeMap<String, Vec<(uuid::Uuid, Option<Side>)>> {
    let mut unacked: BTreeMap<uuid::Uuid, (Vec<String>, Option<Side>)> = BTreeMap::new();
    for event in events {
        match &event.kind {
            EventKind::IntentReceived { intent } if intent.intent_id != except => {
                let held = match &intent.kind {
                    OrderKind::Spread { legs, .. } => {
                        (legs.iter().map(|leg| leg.instrument.id()).collect(), None)
                    }
                    OrderKind::Order {
                        instrument, side, ..
                    } => (vec![instrument.id()], Some(*side)),
                };
                unacked.insert(intent.intent_id, held);
            }
            EventKind::OrderAcked { intent_id, .. }
            | EventKind::IntentRejected { intent_id, .. }
            | EventKind::OrderTerminated { intent_id, .. } => {
                unacked.remove(intent_id);
            }
            _ => {}
        }
    }
    let mut by_key: BTreeMap<String, Vec<(uuid::Uuid, Option<Side>)>> = BTreeMap::new();
    for (id, (keys, side)) in unacked {
        for key in keys {
            by_key.entry(key).or_default().push((id, side));
        }
    }
    by_key
}

/// The refresh loop root runs, less its seats: a pass on each write's answer
/// and every 20 ms, each announced on `changed`.
#[cfg(test)]
pub(crate) fn drive_passes<J: Journal + 'static>(
    account: &str,
    journal: Arc<J>,
    ops: Arc<dyn ExecutionOps>,
    clock: Clock,
    halt: Arc<HaltController<J>>,
    signals: AccountSignals,
) {
    let account = account.to_string();
    let view: Arc<dyn crate::reconcile_ops::ReconcileOps> =
        Arc::new(crate::reconcile_ops::ReconcileView::new(ops));
    tokio::spawn(async move {
        let mut lowered = crate::reconcile::Lowered::new();
        loop {
            tokio::select! {
                () = signals.refresh.notified() => {}
                () = tokio::time::sleep(std::time::Duration::from_millis(20)) => {}
            }
            // Past every row already stamped: the pass reads `[UNIX_EPOCH, now)`.
            let now = clock.now() + jiff::SignedDuration::from_millis(1);
            if let Ok(listed) = view
                .orders_since("tok", &account, jiff::Timestamp::UNIX_EPOCH)
                .await
            {
                let _ = crate::reconcile::reconcile_pass(
                    &account,
                    &journal,
                    &view,
                    &listed,
                    None,
                    "tok",
                    taji_brokerage::FillSource::BrokerWire,
                    None,
                    &mut lowered,
                    now,
                    &halt,
                )
                .await;
            }
            let _ = signals.changed.send(());
        }
    });
}

#[cfg(test)]
mod amend_tightening_oto {
    use super::amend_tightening;
    use rust_decimal::Decimal;
    use taji_brokerage::EquitySession;
    use taji_brokerage::amend::ReplaceRequest;
    use taji_brokerage::intent::{
        Exec, Instrument, OcaMode, OrderIntent, OrderKind, OrderSource, Side, Stop, Tif, Tranche,
    };

    fn oto() -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "A".to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(100, 0),
            ref_price_asof: "2026-09-12T14:00:00Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AAPL".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(Decimal::new(100, 0))),
                exits: vec![Tranche {
                    qty: Decimal::ONE,
                    take: None,
                    stop: Stop {
                        price: Decimal::new(90, 0),
                        limit: None,
                        adjust: None,
                    },
                    oca: OcaMode::default(),
                }],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    /// An OTO holds no take-profit, so a limit reprice has no leg to compare.
    #[test]
    fn a_limit_reprice_is_underivable() {
        let req = ReplaceRequest::new(None, Some(Decimal::new(101, 0)), None).unwrap();
        assert_eq!(amend_tightening(&oto(), &[], &req), None);
    }

    /// The entry's side is the position's, and the stop axis is the OTO's stop.
    #[test]
    fn a_stop_reprice_compares_against_the_stop() {
        let up = ReplaceRequest::new(None, None, Some(Decimal::new(95, 0))).unwrap();
        let down = ReplaceRequest::new(None, None, Some(Decimal::new(85, 0))).unwrap();
        assert_eq!(amend_tightening(&oto(), &[], &up), Some(true));
        assert_eq!(amend_tightening(&oto(), &[], &down), Some(false));
    }
}

#[cfg(test)]
pub mod intent_before_wire_probe {
    use std::sync::Mutex;
    static COMMITTED: Mutex<Vec<uuid::Uuid>> = Mutex::new(Vec::new());

    /// Actions to run, ONCE, when a specific intent reaches the pre-wire commit -- i.e. at the
    /// exact seam between the admission halt check and the pre-dispatch re-check.
    ///
    /// It exists so a test can make a halt latch IN that window, which is otherwise unreachable
    /// from outside `handle`: the window has no await a test can hook and no collaborator it
    /// passes through. Keyed by `intent_id` rather than global, because the whole suite shares
    /// this static and a broad hook would fire inside unrelated tests running in parallel.
    #[allow(clippy::type_complexity)]
    static AT_COMMIT: Mutex<Vec<(uuid::Uuid, Box<dyn Fn() + Send + Sync>)>> =
        Mutex::new(Vec::new());

    pub fn mark_committed(id: uuid::Uuid) {
        COMMITTED.lock().unwrap().push(id);
        // Take the action OUT of the registry before running it, so it fires once and so the
        // lock is not held across arbitrary caller code.
        let action = {
            let mut armed = AT_COMMIT.lock().unwrap();
            armed
                .iter()
                .position(|(want, _)| *want == id)
                .map(|i| armed.remove(i).1)
        };
        if let Some(action) = action {
            action();
        }
    }

    /// Arm `action` to run when `id` reaches the pre-wire commit. Consumed on the first fire.
    pub fn arm_at_commit(id: uuid::Uuid, action: Box<dyn Fn() + Send + Sync>) {
        AT_COMMIT.lock().unwrap().push((id, action));
    }

    pub fn was_committed(id: uuid::Uuid) -> bool {
        COMMITTED.lock().unwrap().contains(&id)
    }
}

/// Load-bearing wire-boundary proof of intent-before-wire. This module is
/// in-crate (unlike `tests/actor_e2e.rs`, which links the non-test `rlib`
/// where `intent_before_wire_probe` is compiled out and therefore
/// unreachable) so `#[cfg(test)]` items ARE visible here. `AssertCommittedBroker`
/// asserts, at the instant of the wire POST, that the durable intent commit
/// already happened -- a direct proof, complementary to (and stronger than)
/// the journal-id-order assertion in `happy_path_commits_intent_before_wire_and_fills`.
#[cfg(test)]
mod intent_before_wire_unit {
    use super::{AccountActor, Clock, RiskGate, SubmitOutcome, intent_before_wire_probe};
    use crate::gate::GateConfig;
    use crate::halt::HaltController;
    use crate::journal::mem::MemJournal;
    use crate::sim::{Script, SimBroker};
    use rust_decimal::Decimal;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use taji_brokerage::EquitySession;
    use taji_brokerage::capabilities::CapabilityMatrix;
    use taji_brokerage::error::BrokerageError;
    use taji_brokerage::execution::{InstrumentPosition, OrderSnapshot};
    use taji_brokerage::intent::{
        Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
        PositionIntentEffect, Side, Tif,
    };
    use taji_brokerage::traits::ExecutionOps;

    /// Broker that asserts, at the instant of POST, that the intent was
    /// already durably committed. If the actor ever POSTs before the durable
    /// `IntentReceived` commit, `was_committed` is false here and this
    /// panics -> the test fails. Wraps `SimBroker` for the read methods this
    /// test doesn't exercise (avoids re-stubbing them).
    struct AssertCommittedBroker {
        inner: SimBroker,
    }

    impl ExecutionOps for AssertCommittedBroker {
        fn broker_id(&self) -> &'static str {
            self.inner.broker_id()
        }

        fn capabilities(&self) -> CapabilityMatrix {
            self.inner.capabilities()
        }

        fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
            self.inner.expected_ref(intent)
        }

        fn place_order(
            &self,
            token: &str,
            intent: &OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            assert!(
                intent_before_wire_probe::was_committed(intent.intent_id),
                "intent-before-wire VIOLATED: place_order reached before the durable intent commit"
            );
            self.inner.place_order(token, intent)
        }

        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.inner.order_status(token, order_id)
        }

        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            self.inner.orders_since(token, account, since)
        }

        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            self.inner.positions(token, account)
        }

        fn cancel_order(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            self.inner.cancel_order(token, order_id)
        }
    }

    fn gate_cfg() -> GateConfig {
        // This test proves intent-before-wire ordering, not staleness. It spawns
        // under `Clock::Wall` and `condor_intent()` stamps `ref_price_asof` via
        // the sanctioned `Clock` API (unlike a bare wall-clock read, which
        // clippy disallows), so age ~= 0 and a realistic max-age keeps the
        // intent fresh while the staleness rule stays genuinely active.
        toml::from_str(
            r#"
            [sources."seat:demo"]
            kill = false
            max_ref_price_age_ms = 60000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["5RH00000/Option"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:demo".position_limits]
        "#,
        )
        .unwrap()
    }

    fn condor_intent() -> OrderIntent {
        // A RECOGNIZED SPX 4-leg iron condor so the rule-4a defined-risk
        // block ADMITS it (an inverted put wing or a non-SPX underlying
        // would reject). Non-round
        // wings (put 22.5 / call 28.5); `ref_price` stamped honestly at
        // M = (28.5 - 1.37) * 100 = 2713 so the cross-check passes.
        let leg = |strike: Decimal, right: OptionRight, side: Side| Leg {
            instrument: Instrument::Option {
                root: "SPX".into(),
                expiry: jiff::civil::date(2026, 7, 6),
                strike,
                right,
            },
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(2713, 2),
            ref_price_asof: Clock::Wall.now(),
            kind: OrderKind::Spread {
                legs: vec![
                    leg(Decimal::new(4975, 0), OptionRight::Put, Side::Sell),
                    leg(Decimal::new(49525, 1), OptionRight::Put, Side::Buy),
                    leg(Decimal::new(5005, 0), OptionRight::Call, Side::Sell),
                    leg(Decimal::new(50335, 1), OptionRight::Call, Side::Buy),
                ],
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(137, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    #[tokio::test]
    async fn post_never_precedes_intent_commit() {
        let journal = Arc::new(MemJournal::new());
        let broker = Arc::new(AssertCommittedBroker {
            inner: SimBroker::new(),
        });
        let halt_dir = tempfile::tempdir().unwrap().keep();
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            halt_dir.clone(),
            Clock::Wall,
        ));
        let handle = AccountActor::spawn(
            "5RH00000",
            journal.clone(),
            RiskGate::new(gate_cfg()),
            broker.clone(),
            "tok",
            Clock::Wall,
            halt,
            crate::actor::AccountSignals::new(),
        );
        let intent = condor_intent();
        broker
            .inner
            .script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
        let out = handle.submit_working(intent.clone()).await.unwrap();
        assert!(matches!(out, SubmitOutcome::Accepted { .. }));
        let _ = std::fs::remove_dir_all(&halt_dir);
    }
}

/// A corrupt attribution store (a leg id folded under TWO
/// underlyings) must, on the close side, drive the gate to REJECT and the actor
/// to LATCH a GLOBAL `ProtocolContradiction` halt -- never a panic, which on
/// the actor mailbox would unwind to a silent zombie process.
#[cfg(test)]
mod attribution_contradiction_halt {
    use super::{AccountActor, Clock, RiskGate, SubmitOutcome};
    use crate::event::{EventKind, NewEvent};
    use crate::gate::{GateConfig, RejectReason};
    use crate::halt::{HaltController, HaltScope, HaltTaxonomy};
    use crate::journal::Journal;
    use crate::journal::mem::MemJournal;
    use crate::sim::SimBroker;
    use rust_decimal::Decimal;
    use std::sync::Arc;
    use taji_brokerage::EquitySession;
    use taji_brokerage::FillSource;
    use taji_brokerage::intent::{
        Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
        PositionIntentEffect, Side, Tif,
    };
    use taji_brokerage::traits::ExecutionOps;

    const ACCT: &str = "5RH00000";

    fn one_leg(underlying: &str, effect: PositionIntentEffect) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: ACCT.into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: Clock::Wall.now(),
            kind: OrderKind::Spread {
                legs: vec![Leg {
                    instrument: Instrument::Option {
                        root: underlying.into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(480, 0),
                        right: OptionRight::Put,
                    },
                    side: Side::Sell,
                    ratio: 1,
                    effect: Some(effect),
                }],
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    /// IntentReceived + OrderAcked + LegFilled for `underlying`, the fill landing
    /// on the SHARED leg id "XSP260706P09019000" -- so two of these on different
    /// underlyings corrupt the attribution store.
    fn seed_combo(underlying: &str, order_id: &str, exec: &str) -> Vec<NewEvent> {
        let intent = one_leg(underlying, PositionIntentEffect::Open);
        let iid = intent.intent_id;
        let now = Clock::Wall.now();
        vec![
            NewEvent::new(ACCT, now, EventKind::IntentReceived { intent }),
            NewEvent::new(
                ACCT,
                now,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: order_id.into(),
                },
            ),
            NewEvent::new(
                ACCT,
                now,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: order_id.into(),
                    instrument_id: "XSP260706P09019000".into(),
                    side: Side::Sell,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: exec.into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        ]
    }

    fn gate_cfg_limit() -> GateConfig {
        toml::from_str(
            r#"
            [sources."seat:demo"]
            kill = false
            max_ref_price_age_ms = 60000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["5RH00000/Option"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:demo".position_limits]
            "5RH00000/XSP" = "4"
        "#,
        )
        .unwrap()
    }

    #[tokio::test]
    async fn close_capacity_contradiction_rejects_and_latches_global_halt() {
        let journal = Arc::new(MemJournal::new());
        // CORRUPT attribution store: the same leg id filled under an XSP intent
        // AND an SPX intent -> leg_underlying["XSP260706P09019000"] = {SPX, XSP}.
        let mut seed = seed_combo("XSP", "o1", "e-1");
        seed.extend(seed_combo("SPX", "o2", "e-2"));
        journal.append_money(&seed).await.unwrap();

        let ops: Arc<dyn ExecutionOps> = Arc::new(SimBroker::new());
        let halt_dir = tempfile::tempdir().unwrap().keep();
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            halt_dir.clone(),
            Clock::Wall,
        ));
        let halt_check = halt.clone();
        let handle = AccountActor::spawn(
            ACCT,
            journal.clone(),
            RiskGate::new(gate_cfg_limit()),
            ops,
            "tok",
            Clock::Wall,
            halt,
            crate::actor::AccountSignals::new(),
        );

        // An all-Close XSP intent reaches the close side, where close_capacity
        // hits the contradiction.
        let out = handle
            .submit(one_leg("XSP", PositionIntentEffect::Close))
            .await
            .unwrap();

        // (a) the submit is REJECTED with the attribution-contradiction reason.
        assert!(
            matches!(&out, SubmitOutcome::Rejected(RejectReason::AttributionContradiction { leg, .. })
                if leg == "XSP260706P09019000"),
            "expected an AttributionContradiction reject, got {out:?}"
        );
        // (b) a GLOBAL ProtocolContradiction halt is LATCHED (fail-closed: every
        //     subsequent intent -- any source -- now blocks at admission).
        assert_eq!(
            halt_check.blocking(&HaltScope::Global),
            Some((HaltScope::Global, HaltTaxonomy::ProtocolContradiction)),
            "the corrupt attribution store must latch a Global ProtocolContradiction halt"
        );
        let _ = std::fs::remove_dir_all(&halt_dir);
    }
}

/// Proof of the spawn-side supervisor (`AccountActor::spawn`, this file):
/// unsupervised, a panic in the per-account execution actor task would unwind the
/// `tokio::spawn`ed mailbox loop with the `JoinHandle` discarded -- invisible
/// until the next caller's `tx.send` hit the closed channel. The supervisor
/// awaits `actor_task` on a SEPARATE task and, on `Err(JoinError)` (panic
/// or cancel), latches `HaltTaxonomy::ActorTaskDied` at `HaltScope::Global`
/// naming the account; a clean `Ok(())` exit (all
/// senders dropped -- an intended shutdown) is benign and latches nothing.
#[cfg(test)]
mod actor_task_died_supervisor {
    use super::{AccountActor, Clock, RiskGate};
    use crate::error::StadiumError;
    use crate::gate::GateConfig;
    use crate::halt::{HaltController, HaltScope, HaltTaxonomy};
    use crate::journal::mem::MemJournal;
    use crate::sim::SimBroker;
    use rust_decimal::Decimal;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use taji_brokerage::EquitySession;
    use taji_brokerage::capabilities::CapabilityMatrix;
    use taji_brokerage::error::BrokerageError;
    use taji_brokerage::execution::{InstrumentPosition, OrderSnapshot};
    use taji_brokerage::intent::{
        Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
        PositionIntentEffect, Side, Tif,
    };
    use taji_brokerage::traits::ExecutionOps;

    const ACCT: &str = "5RH00000";

    /// Broker double that PANICS on `place_order` -- the proof fixture for
    /// Test 1. Wraps `SimBroker` for the read/cancel surfaces this test never
    /// exercises (mirrors `AssertCommittedBroker` in
    /// `intent_before_wire_unit` above).
    struct PanicOnPlaceOrderBroker {
        inner: SimBroker,
    }

    impl ExecutionOps for PanicOnPlaceOrderBroker {
        fn broker_id(&self) -> &'static str {
            self.inner.broker_id()
        }

        fn capabilities(&self) -> CapabilityMatrix {
            self.inner.capabilities()
        }

        fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
            self.inner.expected_ref(intent)
        }

        fn place_order(
            &self,
            _token: &str,
            _intent: &OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            // Fires INSIDE the actor's spawned future when it awaits this
            // future (not at construction time) -- the silent-panic mode the
            // supervisor exists to catch.
            Box::pin(async {
                panic!(
                    "PanicOnPlaceOrderBroker: simulated ops panic on Submit (ActorTaskDied proof fixture)"
                );
            })
        }

        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.inner.order_status(token, order_id)
        }

        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            self.inner.orders_since(token, account, since)
        }

        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            self.inner.positions(token, account)
        }

        fn cancel_order(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            self.inner.cancel_order(token, order_id)
        }
    }

    /// Permissive gate config so a well-formed SPX condor clears admission +
    /// the gate and reaches the ops call (mirrors `gate_cfg` in
    /// `intent_before_wire_unit` above -- this test needs the same "reaches
    /// the wire" property, not a reject).
    fn gate_cfg() -> GateConfig {
        toml::from_str(
            r#"
            [sources."seat:demo"]
            kill = false
            max_ref_price_age_ms = 60000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["5RH00000/Option"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:demo".position_limits]
        "#,
        )
        .unwrap()
    }

    /// A RECOGNIZED SPX 4-leg iron condor (rule-4a defined-risk block admits
    /// it; see `intent_before_wire_unit::condor_intent` above for the same
    /// shape + rationale) -- this test only needs "clears the gate", not a
    /// novel intent shape.
    fn condor_intent() -> OrderIntent {
        let leg = |strike: Decimal, right: OptionRight, side: Side| Leg {
            instrument: Instrument::Option {
                root: "SPX".into(),
                expiry: jiff::civil::date(2026, 7, 6),
                strike,
                right,
            },
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: ACCT.into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(2713, 2),
            ref_price_asof: Clock::Wall.now(),
            kind: OrderKind::Spread {
                legs: vec![
                    leg(Decimal::new(4975, 0), OptionRight::Put, Side::Sell),
                    leg(Decimal::new(49525, 1), OptionRight::Put, Side::Buy),
                    leg(Decimal::new(5005, 0), OptionRight::Call, Side::Sell),
                    leg(Decimal::new(50335, 1), OptionRight::Call, Side::Buy),
                ],
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(137, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    /// Test 1 (the proof): a panic inside the actor's ops call must be
    /// observed by the spawn-side supervisor -- NOT silently swallowed by the
    /// discarded-`JoinHandle` gap. The supervisor runs on a
    /// SEPARATE task from the panicking actor task, so this polls (bounded)
    /// rather than assuming the halt is instantaneous.
    #[tokio::test]
    async fn supervisor_latches_global_halt_when_actor_task_panics() {
        let journal = Arc::new(MemJournal::new());
        let ops: Arc<dyn ExecutionOps> = Arc::new(PanicOnPlaceOrderBroker {
            inner: SimBroker::new(),
        });
        let halt_dir = tempfile::tempdir().unwrap().keep();
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            halt_dir.clone(),
            Clock::Wall,
        ));

        let handle = AccountActor::spawn(
            ACCT,
            journal.clone(),
            RiskGate::new(gate_cfg()),
            ops,
            "tok",
            Clock::Wall,
            halt.clone(),
            crate::actor::AccountSignals::new(),
        );

        // Submit an intent that clears admission + the gate and REACHES the
        // panicking `place_order` call. The actor task panics inside
        // `Self::handle`; the `reply` oneshot `Sender` is dropped mid-unwind
        // (panic seat = unwind), so this `.await` resolves to an ordinary
        // `Err` rather than a propagated panic -- the load-bearing proof is
        // the supervisor's halt latch below, not this return value.
        let submit_res = handle.submit(condor_intent()).await;
        assert!(
            submit_res.is_err(),
            "submit must not report success once its actor task has panicked: {submit_res:?}"
        );

        // The supervisor task is separate from the actor task -- bounded poll,
        // never an instant-fire assumption.
        taji_types::testing::until_async("the supervisor's Global halt", || {
            halt.is_halted(&HaltScope::Global)
        })
        .await;

        assert_eq!(
            halt.blocking(&HaltScope::Global)
                .map(|(_, taxonomy)| taxonomy),
            Some(HaltTaxonomy::ActorTaskDied),
            "the actor-death halt must carry HaltTaxonomy::ActorTaskDied"
        );

        let reason = halt.halt_of(&HaltScope::Global).map(|r| r.reason);
        assert!(
            reason.as_deref().is_some_and(|r| r.contains(ACCT)),
            "the halt reason must name the dead account {ACCT}: {reason:?}"
        );

        let _ = std::fs::remove_dir_all(&halt_dir);
    }

    /// An order the dead task never had answers `NeverSent`; one whose intent is journaled was in
    /// the task's hands and may rest, so its id never does.
    #[tokio::test]
    async fn a_dead_task_never_sent_only_an_order_it_never_had() {
        let journal = Arc::new(MemJournal::new());
        let halt_dir = tempfile::tempdir().unwrap().keep();
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            halt_dir.clone(),
            Clock::Wall,
        ));
        let handle = AccountActor::spawn(
            ACCT,
            journal,
            RiskGate::new(gate_cfg()),
            Arc::new(PanicOnPlaceOrderBroker {
                inner: SimBroker::new(),
            }),
            "tok",
            Clock::Wall,
            halt.clone(),
            crate::actor::AccountSignals::new(),
        );
        let in_hand = condor_intent();
        let died = handle.submit_working(in_hand.clone()).await;
        assert!(matches!(died, Err(StadiumError::Brokerage(_))), "{died:?}");
        let mut changes = halt.changes();
        tokio::time::timeout(
            taji_types::testing::HANG,
            changes.wait_for(|_| halt.is_halted(&HaltScope::Global)),
        )
        .await
        .expect("the supervisor halts")
        .unwrap();

        for sent in [
            handle.submit(condor_intent()).await,
            handle.submit_working(condor_intent()).await,
        ] {
            assert!(
                matches!(sent, Err(StadiumError::NeverSent)),
                "never handed over: {sent:?}"
            );
        }
        let again = handle.submit_working(in_hand).await;
        assert!(
            matches!(again, Err(StadiumError::Brokerage(_))),
            "it may rest: {again:?}"
        );
        let _ = std::fs::remove_dir_all(&halt_dir);
    }

    /// Test 2 (no false-fire): a normally-built actor whose `StadiumHandle`
    /// (the mailbox's only `Sender`) is dropped exits its `rx.recv()` loop
    /// with a clean `Ok(())` -- an INTENDED shutdown, not a panic. The
    /// supervisor must NOT latch a halt for this case.
    #[tokio::test]
    async fn supervisor_does_not_fire_on_clean_actor_shutdown() {
        let journal = Arc::new(MemJournal::new());
        let ops: Arc<dyn ExecutionOps> = Arc::new(SimBroker::new());
        let halt_dir = tempfile::tempdir().unwrap().keep();
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            halt_dir.clone(),
            Clock::Wall,
        ));

        let handle = AccountActor::spawn(
            ACCT,
            journal.clone(),
            RiskGate::new(gate_cfg()),
            ops,
            "tok",
            Clock::Wall,
            halt.clone(),
            crate::actor::AccountSignals::new(),
        );

        // Drop the ONLY sender -- the actor loop's `rx.recv()` returns `None`,
        // the `while let` exits, and the actor task future resolves `Ok(())`.
        drop(handle);

        // The supervisor lets go of its halt controller only once it has seen
        // the actor's end and done all it does about it.
        taji_types::testing::until_async("the supervisor's end", || Arc::strong_count(&halt) == 1)
            .await;

        assert!(
            !halt.is_halted(&HaltScope::Global),
            "a clean actor-task exit (Ok(())) must NOT latch a Global halt"
        );

        let _ = std::fs::remove_dir_all(&halt_dir);
    }
}

/// The halt checks, driven END-TO-END through the real `handle`: a latched halt, a real journal
/// fold, the real gate, the real `SimBroker`.
#[cfg(test)]
mod halt_checks {
    use super::{AccountActor, Clock, RiskGate, SubmitOutcome, intent_before_wire_probe};
    use crate::error::{JournalError, StadiumError};
    use crate::event::{Event, EventId, EventKind, NewEvent};
    use crate::gate::{GateConfig, RejectReason};
    use crate::halt::{HaltController, HaltScope, HaltTaxonomy, Holder};
    use crate::journal::mem::MemJournal;
    use crate::journal::{AppendOutcome, Journal};
    use crate::sim::SimBroker;
    use rust_decimal::Decimal;
    use std::future::Future;
    use std::io::Write as _;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::{
        Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif,
    };

    pub(super) const ACCOUNT: &str = "5RH00000";
    pub(super) const ALPHA: &str = "seat:alpha";

    pub(super) fn gate_cfg() -> GateConfig {
        toml::from_str(
            r#"
            [sources."seat:alpha"]
            kill = false
            max_ref_price_age_ms = 600000
            capped_only = false
            max_intents_per_minute = 1000
            notional_cap = "250000"
            allow = ["5RH00000/Equity"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:alpha".position_limits]
        "#,
        )
        .unwrap()
    }

    /// `ref_price_asof` through the sanctioned `Clock` API so the gate's staleness rule stays
    /// genuinely active while the intent is fresh (the reason `sim::tests_support::equity_intent`
    /// -- whose stamp is a fixed 2026 literal -- is not reused here).
    pub(super) fn equity_intent(seat: &str, symbol: &str, side: Side, qty: i64) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: ACCOUNT.into(),
            source: OrderSource::Seat(seat.into()),
            ref_price: Decimal::new(10000, 2),
            ref_price_asof: Clock::Wall.now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.into(),
                },
                side,
                qty: Decimal::new(qty, 0),
                entry: Some(Exec::Moo),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    /// Journal a FILLED long of `qty` shares -- the overnight book a scheduled flatten
    /// exists to close. Written through the real journal so the actor's own fold reads it.
    pub(super) async fn seed_long(journal: &Arc<MemJournal>, symbol: &str, qty: i64) {
        let iid = taji_brokerage::ids::mint("intent");
        let ts = Clock::Wall.now();
        let mut intent = equity_intent("alpha", symbol, Side::Buy, qty);
        intent.intent_id = iid;
        journal
            .append_money(&[
                NewEvent::new(ACCOUNT, ts, EventKind::IntentReceived { intent }),
                NewEvent::new(
                    ACCOUNT,
                    ts,
                    EventKind::OrderAcked {
                        native_id: None,
                        intent_id: iid,
                        broker: "sim".into(),
                        order_id: format!("seed-{iid}"),
                    },
                ),
                NewEvent::new(
                    ACCOUNT,
                    ts,
                    EventKind::LegFilled {
                        intent_id: iid,
                        broker: "sim".into(),
                        order_id: format!("seed-{iid}"),
                        instrument_id: symbol.into(),
                        side: Side::Buy,
                        price: Decimal::new(10000, 2),
                        quantity: Decimal::new(qty, 0),
                        fee: None,
                        fee_in_kind: None,
                        execution_id: format!("x-{iid}"),
                        fill_source: taji_brokerage::FillSource::BrokerWire,
                        role: None,
                        tranche: None,
                    },
                ),
                // Terminal, so the seeding BUY is not itself a working order.
                NewEvent::new(
                    ACCOUNT,
                    ts,
                    EventKind::OrderTerminated {
                        intent_id: iid,
                        order_id: format!("seed-{iid}"),
                        state: crate::event::TerminalState::Filled,
                        terminal_source: crate::event::TerminalSource::BrokerWire,
                        broker: "sim".into(),
                        why: None,
                    },
                ),
            ])
            .await
            .unwrap();
    }

    fn temp_dir() -> std::path::PathBuf {
        tempfile::tempdir().unwrap().keep()
    }

    /// Every scope a finding on `A` latches holds the seat alone: the human and the agent are
    /// never refused for a break.
    #[tokio::test]
    async fn a_human_intent_is_never_refused_for_a_break() {
        let sources = crate::boot::AccountSources::from_pairs(
            ["human", "agent:taji-agent", ALPHA].map(|s| (ACCOUNT.to_string(), s.to_string())),
        );
        let dir = temp_dir();
        let journal = Arc::new(MemJournal::new());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.clone(),
            Clock::Wall,
        ));
        for scope in sources.scopes(ACCOUNT).unwrap() {
            halt.halt(scope, HaltTaxonomy::HumanFlatten, "a break on the account")
                .await;
        }
        let handle = AccountActor::spawn(
            ACCOUNT,
            journal,
            RiskGate::new(gate_cfg()),
            Arc::new(SimBroker::with_clock(Clock::Wall)),
            "tok",
            Clock::Wall,
            halt,
            crate::actor::AccountSignals::new(),
        );
        for source in [OrderSource::Human, OrderSource::Agent("taji-agent".into())] {
            let mut intent = equity_intent("alpha", "ALAB", Side::Buy, 1);
            intent.source = source.clone();
            let out = handle.submit_working(intent).await.unwrap();
            assert!(
                !matches!(out, SubmitOutcome::Rejected(RejectReason::Halted { .. })),
                "{source:?} passes admission, got {out:?}"
            );
        }
        let out = handle
            .submit_working(equity_intent("alpha", "ALAB", Side::Buy, 1))
            .await
            .unwrap();
        assert!(
            matches!(
                &out,
                SubmitOutcome::Rejected(RejectReason::Halted { scope, .. })
                    if *scope == HaltScope::Source(ALPHA.into())
            ),
            "{out:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The PRE-DISPATCH check site, reached through the `intent_before_wire_probe`
    /// seam: the halt latches in the window between admission and dispatch, which is precisely
    /// where the second check exists. The intent is rejected there, leaving the
    /// committed-but-never-POSTed intent that check has always left.
    #[tokio::test]
    async fn a_halt_latching_before_dispatch_rejects_there() {
        let dir = temp_dir();
        let journal = Arc::new(MemJournal::new());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.clone(),
            Clock::Wall,
        ));
        seed_long(&journal, "ALAB", 3).await;
        // NOTHING is halted at admission.
        let intent = equity_intent("alpha", "ALAB", Side::Sell, 3);
        let latcher = halt.clone();
        intent_before_wire_probe::arm_at_commit(
            intent.intent_id,
            Box::new(move || {
                latcher.latch(
                    HaltScope::Source(ALPHA.to_string()),
                    HaltTaxonomy::FeedStale,
                    "the feed died between admission and dispatch",
                );
            }),
        );

        let handle = AccountActor::spawn(
            ACCOUNT,
            journal.clone(),
            RiskGate::new(gate_cfg()),
            Arc::new(SimBroker::with_clock(Clock::Wall)),
            "tok",
            Clock::Wall,
            halt.clone(),
            crate::actor::AccountSignals::new(),
        );
        let out = handle.submit_working(intent.clone()).await.unwrap();
        assert!(
            halt.is_halted(&HaltScope::Source(ALPHA.to_string())),
            "the hook must have latched the halt mid-handle"
        );
        assert!(
            matches!(
                out,
                SubmitOutcome::Rejected(RejectReason::Halted {
                    taxonomy: HaltTaxonomy::FeedStale,
                    ..
                })
            ),
            "the pre-dispatch check must reject, got {out:?}"
        );
        // The pre-dispatch reject leaves the intent COMMITTED and never POSTed -- the
        // documented crash-mid-POST class.
        let evs = journal.events_since(ACCOUNT, None).await.unwrap();
        assert!(
            evs.iter().any(|e| matches!(&e.kind,
                EventKind::IntentReceived { intent: i } if i.intent_id == intent.intent_id)),
            "the pre-wire commit happened before the reject"
        );
        assert!(
            !evs.iter().any(|e| matches!(&e.kind,
                EventKind::OrderAcked { intent_id, .. } if *intent_id == intent.intent_id)),
            "nothing reached the wire"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same window as [`a_halt_latching_before_dispatch_rejects_there`], under a hold.
    #[tokio::test]
    async fn a_hold_latched_after_admission_refuses_before_dispatch() {
        use futures_util::FutureExt;
        let dir = temp_dir();
        let journal = Arc::new(MemJournal::new());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.clone(),
            Clock::Wall,
        ));
        let intent = equity_intent("alpha", "ALAB", Side::Buy, 3);
        let holder = halt.clone();
        intent_before_wire_probe::arm_at_commit(
            intent.intent_id,
            Box::new(move || {
                let held = holder
                    .hold(
                        "alpha",
                        Holder::Person,
                        "held between admission and dispatch",
                    )
                    .now_or_never();
                assert!(
                    matches!(held, Some(Ok(true))),
                    "the hook holds the seat mid-handle"
                );
            }),
        );

        let handle = AccountActor::spawn(
            ACCOUNT,
            journal.clone(),
            RiskGate::new(gate_cfg()),
            Arc::new(SimBroker::with_clock(Clock::Wall)),
            "tok",
            Clock::Wall,
            halt.clone(),
            crate::actor::AccountSignals::new(),
        );
        let out = handle.submit_working(intent.clone()).await.unwrap();
        assert!(!halt.held(ALPHA).is_empty(), "the hook held the seat");
        assert!(
            matches!(
                &out,
                SubmitOutcome::Rejected(RejectReason::Halted { scope, taxonomy })
                    if *scope == HaltScope::Source(ALPHA.into())
                        && *taxonomy == HaltTaxonomy::Requested
            ),
            "the pre-dispatch check must refuse, got {out:?}"
        );
        let evs = journal.events_since(ACCOUNT, None).await.unwrap();
        assert!(
            evs.iter().any(|e| matches!(&e.kind,
                EventKind::IntentReceived { intent: i } if i.intent_id == intent.intent_id)),
            "the pre-wire commit happened before the refusal"
        );
        assert!(
            !evs.iter().any(|e| matches!(&e.kind,
                EventKind::OrderAcked { intent_id, .. } if *intent_id == intent.intent_id)),
            "nothing reached the wire"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A [`MemJournal`] on a disk that takes no append while `full`.
    struct FullDisk {
        inner: MemJournal,
        full: AtomicBool,
    }

    type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, JournalError>> + Send + 'a>>;

    impl Journal for FullDisk {
        fn durable(&self) -> bool {
            self.inner.durable()
        }
        fn append_money_reporting<'a>(
            &'a self,
            events: &'a [NewEvent],
        ) -> Answer<'a, Vec<AppendOutcome>> {
            if self.full.load(Ordering::SeqCst) {
                return Box::pin(async { Err(JournalError::Unavailable("disk full".into())) });
            }
            self.inner.append_money_reporting(events)
        }
        fn events_since<'a>(
            &'a self,
            stream_id: &'a str,
            after: Option<EventId>,
        ) -> Answer<'a, Vec<Event>> {
            self.inner.events_since(stream_id, after)
        }
        fn intent_stream<'a>(&'a self, intent_id: uuid::Uuid) -> Answer<'a, Option<String>> {
            self.inner.intent_stream(intent_id)
        }
        fn events_in_range<'a>(
            &'a self,
            stream_id: &'a str,
            start: jiff::Timestamp,
            end: jiff::Timestamp,
        ) -> Answer<'a, Vec<Event>> {
            self.inner.events_in_range(stream_id, start, end)
        }
        fn stream_ids(&self) -> Answer<'_, Vec<String>> {
            self.inner.stream_ids()
        }
    }

    /// A cancel on a full disk still reaches the venue and says at once that it is not
    /// recorded, trading halted; one on the way to another order stays unsent.
    #[tokio::test(start_paused = true)]
    async fn a_cancel_on_a_full_disk_still_reaches_the_venue_unless_an_order_follows_it() {
        use taji_brokerage::traits::ExecutionOps;

        let journal = Arc::new(FullDisk {
            inner: MemJournal::new(),
            full: AtomicBool::new(false),
        });
        let sim = Arc::new(SimBroker::with_clock(Clock::Wall));
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            temp_dir(),
            Clock::Wall,
        ));
        let handle = AccountActor::spawn(
            ACCOUNT,
            journal.clone(),
            RiskGate::new(gate_cfg()),
            sim.clone(),
            "tok",
            Clock::Wall,
            halt.clone(),
            crate::actor::AccountSignals::new(),
        );
        let mut order = equity_intent("alpha", "AMD", Side::Buy, 1);
        order.source = OrderSource::Human;
        if let OrderKind::Order { entry, .. } = &mut order.kind {
            *entry = Some(Exec::Limit(Decimal::ONE));
        }
        let id = order.intent_id;
        let placed = handle.submit_working(order).await.unwrap();
        assert!(
            matches!(placed, SubmitOutcome::Accepted { .. }),
            "{placed:?}"
        );

        let state = async || {
            let mut listed = (sim.orders_since("tok", ACCOUNT, jiff::Timestamp::UNIX_EPOCH))
                .await
                .unwrap();
            assert_eq!(listed.len(), 1);
            listed.remove(0).state
        };
        let working = state().await;
        journal.full.store(true, Ordering::SeqCst);
        let step = handle.cancel_if_saved(id, "move").await;
        assert!(matches!(step, Err(StadiumError::Journal(_))), "{step:?}");
        assert_eq!(state().await, working);

        let asked = tokio::time::Instant::now();
        let answered = handle.cancel_and_resolve(id, "cancel").await;
        assert_eq!(
            state().await,
            "canceled",
            "the cancel answered {answered:?}"
        );
        assert_eq!(
            answered.unwrap(),
            crate::actor::CancelOutcome::Unresolved {
                reason: "the venue has the request; Taji could not record it: \
                         journal unavailable: disk full"
                    .into()
            }
        );
        assert_eq!(asked.elapsed(), std::time::Duration::ZERO);
        assert!(halt.is_halted(&HaltScope::Global));
    }

    /// A logger over stderr, counting the lines it could not write.
    struct Stderr(Arc<AtomicUsize>);

    impl tracing::Subscriber for Stderr {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            if writeln!(std::io::stderr(), "{event:?}").is_err() {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    const UNWRITABLE: &str = "STADIUM_TEST_UNWRITABLE_STDERR";

    /// A full disk fails the journal, the halt's record of it and the log line that says so. The
    /// task outlives all three: once the disk has room, an order is still answered.
    #[test]
    fn heavy_a_full_disk_leaves_the_order_task_answering() {
        if std::env::var_os(UNWRITABLE).is_some() {
            std::panic::set_hook(Box::new(|why| println!("{why}")));
            return answers_past_a_full_disk();
        }
        // Stderr is the process's own, so the disk fills in a child whose stderr nobody reads.
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "actor::halt_checks::heavy_a_full_disk_leaves_the_order_task_answering",
                "--nocapture",
            ])
            .env(UNWRITABLE, "1")
            .stderr(writer)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && said.contains("1 passed"),
            "{said}"
        );
    }

    #[tokio::main(flavor = "current_thread")]
    async fn answers_past_a_full_disk() {
        let unlogged = Arc::new(AtomicUsize::new(0));
        let _logger = tracing::subscriber::set_default(Stderr(unlogged.clone()));
        let dir = tempfile::tempdir().unwrap().keep().join("halt");
        let journal = Arc::new(FullDisk {
            inner: MemJournal::new(),
            full: AtomicBool::new(true),
        });
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.clone(),
            Clock::Wall,
        ));
        // A file where the halt directory goes: no record can be written under it.
        std::fs::write(&dir, "").unwrap();
        let handle = AccountActor::spawn(
            ACCOUNT,
            journal.clone(),
            RiskGate::new(gate_cfg()),
            Arc::new(SimBroker::with_clock(Clock::Wall)),
            "tok",
            Clock::Wall,
            halt.clone(),
            crate::actor::AccountSignals::new(),
        );
        let order = || equity_intent("alpha", "AMD", Side::Buy, 1);

        let first = handle.submit_working(order()).await;
        assert!(
            matches!(
                first,
                Err(StadiumError::Journal(JournalError::Unavailable(_)))
            ),
            "{first:?}"
        );
        assert_eq!(unlogged.load(Ordering::SeqCst), 2, "history and HALTED");
        journal.full.store(false, Ordering::SeqCst);
        let second = handle.submit_working(order()).await;
        let Ok(SubmitOutcome::Rejected(reason)) = &second else {
            panic!("the task is gone: {second:?}");
        };
        assert_eq!(reason.to_string(), "trading is halted");

        // Each other record a halt directory takes fails the same way.
        let seat = HaltScope::Source(ALPHA.into());
        assert!(halt.latch(seat.clone(), HaltTaxonomy::Other, "a test's"));
        assert!(halt.lift(&seat));
        assert!(halt.hold("alpha", Holder::Person, "stop").await.is_err());
        assert!(halt.release("alpha", Holder::Person).await);
        assert_eq!(unlogged.load(Ordering::SeqCst), 9);
        std::fs::remove_file(&dir).unwrap();
    }
}

/// `Command::Batch`: what the module doc says is serialized, and what is not.
#[cfg(test)]
mod instrument_pending {
    use super::halt_checks::{ACCOUNT, ALPHA, equity_intent, gate_cfg, seed_long};
    use super::{
        AccountActor, Clock, RiskGate, StadiumHandle, SubmitOutcome, intent_before_wire_probe,
    };
    use crate::discrepancy::{Discrepancy, DiscrepancyKind, QuietMark, Resolution, break_id};
    use crate::error::StadiumError;
    use crate::event::{EventKind, NewEvent};
    use crate::gate::RejectReason;
    use crate::halt::{HaltController, HaltScope};
    use crate::journal::Journal;
    use crate::journal::mem::MemJournal;
    use crate::projection::Projections;
    use crate::sim::SimBroker;
    use rust_decimal::Decimal;
    use std::sync::Arc;
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::{
        Exec, Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
        PositionIntentEffect, Side, Stop, Tif, Tranche,
    };
    use taji_brokerage::traits::ExecutionOps;

    const OPTION_LEG: &str = "SPXW260810C06425000";

    fn discrepancy(instrument: &str) -> Discrepancy {
        Discrepancy {
            break_id: break_id(ACCOUNT, instrument, Clock::Wall.now()),
            account: ACCOUNT.into(),
            instrument: instrument.into(),
            owner: Some(ALPHA.into()),
            kind: DiscrepancyKind::QuantityShort,
            expected: Decimal::new(3, 0),
            actual: Decimal::ONE,
            structure: vec![],
        }
    }

    fn quiet() -> QuietMark {
        QuietMark {
            last_order_event: 0,
            venue_cum: Decimal::ZERO,
            in_flight: Decimal::ZERO,
        }
    }

    async fn open_break(journal: &Arc<MemJournal>, instrument: &str) -> uuid::Uuid {
        let discrepancy = discrepancy(instrument);
        let id = discrepancy.break_id;
        journal
            .append_money(&[NewEvent::new(
                ACCOUNT,
                Clock::Wall.now(),
                EventKind::DiscrepancyOpened {
                    discrepancy,
                    quiet: quiet(),
                },
            )])
            .await
            .unwrap();
        id
    }

    async fn resolve(journal: &Arc<MemJournal>, instrument: &str, break_id: uuid::Uuid) {
        journal
            .append_money(&[NewEvent::new(
                ACCOUNT,
                Clock::Wall.now(),
                EventKind::DiscrepancyResolved {
                    break_id,
                    account: ACCOUNT.into(),
                    instrument: instrument.into(),
                    resolution: Resolution::Converged,
                },
            )])
            .await
            .unwrap();
    }

    fn actor(journal: &Arc<MemJournal>) -> (StadiumHandle, Arc<HaltController<MemJournal>>) {
        actor_on(journal, Arc::new(SimBroker::with_clock(Clock::Wall)))
    }

    /// An excess the venue states no average for is adopted and its break resolved, so a seat's
    /// open stops being held.
    #[tokio::test]
    async fn an_excess_adopted_without_a_venue_average_leaves_no_break_to_hold_a_seat_open() {
        use crate::discrepancy::{
            HUMAN_POLICY, declared_policies, open_breaks, to_events, transitions,
        };
        let human = crate::projection::source_key(&OrderSource::Human);
        let journal = Arc::new(MemJournal::new());
        journal
            .append_money(&[NewEvent::new(
                ACCOUNT,
                Clock::Wall.now(),
                EventKind::PolicyDeclared {
                    source: human.clone(),
                    policy: HUMAN_POLICY,
                },
            )])
            .await
            .unwrap();
        seed_long(&journal, "ALAB", 3).await;
        let listed = [taji_brokerage::execution::InstrumentPosition {
            instrument_id: "ALAB".into(),
            side_quantity: Decimal::new(5, 0),
            avg_entry_price: None,
            current_price: None,
        }];
        let excess = Discrepancy {
            break_id: uuid::Uuid::nil(),
            owner: None,
            kind: DiscrepancyKind::QuantityExcess,
            expected: Decimal::new(3, 0),
            actual: Decimal::new(5, 0),
            ..discrepancy("ALAB")
        };
        let open_buy = equity_intent("alpha", "ALAB", Side::Buy, 1);
        let mut refused = Vec::new();
        for _ in 0..2 {
            let events = journal.events_since(ACCOUNT, None).await.unwrap();
            let now = Clock::Wall.now();
            let t = transitions(
                ACCOUNT,
                &open_breaks(&events).unwrap(),
                &[(excess.clone(), quiet())],
                now,
                &declared_policies(&events),
                &crate::reconcile::adoptable_keys(&events, ACCOUNT),
                &listed,
                &std::collections::BTreeMap::new(),
            );
            journal
                .append_money(&to_events(
                    ACCOUNT,
                    now,
                    &t,
                    "sim",
                    &std::collections::BTreeSet::new(),
                ))
                .await
                .unwrap();
            let events = journal.events_since(ACCOUNT, None).await.unwrap();
            refused.push(AccountActor::pending_block(
                ACCOUNT,
                &human,
                &open_buy,
                &Projections::from_events(&events),
                &open_breaks(&events).unwrap(),
                &Default::default(),
            ));
        }
        assert!(
            matches!(
                &refused[..],
                [Some(RejectReason::InstrumentPending { .. }), None]
            ),
            "the sighting holds the open, the adopt releases it: {refused:?}"
        );
    }

    fn actor_on(
        journal: &Arc<MemJournal>,
        ops: Arc<dyn ExecutionOps>,
    ) -> (StadiumHandle, Arc<HaltController<MemJournal>>) {
        let dir = tempfile::tempdir().unwrap().keep();
        let halt = Arc::new(HaltController::new(journal.clone(), dir, Clock::Wall));
        let handle = AccountActor::spawn(
            ACCOUNT,
            journal.clone(),
            RiskGate::new(gate_cfg()),
            ops,
            "tok",
            Clock::Wall,
            halt.clone(),
            crate::actor::AccountSignals::new(),
        );
        (handle, halt)
    }

    fn option_intent(strike: i64, effect: PositionIntentEffect) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: ACCOUNT.into(),
            source: OrderSource::Seat("alpha".into()),
            ref_price: Decimal::new(100, 0),
            ref_price_asof: Clock::Wall.now(),
            kind: OrderKind::Spread {
                legs: vec![Leg {
                    instrument: Instrument::Option {
                        root: "SPXW".into(),
                        expiry: jiff::civil::date(2026, 8, 10),
                        strike: Decimal::new(strike, 0),
                        right: OptionRight::Call,
                    },
                    side: Side::Buy,
                    ratio: 1,
                    effect: Some(effect),
                }],
                qty: Decimal::ONE,
                net: NetPrice::Debit(Decimal::ONE),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    fn is_pending(out: &SubmitOutcome) -> bool {
        matches!(
            out,
            SubmitOutcome::Rejected(RejectReason::InstrumentPending { .. })
        )
    }

    /// A venue whose every place times out after the request left.
    struct UnconfirmedVenue(SimBroker);

    impl ExecutionOps for UnconfirmedVenue {
        fn broker_id(&self) -> &'static str {
            self.0.broker_id()
        }
        fn capabilities(&self) -> taji_brokerage::capabilities::CapabilityMatrix {
            self.0.capabilities()
        }
        fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
            self.0.expected_ref(intent)
        }
        fn place_order(
            &self,
            _token: &str,
            _intent: &OrderIntent,
        ) -> Boxed<'_, taji_brokerage::execution::OrderSnapshot> {
            Box::pin(async {
                Err(taji_brokerage::BrokerageError::AckedUnconfirmed(
                    "timed out after the request left".into(),
                ))
            })
        }
        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Boxed<'_, taji_brokerage::execution::OrderSnapshot> {
            self.0.order_status(token, order_id)
        }
        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Boxed<'_, Vec<taji_brokerage::execution::OrderSnapshot>> {
            self.0.orders_since(token, account, since)
        }
        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Boxed<'_, Vec<taji_brokerage::execution::InstrumentPosition>> {
            self.0.positions(token, account)
        }
        fn cancel_order(&self, token: &str, order_id: &str) -> Boxed<'_, ()> {
            self.0.cancel_order(token, order_id)
        }
    }

    fn unconfirmed_actor(journal: &Arc<MemJournal>) -> StadiumHandle {
        actor_on(
            journal,
            Arc::new(UnconfirmedVenue(SimBroker::with_clock(Clock::Wall))),
        )
        .0
    }

    /// `equity_intent` at market: a Moo in its dead window is refused `cutoff` before the place.
    fn market_intent(seat: &str, symbol: &str, side: Side, qty: i64) -> OrderIntent {
        let mut intent = equity_intent(seat, symbol, side, qty);
        if let OrderKind::Order { entry, .. } = &mut intent.kind {
            *entry = Some(Exec::Market);
        }
        intent
    }

    fn is_unconfirmed(out: &Result<SubmitOutcome, StadiumError>) -> bool {
        matches!(
            out,
            Ok(SubmitOutcome::Rejected(
                RejectReason::IntentUnconfirmed { .. }
            ))
        )
    }

    /// A place the venue may hold is ambiguous, not failed: nothing is journaled after
    /// the intent, so reconcile Phase A adopts it or ends it lost.
    #[tokio::test]
    async fn an_unconfirmed_place_answers_ambiguous_submit() {
        let journal = Arc::new(MemJournal::new());
        let handle = unconfirmed_actor(&journal);
        let intent = market_intent("alpha", "ALAB", Side::Buy, 2);
        let intent_id = intent.intent_id;

        let out = handle.submit_working(intent).await;
        assert!(
            matches!(&out, Err(StadiumError::AmbiguousSubmit { intent_id: i, .. }) if *i == intent_id),
            "{out:?}"
        );
        let events = journal.events_since(ACCOUNT, None).await.unwrap();
        assert!(
            matches!(&events.last().unwrap().kind,
                EventKind::IntentReceived { intent } if intent.intent_id == intent_id),
            "{events:?}"
        );
    }

    /// Re-placing an unconfirmed order rests two: a second opening order on its instrument
    /// waits for reconcile, and so does a reduce-only close behind an unconfirmed one on its
    /// side; the first such close and another instrument pass.
    #[tokio::test]
    async fn a_second_opening_order_on_an_unconfirmed_instrument_is_refused() {
        let journal = Arc::new(MemJournal::new());
        seed_long(&journal, "ALAB", 3).await;
        let handle = unconfirmed_actor(&journal);
        let first = market_intent("alpha", "ALAB", Side::Buy, 2);
        let first_id = first.intent_id;
        let out = handle.submit_working(first).await;
        assert!(
            matches!(out, Err(StadiumError::AmbiguousSubmit { .. })),
            "{out:?}"
        );

        let out = handle
            .submit_working(market_intent("alpha", "ALAB", Side::Buy, 2))
            .await;
        assert_eq!(
            out.unwrap(),
            SubmitOutcome::Rejected(RejectReason::IntentUnconfirmed {
                instrument: "ALAB".into(),
                intent_id: first_id,
            })
        );
        let close = market_intent("alpha", "ALAB", Side::Sell, 3);
        let close_id = close.intent_id;
        let out = handle.submit_working(close).await;
        assert!(
            matches!(out, Err(StadiumError::AmbiguousSubmit { .. })),
            "Sell 3 closes a long 3: {out:?}"
        );
        let out = handle
            .submit_working(market_intent("alpha", "ALAB", Side::Sell, 3))
            .await;
        assert_eq!(
            out.unwrap(),
            SubmitOutcome::Rejected(RejectReason::IntentUnconfirmed {
                instrument: "ALAB".into(),
                intent_id: close_id,
            }),
            "a second close behind an unconfirmed one would short 3"
        );
        let out = handle
            .submit_working(market_intent("alpha", "QQQ", Side::Buy, 1))
            .await;
        assert!(!is_unconfirmed(&out), "another instrument: {out:?}");
    }

    #[tokio::test]
    async fn an_open_on_a_pending_instrument_is_refused_and_nothing_halts() {
        let journal = Arc::new(MemJournal::new());
        seed_long(&journal, "ALAB", 3).await;
        let break_id = open_break(&journal, "ALAB").await;
        let (handle, halt) = actor(&journal);

        let intent = equity_intent("alpha", "ALAB", Side::Buy, 2);
        let intent_id = intent.intent_id;
        let out = handle.submit_working(intent).await.unwrap();
        let want = RejectReason::InstrumentPending {
            instrument: "ALAB".into(),
            break_id,
        };
        assert_eq!(out, SubmitOutcome::Rejected(want.clone()));

        let events = journal.events_since(ACCOUNT, None).await.unwrap();
        assert!(matches!(
            &events.last().unwrap().kind,
            EventKind::IntentRejected { intent_id: i, reason } if *i == intent_id && *reason == want
        ));
        assert!(
            !events
                .iter()
                .any(|e| matches!(e.kind, EventKind::Halted { .. }))
        );
        assert!(!halt.is_halted(&HaltScope::Source(ALPHA.into())));
        // Intent-before-wire: an uncommitted intent was never POSTed.
        assert!(!intent_before_wire_probe::was_committed(intent_id));
    }

    /// A break holds a seat's orders, never a person's or an agent's.
    #[tokio::test]
    async fn a_person_and_an_agent_open_on_a_pending_instrument_a_seat_cannot() {
        let journal = Arc::new(MemJournal::new());
        seed_long(&journal, "ALAB", 3).await;
        open_break(&journal, "ALAB").await;
        let (handle, _halt) = actor(&journal);

        for source in [
            OrderSource::Human,
            OrderSource::Agent("taji-agent".into()),
            OrderSource::Exit(Box::new(OrderSource::Human)),
            OrderSource::Exit(Box::new(OrderSource::Agent("taji-agent".into()))),
        ] {
            let mut intent = equity_intent("alpha", "ALAB", Side::Buy, 2);
            intent.source = source.clone();
            let out = handle.submit_working(intent).await.unwrap();
            assert!(
                !is_pending(&out),
                "{source:?} is never held by a break: {out:?}"
            );
        }
        for source in [
            OrderSource::Seat("alpha".into()),
            OrderSource::Exit(Box::new(OrderSource::Seat("alpha".into()))),
        ] {
            let mut intent = equity_intent("alpha", "ALAB", Side::Buy, 2);
            intent.source = source.clone();
            let out = handle.submit_working(intent).await.unwrap();
            assert!(is_pending(&out), "{source:?} is held: {out:?}");
        }
    }

    #[tokio::test]
    async fn a_reduce_only_close_passes_the_pending_block() {
        let journal = Arc::new(MemJournal::new());
        seed_long(&journal, "ALAB", 3).await;
        open_break(&journal, "ALAB").await;
        let (handle, _halt) = actor(&journal);

        let out = handle
            .submit_working(equity_intent("alpha", "ALAB", Side::Sell, 4))
            .await
            .unwrap();
        assert!(is_pending(&out), "Sell 4 over-closes a long 3: {out:?}");
        let out = handle
            .submit_working(equity_intent("alpha", "ALAB", Side::Sell, 3))
            .await
            .unwrap();
        assert!(!is_pending(&out), "Sell 3 closes a long 3: {out:?}");
    }

    #[tokio::test]
    async fn the_block_lifts_on_resolved() {
        let journal = Arc::new(MemJournal::new());
        seed_long(&journal, "ALAB", 3).await;
        let break_id = open_break(&journal, "ALAB").await;
        let (handle, _halt) = actor(&journal);
        let out = handle
            .submit_working(equity_intent("alpha", "ALAB", Side::Buy, 2))
            .await
            .unwrap();
        assert!(is_pending(&out), "{out:?}");

        resolve(&journal, "ALAB", break_id).await;
        let out = handle
            .submit_working(equity_intent("alpha", "ALAB", Side::Buy, 2))
            .await
            .unwrap();
        assert!(!is_pending(&out), "{out:?}");
    }

    #[tokio::test]
    async fn a_break_on_another_instrument_blocks_nothing() {
        let journal = Arc::new(MemJournal::new());
        open_break(&journal, "ALAB").await;
        let (handle, _halt) = actor(&journal);
        let out = handle
            .submit_working(equity_intent("alpha", "QQQ", Side::Buy, 1))
            .await
            .unwrap();
        assert!(!is_pending(&out), "{out:?}");
    }

    #[tokio::test]
    async fn an_option_open_on_a_pending_leg_is_refused_and_an_all_close_is_not() {
        let journal = Arc::new(MemJournal::new());
        let break_id = open_break(&journal, OPTION_LEG).await;
        let (handle, _halt) = actor(&journal);

        let out = handle
            .submit_working(option_intent(6425, PositionIntentEffect::Open))
            .await
            .unwrap();
        assert_eq!(
            out,
            SubmitOutcome::Rejected(RejectReason::InstrumentPending {
                instrument: OPTION_LEG.into(),
                break_id,
            })
        );
        let out = handle
            .submit_working(option_intent(6425, PositionIntentEffect::Close))
            .await
            .unwrap();
        assert!(!is_pending(&out), "an all-Close passes: {out:?}");
        let out = handle
            .submit_working(option_intent(6400, PositionIntentEffect::Open))
            .await
            .unwrap();
        assert!(!is_pending(&out), "another strike passes: {out:?}");
    }

    #[tokio::test]
    async fn a_corrupt_lifecycle_refuses_every_intent() {
        let journal = Arc::new(MemJournal::new());
        seed_long(&journal, "ALAB", 3).await;
        journal
            .append_money(&[NewEvent::new(
                ACCOUNT,
                Clock::Wall.now(),
                EventKind::DiscrepancySighted {
                    discrepancy: discrepancy("ALAB"),
                    quiet: quiet(),
                    n: 1,
                },
            )])
            .await
            .unwrap();
        let (handle, _halt) = actor(&journal);

        for (side, qty) in [(Side::Buy, 2), (Side::Sell, 3)] {
            let intent = equity_intent("alpha", "ALAB", side, qty);
            let intent_id = intent.intent_id;
            let out = handle.submit_working(intent).await.unwrap();
            assert_eq!(
                out,
                SubmitOutcome::Rejected(RejectReason::ProjectionUnavailable),
                "{side:?} {qty}"
            );
            let events = journal.events_since(ACCOUNT, None).await.unwrap();
            assert!(matches!(
                &events.last().unwrap().kind,
                EventKind::IntentRejected { intent_id: i, reason: RejectReason::ProjectionUnavailable }
                    if *i == intent_id
            ));
        }
    }

    #[tokio::test]
    async fn pending_block_blocks_crypto_and_passes_a_reduce_only_bracket() {
        let journal = Arc::new(MemJournal::new());
        seed_long(&journal, "ALAB", 3).await;
        open_break(&journal, "ALAB").await;
        open_break(&journal, "BTC/USD").await;
        let events = journal.events_since(ACCOUNT, None).await.unwrap();
        let proj = Projections::from_events(&events);
        let open = crate::discrepancy::open_breaks(&events).unwrap();
        let with_kind = |kind: OrderKind| OrderIntent {
            kind,
            ..equity_intent("alpha", "ALAB", Side::Sell, 3)
        };

        let crypto = with_kind(OrderKind::Order {
            instrument: Instrument::Crypto {
                pair: "BTC/USD".into(),
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: Some(taji_brokerage::intent::Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        assert!(matches!(
            AccountActor::pending_block(ACCOUNT, ALPHA, &crypto, &proj, &open, &Default::default()),
            Some(RejectReason::InstrumentPending { instrument, .. }) if instrument == "BTC/USD"
        ));

        let bracket = with_kind(OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "ALAB".into(),
            },
            side: Side::Sell,
            qty: Decimal::new(3, 0),
            entry: Some(Exec::Market),
            exits: vec![Tranche {
                qty: Decimal::new(3, 0),
                take: Some(Decimal::new(90, 0)),
                stop: Stop {
                    price: Decimal::new(110, 0),
                    limit: None,
                    adjust: None,
                },
                oca: Default::default(),
            }],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        assert_eq!(
            AccountActor::pending_block(
                ACCOUNT,
                ALPHA,
                &bracket,
                &proj,
                &open,
                &Default::default()
            ),
            None
        );
    }

    type Boxed<'a, T> = std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<T, taji_brokerage::BrokerageError>> + Send + 'a,
        >,
    >;

    /// A no-ref venue's shape: the venue echoes no ref on an order row.
    struct NoRefVenue {
        orders: Vec<taji_brokerage::execution::OrderSnapshot>,
        positions: Vec<taji_brokerage::execution::InstrumentPosition>,
    }

    impl crate::reconcile_ops::ReconcileOps for NoRefVenue {
        fn broker_id(&self) -> &'static str {
            "second"
        }
        fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
            Some(intent.intent_id.to_string())
        }
        fn order_status(
            &self,
            _token: &str,
            _order_id: &str,
        ) -> Boxed<'_, taji_brokerage::execution::OrderSnapshot> {
            Box::pin(async { Err(taji_brokerage::BrokerageError::Provider("unused".into())) })
        }
        fn orders_since(
            &self,
            _token: &str,
            _account: &str,
            _since: jiff::Timestamp,
        ) -> Boxed<'_, Vec<taji_brokerage::execution::OrderSnapshot>> {
            let o = self.orders.clone();
            Box::pin(async move { Ok(o) })
        }
        fn positions(
            &self,
            _token: &str,
            _account: &str,
        ) -> Boxed<'_, Vec<taji_brokerage::execution::InstrumentPosition>> {
            let p = self.positions.clone();
            Box::pin(async move { Ok(p) })
        }
    }

    /// One arm's first slice filling before its ack is booked must not be read as
    /// `QuantityExcess`, nor the second slice refused `InstrumentPending`.
    #[tokio::test]
    async fn a_first_slices_fill_before_its_ack_opens_no_break_and_the_second_slice_is_admitted() {
        use taji_brokerage::execution::{Execution, InstrumentPosition, LegState, OrderSnapshot};
        let journal = Arc::new(MemJournal::new());
        seed_long(&journal, "PEP", 1).await;
        journal
            .append_money(&[NewEvent::new(
                ACCOUNT,
                Clock::Wall.now(),
                EventKind::IntentReceived {
                    intent: equity_intent("alpha", "PEP", Side::Buy, 2),
                },
            )])
            .await
            .unwrap();
        let venue: Arc<dyn crate::reconcile_ops::ReconcileOps> = Arc::new(NoRefVenue {
            orders: vec![OrderSnapshot {
                native_id: None,
                order_id: "111".into(),
                ref_id: None,
                state: "filled".into(),
                cancelable: false,
                legs: vec![LegState {
                    instrument_id: "PEP".into(),
                    side: Side::Buy,
                    executions: vec![Execution {
                        corrects: None,
                        price: Decimal::new(100, 0),
                        quantity: Decimal::new(2, 0),
                        timestamp: "2026-09-25T14:00:00Z".into(),
                        execution_id: Some("111:0".into()),
                        fee: None,
                        fee_in_kind: None,
                    }],
                    role: None,
                    order_id: None,
                    state: None,
                    tranche: None,
                    price: None,
                    filled: None,
                    limit: None,
                }],
                asked: None,
                why: None,
            }],
            positions: vec![InstrumentPosition {
                instrument_id: "PEP".into(),
                side_quantity: Decimal::new(3, 0),
                avg_entry_price: None,
                current_price: None,
            }],
        });
        let (handle, halt) = actor(&journal);

        crate::reconcile::listed_pass(
            ACCOUNT,
            &journal,
            &venue,
            None,
            "tok",
            Clock::Wall.now(),
            &*halt,
        )
        .await
        .unwrap();
        let events = journal.events_since(ACCOUNT, None).await.unwrap();
        assert!(
            crate::discrepancy::open_breaks(&events).unwrap().is_empty(),
            "no break opens for an in-flight intent's own fill"
        );

        let out = handle
            .submit_working(equity_intent("alpha", "PEP", Side::Buy, 1))
            .await
            .unwrap();
        assert!(!is_pending(&out), "{out:?}");
    }
}

#[cfg(test)]
mod batch_command {
    use super::{
        AccountActor, BatchOp, BatchOutcome, CANCEL_WAIT, CancelOutcome, Clock, Filed,
        ReplaceOutcome, RiskGate, StadiumHandle, SubmitOutcome, VENUE_CALL_WAIT, order_legs,
        reused,
    };
    use crate::error::StadiumError;
    use crate::event::{EventKind, NewEvent, TerminalSource, TerminalState};
    use crate::gate::{GateConfig, RejectReason};
    use crate::halt::HaltController;
    use crate::journal::Journal;
    use crate::journal::mem::MemJournal;
    use crate::sim::{Script, SimBroker};
    use rust_decimal::Decimal;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use taji_brokerage::EquitySession;
    use taji_brokerage::amend::{ReplaceAck, ReplaceRequest};
    use taji_brokerage::capabilities::CapabilityMatrix;
    use taji_brokerage::error::BrokerageError;
    use taji_brokerage::execution::{InstrumentPosition, OrderSnapshot};
    use taji_brokerage::intent::{
        ConstraintWord, Constraints, Exec, Instrument, Leg, NetPrice, OptionRight, OrderIntent,
        OrderKind, OrderSource, PositionIntentEffect, Side, Tif,
    };
    use taji_brokerage::traits::ExecutionOps;
    use taji_brokerage::{Queued, WriteSlot};
    use tokio::sync::Semaphore;

    const ACCOUNT: &str = "5RH00000";

    /// A `SimBroker` whose POST can be PARKED. `hold` makes every `place_order`
    /// register its arrival and then wait for a permit, so a test can observe how
    /// many POSTs are in flight AT ONCE -- the only way to tell a concurrent wire
    /// phase from a serial one from outside the actor.
    struct ParkingBroker {
        inner: SimBroker,
        places: AtomicU32,
        hold: AtomicBool,
        rate_limit: AtomicBool,
        unsupported: AtomicBool,
        refused: AtomicBool,
        /// A DELETE or PATCH that never answers.
        stall_cancel: AtomicBool,
        stall_replace: AtomicBool,
        /// Every PATCH answered this error, unsent.
        refuse_replace: std::sync::Mutex<Option<fn() -> BrokerageError>>,
        release: Semaphore,
        /// Replaces the sim's declared equity constraint words when set.
        declared: std::sync::Mutex<Option<Vec<ConstraintWord>>>,
    }

    impl ParkingBroker {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                // `with_clock`, not `new`: an equity auction order refuses to
                // place without an injected clock.
                inner: SimBroker::with_clock(Clock::Wall),
                places: AtomicU32::new(0),
                hold: AtomicBool::new(false),
                rate_limit: AtomicBool::new(false),
                unsupported: AtomicBool::new(false),
                refused: AtomicBool::new(false),
                stall_cancel: AtomicBool::new(false),
                stall_replace: AtomicBool::new(false),
                refuse_replace: std::sync::Mutex::new(None),
                release: Semaphore::new(0),
                declared: std::sync::Mutex::new(None),
            })
        }

        fn placed(&self) -> u32 {
            self.places.load(Ordering::SeqCst)
        }

        /// Yield until `n` POSTs have arrived at the broker. A serial wire phase
        /// stalls at 1 and this FAILS with that count rather than hanging.
        async fn await_in_flight(&self, n: u32) {
            for _ in 0..10_000 {
                if self.placed() >= n {
                    return;
                }
                tokio::task::yield_now().await;
            }
            panic!(
                "only {} of {n} POSTs ever reached the broker while every one of them was \
                 parked -- the batch's wire phase is running SERIALLY",
                self.placed()
            );
        }
    }

    impl ExecutionOps for ParkingBroker {
        fn broker_id(&self) -> &'static str {
            self.inner.broker_id()
        }
        fn capabilities(&self) -> CapabilityMatrix {
            let mut matrix = self.inner.capabilities();
            if let Some(words) = self.declared.lock().unwrap().clone() {
                matrix.equity.orders.constraints = words;
            }
            matrix
        }
        fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
            self.inner.expected_ref(intent)
        }
        fn place_order(
            &self,
            token: &str,
            intent: &OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            let (token, intent) = (token.to_string(), intent.clone());
            Box::pin(async move {
                self.places.fetch_add(1, Ordering::SeqCst);
                if self.hold.load(Ordering::SeqCst) {
                    self.release
                        .acquire()
                        .await
                        .expect("the parking semaphore is never closed")
                        .forget();
                }
                if self.rate_limit.load(Ordering::SeqCst) {
                    return Err(BrokerageError::RateLimited {
                        retry_after_ms: 250,
                    });
                }
                if self.unsupported.load(Ordering::SeqCst) {
                    return Err(BrokerageError::Unsupported("x".into()));
                }
                if self.refused.load(Ordering::SeqCst) {
                    return Err(BrokerageError::Refused {
                        status: 422,
                        body: "insufficient qty".into(),
                    });
                }
                self.inner.place_order(&token, &intent).await
            })
        }
        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.inner.order_status(token, order_id)
        }
        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            self.inner.orders_since(token, account, since)
        }
        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            self.inner.positions(token, account)
        }
        fn cancel_order(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            if self.stall_cancel.load(Ordering::SeqCst) {
                return Box::pin(std::future::pending());
            }
            self.inner.cancel_order(token, order_id)
        }
        fn replace_order(
            &self,
            token: &str,
            order_id: &str,
            req: &ReplaceRequest,
        ) -> Pin<Box<dyn Future<Output = Result<ReplaceAck, BrokerageError>> + Send + '_>> {
            if self.stall_replace.load(Ordering::SeqCst) {
                return Box::pin(std::future::pending());
            }
            if let Some(refusal) = *self.refuse_replace.lock().unwrap() {
                return Box::pin(async move { Err(refusal()) });
            }
            self.inner.replace_order(token, order_id, req)
        }
    }

    /// `max_intents_per_minute` is the knob a test turns: a batch that spends N
    /// tokens is proven by the (N+1)th intent being refused.
    fn gate_cfg(max_per_minute: u32) -> GateConfig {
        toml::from_str(&format!(
            r#"
            [sources."seat:alpha"]
            kill = false
            max_ref_price_age_ms = 600000
            capped_only = false
            max_intents_per_minute = {max_per_minute}
            notional_cap = "250000"
            allow = ["5RH00000/Equity"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:alpha".position_limits]
            [sources."seat:demo"]
            kill = false
            max_ref_price_age_ms = 600000
            capped_only = false
            max_intents_per_minute = {max_per_minute}
            notional_cap = "250000"
            allow = ["5RH00000/Option"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:demo".position_limits]
        "#
        ))
        .unwrap()
    }

    /// `ref_price_asof` through the sanctioned `Clock` API so the gate's staleness
    /// rule stays genuinely active while the intent is fresh.
    fn equity_intent(symbol: &str) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: ACCOUNT.into(),
            source: OrderSource::Seat("alpha".into()),
            ref_price: Decimal::new(10000, 2),
            ref_price_asof: Clock::Wall.now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.into(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    /// The recognized SPX condor `intent_before_wire_unit` uses, re-stamped fresh
    /// (`sim::tests_support::condor_intent`'s `ref_price_asof` is a fixed 2026
    /// literal that the staleness rule would refuse under `Clock::Wall`).
    fn condor_intent() -> OrderIntent {
        let leg = |strike: Decimal, right: OptionRight, side: Side| Leg {
            instrument: Instrument::Option {
                root: "SPX".into(),
                expiry: jiff::civil::date(2026, 7, 6),
                strike,
                right,
            },
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: ACCOUNT.into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(2713, 2),
            ref_price_asof: Clock::Wall.now(),
            kind: OrderKind::Spread {
                legs: vec![
                    leg(Decimal::new(4975, 0), OptionRight::Put, Side::Sell),
                    leg(Decimal::new(49525, 1), OptionRight::Put, Side::Buy),
                    leg(Decimal::new(5005, 0), OptionRight::Call, Side::Sell),
                    leg(Decimal::new(50335, 1), OptionRight::Call, Side::Buy),
                ],
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(137, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    fn spawn_actor(
        journal: &Arc<MemJournal>,
        broker: Arc<ParkingBroker>,
        max_per_minute: u32,
    ) -> (StadiumHandle, std::path::PathBuf) {
        spawn_actor_at(journal, broker, max_per_minute, Clock::Wall)
    }

    fn spawn_actor_at(
        journal: &Arc<MemJournal>,
        broker: Arc<ParkingBroker>,
        max_per_minute: u32,
        clock: Clock,
    ) -> (StadiumHandle, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap().keep();
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.clone(),
            clock.clone(),
        ));
        let signals = crate::actor::AccountSignals::new();
        let handle = AccountActor::spawn(
            ACCOUNT,
            journal.clone(),
            RiskGate::new(gate_cfg(max_per_minute)),
            broker.clone(),
            "tok",
            clock.clone(),
            halt.clone(),
            signals.clone(),
        );
        crate::actor::drive_passes(ACCOUNT, journal.clone(), broker, clock, halt, signals);
        (handle, dir)
    }

    /// A bracket resting at the sim, journaled as acked with its entry's fill on
    /// file and, if `terminal`, a `Filled` terminal; an actor with no passes.
    async fn filled_entry(terminal: bool) -> (Arc<MemJournal>, StadiumHandle, uuid::Uuid) {
        use taji_brokerage::FillSource;
        use taji_brokerage::execution::LegRole;
        use taji_brokerage::intent::{Instrument, Stop, Tranche};

        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let intent = OrderIntent {
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "SPY".into(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(Decimal::new(10000, 2))),
                exits: vec![Tranche {
                    qty: Decimal::ONE,
                    take: Some(Decimal::new(11000, 2)),
                    stop: Stop {
                        price: Decimal::new(9000, 2),
                        limit: None,
                        adjust: None,
                    },
                    oca: Default::default(),
                }],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
            ..equity_intent("SPY")
        };
        let id = intent.intent_id;
        let placed = broker.inner.place_order("tok", &intent).await.unwrap();
        let mut rows = vec![
            EventKind::IntentReceived {
                intent: intent.clone(),
            },
            EventKind::OrderAcked {
                intent_id: id,
                broker: "sim".into(),
                order_id: placed.order_id.clone(),
                native_id: None,
            },
            EventKind::LegFilled {
                intent_id: id,
                broker: "sim".into(),
                order_id: placed.order_id.clone(),
                instrument_id: "SPY".into(),
                side: Side::Buy,
                price: Decimal::new(10000, 2),
                quantity: Decimal::ONE,
                fee: None,
                fee_in_kind: None,
                execution_id: "entry-1".into(),
                fill_source: FillSource::ReconcilerDiscovery,
                role: Some(LegRole::Entry),
                tranche: None,
            },
        ];
        if terminal {
            rows.push(EventKind::OrderTerminated {
                intent_id: id,
                order_id: placed.order_id,
                state: TerminalState::Filled,
                terminal_source: TerminalSource::ReconcilerCorrection,
                broker: "sim".into(),
                why: None,
            });
        }
        let rows: Vec<NewEvent> = rows
            .into_iter()
            .map(|k| NewEvent::new(ACCOUNT, Clock::Wall.now(), k))
            .collect();
        journal.append_money(&rows).await.unwrap();
        let dir = tempfile::tempdir().unwrap().keep();
        let halt = Arc::new(HaltController::new(journal.clone(), dir, Clock::Wall));
        let handle = AccountActor::spawn(
            ACCOUNT,
            journal.clone(),
            RiskGate::new(gate_cfg(10)),
            broker,
            "tok",
            Clock::Wall,
            halt,
            crate::actor::AccountSignals::new(),
        );
        (journal, handle, id)
    }

    /// The entry filled and no terminal is on file: the cancel withdraws the
    /// exits and journals nothing past its `CancelRequested`.
    #[tokio::test]
    async fn a_cancel_of_a_filled_entry_withdraws_its_exits() {
        let (journal, handle, id) = filled_entry(false).await;
        let out = handle.cancel_and_resolve(id, "flatten").await.unwrap();
        assert_eq!(out, CancelOutcome::ExitsWithdrawn);
        assert_eq!(
            kinds(&journal).await,
            [
                "IntentReceived",
                "OrderAcked",
                "LegFilled",
                "CancelRequested"
            ]
        );
    }

    /// A terminal on file says the group is done, whatever the entry did.
    #[tokio::test]
    async fn a_cancel_of_a_done_group_is_already_terminal() {
        let (journal, handle, id) = filled_entry(true).await;
        let out = handle.cancel_and_resolve(id, "flatten").await.unwrap();
        assert_eq!(out, CancelOutcome::AlreadyTerminal(TerminalState::Filled));
        assert_eq!(kinds(&journal).await.len(), 4, "no cancel row");
    }

    /// Phase A over the journal against an empty venue must not sight `intent_id` lost: a
    /// rejected intent placed nothing.
    async fn assert_not_sighted_lost(journal: &Arc<MemJournal>, intent_id: uuid::Uuid) {
        let events = journal.events_since(ACCOUNT, None).await.unwrap();
        let refs = [(intent_id, None)].into_iter().collect();
        let result = crate::reconcile::run(
            ACCOUNT,
            &events,
            &[],
            &[],
            &refs,
            "sim",
            &Default::default(),
            &Default::default(),
            crate::clock::Clock::Wall.now(),
        );
        let crate::reconcile::PassFindings::Compared { sightings, .. } = result.findings else {
            panic!("{:?}", result.findings);
        };
        assert!(
            !sightings
                .iter()
                .any(|(d, _)| d.structure.contains(&intent_id)),
            "a rejected intent is closed, not lost: {sightings:?}"
        );
    }

    async fn kinds(journal: &Arc<MemJournal>) -> Vec<&'static str> {
        journal
            .events_since(ACCOUNT, None)
            .await
            .unwrap()
            .iter()
            .map(|e| match &e.kind {
                EventKind::IntentReceived { .. } => "IntentReceived",
                EventKind::IntentRejected { .. } => "IntentRejected",
                EventKind::OrderAcked { .. } => "OrderAcked",
                EventKind::LegFilled { .. } => "LegFilled",
                EventKind::OrderTerminated { .. } => "OrderTerminated",
                EventKind::CancelRequested { .. } => "CancelRequested",
                EventKind::ReplaceRequested { .. } => "ReplaceRequested",
                EventKind::OrderReplaced { .. } => "OrderReplaced",
                _ => "other",
            })
            .collect()
    }

    /// The intent is in the record while the venue's POST is still held, and `await_filed`
    /// wakes on it: a door can answer once its order is journaled.
    #[tokio::test]
    async fn await_filed_resolves_on_the_intent_while_the_post_is_held() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        broker.hold.store(true, Ordering::SeqCst);
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);
        let intent = equity_intent("ALAB");
        let id = intent.intent_id;
        assert_eq!(handle.filed(id).await.unwrap(), None);

        let placing = {
            let handle = handle.clone();
            tokio::spawn(async move { handle.submit_working(intent).await })
        };
        let waiting = {
            let handle = handle.clone();
            tokio::spawn(async move { handle.await_filed(id).await })
        };
        broker.await_in_flight(1).await;
        tokio::time::timeout(taji_types::testing::HANG, waiting)
            .await
            .expect("await_filed never woke on the pre-wire IntentReceived")
            .unwrap()
            .unwrap();
        assert!(
            matches!(handle.filed(id).await.unwrap(), Some(Filed::Received(i)) if i.intent_id == id)
        );
        assert_eq!(
            kinds(&journal).await,
            ["IntentReceived"],
            "the POST is still held"
        );
        assert!(!placing.is_finished());

        broker.release.add_permits(1);
        placing.await.unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `filed` reads the journal alone: a restarted actor over the same record finds a placed
    /// order as `Received` and a refusal before the wire as `Rejected`.
    #[tokio::test]
    async fn filed_finds_a_received_and_a_rejected_after_a_restart() {
        let journal = Arc::new(MemJournal::new());
        let (handle, dir) = spawn_actor(&journal, ParkingBroker::new(), 100);
        let intent = equity_intent("ALAB");
        let (received, refused) = (intent.intent_id, taji_brokerage::ids::mint("intent"));
        handle.submit_working(intent).await.unwrap();
        journal
            .append_money(&[NewEvent::new(
                ACCOUNT,
                Clock::Wall.now(),
                EventKind::IntentRejected {
                    intent_id: refused,
                    reason: RejectReason::ProjectionUnavailable,
                },
            )])
            .await
            .unwrap();

        let (restarted, restarted_dir) = spawn_actor(&journal, ParkingBroker::new(), 100);
        assert!(matches!(
            restarted.filed(received).await.unwrap(),
            Some(Filed::Received(i)) if i.intent_id == received
        ));
        assert_eq!(
            restarted.filed(refused).await.unwrap(),
            Some(Filed::Rejected)
        );
        assert_eq!(
            restarted
                .filed(taji_brokerage::ids::mint("intent"))
                .await
                .unwrap(),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&restarted_dir);
    }

    /// Every adapter reads a missing effect as `Open`, so a strategy's sell of the calls it
    /// holds, naming none, asked the venue for a short beside them.
    #[tokio::test]
    async fn an_option_sell_naming_no_effect_never_opens_a_short_beside_the_held_long() {
        let option = |side| {
            let mut intent = equity_intent("SPY");
            intent.source = OrderSource::Seat("demo".into());
            if let OrderKind::Order {
                instrument,
                side: on,
                entry,
                ..
            } = &mut intent.kind
            {
                *instrument = Instrument::of_symbol("SPY301220C00500000").unwrap();
                *on = side;
                *entry = Some(Exec::Limit(Decimal::ONE));
            }
            intent
        };
        let journal = Arc::new(MemJournal::new());
        let (handle, dir) = spawn_actor(&journal, ParkingBroker::new(), 100);
        let (bought, sold) = (option(Side::Buy), option(Side::Sell));
        let (first, last) = (bought.intent_id, sold.intent_id);
        handle.submit_working(bought).await.unwrap();
        let row = |kind| NewEvent::new(ACCOUNT, Clock::Wall.now(), kind);
        journal
            .append_money(&[
                row(EventKind::LegFilled {
                    intent_id: first,
                    broker: "sim".into(),
                    order_id: "seed".into(),
                    instrument_id: "SPY301220C00500000".into(),
                    side: Side::Buy,
                    price: Decimal::ONE,
                    quantity: Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "x-seed".into(),
                    fill_source: taji_brokerage::FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                }),
                row(EventKind::OrderTerminated {
                    intent_id: first,
                    order_id: "seed".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                }),
            ])
            .await
            .unwrap();
        handle.submit_working(sold).await.unwrap();
        let mut effects = Vec::new();
        for id in [first, last] {
            let Some(Filed::Received(intent)) = handle.filed(id).await.unwrap() else {
                panic!("{id} is journaled");
            };
            effects.push(intent.kind.option_effect());
        }
        assert_eq!(
            effects,
            [PositionIntentEffect::Open, PositionIntentEffect::Close]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `reused` is the guard's rule: another source is taken, other legs are reused, and with
    /// no legs only the source is judged.
    #[test]
    fn reused_judges_the_source_and_the_legs() {
        let journaled = equity_intent("ALAB");
        let legs = order_legs(&journaled.kind);
        assert_eq!(reused(&journaled, &journaled.source, Some(&legs)), None);
        assert_eq!(reused(&journaled, &journaled.source, None), None);
        let other = equity_intent("MRNA");
        assert!(matches!(
            reused(
                &journaled,
                &journaled.source,
                Some(&order_legs(&other.kind))
            ),
            Some(RejectReason::IntentIdReused { .. })
        ));
        assert!(matches!(
            reused(&journaled, &OrderSource::Human, None),
            Some(RejectReason::IntentIdTaken { .. })
        ));
    }

    /// A halt latched while a later op of the batch is admitted withdraws the ops admitted
    /// before it: each is checked again just before its own POST.
    #[tokio::test]
    async fn a_halt_latched_mid_batch_withdraws_the_ops_admitted_before_it() {
        use crate::halt::{HaltScope, HaltTaxonomy};
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            tempfile::tempdir().unwrap().keep(),
            Clock::Wall,
        ));
        let handle = AccountActor::spawn(
            ACCOUNT,
            journal.clone(),
            RiskGate::new(gate_cfg(10)),
            broker.clone(),
            "tok",
            Clock::Wall,
            halt.clone(),
            crate::actor::AccountSignals::new(),
        );
        let (first, second) = (equity_intent("ALAB"), equity_intent("MRNA"));
        let latcher = halt.clone();
        super::intent_before_wire_probe::arm_at_commit(
            second.intent_id,
            Box::new(move || {
                latcher.latch(
                    HaltScope::Source("seat:alpha".into()),
                    HaltTaxonomy::FeedStale,
                    "the feed died mid-batch",
                );
            }),
        );

        let outcomes = handle
            .batch(vec![
                BatchOp::Submit(Box::new(first)),
                BatchOp::Submit(Box::new(second)),
            ])
            .await
            .expect("the batch itself is admitted");

        for outcome in &outcomes {
            assert!(
                matches!(
                    outcome,
                    BatchOutcome::Submitted(Ok(SubmitOutcome::Rejected(RejectReason::Halted {
                        taxonomy: HaltTaxonomy::FeedStale,
                        ..
                    })))
                ),
                "every op is refused by the halt: {outcomes:?}"
            );
        }
        assert_eq!(broker.placed(), 0, "no POST after the halt latched");
    }

    /// The capability the batch exists for. Every POST parks, so the batch can only
    /// reply once all N have ARRIVED -- which a serial wire phase never lets happen.
    ///
    /// Three assertions, and the pre-wire invariant is two of them: every
    /// `IntentReceived` is committed before ANY `OrderAcked` (the intent-before-wire
    /// order survives the concurrency), and the gate charged the source exactly N
    /// tokens (the rate counter is still spent serially, once per op).
    #[tokio::test]
    async fn a_batch_of_distinct_submits_places_concurrently() {
        const N: usize = 4;
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        broker.hold.store(true, Ordering::SeqCst);
        let (handle, dir) = spawn_actor(&journal, broker.clone(), N as u32);

        let ops: Vec<BatchOp> = ["ALAB", "MRNA", "PLTR", "RIVN"]
            .iter()
            .map(|s| BatchOp::Submit(Box::new(equity_intent(s))))
            .collect();
        let batching = {
            let handle = handle.clone();
            tokio::spawn(async move { handle.batch(ops).await })
        };

        broker.await_in_flight(N as u32).await;
        broker.release.add_permits(N);
        let outcomes = batching
            .await
            .unwrap()
            .expect("the batch itself is admitted");

        assert_eq!(outcomes.len(), N, "one outcome per op, in submission order");
        for outcome in &outcomes {
            assert!(
                matches!(
                    outcome,
                    BatchOutcome::Submitted(Ok(SubmitOutcome::Accepted { .. }))
                ),
                "every distinct submit is accepted: {outcome:?}"
            );
        }

        let ks = kinds(&journal).await;
        let last_intent = ks.iter().rposition(|k| *k == "IntentReceived").unwrap();
        let first_ack = ks.iter().position(|k| *k == "OrderAcked").unwrap();
        assert!(
            last_intent < first_ack,
            "intent-before-wire holds for the WHOLE batch: every IntentReceived must be \
             committed before any OrderAcked, got {ks:?}"
        );

        let extra = handle.submit_working(equity_intent("EXTRA")).await.unwrap();
        assert!(
            matches!(
                extra,
                SubmitOutcome::Rejected(RejectReason::RateLimited { .. })
            ),
            "the batch spent exactly {N} rate tokens, so the next intent this minute is \
             refused: {extra:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two ops on one id would race each other below the wire -- exactly the
    /// interleaving the mailbox forbids -- so the batch is refused WHOLE, above
    /// every append.
    #[tokio::test]
    async fn a_batch_naming_one_intent_twice_is_refused_whole_and_journals_nothing() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let intent = equity_intent("ALAB");
        let id = intent.intent_id;
        let err = handle
            .batch(vec![
                BatchOp::Submit(Box::new(intent)),
                BatchOp::Cancel {
                    intent_id: id,
                    reason: "the same name twice".into(),
                },
            ])
            .await
            .expect_err("a batch naming one intent twice is refused");
        assert!(
            matches!(&err, StadiumError::Brokerage(m)
                if m.contains("names intent") && m.contains(&id.to_string())),
            "the refusal names the offending intent: {err:?}"
        );
        assert!(
            kinds(&journal).await.is_empty(),
            "the refusal is above every append: NOTHING is journaled"
        );
        assert_eq!(broker.placed(), 0, "and nothing reached the wire");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The mailbox half of the invariant: ONE command in flight per account. A
    /// cancel queued while a batch is mid-wire is not served until the batch has
    /// replied -- the batch releases concurrency among its OWN ops and nowhere else.
    #[tokio::test]
    async fn a_cancel_after_a_batch_waits_for_the_batch() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        broker.hold.store(true, Ordering::SeqCst);
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        // A terminal already on file: the cancel answers from the fold alone, so
        // what this test times is the MAILBOX and nothing else.
        let done = equity_intent("DONE");
        let ts = Clock::Wall.now();
        journal
            .append_money(&[
                NewEvent::new(
                    ACCOUNT,
                    ts,
                    EventKind::IntentReceived {
                        intent: done.clone(),
                    },
                ),
                NewEvent::new(
                    ACCOUNT,
                    ts,
                    EventKind::OrderTerminated {
                        intent_id: done.intent_id,
                        order_id: format!("seed-{}", done.intent_id),
                        state: TerminalState::Filled,
                        terminal_source: TerminalSource::BrokerWire,
                        broker: "sim".into(),
                        why: None,
                    },
                ),
            ])
            .await
            .unwrap();

        let replies: Arc<std::sync::Mutex<Vec<&'static str>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));

        let batching = {
            let (handle, replies) = (handle.clone(), replies.clone());
            tokio::spawn(async move {
                let out = handle
                    .batch(vec![
                        BatchOp::Submit(Box::new(equity_intent("ALAB"))),
                        BatchOp::Submit(Box::new(equity_intent("MRNA"))),
                    ])
                    .await;
                replies.lock().unwrap().push("batch");
                out
            })
        };
        broker.await_in_flight(2).await;

        let cancelling = {
            let (handle, replies) = (handle.clone(), replies.clone());
            tokio::spawn(async move {
                let out = handle
                    .cancel_and_resolve(done.intent_id, "queued behind the batch")
                    .await;
                replies.lock().unwrap().push("cancel");
                out
            })
        };
        // Let the cancel reach the mailbox; it must still be unanswered there.
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
        assert!(
            replies.lock().unwrap().is_empty(),
            "the cancel is queued behind a batch whose POSTs are still parked, so NEITHER \
             command may have replied yet"
        );

        broker.release.add_permits(2);
        let batched = batching.await.unwrap().expect("the batch is admitted");
        let cancelled = cancelling.await.unwrap().expect("the cancel is admitted");

        assert_eq!(batched.len(), 2);
        for outcome in &batched {
            assert!(
                matches!(
                    outcome,
                    BatchOutcome::Submitted(Ok(SubmitOutcome::Accepted { .. }))
                ),
                "{outcome:?}"
            );
        }
        assert!(matches!(
            cancelled,
            CancelOutcome::AlreadyTerminal(TerminalState::Filled)
        ));
        assert_eq!(
            *replies.lock().unwrap(),
            vec!["batch", "cancel"],
            "the mailbox is still one command at a time"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The refactor's stop condition, as a test: splitting `handle` into an
    /// admission half and a wire half must leave a SINGLE-op submit journaling
    /// exactly what it journaled before.
    #[tokio::test]
    async fn single_op_commands_are_unchanged() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let intent = condor_intent();
        broker
            .inner
            .script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
        let out = handle.submit(intent).await.unwrap();
        assert!(matches!(out, SubmitOutcome::Accepted { .. }));

        let ks = kinds(&journal).await;
        assert_eq!(
            ks,
            vec![
                "IntentReceived",
                "OrderAcked",
                "LegFilled",
                "LegFilled",
                "LegFilled",
                "LegFilled",
                "OrderTerminated",
            ],
            "a single-op submit still commits the intent, acks, journals its fills and \
             terminalizes -- all before replying"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A 429 the adapter could not back off past is the ONE wire error class that
    /// establishes no order exists, so it closes the id with a reject row instead of
    /// halting the seat through the ambiguous `Err` arm.
    #[tokio::test]
    async fn a_429_closes_the_id_with_an_intent_rejected_row() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        broker.rate_limit.store(true, Ordering::SeqCst);
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let intent = equity_intent("ALAB");
        let out = handle.submit_working(intent.clone()).await.unwrap();
        match out {
            SubmitOutcome::Rejected(RejectReason::VenueRefused { detail, .. }) => assert!(
                detail == "429 rate limited, retry after 1 s",
                "the reject carries the retry hint verbatim: {detail}"
            ),
            other => panic!("a 429 must close the id, not halt the seat: {other:?}"),
        }
        assert_eq!(
            kinds(&journal).await,
            vec!["IntentReceived", "IntentRejected"],
            "no ack and no terminal: no order was ever minted to terminalize"
        );
        assert_not_sighted_lost(&journal, intent.intent_id).await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A resting SPY limit at the sim, journaled as received and acked, on an actor with no
    /// passes: nothing but the actor writes the record.
    async fn working_order() -> (
        Arc<MemJournal>,
        Arc<ParkingBroker>,
        StadiumHandle,
        uuid::Uuid,
    ) {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let intent = OrderIntent {
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "SPY".into(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(Decimal::ONE)),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
            ..equity_intent("SPY")
        };
        let id = intent.intent_id;
        let placed = broker.inner.place_order("tok", &intent).await.unwrap();
        let now = Clock::Wall.now();
        journal
            .append_money(&[
                NewEvent::new(ACCOUNT, now, EventKind::IntentReceived { intent }),
                NewEvent::new(
                    ACCOUNT,
                    now,
                    EventKind::OrderAcked {
                        intent_id: id,
                        broker: "sim".into(),
                        order_id: placed.order_id,
                        native_id: None,
                    },
                ),
            ])
            .await
            .unwrap();
        let dir = tempfile::tempdir().unwrap().keep();
        let halt = Arc::new(HaltController::new(journal.clone(), dir, Clock::Wall));
        let handle = AccountActor::spawn(
            ACCOUNT,
            journal.clone(),
            RiskGate::new(gate_cfg(10)),
            broker.clone(),
            "tok",
            Clock::Wall,
            halt,
            crate::actor::AccountSignals::new(),
        );
        (journal, broker, handle, id)
    }

    const NO_ANSWER: &str = "sim did not answer in 10 s; reconcile will settle it";

    /// A hung POST frees the account's actor at ten seconds, not thirty.
    #[tokio::test(start_paused = true)]
    async fn a_hung_post_frees_the_actor_within_ten_seconds() {
        let (_journal, broker, handle, _working) = working_order().await;
        broker.hold.store(true, Ordering::SeqCst);
        let start = tokio::time::Instant::now();
        let placed = handle.submit_working(equity_intent("QQQ")).await;
        assert!(
            matches!(placed, Err(StadiumError::AmbiguousSubmit { .. })),
            "{placed:?}"
        );
        assert!(
            start.elapsed() < std::time::Duration::from_secs(11),
            "{:?}",
            start.elapsed()
        );
    }

    /// A POST that never answers holds the account's actor for `VENUE_CALL_WAIT` and no
    /// longer: the submit answers `AmbiguousSubmit` (the order may be live) and the cancel
    /// queued behind it reaches the venue.
    #[tokio::test(start_paused = true)]
    async fn a_stalled_place_does_not_block_a_cancel() {
        let (journal, broker, handle, working) = working_order().await;
        broker.hold.store(true, Ordering::SeqCst);
        let start = tokio::time::Instant::now();
        let run = async {
            let placing = {
                let handle = handle.clone();
                tokio::spawn(async move { handle.submit(equity_intent("QQQ")).await })
            };
            broker.await_in_flight(1).await;
            let cancelled = handle.cancel_and_resolve(working, "flatten").await;
            (placing.await.unwrap(), cancelled)
        };
        let (placed, cancelled) = tokio::time::timeout(VENUE_CALL_WAIT * 4, run)
            .await
            .expect("a stalled POST held the actor: the cancel never ran");
        assert!(
            matches!(&placed, Err(StadiumError::AmbiguousSubmit { detail, .. }) if detail.contains(NO_ANSWER)),
            "{placed:?}"
        );
        assert_eq!(
            cancelled.unwrap(),
            CancelOutcome::Unresolved {
                reason: "the venue has the request; its record shows no final state yet".into()
            },
            "the DELETE reached the venue and answered"
        );
        assert!(start.elapsed() >= VENUE_CALL_WAIT);
        assert_eq!(
            kinds(&journal).await,
            [
                "IntentReceived",
                "OrderAcked",
                "IntentReceived",
                "CancelRequested"
            ],
            "the stalled place journals nothing past its intent: reconcile adopts or ends it"
        );
    }

    /// An actor over a venue whose writes queue on `slot`, as a login's accounts do.
    fn queued_on(slot: Arc<WriteSlot>) -> (Arc<MemJournal>, Arc<ParkingBroker>, StadiumHandle) {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let dir = tempfile::tempdir().unwrap().keep();
        let halt = Arc::new(HaltController::new(journal.clone(), dir, Clock::Wall));
        let handle = AccountActor::spawn(
            ACCOUNT,
            journal.clone(),
            RiskGate::new(gate_cfg(10)),
            Arc::new(Queued::new(broker.clone() as Arc<dyn ExecutionOps>, slot)),
            "tok",
            Clock::Wall,
            halt,
            crate::actor::AccountSignals::new(),
        );
        (journal, broker, handle)
    }

    /// The other account's write holds the login's slot for 9 s and the venue takes 5 s over
    /// this one: its ten seconds count from its turn, so the venue's answer is heard.
    #[tokio::test(start_paused = true)]
    async fn a_place_has_the_venues_whole_wait_from_its_turn() {
        let slot = Arc::new(WriteSlot::new());
        let (_journal, broker, handle) = queued_on(slot.clone());
        broker.hold.store(true, Ordering::SeqCst);
        let other = slot.take().await;
        let placing =
            tokio::spawn(async move { handle.submit_working(equity_intent("QQQ")).await });
        tokio::time::sleep(std::time::Duration::from_secs(9)).await;
        assert_eq!(broker.placed(), 0, "it waits its turn");
        drop(other);
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        broker.release.add_permits(1);
        let placed = placing.await.unwrap();
        assert!(
            matches!(placed, Ok(SubmitOutcome::Accepted { .. })),
            "{placed:?}"
        );
    }

    /// The same write is waited out by a pause, so its ack is journaled before what the pause
    /// guards: a root closing its journal, a read of what a stopped seat has working.
    #[tokio::test(start_paused = true)]
    async fn a_pause_outlasts_a_queued_write() {
        let slot = Arc::new(WriteSlot::new());
        let (journal, broker, handle) = queued_on(slot.clone());
        broker.hold.store(true, Ordering::SeqCst);
        let other = slot.take().await;
        let placing = tokio::spawn({
            let handle = handle.clone();
            async move { handle.submit_working(equity_intent("QQQ")).await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let pausing = tokio::spawn(async move { handle.pause().await.is_some() });
        tokio::time::sleep(std::time::Duration::from_secs(9)).await;
        drop(other);
        tokio::time::sleep(std::time::Duration::from_secs(9)).await;
        broker.release.add_permits(1);
        assert!(pausing.await.unwrap(), "it gave up on the write");
        assert!(kinds(&journal).await.contains(&"OrderAcked"));
        placing.await.unwrap().expect("placed");
    }

    /// A write whose turn never comes left nothing at the venue, so it reads not sent, never
    /// possibly live.
    #[tokio::test(start_paused = true)]
    async fn a_place_whose_turn_never_comes_is_not_sent() {
        let slot = Arc::new(WriteSlot::new());
        let (journal, broker, handle) = queued_on(slot.clone());
        let _other = slot.take().await;
        let placed = handle.submit_working(equity_intent("QQQ")).await;
        assert!(
            matches!(&placed, Ok(SubmitOutcome::Rejected(RejectReason::VenueRefused { detail, .. }))
                if detail.starts_with("not sent")),
            "{placed:?}"
        );
        assert_eq!(broker.placed(), 0);
        assert_eq!(kinds(&journal).await, ["IntentReceived", "IntentRejected"]);
    }

    /// A cancel whose turn never comes left nothing at the venue: it says so at once, as one
    /// held by a budget does, and the order works as before.
    #[tokio::test(start_paused = true)]
    async fn a_cancel_whose_turn_never_comes_is_refused_as_not_sent() {
        let slot = Arc::new(WriteSlot::new());
        let (_journal, _broker, handle) = queued_on(slot.clone());
        let mut resting = equity_intent("QQQ");
        if let OrderKind::Order { entry, .. } = &mut resting.kind {
            *entry = Some(Exec::Limit(Decimal::ONE));
        }
        let id = resting.intent_id;
        let placed = handle.submit_working(resting).await.unwrap();
        assert!(
            matches!(placed, SubmitOutcome::Accepted { .. }),
            "{placed:?}"
        );

        let _other = slot.take().await;
        let asked = tokio::time::Instant::now();
        let out = handle.cancel_and_resolve(id, "cancel").await.unwrap();
        let unsent = BrokerageError::NotSent(
            "sim has not answered an earlier order on this login in 10 s".into(),
        );
        assert_eq!(
            (out, asked.elapsed().as_secs()),
            (
                CancelOutcome::Refused {
                    reason: unsent.to_string()
                },
                VENUE_CALL_WAIT.as_secs()
            )
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_stalled_cancel_is_unresolved() {
        let (_journal, broker, handle, working) = working_order().await;
        broker.stall_cancel.store(true, Ordering::SeqCst);
        let start = tokio::time::Instant::now();
        let out = tokio::time::timeout(
            VENUE_CALL_WAIT * 4,
            handle.cancel_and_resolve(working, "flatten"),
        )
        .await
        .expect("a stalled DELETE held the actor")
        .unwrap();
        assert!(
            matches!(&out, CancelOutcome::Unresolved { reason } if reason.contains(NO_ANSWER)),
            "{out:?}"
        );
        assert!(start.elapsed() <= VENUE_CALL_WAIT + CANCEL_WAIT);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stalled_replace_is_unresolved() {
        let (_journal, broker, handle, working) = working_order().await;
        broker.stall_replace.store(true, Ordering::SeqCst);
        let req = ReplaceRequest::new(None, Some(Decimal::TWO), None).unwrap();
        let out = tokio::time::timeout(
            VENUE_CALL_WAIT * 4,
            handle.replace_and_resolve(working, req, "reprice"),
        )
        .await
        .expect("a stalled PATCH held the actor")
        .unwrap();
        assert!(
            matches!(&out, ReplaceOutcome::Unresolved { reason } if reason.contains(NO_ANSWER)),
            "{out:?}"
        );
    }

    /// A venue's "not in place, nothing sent" is not replaceable whether or not
    /// the entry filled; an `Unsupported` past the fill stays unresolved.
    #[tokio::test]
    async fn a_leg_the_venue_cannot_move_in_place_is_not_replaceable_after_the_fill() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let ops: Arc<dyn ExecutionOps> = broker.clone();
        let current = crate::event::CurrentOrder {
            order_id: "ord-1".into(),
            broker: "sim".into(),
            ref_expectation: crate::event::RefExpectation::Placed,
        };
        let req = ReplaceRequest::new(
            Some(taji_brokerage::order::Leg::Stop),
            None,
            Some(Decimal::TWO),
        )
        .unwrap();
        let replace = |entry_filled| {
            AccountActor::replace_admitted(
                ACCOUNT,
                &journal,
                &ops,
                "tok",
                taji_brokerage::ids::mint("intent"),
                current.clone(),
                entry_filled,
                0,
                &req,
                &Clock::Wall,
            )
        };
        *broker.refuse_replace.lock().unwrap() =
            Some(|| BrokerageError::NotInPlace("a multibracket entry".into()));
        for entry_filled in [false, true] {
            let out = replace(entry_filled).await.unwrap();
            assert!(
                matches!(&out, ReplaceOutcome::NotReplaceable { detail }
                    if detail.contains("a multibracket entry")),
                "entry filled {entry_filled}: {out:?}"
            );
        }
        *broker.refuse_replace.lock().unwrap() = Some(|| BrokerageError::Unsupported("x".into()));
        let out = replace(true).await.unwrap();
        assert!(matches!(out, ReplaceOutcome::Unresolved { .. }), "{out:?}");
    }

    /// An equity auction order on a virtual clock at 2024-01-02 `hh:mm` ET.
    async fn auction_at(entry: Exec, hh: i8, mm: i8) -> (SubmitOutcome, Vec<&'static str>, u32) {
        let at = jiff::civil::date(2024, 1, 2)
            .at(hh, mm, 0, 0)
            .in_tz("America/New_York")
            .unwrap()
            .timestamp();
        let clock = Clock::Virtual(Arc::new(crate::clock::VirtualClock::new(at)));
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let (handle, dir) = spawn_actor_at(&journal, broker.clone(), 100, clock);
        let mut intent = equity_intent("ALAB");
        intent.ref_price_asof = at;
        if let OrderKind::Order { entry: e, .. } = &mut intent.kind {
            *e = Some(entry);
        }
        let out = handle.submit_working(intent).await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        (out, kinds(&journal).await, broker.placed())
    }

    /// A late `Moc`/`Moo` is refused `cutoff` above the POST, as the backtest refuses it.
    #[tokio::test]
    async fn a_moc_in_the_dead_window_is_refused_cutoff_above_the_post() {
        let (out, kinds, placed) = auction_at(Exec::Moc, 15, 55).await;
        assert!(
            matches!(out, SubmitOutcome::Rejected(RejectReason::Cutoff { .. })),
            "{out:?}"
        );
        assert_eq!(kinds, vec!["IntentReceived", "IntentRejected"]);
        assert_eq!(placed, 0, "the broker never saw the POST");

        let (out, _, placed) = auction_at(Exec::Moc, 15, 0).await;
        assert!(
            !matches!(out, SubmitOutcome::Rejected(RejectReason::Cutoff { .. })),
            "{out:?}"
        );
        assert_eq!(placed, 1, "a timely Moc reaches the broker");

        let (out, _, placed) = auction_at(Exec::Moo, 9, 29).await;
        assert!(
            matches!(out, SubmitOutcome::Rejected(RejectReason::Cutoff { .. })),
            "{out:?}"
        );
        assert_eq!(placed, 0);
    }

    /// A late `Loc`/`Loo` is refused `cutoff` above the POST, as `Moc`/`Moo` and the sim refuse it.
    #[tokio::test]
    async fn a_loc_and_loo_in_the_dead_window_are_refused_cutoff_above_the_post() {
        let px = Decimal::new(10000, 2);

        let (out, kinds, placed) = auction_at(Exec::Loc(px), 15, 55).await;
        assert!(
            matches!(out, SubmitOutcome::Rejected(RejectReason::Cutoff { .. })),
            "{out:?}"
        );
        assert_eq!(kinds, vec!["IntentReceived", "IntentRejected"]);
        assert_eq!(placed, 0, "the broker never saw the late Loc POST");

        let (out, _, placed) = auction_at(Exec::Loc(px), 15, 0).await;
        assert!(
            !matches!(out, SubmitOutcome::Rejected(RejectReason::Cutoff { .. })),
            "{out:?}"
        );
        assert_eq!(placed, 1, "a timely Loc reaches the broker");

        let (out, kinds, placed) = auction_at(Exec::Loo(px), 9, 29).await;
        assert!(
            matches!(out, SubmitOutcome::Rejected(RejectReason::Cutoff { .. })),
            "{out:?}"
        );
        assert_eq!(kinds, vec!["IntentReceived", "IntentRejected"]);
        assert_eq!(placed, 0, "the broker never saw the late Loo POST");

        let (out, _, placed) = auction_at(Exec::Loo(px), 9, 0).await;
        assert!(
            !matches!(out, SubmitOutcome::Rejected(RejectReason::Cutoff { .. })),
            "{out:?}"
        );
        assert_eq!(placed, 1, "a timely Loo reaches the broker");
    }

    /// An auction order sent in time and never answered, its strategy sending the same id
    /// after the cutoff: the venue may hold it, so nothing closes the id.
    #[tokio::test]
    async fn audit_1_2_an_unanswered_auction_order_sent_again_past_the_cutoff_stays_open() {
        let et = |hh: i8, mm: i8| {
            (jiff::civil::date(2024, 1, 2).at(hh, mm, 0, 0))
                .in_tz("America/New_York")
                .unwrap()
                .timestamp()
        };
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let mut intent = equity_intent("ALAB");
        intent.ref_price_asof = et(15, 49);
        if let OrderKind::Order { entry, .. } = &mut intent.kind {
            *entry = Some(Exec::Moc);
        }
        let sent = EventKind::IntentReceived {
            intent: intent.clone(),
        };
        journal
            .append_money(&[NewEvent::new(ACCOUNT, et(15, 49), sent)])
            .await
            .unwrap();
        let clock = Clock::Virtual(Arc::new(crate::clock::VirtualClock::new(et(15, 51))));
        let dir = tempfile::tempdir().unwrap().keep();
        let halt = Arc::new(HaltController::new(journal.clone(), dir, clock.clone()));
        let handle = AccountActor::spawn(
            ACCOUNT,
            journal.clone(),
            RiskGate::new(gate_cfg(100)),
            broker.clone(),
            "tok",
            clock,
            halt,
            crate::actor::AccountSignals::new(),
        );

        let out = handle.submit_working(intent).await;
        assert_eq!(broker.placed(), 0, "never sent twice");
        assert_eq!(kinds(&journal).await, ["IntentReceived"], "{out:?}");
        assert!(
            matches!(out, Err(StadiumError::AmbiguousSubmit { .. })),
            "{out:?}"
        );
    }

    /// An adapter's shape refusal is minted before the wire, so it closes the id like a 429,
    /// and the reconciler never sights the intent as lost.
    #[tokio::test]
    async fn an_adapter_refusal_closes_the_id_and_is_never_sighted_lost() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        broker.unsupported.store(true, Ordering::SeqCst);
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let intent = equity_intent("ALAB");
        let out = handle.submit_working(intent.clone()).await.unwrap();
        assert!(
            matches!(&out, SubmitOutcome::Rejected(RejectReason::VenueRefused { detail, .. }) if detail == "x"),
            "{out:?}"
        );
        assert_eq!(
            kinds(&journal).await,
            vec!["IntentReceived", "IntentRejected"]
        );

        assert_not_sighted_lost(&journal, intent.intent_id).await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A determinate 4xx means the venue did not act, so the id is terminalized like a wire
    /// refusal and the reconciler never sights the intent as lost.
    #[tokio::test]
    async fn a_determinate_4xx_terminalizes_the_intent_and_is_never_sighted_lost() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        broker.refused.store(true, Ordering::SeqCst);
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let intent = equity_intent("ALAB");
        let out = handle.submit_working(intent.clone()).await.unwrap();
        assert!(
            matches!(&out, SubmitOutcome::WireRejected { reason: RejectReason::VenueRefused { detail, .. }, .. } if detail == "insufficient qty"),
            "{out:?}"
        );
        assert_eq!(
            kinds(&journal).await,
            vec!["IntentReceived", "OrderTerminated"]
        );

        assert_not_sighted_lost(&journal, intent.intent_id).await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn constrained(symbol: &str, c: Constraints) -> OrderIntent {
        let mut intent = equity_intent(symbol);
        if let OrderKind::Order {
            constraints, entry, ..
        } = &mut intent.kind
        {
            *constraints = Some(c);
            *entry = Some(Exec::Limit(Decimal::new(5000, 2)));
        }
        intent
    }

    fn liquidity() -> Constraints {
        Constraints {
            add_liquidity: true,
            book_only: true,
            ..Constraints::default()
        }
    }

    fn refused_by_the_guard(out: &SubmitOutcome, words: &str) {
        assert!(
            matches!(out, SubmitOutcome::Rejected(RejectReason::VenueRefused { detail, .. })
                if detail == &format!("{ACCOUNT} does not hold {words}")),
            "{out:?}"
        );
    }

    /// The router's and a named row's path, and a seat's (`submit_working`): a
    /// word the adapter does not declare is refused by name, journaled as the
    /// intent's refusal, and never reaches the adapter.
    #[tokio::test]
    async fn guard_refuses_an_undeclared_word_before_the_wire() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let intent = constrained("ALAB", liquidity());
        let out = handle.submit_working(intent.clone()).await.unwrap();
        refused_by_the_guard(&out, "add_liquidity, book_only");
        assert_eq!(broker.placed(), 0, "never sent");
        assert_eq!(
            kinds(&journal).await,
            vec!["IntentReceived", "IntentRejected"]
        );
        assert_not_sighted_lost(&journal, intent.intent_id).await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The tracked submit and the batch cross the same guard; only the words
    /// the adapter lacks are named.
    #[tokio::test]
    async fn guard_holds_on_the_tracked_submit_and_the_batch() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        *broker.declared.lock().unwrap() = Some(vec![ConstraintWord::AddLiquidity]);
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let out = handle
            .submit(constrained("ALAB", liquidity()))
            .await
            .unwrap();
        refused_by_the_guard(&out, "book_only");
        let batched = handle
            .batch(vec![BatchOp::Submit(Box::new(constrained(
                "CRDO",
                Constraints {
                    all_or_none: true,
                    ..Constraints::default()
                },
            )))])
            .await
            .unwrap();
        let [BatchOutcome::Submitted(Ok(out))] = batched.as_slice() else {
            panic!("{batched:?}");
        };
        refused_by_the_guard(out, "all_or_none");
        assert_eq!(broker.placed(), 0, "never sent");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A condition kind, a rule's trigger and a flag are each their own word:
    /// a row that declares `activate` alone is refused the rest by name.
    #[tokio::test]
    async fn guard_names_each_condition_trigger_and_flag() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        *broker.declared.lock().unwrap() = Some(vec![ConstraintWord::Activate]);
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let c: Constraints = serde_json::from_value(serde_json::json!({
            "activate": [
                {"symbol": "ALAB", "predicate": "Gte", "price": "1", "trigger": "last"},
                {"symbol": "ALAB", "predicate": "Gte", "volume": 1}
            ],
            "not_held": true
        }))
        .unwrap();
        let out = handle.submit_working(constrained("ALAB", c)).await.unwrap();
        refused_by_the_guard(&out, "activate_volume, trigger, not_held");
        assert_eq!(broker.placed(), 0, "never sent");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A peg's offset and sizes and a scale are words of their own beside
    /// `peg`, and a group's adjusted stop is `adjust`.
    #[tokio::test]
    async fn guard_names_the_peg_scale_adjust_and_oca_words() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        *broker.declared.lock().unwrap() = Some(vec![ConstraintWord::Peg]);
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let c: Constraints = serde_json::from_value(serde_json::json!({
            "peg": "best", "peg_offset": {"Amount": "0.01"}, "peg_min_qty": 1
        }))
        .unwrap();
        let out = handle.submit_working(constrained("ALAB", c)).await.unwrap();
        refused_by_the_guard(&out, "peg_offset, peg_min_qty");

        let c: Constraints = serde_json::from_value(serde_json::json!({
            "scale": {"level_size": 1, "increment": "0.01"}
        }))
        .unwrap();
        let out = handle.submit_working(constrained("ALAB", c)).await.unwrap();
        refused_by_the_guard(&out, "scale");

        let mut oto = equity_intent("CRDO");
        oto.kind = serde_json::from_value(serde_json::json!({"Order": {
            "instrument": {"Equity": {"symbol": "CRDO"}}, "side": "Buy", "qty": "1",
            "entry": {"Limit": "50"}, "tif": "Day",
            "exits": [{"qty": "1", "stop": {"price": "40",
                       "adjust": {"at": "45", "to": {"Stop": "42"}}}}]
        }}))
        .unwrap();
        let out = handle.submit_working(oto).await.unwrap();
        refused_by_the_guard(&out, "adjust");

        let mut bracket = equity_intent("CRDO");
        bracket.kind = serde_json::from_value(serde_json::json!({"Order": {
            "instrument": {"Equity": {"symbol": "CRDO"}}, "side": "Buy", "qty": "1",
            "entry": {"Limit": "50"}, "tif": "Day",
            "exits": [{"qty": "1", "take": "60", "stop": {"price": "40"},
                       "oca": "reduce_with_block"}]
        }}))
        .unwrap();
        let out = handle.submit_working(bracket).await.unwrap();
        refused_by_the_guard(&out, "oca");
        assert_eq!(broker.placed(), 0, "never sent");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An algo is one venue's word alone: a row that declares every other word
    /// still refuses it before the wire.
    #[tokio::test]
    async fn guard_refuses_an_algo_the_adapter_does_not_declare() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let others = ConstraintWord::ALL
            .into_iter()
            .filter(|word| *word != ConstraintWord::Algo)
            .collect();
        *broker.declared.lock().unwrap() = Some(others);
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let c: Constraints = serde_json::from_value(serde_json::json!({
            "algo": {"strategy": "adaptive", "priority": "normal"}
        }))
        .unwrap();
        let out = handle.submit_working(constrained("ALAB", c)).await.unwrap();
        refused_by_the_guard(&out, "algo");
        assert_eq!(broker.placed(), 0, "never sent");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A declared word passes the guard to the adapter, whose own answer
    /// stands: the sim sends no constraint and refuses it by name.
    #[tokio::test]
    async fn guard_passes_a_declared_word_to_the_adapter() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        *broker.declared.lock().unwrap() = Some(vec![ConstraintWord::AllOrNone]);
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let intent = constrained(
            "ALAB",
            Constraints {
                all_or_none: true,
                ..Constraints::default()
            },
        );
        let out = handle.submit_working(intent).await.unwrap();
        assert_eq!(broker.placed(), 1, "the declared word reached the adapter");
        assert!(
            matches!(&out, SubmitOutcome::Rejected(RejectReason::VenueRefused { detail, .. })
                if detail.contains("all_or_none")),
            "{out:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A session off `Regular` the class does not declare is refused by name;
    /// the sim's options rest in regular hours alone.
    #[tokio::test]
    async fn guard_refuses_an_undeclared_session() {
        let journal = Arc::new(MemJournal::new());
        let broker = ParkingBroker::new();
        let (handle, dir) = spawn_actor(&journal, broker.clone(), 100);

        let mut intent = condor_intent();
        if let OrderKind::Spread { session, .. } = &mut intent.kind {
            *session = EquitySession::Extended;
        }
        let out = handle.submit_working(intent).await.unwrap();
        assert!(
            matches!(&out, SubmitOutcome::Rejected(RejectReason::VenueRefused { detail, .. })
                if detail == &format!("{ACCOUNT} does not hold the extended session")),
            "{out:?}"
        );
        assert_eq!(broker.placed(), 0, "never sent");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
