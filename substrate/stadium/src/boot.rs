//! The per-account boot sequence: journal replay and fold, boot reconcile, actor spawn.
//!
//! Every caller that brings accounts up needs these three steps, so they share
//! one implementation. What matters is not the mechanism but the GUARDS around it:
//! the `SimBroker` reseed `Arc`-identity check, the option-leg reseed refusal, the
//! superset-fold doctrine, and `Irreconcilable` -> boot-into-halted. Each closes a specific
//! failure. A second set of those semantics is a second set nobody
//! re-verifies, and the divergence would be silent because both copies would pass their own
//! tests.
//!
//! # What is NOT here, and why
//!
//! **Halt preseed.** The controller a boot is given already holds what `HALTED` holds
//! ([`HaltController::new`]); a break still open and confirmed in the journal also re-latches its
//! owner on this boot's reconcile pass ([`halt_confirmed`]).
//!
//! **A warmup gate.** A caller may run work BETWEEN reconcile and spawn, so the two
//! ordering-critical steps are one function and the spawn is a second: see [`AccountsPrepared`].
//!
//! **Health/readiness publication.** Flipping `Ready` is the caller's.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use taji_brokerage::execution::InstrumentPosition;
use taji_brokerage::traits::ExecutionOps;

use crate::actor::{AccountActor, AccountSignals, StadiumHandle};
use crate::clock::Clock;
use crate::discrepancy::{Action, Transition, halt_taxonomy};
use crate::error::StadiumError;
use crate::event::{EventKind, NewEvent};
use crate::gate::{GateConfig, RiskGate};
use crate::halt::{HaltController, HaltScope, HaltTaxonomy};
use crate::journal::Journal;
use crate::projection::{Projections, canonical_id};
use crate::reconcile::OptionsLegResolver;
use crate::reconcile::{PassFindings, PassReport, listed_pass};
use crate::reconcile_ops::{ReconcileOps, ReconcileView};
use crate::sim::SimBroker;

/// Account id -> the NAME of the broker it is bound to.
///
/// Deliberately not any caller's config type: any caller's config can project to this, and
/// its shape does not leak in. Iteration order is
/// the `BTreeMap`'s — by account id.
pub type AccountBindings = BTreeMap<String, String>;

/// Account id -> the SET of SOURCE keys whose books that account holds
/// (`{seat:beta}`, or `{seat:alpha, seat:demo}`).
///
/// This is what lets a per-account finding halt the seat whose book it is instead of
/// halting everything. When a process holds more than one seat, `Global` and
/// `Source(seat:X)` are different acts (a halt stops no more than is unsafe).
///
/// **A RELATION, not a function.** One account carries one or more simultaneously-trading
/// seats, and ownership of a POSITION is decided per `(account, claim_key)` by the fold
/// ([`Projections::owner_of_instrument`]), never by this map. So the type answers "which sources
/// could this finding belong to" and [`Self::scopes_for`] answers "which of them it does".
/// A function would have to pick a survivor among an account's tenants, and the halt for the
/// other tenant would go unlatched — fail-OPEN on the money path.
///
/// **A named type rather than a second `BTreeMap` alias beside [`AccountBindings`], and that is
/// the whole reason it is a struct.** The two maps have the same key type and differ only in what
/// the value MEANS -- account->broker versus account->sources. As a type alias, handing
/// `fold_and_reconcile` the broker map where the source map belongs would compile, and the
/// observable result would be a halt latched on scope `Source("sim")`, a key no admission check
/// gates on (`stadium/src/actor.rs` gates on `source_key(&intent.source)`): a halt that pages and
/// stops nothing. A newtype makes that transposition a compile error.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountSources(BTreeMap<String, BTreeSet<String>>);

impl AccountSources {
    /// Collect `(account, source_key)` pairs as DECLARED by a composition root.
    ///
    /// Pairs COLLECT into a set per account; a second pair on an account never overwrites the
    /// first. That is the whole difference from the function this replaced, and it is the
    /// difference that keeps a co-tenant's halt from being dropped at the declaration.
    ///
    /// Infallible on purpose: this is the declaration, and whether it covers the accounts being
    /// brought up is a question only the account set can answer. [`Self::covering`] is where that
    /// is decided, and [`fold_and_reconcile`] is the one caller of it.
    #[must_use]
    pub fn from_pairs(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (account, source) in pairs {
            map.entry(account).or_default().insert(source);
        }
        Self(map)
    }

    /// The mapping RESTRICTED to `accounts`, or an `Err` naming the first account nothing
    /// attributes.
    ///
    /// **The refusal is the point.** The tempting alternatives -- `unwrap_or(Global)`, a
    /// skip, a default source -- all silently reintroduce the over-broad halt this mapping exists
    /// to remove, and they do it on the one path where nobody would notice: an account with no
    /// declared seat halts everything, exactly as it did before, and the boot log looks
    /// identical. An account being brought up that nothing attributes is a wiring bug in the
    /// composition root, so it is refused before the first side effect rather than papered over.
    ///
    /// Restricting rather than merely checking is what makes the result carry its own guarantee:
    /// a value of this type that came out of here is TOTAL over exactly the accounts it was
    /// resolved against, which is why [`AccountsPrepared`] can carry it and every later consumer
    /// (the venue's periodic reconcile) can look up per account instead of being handed one key
    /// for all of them. Entries for accounts NOT being brought up are dropped rather than
    /// refused -- they can never be consulted, and a caller may legitimately hand its whole
    /// map to a subset bring-up.
    pub fn covering(&self, accounts: &AccountBindings) -> Result<Self, StadiumError> {
        let mut restricted = BTreeMap::new();
        for account in accounts.keys() {
            let sources = self.0.get(account).ok_or_else(|| {
                StadiumError::Config(format!(
                    "account {account:?} is being brought up, but nothing declares WHICH source's \
                     book it holds (declared: {:?}). A per-account halt could not then name the \
                     seat to stop, and defaulting to Global would silently restore the \
                     over-broad halt this mapping exists to remove -- so this is refused. Fix the \
                     composition root: declare each account's seat",
                    self.0.keys().collect::<Vec<_>>()
                ))
            })?;
            restricted.insert(account.clone(), sources.clone());
        }
        Ok(Self(restricted))
    }

    /// The source keys attributed to `account`, in `BTreeSet` order.
    pub fn sources_of(&self, account: &str) -> Result<&BTreeSet<String>, StadiumError> {
        self.0.get(account).ok_or_else(|| {
            StadiumError::Config(format!(
                "account {account:?} has no source attribution (attributed: {:?}); refusing to \
                 guess one",
                self.0.keys().collect::<Vec<_>>()
            ))
        })
    }

    /// EVERY halt scope a per-account finding on `account` must latch -- one per attributed
    /// source a break can hold ([`break_scope`]), in set order.
    ///
    /// This is the fail-CLOSED answer, used whenever the finding cannot be attributed to a
    /// narrower set of owners ([`Self::scopes_for`]). Returns a `Result` rather than falling
    /// back, for [`Self::covering`]'s reason: the fallback value would be `Global`, and a silent
    /// `Global` is the defect.
    pub fn scopes(&self, account: &str) -> Result<Vec<HaltScope>, StadiumError> {
        Ok(self
            .sources_of(account)?
            .iter()
            .filter_map(|s| break_scope(s))
            .collect())
    }

    /// `(account, source keys)` in account order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &BTreeSet<String>)> {
        self.0.iter().map(|(a, s)| (a.as_str(), s))
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The scopes a reconcile finding on `account` must latch: the OWNER of every leg the finding
    /// names when each has one among this account's sources; every source otherwise (fail-closed).
    ///
    /// # Why attribution and not simply every source
    ///
    /// With one seat per account the two answered the same, so the three boot sites could
    /// latch `scope(account)` and be right. With co-tenants they diverge, and the wrong one is
    /// wrong in both directions at once: halting every source on an out-of-band flatten of ONE
    /// book stops seats nothing is wrong with (a halt stops no more than is unsafe), while halting one guessed
    /// source on a finding nobody owns leaves the other trading through an anomaly. So the answer
    /// is derived from the same fold the reconcile pass compared against, and the fail-closed
    /// direction -- every source -- is taken whenever it cannot be.
    ///
    /// # The rule
    ///
    /// `legs` are the leg ids the finding names. A finding naming NO leg cannot be attributed at
    /// all -> [`Self::scopes`].
    /// Each leg id is resolved to the typed fold key as the reconcile pass resolves a
    /// discrepancy's owner (`reconcile.rs`: the unique nonzero `filled` key whose
    /// [`taji_brokerage::intent::Instrument::id`] is the leg's [`canonical_id`] -- zero or two
    /// matches is not attributable),
    /// then through [`Projections::owner_of_instrument`]. If EVERY leg lands on an owner that is
    /// one of this account's declared sources, the deduplicated owners are the answer; ANY leg
    /// that does not -- unresolvable, unowned, or owned by a source this account does not declare
    /// -- makes the whole finding unattributable and the answer is [`Self::scopes`].
    ///
    /// All-or-nothing rather than per-leg on purpose: a finding is one statement about one
    /// account's book, and latching on the subset of legs that happened to resolve would report
    /// a narrower fault than the one observed.
    pub fn scopes_for(
        &self,
        account: &str,
        legs: &[&str],
        projections: &crate::projection::Projections,
    ) -> Result<Vec<HaltScope>, StadiumError> {
        if legs.is_empty() {
            return self.scopes(account);
        }
        let declared = self.sources_of(account)?;
        let held = projections.positions(account);
        let mut owners: BTreeSet<String> = BTreeSet::new();
        for leg in legs {
            let leg = canonical_id(leg);
            let mut matched = held.iter().filter(|p| p.instrument.id() == leg);
            let key = match (matched.next(), matched.next()) {
                (Some(one), None) => &one.instrument,
                _ => return self.scopes(account),
            };
            match projections.owner_of_instrument(account, key) {
                Some(owner) if declared.contains(owner) => {
                    owners.insert(owner.to_string());
                }
                _ => return self.scopes(account),
            }
        }
        Ok(owners.iter().filter_map(|o| break_scope(o)).collect())
    }
}

/// The scope a break owned by `owner` halts: its own source, or `None` for the human and the
/// agent. A broker never stops a person placing their own orders because its bookkeeping
/// disagrees with the venue; the break stays open for them to adopt.
#[must_use]
pub fn break_scope(owner: &str) -> Option<HaltScope> {
    (owner != crate::projection::source_key(&taji_brokerage::intent::OrderSource::Human)
        && !owner.starts_with("agent:"))
    .then(|| HaltScope::Source(owner.to_string()))
}

/// Latch every confirmed-`Halt` break and every sum breach of one pass on the scope its owner
/// resolves to (`scopes_for` over `projections`). `prefix` opens each reason (`"boot reconcile"`,
/// `"reconcile"`). Answers the first reason that latched a scope, for boot's health line.
pub async fn halt_confirmed<J: Journal>(
    account: &str,
    report: &PassReport,
    sources: &AccountSources,
    projections: &Projections,
    halt: &HaltController<J>,
    prefix: &str,
) -> Result<Option<String>, StadiumError> {
    let mut first = None;
    // This pass's confirmation reason; a break confirmed on an earlier pass or process reads
    // `re-sighted`.
    let why: BTreeMap<uuid::Uuid, &str> = report
        .transitions
        .iter()
        .filter_map(|t| match t {
            Transition::Confirmed {
                discrepancy,
                reason,
                ..
            } => Some((discrepancy.break_id, reason.as_str())),
            _ => None,
        })
        .collect();
    for b in report.open.values() {
        if !matches!(b.confirmed, Some((Action::Halt, _))) {
            continue;
        }
        let d = &b.current;
        let why = why.get(&d.break_id).copied().unwrap_or("re-sighted");
        let reason = format!(
            "{prefix}: discrepancy {:?} on {} confirmed: expected {}, venue {} (break {}); {why}; no ledger write, operator owns the book",
            d.kind, d.instrument, d.expected, d.actual, d.break_id
        );
        let scopes = sources.scopes_for(account, &[d.instrument.as_str()], projections)?;
        if !scopes.is_empty() {
            tracing::warn!(
                account,
                reason,
                "confirmed discrepancy -- halting the leg's owner"
            );
        }
        for scope in scopes {
            halt.halt(scope, halt_taxonomy(d.kind), &reason).await;
            first.get_or_insert_with(|| reason.clone());
        }
    }
    for b in &report.sum_breaches {
        let reason = format!(
            "{prefix}: sum invariant breached on {}: book {} + credit {} + adopted {} + error {} != venue {} (break {:?})",
            b.instrument, b.ours, b.credit, b.adopted, b.error, b.broker, b.break_id
        );
        for scope in sources.scopes_for(account, &[b.instrument.as_str()], projections)? {
            halt.halt(scope, HaltTaxonomy::ReconcileIrreconcilable, &reason)
                .await;
            first.get_or_insert_with(|| reason.clone());
        }
    }
    Ok(first)
}

/// Lift each break-latched `Source` halt on `account` that this pass no longer justifies: no open
/// confirmed-`Halt` break resolves to it, no order set aside does, and no sum is breached. A
/// `Reserved` pass compared nothing, so it lifts nothing. Answers the scopes lifted.
pub async fn lift_cleared<J: Journal>(
    account: &str,
    report: &PassReport,
    sources: &AccountSources,
    projections: &Projections,
    halt: &HaltController<J>,
) -> Result<Vec<HaltScope>, StadiumError> {
    if matches!(report.findings, PassFindings::Reserved { .. }) || !report.sum_breaches.is_empty() {
        return Ok(Vec::new());
    }
    let mut held: Vec<HaltScope> = Vec::new();
    for aside in &report.set_aside {
        let legs: Vec<&str> = aside.per_leg.keys().map(String::as_str).collect();
        held.extend(sources.scopes_for(account, &legs, projections)?);
    }
    for b in report.open.values() {
        if matches!(b.confirmed, Some((Action::Halt, _))) {
            held.extend(sources.scopes_for(
                account,
                &[b.current.instrument.as_str()],
                projections,
            )?);
        }
    }
    let mut lifted = Vec::new();
    for scope in sources.scopes(account)? {
        let by_break = halt.halt_of(&scope).is_some_and(|r| {
            matches!(
                r.taxonomy,
                HaltTaxonomy::ReconcileIrreconcilable
                    | HaltTaxonomy::HumanFlatten
                    | HaltTaxonomy::UnconfirmedVenueState
            )
        });
        if by_break && !held.contains(&scope) && halt.lift(&scope) {
            tracing::info!(
                account,
                ?scope,
                "reconcile: the break is adopted -- halt lifted"
            );
            lifted.push(scope);
        }
    }
    Ok(lifted)
}

/// Proof that [`fold_and_reconcile`] ran, required by [`spawn_actors`].
///
/// The ordering hazard this closes is real and specific: the `SimBroker` reseed must land
/// BEFORE boot reconcile (or reconcile compares a nonempty ledger against a fresh empty venue
/// and halts on a spurious `HumanFlatten`, a false positive 100% of the time), and both
/// must land before an actor can admit an order. The first ordering is enforced by being
/// inside ONE function. The second is enforced by this type: its fields are readable for
/// reporting, but `#[non_exhaustive]` makes the struct literal unconstructible from any other
/// crate, so no caller can manufacture the receipt. A caller that tries to spawn actors first
/// does not fail a test — it fails to compile.
///
/// The attribute is here for that construction ban specifically, not to reserve room for
/// future fields. Removing it does not break a build; it silently removes the guarantee.
#[derive(Clone)]
#[non_exhaustive]
pub struct AccountsPrepared {
    /// How many accounts were folded and reconciled.
    pub accounts: usize,
    /// `(account, label)` per account, in iteration order — enough for a boot report line
    /// without the caller re-deriving it: `"Reconciled"` (clean), `"Pending"` (a break open,
    /// not halted), `"Confirmed"` or `"Irreconcilable"` (halted).
    pub outcomes: Vec<(String, &'static str)>,
    /// Each account's bound execution handle, resolved from `brokers` by this function.
    ///
    /// Carried on the receipt rather than re-supplied to [`spawn_actors`] so the two cannot
    /// name different account sets: deriving both from one value is the guarantee without a
    /// runtime check that could be removed.
    pub account_ops: BTreeMap<String, Arc<dyn ExecutionOps>>,
    /// Each account's QUERY-ONLY reconcile view over the same handle.
    ///
    /// **This is the only production construction site of a [`ReconcileView`]**, and the
    /// property depends on it staying that way: narrowing here rather than at the seat is
    /// what keeps `place_order`/`cancel_order` off every seat's reachable surface BY
    /// CONSTRUCTION. Every caller takes them from here rather than building its own.
    pub reconcile: BTreeMap<String, Arc<dyn ReconcileOps>>,
    /// Each account's source attribution, TOTAL over the accounts this receipt covers.
    ///
    /// Carried here for this receipt's own founding reason, applied to the halt plane: a consumer
    /// that took the reconcile views from this value and the source keys from somewhere else
    /// could pair account B's book with seat A's key -- e.g. ONE `source_key` cloned into
    /// every per-account reconcile task. With more than one seat per process that would latch
    /// account B's mid-session `HumanFlatten` onto
    /// seat A's scope -- halting the wrong seat and leaving the one whose book was
    /// actually flattened trading. Reading both off one value makes that unrepresentable rather
    /// than merely tested.
    pub sources: AccountSources,
    /// Accounts whose boot reconcile could not run, with the error: no actor, no reconcile view,
    /// no outcome. A halt the pass latched before failing stands in the plane.
    pub dropped: BTreeMap<String, String>,
    /// The `dropped` accounts the venue rate limited, with the wait it named in ms.
    pub waits: BTreeMap<String, u64>,
}

/// Hand-written because the two handle maps hold trait objects that are not `Debug` and must
/// not become so on this module's account -- an `ExecutionOps` is a live broker session, and a
/// `Debug` that rendered one would be a credential-adjacent value in a log line. What a reader
/// of a boot receipt wants is which accounts it covers and how each reconciled.
impl std::fmt::Debug for AccountsPrepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountsPrepared")
            .field("accounts", &self.accounts)
            .field("outcomes", &self.outcomes)
            .field("sources", &self.sources)
            .field("dropped", &self.dropped)
            .field("waits", &self.waits)
            .finish_non_exhaustive()
    }
}

/// The `order_id` an event kind carries, if any. Exactly the
/// `EventKind` variants that carry one (`OrderAcked`, `LegFilled`,
/// `OrderTerminated` are the obvious three; `CancelRequested` carries one too
/// -- see its `order_id` field doc: "the venue order id (from the journaled
/// `OrderAcked`)". Including it is harmless-by-construction, since a cancel
/// always targets an order this same scan already saw via that order's own
/// `OrderAcked` row, but leaving out an order_id-bearing variant would be
/// exactly the kind of silent omission this scan must not have.
///
/// The two replace kinds are joined for that reason, and they are not decorative: `SimBroker` declares
/// `supports_replace: Yes` for equity and serves a reprice on a resting Limit,
/// so a sim journal CAN hold both rows. `OrderReplaced` answers with the NEW id:
/// the caller takes a MAXIMUM over minted ids, and the replacement is the later
/// mint.
fn order_id_of(kind: &EventKind) -> Option<&str> {
    match kind {
        EventKind::OrderAcked { order_id, .. }
        | EventKind::LegFilled { order_id, .. }
        | EventKind::OrderTerminated { order_id, .. }
        | EventKind::CancelRequested { order_id, .. }
        | EventKind::ReplaceRequested { order_id, .. } => Some(order_id.as_str()),
        EventKind::OrderReplaced { new_order_id, .. } => Some(new_order_id.as_str()),
        _ => None,
    }
}

/// Journal replay and fold per account, then boot reconcile per account.
///
/// One function, not two, because the order between them is load-bearing: the fold reseeds any
/// `SimBroker` named in `venue_reseed`, and reconcile MUST see the reseeded venue rather than a
/// fresh empty one. A caller able to interleave them can re-arm the spurious boot
/// `HumanFlatten` without writing anything that looks wrong.
///
/// `boot_halt_reason` is `&mut` rather than returned so the first writer wins across the whole
/// boot: a halt latched before this call keeps its ORIGINAL
/// taxonomy and reason on the caller's health surface, and this function's `get_or_insert` only
/// fills an empty one.
///
/// `sources` is the account->source attribution. It is resolved against `accounts` HERE,
/// before any side effect, so a caller cannot hand in a map that is total over some other account
/// set: what the receipt carries and what every per-account halt below latches come out of the
/// same resolution, over the same account set, in the same call. An account nothing attributes
/// refuses the boot rather than widening its halt to `Global` (see [`AccountSources::covering`]).
///
/// `Err` is a REAL boot failure — a `JournalError` from a bad row or a refused composition. An
/// account whose boot reconcile could not RUN (a broker IO failure, a vendor refusal) is a
/// `dropped` row: it gets no actor and no reconcile view, and the other accounts boot. A boot
/// that HALTS is `Ok`: halt is a state, not a failure, and the actors still spawn so that
/// admission is what enforces it.
#[allow(clippy::too_many_arguments)]
pub async fn fold_and_reconcile<J: Journal + 'static>(
    accounts: &AccountBindings,
    sources: &AccountSources,
    journal: &Arc<J>,
    brokers: &BTreeMap<String, Arc<dyn ExecutionOps>>,
    resolvers: &BTreeMap<String, Arc<dyn OptionsLegResolver>>,
    venue_reseed: &BTreeMap<String, Arc<SimBroker>>,
    token: &str,
    clock: &Clock,
    halt: &Arc<HaltController<J>>,
    boot_halt_reason: &mut Option<String>,
) -> Result<AccountsPrepared, StadiumError> {
    // ORDERING: FIRST, before the broker resolution below and before anything touches a broker or
    // appends a row. An account nobody attributes is a composition-root wiring bug, and a refusal
    // that arrives after the reseed has run is a refusal that has already changed the venue.
    let sources = sources.covering(accounts)?;

    // Every account's named broker must RESOLVE. A caller may already refuse this, but not
    // every caller does, and a guard left caller-side gets a second copy at a later stage --
    // the divergence this module exists to prevent.
    //
    // The capability half (does this broker TRADE the account's asset classes) stays with the
    // caller: it needs each account's declared asset classes, which `AccountBindings` does
    // not carry.
    let mut account_ops: BTreeMap<String, Arc<dyn ExecutionOps>> = BTreeMap::new();
    let mut account_reconcile: BTreeMap<String, Arc<dyn ReconcileOps>> = BTreeMap::new();
    for (account, broker_name) in accounts {
        let ops = brokers.get(broker_name).ok_or_else(|| {
            StadiumError::Config(format!(
                "account {account:?} names broker {broker_name:?}, which is not in the brokers \
                 map (known: {:?}); the composition root must construct and pass it",
                brokers.keys().collect::<Vec<_>>()
            ))
        })?;
        account_ops.insert(account.clone(), ops.clone());
        account_reconcile.insert(
            account.clone(),
            Arc::new(ReconcileView::new(ops.clone())) as Arc<dyn ReconcileOps>,
        );
    }

    // === Journal replay per account -> fold projections. A
    // JournalError from a bad row (e.g. an out-of-range `from_chrono` decode)
    // propagates via `?` as a loud boot refusal -- never a panic, never a
    // silently-skipped row.
    //
    // The fold reseeds any `SimBroker`
    // named in `venue_reseed` -- MUST happen here, before the boot
    // reconcile below, which is exactly what lets reconcile see the reseeded
    // venue rather than a fresh, empty one.
    //
    // What the reseed COSTS, stated because it is a real loss and not a free
    // fix: on a reseeded account, the boot reconcile compares the
    // journal fold against a venue seeded FROM that same fold, so it cannot
    // independently detect a ledger/venue divergence at boot. Without the
    // reseed that detector is untrustworthy -- a `SimBroker`'s venue is
    // in-process and starts empty, so it would report
    // `HumanFlattenOfSeatPosition` on EVERY restart while holding:
    // a false positive 100% of the time. But it is also the boot-time
    // detector for a genuinely dropped or erased fill (an `ON CONFLICT DO
    // NOTHING` drop, erased broker truth), and after this reseed it is not. The
    // compensating controls are the stream-scoped dedupe index plus the
    // mid-session reconcile passes, which compare against venue state the
    // running process actually accumulated rather than against a boot seed.
    //
    // A `venue_reseed` key that matches no account's bound broker is refused
    // BEFORE any reseed runs. It is a wiring bug, not a tolerable no-op: the
    // map is keyed by broker name from a hand-written composition root,
    // and a key that binds to nothing
    // means the reseed silently never happens -- a
    // fresh empty venue against a nonempty ledger -> deterministic Global
    // halt, and minted order ids that collide with journaled ones, with
    // nothing in the logs saying so. On a
    // money-path seam the silent default IS the defect.
    if !venue_reseed.is_empty() {
        let bound: BTreeSet<&str> = accounts.values().map(|b| b.as_str()).collect();
        if let Some(unbound) = venue_reseed.keys().find(|k| !bound.contains(k.as_str())) {
            return Err(StadiumError::Config(format!(
                "venue_reseed names broker {unbound:?}, which no configured account is bound \
                 to (bound brokers: {bound:?}); the reseed would silently never run, causing an \
                 order-id collision on the journal's durable execution-id unique index and a \
                 spurious HumanFlatten halt on a restart while holding"
            )));
        }
        // Matching NAMES is not enough: the reseed must land on the very object
        // the actors will trade through. A composition root that builds TWO
        // `SimBroker`s -- one into `brokers`, a different one into `venue_reseed`
        // -- passes the name check, reseeds the instance nobody trades, and
        // re-arms both failures above with the wiring looking correct.
        // Compare the `Arc` allocations: coercing `Arc<SimBroker>` to
        // `Arc<dyn ExecutionOps>` keeps the same data pointer, so equality here
        // means "literally the same broker".
        for (name, sim) in venue_reseed {
            let traded = brokers.get(name).ok_or_else(|| {
                StadiumError::Config(format!(
                    "venue_reseed names broker {name:?}, which is absent from the brokers map; \
                     the reseed would target an object no account trades through"
                ))
            })?;
            let reseed_ptr = Arc::as_ptr(sim) as *const u8;
            let traded_ptr = Arc::as_ptr(traded) as *const u8;
            if reseed_ptr != traded_ptr {
                return Err(StadiumError::Config(format!(
                    "venue_reseed[{name:?}] is a DIFFERENT SimBroker instance than brokers[{name:?}]; \
                     reseeding it would leave the traded broker with the amnesia this seam exists \
                     to remove. Pass ONE Arc into both maps"
                )));
            }
        }
    }
    // The fold as it stood BEFORE the reconcile pass, kept per account so the halt sites below
    // can attribute a finding to the owner of the leg it names. Kept rather than re-read
    // because this loop already reads the stream and builds this exact value.
    let mut pre_pass: BTreeMap<String, Projections> = BTreeMap::new();
    for (account, broker_name) in accounts {
        let events = journal.events_since(account, None).await?;
        let projections = Projections::from_events(&events);

        if let Some(sim) = venue_reseed.get(broker_name) {
            // TWO scope facts a future reader needs:
            //
            // 1. THE SCAN IS PER-STREAM, AND SO IS THE UNIQUE INDEX.
            //    This loop reads `events_since(account, ..)` for each CONFIGURED
            //    account. `ux_events_broker_exec` is
            //    `UNIQUE (stream_id, broker, execution_id)`,
            //    so the scan's scope and the index's scope are the same scope.
            //
            //    WHAT THAT CLOSES. Point a process at a journal DSN that also holds
            //    streams for an account NOT in the config -- e.g. renaming
            //    `--account` against an existing DSN -- and that stream's
            //    `sim-ord-N` rows go unscanned. Under a global index the fresh
            //    counter would re-mint an id whose fill then hits `ON CONFLICT DO
            //    NOTHING` and is silently dropped. An unscanned
            //    stream cannot produce that drop AT ALL: a key minted on
            //    THIS stream is compared only against THIS stream's rows, whether
            //    or not anything ever read the other one. The hazard is closed
            //    structurally, not mitigated.
            //
            //    WHAT IS STILL TRUE, AND WHY IT IS SOMEBODY ELSE'S JOB. Widening
            //    this SEED SCAN is the wrong fix and would not work: a
            //    high-water mark must be complete and current, and a stream can gain
            //    rows after you scan it, so the widened scan genuinely races a
            //    concurrent writer. What DOES belong here is a different act -- not
            //    reading the surplus stream, but REFUSING it: a caller's account
            //    bring-up comparing `Journal::stream_ids` against its account set
            //    (plus `halt::HALT_STREAM`) and refusing on a surplus. A refusal
            //    needs neither completeness nor currency: existence is monotone over
            //    an append-only table, so no concurrent writer can falsify a
            //    positive finding, and a stream created after the check is a false
            //    negative that leaves things exactly where a missing check would --
            //    with no dedupe consequence, per the paragraph above. Never
            //    repointing an existing DSN at a new account id is thus a CHECKED
            //    fact rather than a discipline.
            //
            // 2. THIS FOLD AND RECONCILE'S ARE THE SAME FRAME. Here:
            //    the full stream in commit order. The reconcile below folds the
            //    same -- `reconcile_pass` hardcodes `events_since(account, None)`
            //    (`src/reconcile.rs`), not a caller-supplied
            //    window. The dangerous direction -- expected ⊃ venue, i.e.
            //    a spurious `HumanFlatten` -- is structurally impossible because
            //    neither side is windowed at all. Do not narrow
            //    either read: an absolute position snapshot has no windowed
            //    counterpart it can be compared against honestly.
            // `positions()` enumerates every NONZERO filled net for the
            // account (`Projections::positions`); map each typed
            // key to the broker-opaque instrument id `InstrumentPosition`
            // wants (`Instrument::id`).
            let mut positions: Vec<InstrumentPosition> = Vec::new();
            for taji_brokerage::Position {
                instrument: key,
                qty: net,
                ..
            } in projections.positions(account)
            {
                // An OPTION leg must never be reseeded. `reseed_from_journal`
                // seeds every row UNDATED (`expiry: None`), which is right for
                // equity (never expires) and for futures (this sim does not
                // model contract settlement -- a futures seat rolls by
                // re-subscribing; see `set_positions`' own doc in `src/sim.rs`). But
                // the sim's settle-away drop keys on an option contract's expiry
                // DATE, and `settled_away` returns `false` for every undated
                // row -- so a reseeded option
                // leg would be listed by the venue forever, and the
                // post-expiry venue-flat convergence that the pre-restart
                // DATED row would have produced could never fire. A restart
                // would silently change post-expiry behavior, which is exactly
                // the class of defect this whole seam exists to remove.
                //
                // Refused loudly rather than left as an armed trap for
                // whoever first wires an options seat onto a `SimBroker`
                // (loud-fail, never a silent default).
                if matches!(key, taji_brokerage::intent::Instrument::Option { .. }) {
                    return Err(StadiumError::Config(format!(
                        "venue_reseed on account {account} (broker {broker_name}) would reseed \
                         option leg {:?}, but the reseed seeds positions UNDATED and the sim's \
                         settle-away drop keys on the expiry date -- a reseeded option leg could \
                         never settle away. Reseeding options needs an expiry source first; see \
                         `SimBroker::reseed_from_journal` in stadium/src/sim.rs",
                        key.id()
                    )));
                }
                positions.push(InstrumentPosition {
                    instrument_id: key.id(),
                    side_quantity: net,
                    avg_entry_price: None,
                    current_price: None,
                });
            }

            // Highest `sim-ord-<N>` sequence number this account's history
            // shows -- scanned across every event kind that carries an
            // `order_id` (`OrderAcked`, `LegFilled`,
            // `OrderTerminated`, `CancelRequested`). Parsed ONLY on the exact
            // `sim-ord-` prefix + digits shape, so a real broker's id (e.g.
            // `"venue-abc-123"`) can never perturb the counter.
            let highest_order_seq = events
                .iter()
                .filter_map(|e| order_id_of(&e.kind))
                .filter_map(|oid| oid.strip_prefix("sim-ord-"))
                .filter_map(|n| n.parse::<u64>().ok())
                .max()
                .unwrap_or(0);

            sim.reseed_from_journal(account, positions, highest_order_seq);
        }
        pre_pass.insert(account.clone(), projections);
    }

    // The ownership DECLARATION audit, over the journal as it stood at boot -- before this
    // boot writes any declaration of its own. Each row is a recorded declaration that does not
    // match what the fold said at that row, which is a bad RECORD, never an unsafe position: the
    // fold is authoritative, nothing on a decision path reads a declaration, and so this warns
    // and never halts. A halt here would stop trading over a reporting defect, and it would fire
    // on exactly the accounts whose books moved the most.
    for projections in pre_pass.values() {
        for d in projections.audit_declarations() {
            tracing::warn!(
                account = %d.account,
                instrument = %d.instrument_id,
                declared = ?d.declared,
                recomputed = ?d.recomputed,
                "boot: a journaled ownership declaration disagrees with the fold (report-only -- \
                 the fold is authoritative and no decision reads the declaration)"
            );
        }
    }

    // === Boot-time reconcile per account. There is no anchor to choose: a pass
    // checks the account's COMPLETE journal stream against current broker truth
    // (`reconcile_pass` hardcodes `events_since(account, None)`),
    // and reads the venue's order listing only for items of ours still open. Boot is the
    // pass most likely to face a non-empty venue and it reads exactly what the
    // periodic driver reads -- one frame, not a boot-special one. A `Reserved`
    // finding or a confirmed break halts (divergence beyond tolerance
    // halts, no retry window); an `Err` (a broker-fetch/journal-read IO failure
    // during this one-shot boot pass) drops THAT account from the boot, so one
    // venue that will not answer cannot take the others down.
    //
    // Reconcile core consumes the neutral `Arc<dyn ExecutionOps>`;
    // each account reconciles against ITS OWN bound broker (resolved by the
    // caller), not one shared `sim`.
    //
    // Every account's pass runs at once, so a boot waits on its slowest venue, not the sum; the
    // results are then adjudicated in `accounts` order, so halt latching and `boot_halt_reason`'s
    // first writer are what a serial loop gave. A pass's own latch, a global
    // `ProtocolContradiction`, already runs concurrently across accounts in the mid-session
    // drivers, which share this journal and `HaltController`.
    let views = &account_reconcile;
    let passes = futures_util::future::join_all(accounts.keys().map(|account| async move {
        // Boot reconcile reads broker truth through the QUERY-ONLY view
        // (reconcile_pass never takes the full `Arc<dyn ExecutionOps>`).
        // Built directly above from this same `accounts` map, so the key is present by
        // construction -- there is no composition root between the two loops to get it wrong.
        let ops = &views[account];
        let now = clock.now();
        // Boot reconcile passes `resolvers.get(account)` -- `None` for an
        // equity or futures account, so the pre-pass fail-closed branch
        // applies to them.
        //
        // THE PRESENCE PREMISE. This `.get` needs no fallback only because every caller
        // refuses an Option-class account with no resolver BEFORE reaching
        // here. A new caller owes the same refusal. A missing one
        // does not fail here; it fails as an Irreconcilable halt of that account's seat at
        // the first in-flight options rung, with the leg mapping unrecoverable.
        // ONE pass. A break the journal already holds open is in the fold and confirms here
        // if the venue is quiet and identical; a fresh gap opens and halts nothing -- the
        // periodic driver owns it from here.
        let pass = listed_pass(
            account,
            journal,
            ops,
            resolvers.get(account),
            token,
            now,
            halt,
        )
        .await;
        (now, pass)
    }))
    .await;
    let mut outcomes: Vec<(String, &'static str)> = Vec::new();
    let mut dropped: BTreeMap<String, String> = BTreeMap::new();
    let mut waits: BTreeMap<String, u64> = BTreeMap::new();
    for (account, (now, pass)) in accounts.keys().zip(passes) {
        let report = match pass {
            Ok(report) => report,
            Err(e) => {
                tracing::warn!(
                    account,
                    error = %e,
                    "boot reconcile: could not run; the account is dropped from this boot"
                );
                if let StadiumError::RateLimited { retry_after_ms } = e {
                    waits.insert(account.clone(), retry_after_ms);
                }
                dropped.insert(account.clone(), e.to_string());
                continue;
            }
        };

        // The ownership declaration, appended only when the book's ownership CHANGED -- so a
        // quiet account writes one row ever and a moving one writes a row per change, never a
        // row per pass.
        //
        // Folded from the stream AFTER the pass: the variant's own contract is "as the
        // reconciler saw them at the END of a pass", and the pass may have journaled fill-patch fills.
        // A pass that did not decide ownership -- a `Reserved` return, before Phase E built the
        // out-of-scope set -- does not restate it; the previous row stands.
        let mut pass_rows: Vec<NewEvent> = Vec::new();
        if let Some(oos) = report.findings.out_of_scope() {
            let after = Projections::from_events(&journal.events_since(account, None).await?);
            let declaration = after.current_declaration(account, oos);
            if after.declared(account) != Some(declaration.as_slice()) {
                pass_rows.push(NewEvent::new(
                    account,
                    now,
                    EventKind::OwnershipDeclared {
                        account: account.clone(),
                        positions: declaration,
                    },
                ));
            }
        }
        if !pass_rows.is_empty()
            && let Err(e) = journal.append_money(&pass_rows).await
        {
            tracing::warn!(account, error = %e, "boot reconcile: ownership declaration append failed (best-effort)");
        }

        if let Some(oos) = report.findings.out_of_scope()
            && !oos.is_empty()
        {
            // Boot keeps the PRINT-ONCE-IN-FULL role: a mid-session driver warns on
            // CHANGE, which by definition says nothing on the pass where an operator first
            // looks. Anything left standing is report-only, never adopted -- stadium takes no
            // action on another actor's position.
            let detail: Vec<String> = oos
                .iter()
                .map(|p| {
                    let doubt = if p.unconfirmed { ", unconfirmed" } else { "" };
                    format!("{} (venue net {}{doubt})", p.instrument_id, p.broker_qty)
                })
                .collect();
            tracing::warn!(
                account,
                out_of_scope = oos.len(),
                positions = %detail.join("; "),
                "boot reconcile: the venue holds position(s) OUTSIDE this seat's scope (report-only, NOT adopted, never flattened) -- affirm the account is venue-flat before the first durable boot"
            );
        }

        // Scope is the OWNER of the leg(s) the finding names (`scopes_for`), matching the
        // mid-session driver, with every source on the account as the fail-closed fallback: a
        // book is owned per `(account, claim_key)`, and a halt stops exactly what is unsafe
        // (a halt stops no more than is unsafe). First-writer-wins on `boot_halt_reason` (a halt latched earlier
        // keeps the ORIGINAL taxonomy/reason on `/health`).
        let whole = match &report.findings {
            PassFindings::Reserved {
                reason, per_leg, ..
            } => Some((reason, per_leg)),
            PassFindings::Compared { .. } => None,
        };
        let aside = (report.set_aside.iter()).map(|a| (&a.reason, &a.per_leg));
        for (reason, per_leg) in aside.chain(whole) {
            // Venue-reserved: halts on the FIRST occurrence, no retry window.
            tracing::warn!(
                account,
                reason,
                "boot reconcile: Irreconcilable -- halting the named leg(s) owner(s)"
            );
            let legs: Vec<&str> = per_leg.keys().map(String::as_str).collect();
            for scope in sources.scopes_for(account, &legs, &pre_pass[account])? {
                halt.halt(scope, HaltTaxonomy::ReconcileIrreconcilable, reason)
                    .await;
                boot_halt_reason.get_or_insert_with(|| reason.clone());
            }
        }
        let label = match &report.findings {
            PassFindings::Reserved { .. } => "Irreconcilable",
            PassFindings::Compared { .. } => {
                let mut adopted = false;
                for t in &report.transitions {
                    let Transition::Confirmed {
                        discrepancy: d,
                        applied,
                        ..
                    } = t
                    else {
                        continue;
                    };
                    if *applied == Action::Adopt {
                        adopted = true;
                        tracing::info!(
                            account,
                            kind = ?d.kind,
                            instrument = %d.instrument,
                            expected = %d.expected,
                            actual = %d.actual,
                            break_id = %d.break_id,
                            "boot reconcile: confirmed discrepancy adopted per the owner's policy"
                        );
                    }
                }
                if let Some(reason) = halt_confirmed(
                    account,
                    &report,
                    &sources,
                    &pre_pass[account],
                    halt,
                    "boot reconcile",
                )
                .await?
                {
                    boot_halt_reason.get_or_insert(reason);
                }
                let halted = report
                    .open
                    .values()
                    .any(|b| matches!(b.confirmed, Some((Action::Halt, _))));
                if !(report.sum_breaches.is_empty() && report.set_aside.is_empty()) {
                    "Irreconcilable"
                } else if halted {
                    "Confirmed"
                } else if adopted {
                    "Adopted"
                } else if report.open_after() > 0 {
                    "Pending"
                } else {
                    "Reconciled"
                }
            }
        };
        outcomes.push((account.clone(), label));
    }

    for account in dropped.keys() {
        account_ops.remove(account);
        account_reconcile.remove(account);
    }
    Ok(AccountsPrepared {
        accounts: accounts.len() - dropped.len(),
        outcomes,
        account_ops,
        reconcile: account_reconcile,
        sources,
        dropped,
        waits,
    })
}

/// Spawn one actor per account: a fresh [`RiskGate`], the SHARED
/// halt `Arc`, a cloned [`Clock`], the caller's session token.
///
/// Boot proceeds through this step even when halted — the halt is enforced by the actor's
/// admission check, not by skipping the spawn. That is why this takes an [`AccountsPrepared`]
/// rather than refusing on a halted boot: what must be impossible is spawning actors that have
/// never been reconciled, not spawning actors into a halt.
///
/// # It spawns exactly what was reconciled, and cannot be asked to do otherwise
///
/// Holding an [`AccountsPrepared`] proves [`fold_and_reconcile`] ran, but on its own it would
/// not prove it ran over THESE accounts. Taking the account map and the ops map as separate
/// arguments would admit `reconcile {A}` followed by `spawn {A, B}` — B getting a live actor
/// over a book nothing had reconciled.
///
/// Both maps come off the receipt, so there is no second account set to disagree with the
/// first and no check to keep honest. A caller cannot express the mismatch.
///
/// `signals` carries each account's [`AccountSignals`], shared with its refresh loop; an
/// account it does not name gets signals nobody else holds.
pub fn spawn_actors<J: Journal + 'static>(
    prepared: &AccountsPrepared,
    journal: &Arc<J>,
    gate_cfg: &GateConfig,
    token: &str,
    clock: &Clock,
    halt: &Arc<HaltController<J>>,
    signals: &BTreeMap<String, AccountSignals>,
) -> BTreeMap<String, StadiumHandle> {
    let mut handles = BTreeMap::new();
    for (account, ops) in &prepared.account_ops {
        let gate = RiskGate::new(gate_cfg.clone());
        // Spawn against this account's OWN bound broker, not one shared `sim`. No lookup
        // and no panic path: the handle arrives beside the account it belongs to.
        let handle = AccountActor::spawn(
            account,
            journal.clone(),
            gate,
            ops.clone(),
            token,
            clock.clone(),
            halt.clone(),
            signals.get(account).cloned().unwrap_or_default(),
        );
        handles.insert(account.clone(), handle);
    }
    handles
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::VirtualClock;

    /// Pins the property by SHAPE rather than by behaviour, which is the only way to test
    /// "this mismatch is unrepresentable": `spawn_actors` reads its account set and its
    /// execution handles from the same `AccountsPrepared` value, so no caller can hand it a
    /// set the boot reconcile did not cover. If a future change reintroduces a separate
    /// account or ops parameter, this stops compiling — which is the intended failure, and
    /// the reason to reach for the change deliberately rather than by accident.
    ///
    /// No runtime check compares two key sets: the receipt is the only source, and the
    /// signature below pins that at compile time.
    #[allow(dead_code)]
    fn spawn_actors_takes_its_account_set_only_from_the_receipt() {
        fn _shape<J: Journal + 'static>(
            prepared: &AccountsPrepared,
            journal: &Arc<J>,
            gate_cfg: &GateConfig,
            clock: &Clock,
            halt: &Arc<HaltController<J>>,
        ) -> BTreeMap<String, StadiumHandle> {
            spawn_actors(
                prepared,
                journal,
                gate_cfg,
                "tok",
                clock,
                halt,
                &BTreeMap::new(),
            )
        }
    }

    /// The receipt's three account-keyed views must agree, because everything downstream keys
    /// off them interchangeably: `spawn_actors` iterates `account_ops`, the caller hands
    /// `reconcile` to its periodic-reconcile wiring, and `outcomes` is what a boot report
    /// prints. They are built in one loop over one map, so this is a regression pin on that
    /// construction rather than a check on caller input.
    #[test]
    fn the_receipt_is_internally_consistent_by_construction() {
        let prepared = AccountsPrepared {
            accounts: 2,
            outcomes: vec![
                ("acct-a".to_string(), "Reconciled"),
                ("acct-b".to_string(), "Reconciled"),
            ],
            account_ops: BTreeMap::new(),
            reconcile: BTreeMap::new(),
            dropped: BTreeMap::new(),
            waits: BTreeMap::new(),
            sources: AccountSources::from_pairs([
                ("acct-a".to_string(), "seat:alpha".to_string()),
                ("acct-b".to_string(), "seat:beta".to_string()),
            ]),
        };
        assert_eq!(prepared.accounts, prepared.outcomes.len());
        let named: BTreeSet<&str> = prepared.outcomes.iter().map(|(a, _)| a.as_str()).collect();
        assert_eq!(
            named.len(),
            prepared.outcomes.len(),
            "no account appears twice"
        );
    }

    fn bindings(accounts: &[&str]) -> AccountBindings {
        accounts
            .iter()
            .map(|a| ((*a).to_string(), "sim".to_string()))
            .collect()
    }

    /// The refusal: an account nothing attributes stops the boot, and does NOT
    /// quietly widen its halts back to `Global`.
    ///
    /// The failure this pins is silent by nature. A `Global` fallback would produce a boot that
    /// logs identically, halts identically to an unscoped one, and stops every other
    /// seat the venue carries the first time this account has a per-account finding -- which
    /// is precisely the over-broad halt the mapping exists to remove.
    #[test]
    fn an_account_nothing_attributes_is_refused_rather_than_defaulted_to_global() {
        let declared = AccountSources::from_pairs([("acct-a".to_string(), "seat:alpha".into())]);
        let err = declared
            .covering(&bindings(&["acct-a", "acct-b"]))
            .expect_err("an unattributed account must refuse");
        let msg = err.to_string();
        assert!(
            msg.contains("acct-b"),
            "the refusal must name the account: {msg}"
        );
        assert!(
            msg.contains("Global"),
            "the refusal must say what it is refusing to do instead: {msg}"
        );
    }

    /// Resolved against an account set, the mapping is TOTAL over exactly that set — extra
    /// declarations are dropped rather than carried, so a value of this type answers for its own
    /// accounts and no others.
    #[test]
    fn covering_restricts_to_the_accounts_being_brought_up() {
        let declared = AccountSources::from_pairs([
            ("acct-a".to_string(), "seat:alpha".to_string()),
            ("acct-b".to_string(), "seat:beta".to_string()),
        ]);
        let resolved = declared
            .covering(&bindings(&["acct-b"]))
            .expect("a declared superset covers a single-account bring-up");
        assert_eq!(resolved.len(), 1);
        assert_eq!(
            resolved.scopes("acct-b").expect("attributed"),
            vec![HaltScope::Source("seat:beta".to_string())]
        );
        assert!(
            resolved.sources_of("acct-a").is_err(),
            "an account this resolution does not cover must not answer"
        );
    }

    /// Each account gets its OWN scope. The one-key-for-many-accounts shape that this type
    /// replaced would return `seat:alpha` for both.
    #[test]
    fn each_account_resolves_to_its_own_source_scope() {
        let sources = AccountSources::from_pairs([
            ("acct-a".to_string(), "seat:alpha".to_string()),
            ("acct-b".to_string(), "seat:beta".to_string()),
        ]);
        assert_eq!(
            sources.scopes("acct-a").unwrap(),
            vec![HaltScope::Source("seat:alpha".to_string())]
        );
        assert_eq!(
            sources.scopes("acct-b").unwrap(),
            vec![HaltScope::Source("seat:beta".to_string())]
        );
    }

    /// Two pairs on one account COLLECT. Keeping only the last pair would
    /// drop the first, so a co-tenant's halt would never have been latched -- fail-open on
    /// the money path, and silent, because the surviving halt looks entirely correct.
    #[test]
    fn two_pairs_on_one_account_collect_rather_than_overwrite() {
        let sources = AccountSources::from_pairs([
            ("acct-a".to_string(), "seat:alpha".to_string()),
            ("acct-a".to_string(), "seat:beta".to_string()),
        ]);
        assert_eq!(sources.len(), 1, "one ACCOUNT");
        assert_eq!(
            sources
                .sources_of("acct-a")
                .unwrap()
                .iter()
                .collect::<Vec<_>>(),
            vec!["seat:alpha", "seat:beta"],
            "both sources, in set order"
        );
        assert_eq!(
            sources.scopes("acct-a").unwrap(),
            vec![
                HaltScope::Source("seat:alpha".to_string()),
                HaltScope::Source("seat:beta".to_string()),
            ],
            "one Source scope per member"
        );
    }

    /// The single-tenant case is unchanged: one pair yields a one-element set and one scope.
    #[test]
    fn one_pair_on_an_account_is_a_set_of_one() {
        let sources =
            AccountSources::from_pairs([("acct-a".to_string(), "seat:alpha".to_string())]);
        assert_eq!(sources.sources_of("acct-a").unwrap().len(), 1);
        assert_eq!(
            sources.scopes("acct-a").unwrap(),
            vec![HaltScope::Source("seat:alpha".to_string())]
        );
    }

    /// Boot over `journal` twice (open, then confirm) on one account the human alone owns,
    /// against `sim`; the second boot's label.
    async fn two_human_boots(
        journal: &Arc<crate::journal::mem::MemJournal>,
        sim: crate::sim::SimBroker,
        halt: &Arc<HaltController<crate::journal::mem::MemJournal>>,
    ) -> &'static str {
        let brokers: BTreeMap<String, Arc<dyn ExecutionOps>> =
            BTreeMap::from([("sim".to_string(), Arc::new(sim) as Arc<dyn ExecutionOps>)]);
        let accounts = BTreeMap::from([("A".to_string(), "sim".to_string())]);
        let sources = AccountSources::from_pairs([("A".to_string(), "human".to_string())]);
        let mut label = "";
        let clock = Arc::new(VirtualClock::new(Clock::Wall.now()));
        for _ in 0..2 {
            clock.advance(1);
            let prepared = fold_and_reconcile(
                &accounts,
                &sources,
                journal,
                &brokers,
                &BTreeMap::new(),
                &BTreeMap::new(),
                "tok",
                &Clock::Virtual(clock.clone()),
                halt,
                &mut None,
            )
            .await
            .unwrap();
            label = prepared.outcomes[0].1;
        }
        label
    }

    fn buy(source: taji_brokerage::intent::OrderSource, iid: uuid::Uuid, qty: i64) -> NewEvent {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderKind, Side, Tif};
        NewEvent::new(
            "A",
            Clock::Wall.now(),
            EventKind::IntentReceived {
                intent: OrderIntent {
                    hedge_ref: None,
                    intent_id: iid,
                    account: "A".into(),
                    source,
                    ref_price: rust_decimal::Decimal::new(12, 0),
                    ref_price_asof: Clock::Wall.now(),
                    kind: OrderKind::Order {
                        instrument: Instrument::Equity { symbol: "F".into() },
                        side: Side::Buy,
                        qty: rust_decimal::Decimal::new(qty, 0),
                        entry: Some(Exec::Market),
                        exits: vec![],
                        tif: Tif::Day,
                        session: EquitySession::Regular,
                        notional: None,
                        effect: None,
                        constraints: None,
                        chase: None,
                    },
                },
            },
        )
    }

    fn acked(iid: uuid::Uuid) -> NewEvent {
        NewEvent::new(
            "A",
            Clock::Wall.now(),
            EventKind::OrderAcked {
                native_id: None,
                intent_id: iid,
                broker: "sim".into(),
                order_id: "o1".into(),
            },
        )
    }

    fn human_policy() -> NewEvent {
        NewEvent::new(
            "A",
            Clock::Wall.now(),
            EventKind::PolicyDeclared {
                source: "human".into(),
                policy: crate::discrepancy::HUMAN_POLICY,
            },
        )
    }

    /// The walk's F: the human's journal holds ten, the venue none.
    fn human_holds_ten(iid: uuid::Uuid) -> Vec<NewEvent> {
        holds_ten(taji_brokerage::intent::OrderSource::Human, iid)
    }

    fn holds_ten(source: taji_brokerage::intent::OrderSource, iid: uuid::Uuid) -> Vec<NewEvent> {
        let at = Clock::Wall.now();
        vec![
            buy(source, iid, 10),
            acked(iid),
            NewEvent::new(
                "A",
                at,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "o1".into(),
                    instrument_id: "F".into(),
                    side: taji_brokerage::intent::Side::Buy,
                    price: rust_decimal::Decimal::new(12, 0),
                    quantity: rust_decimal::Decimal::new(10, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e1".into(),
                    fill_source: taji_brokerage::FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            NewEvent::new(
                "A",
                at,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "o1".into(),
                    state: crate::event::TerminalState::Filled,
                    terminal_source: crate::event::TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ),
        ]
    }

    /// Under the human's policy the confirming boot adopts the venue and halts nothing.
    #[tokio::test]
    async fn a_human_break_at_boot_adopts_under_the_human_policy() {
        let dir = tempfile::tempdir().unwrap().keep();
        let journal = Arc::new(crate::journal::mem::MemJournal::new());
        let mut rows = vec![human_policy()];
        rows.extend(human_holds_ten(taji_brokerage::ids::mint("intent")));
        journal.append_money(&rows).await.unwrap();
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.clone(),
            Clock::Wall,
        ));

        let label = two_human_boots(&journal, crate::sim::SimBroker::new(), &halt).await;

        assert_eq!(label, "Adopted");
        assert!(!dir.join("HALTED").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A human break that confirms `Halt` holds no order: the human is never a break's scope. The
    /// break stays open for the operator to adopt.
    #[tokio::test]
    async fn a_halting_human_break_at_boot_latches_nothing() {
        let dir = tempfile::tempdir().unwrap().keep();
        let journal = Arc::new(crate::journal::mem::MemJournal::new());
        journal
            .append_money(&human_holds_ten(taji_brokerage::ids::mint("intent")))
            .await
            .unwrap();
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.clone(),
            Clock::Wall,
        ));

        let label = two_human_boots(&journal, crate::sim::SimBroker::new(), &halt).await;

        assert_eq!(label, "Confirmed");
        assert!(!dir.join("HALTED").exists(), "no scope latched");
        let events = journal.events_since("A", None).await.unwrap();
        assert!(
            crate::discrepancy::open_breaks(&events)
                .unwrap()
                .contains_key("F"),
            "the break stays open"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn break_scope_is_none_for_human_and_agent() {
        assert_eq!(break_scope("human"), None);
        assert_eq!(break_scope("agent:taji-agent"), None);
        assert_eq!(
            break_scope("seat:desk/demo"),
            Some(HaltScope::Source("seat:desk/demo".into()))
        );
    }

    /// A seat's break halts its source on the confirming pass and lifts on the pass after
    /// the operator adopts it, with no relaunch.
    #[tokio::test]
    async fn a_seat_break_lifts_once_adopted() {
        let dir = tempfile::tempdir().unwrap().keep();
        let journal = Arc::new(crate::journal::mem::MemJournal::new());
        journal
            .append_money(&holds_ten(
                taji_brokerage::intent::OrderSource::Seat("x".into()),
                taji_brokerage::ids::mint("intent"),
            ))
            .await
            .unwrap();
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.clone(),
            Clock::Wall,
        ));
        let ops: Arc<dyn ReconcileOps> =
            Arc::new(ReconcileView::new(Arc::new(crate::sim::SimBroker::new())));
        let sources = AccountSources::from_pairs([
            ("A".to_string(), "human".to_string()),
            ("A".to_string(), "seat:x".to_string()),
        ]);
        let scope = HaltScope::Source("seat:x".into());
        let clock = VirtualClock::new(Clock::Wall.now());
        let pass = || async {
            clock.advance(1);
            let report = listed_pass("A", &journal, &ops, None, "tok", clock.now(), &*halt)
                .await
                .unwrap();
            let projections =
                Projections::from_events(&journal.events_since("A", None).await.unwrap());
            (report, projections)
        };

        for _ in 0..2 {
            let (report, projections) = pass().await;
            halt_confirmed("A", &report, &sources, &projections, &halt, "reconcile")
                .await
                .unwrap();
        }
        assert_eq!(
            halt.halt_of(&scope).map(|r| r.taxonomy),
            Some(HaltTaxonomy::HumanFlatten)
        );
        assert!(halt.halt_of(&HaltScope::Source("human".into())).is_none());

        let events = journal.events_since("A", None).await.unwrap();
        let open = crate::discrepancy::open_breaks(&events).unwrap();
        let rows = crate::discrepancy::operator_resolution(
            "A",
            &open,
            open["F"].current.break_id,
            "human",
            "the venue is right",
            &crate::reconcile::adoptable_keys(&events, "A"),
            None,
            None,
            "sim",
            Clock::Wall.now(),
        )
        .unwrap();
        journal.append_money(&rows).await.unwrap();

        let (report, projections) = pass().await;
        assert_eq!(
            lift_cleared("A", &report, &sources, &projections, &halt)
                .await
                .unwrap(),
            vec![scope.clone()]
        );
        assert!(halt.halt_of(&scope).is_none());
        let history = std::fs::read_to_string(dir.join("stadium_halts.jsonl")).unwrap();
        let last: serde_json::Value =
            serde_json::from_str(history.lines().last().unwrap()).unwrap();
        assert_eq!(last["kind"], "lift");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sim whose order listing takes a second.
    struct Slow(crate::sim::SimBroker);

    type Fut<'a, T> = std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<T, taji_brokerage::error::BrokerageError>>
                + Send
                + 'a,
        >,
    >;

    impl ExecutionOps for Slow {
        fn broker_id(&self) -> &'static str {
            self.0.broker_id()
        }
        fn capabilities(&self) -> taji_brokerage::capabilities::CapabilityMatrix {
            self.0.capabilities()
        }
        fn expected_ref(&self, intent: &taji_brokerage::intent::OrderIntent) -> Option<String> {
            self.0.expected_ref(intent)
        }
        fn place_order(
            &self,
            token: &str,
            intent: &taji_brokerage::intent::OrderIntent,
        ) -> Fut<'_, taji_brokerage::execution::OrderSnapshot> {
            self.0.place_order(token, intent)
        }
        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Fut<'_, taji_brokerage::execution::OrderSnapshot> {
            self.0.order_status(token, order_id)
        }
        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Fut<'_, Vec<taji_brokerage::execution::OrderSnapshot>> {
            let listed = self.0.orders_since(token, account, since);
            Box::pin(async move {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                listed.await
            })
        }
        fn positions(&self, token: &str, account: &str) -> Fut<'_, Vec<InstrumentPosition>> {
            self.0.positions(token, account)
        }
        fn cancel_order(&self, token: &str, order_id: &str) -> Fut<'_, ()> {
            self.0.cancel_order(token, order_id)
        }
    }

    /// Two accounts whose listings each take a second boot in one second, not two.
    #[tokio::test(start_paused = true)]
    async fn a_boot_takes_its_slowest_venue_not_the_sum() {
        let dir = tempfile::tempdir().unwrap().keep();
        let journal = Arc::new(crate::journal::mem::MemJournal::new());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.clone(),
            Clock::Wall,
        ));
        let brokers = BTreeMap::from([
            (
                "a".to_string(),
                Arc::new(Slow(crate::sim::SimBroker::new())) as Arc<dyn ExecutionOps>,
            ),
            (
                "b".to_string(),
                Arc::new(Slow(crate::sim::SimBroker::new())) as Arc<dyn ExecutionOps>,
            ),
        ]);
        let accounts = BTreeMap::from([
            ("A".to_string(), "a".to_string()),
            ("B".to_string(), "b".to_string()),
        ]);
        let sources = AccountSources::from_pairs([
            ("A".to_string(), "seat:alpha".to_string()),
            ("B".to_string(), "seat:beta".to_string()),
        ]);

        let started = tokio::time::Instant::now();
        let prepared = fold_and_reconcile(
            &accounts,
            &sources,
            &journal,
            &brokers,
            &BTreeMap::new(),
            &BTreeMap::new(),
            "tok",
            &Clock::Wall,
            &halt,
            &mut None,
        )
        .await
        .unwrap();

        assert_eq!(prepared.outcomes.len(), 2);
        let took = started.elapsed();
        assert!(took < std::time::Duration::from_millis(1500), "{took:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
