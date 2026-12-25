//! Reconciliation — a 6-phase engine:
//! keyed (account, instrument); Decimal (exact, QTY_EPS retired); jiff; per-leg
//! option compare; conflict-first classification (the pass asks
//! whether the venue CONTRADICTS this seat's book, and a venue-held instrument
//! outside that book is observability, never a verdict); Phase A prefers
//! intent_id/ref_id EXACT match over the +/-20s heuristic.
//! Pure function: (local events, broker orders, per-leg positions) -> findings +
//! synthetic events. All synthetic terminals carry a non-wire terminal_source.
//!
//! ## Fail-closed pre-pass
//! Before Phase D's local-vs-broker per-leg compare runs, each intent's OWN
//! local history is folded through `lifecycle::OrderLifecycle` (the same
//! neutral fold the projections use) as a completeness guard: an option
//! `Spread` by the rules below, every other kind as the read model folds it,
//! reserved on any anomaly — Phase D's
//! per-leg arithmetic assumes a self-consistent local history and would
//! otherwise launder a genuine local contradiction into a spurious per-leg
//! mismatch or a silent clean pass.
//!
//! Two properties the guard holds:
//!   - No false-complete / false-halt: `LegFilled` events are deduped by
//!     `execution_id` (first occurrence wins, mirroring the fold's own
//!     `seen_executions`, lifecycle.rs `apply_fill`) BEFORE computing the
//!     distinct-leg count and per-leg sums. Undeduped, a re-delivered
//!     execution can sum to the target by accident (faking atomic
//!     completeness on a genuinely partial combo) or over-count past the
//!     target (false-halting an honestly complete fill).
//!   - No lost contradiction: the fold ALWAYS runs (it is total, pure,
//!     cheap) rather than being skipped on zero-fill/no-terminal branches, so
//!     seeding-independent anomalies — `ConflictingAck` double-submits,
//!     claim-vs-claim `ConflictingTerminalClaim` — surface even when there is
//!     no fill to seed leg identity from.
//!
//! A terminal partial or ratio>1 combo is classified from the intent's own
//! declared legs when its fills name them in `Instrument::id`'s spelling (an
//! OCC symbol): every declared leg at `fq * ratio`, `0 < fq <= Q`, is a
//! proportional partial and passes; anything else is `PassFindings::Reserved`.
//! Fills on an opaque venue leg id need the `OptionsLegResolver`'s
//! declared-leg resolution, and without one fail closed (`Reserved`).
//!
//! ## Residual assumption (an ASSUMPTION, not a theorem; only a declared-leg match closes it)
//! The provably-atomic branch treats an intent's observed `LegFilled` instrument_ids as ITS OWN
//! declared legs — an integrity assumption about broker execution attribution,
//! NOT something proven here. A mis-attributed execution (the broker reports a
//! fill for this order on a contract NOT in the declared combo) with a
//! distinct-leg count == N and per-leg qty == Q satisfies `provably_atomic`
//! while a declared leg never actually filled; Phase D cannot catch it either,
//! because `expected` derives from the SAME `LegFilled` events. Matching the
//! fills to the declared legs (by id, or through the resolver) detects it; the
//! atomic branch does not. Accepted: this is a broker-catastrophic-bug class.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rust_decimal::Decimal;
use taji_brokerage::InstrumentClass;
use taji_brokerage::execution::{InstrumentPosition, LegRole, OrderSnapshot};
use taji_brokerage::intent::{Instrument, Leg, OrderKind, Side};

/// A declared option leg's identity within one `(underlying, expiry)`
/// resolution: strike ascending, a call before a put.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegRef {
    pub strike: Decimal,
    pub right: taji_brokerage::intent::OptionRight,
}

impl Ord for LegRef {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use taji_brokerage::intent::OptionRight::{Call, Put};
        let rank = |r| match r {
            Call => 0u8,
            Put => 1,
        };
        (self.strike, rank(self.right)).cmp(&(other.strike, rank(other.right)))
    }
}

impl PartialOrd for LegRef {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Declared leg -> venue `option_id`.
pub type ResolvedLegs = BTreeMap<LegRef, String>;

/// The one query a pass may make of an options venue: an intent's declared
/// legs, all on `expiry`, to venue `option_id`s. A missing or ambiguous strike
/// is `Err`, and the pass keeps its fail-closed branch.
pub trait OptionsLegResolver: Send + Sync {
    fn resolve_declared_legs(
        &self,
        token: &str,
        underlying: &str,
        expiry: jiff::civil::Date,
        legs: &[Leg],
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<ResolvedLegs, taji_brokerage::error::BrokerageError>,
                > + Send
                + '_,
        >,
    >;
}

/// The one corporate-actions query a pass may make: the split `symbol`, an equity, took ex after
/// `since`'s New York date through `now`, every such split composed; `None` where none is stated
/// or none answered. Asked only of a quantity break about to confirm.
pub trait SplitSource: Send + Sync {
    fn split_since(
        &self,
        symbol: &str,
        since: jiff::Timestamp,
        now: jiff::Timestamp,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SplitRatio>> + Send + '_>>;
}

use crate::discrepancy::{
    CRYPTO_FEE_CEILING, CRYPTO_QUANTITY_UNIT, Discrepancy, DiscrepancyKind, LegBalance, OpenBreak,
    QuietMark, SplitRatio, SumBreach, Transition, apply, classify, declared_policies, open_breaks,
    sum_check, to_events, transitions,
};
use crate::error::StadiumError;
use crate::event::{AdjustmentBody, Event, EventKind, NewEvent, TerminalSource, TerminalState};
use crate::journal::Journal;
use crate::lifecycle::OrderLifecycle;
use crate::projection::{Projections, canonical_id};
use crate::reconcile_ops::ReconcileOps;
use taji_brokerage::FillSource;

/// Broker tag Phase A stamps on synthetic `OrderAcked` (adoption) rows —
/// a source LABEL, not a dedupe namespace (`OrderAcked` carries no dedupe
/// key). It is also the fixed namespace of the `PositionAdjusted` and
/// discrepancy-lifecycle dedupe keys (`event::dedupe_keys`).
///
/// Synthesized `LegFilled` rows do NOT stamp this tag: that would put a discovered
/// fill in a DISTINCT `(broker, execution_id)` dedupe namespace from a venue-tagged
/// row for the SAME execution, the journal could hold both, and the projection
/// (which sums every `LegFilled` with NO execution-id dedup) would count the fill
/// twice. Synthesized fills stamp the VENUE broker (threaded into `run()` as
/// data) so the keys COLLIDE structurally, and carry their provenance in
/// `fill_source` — the broker names the venue, the
/// provenance is its own dimension. That collision is
/// the WHOLE protection: the fill patch re-submits every execution the venue reports, and
/// the REMAINDER of a re-reported cumulative, or its correction, is journaled by
/// [`crate::halt::cumulative_increments`] rather than skipped.
pub(crate) const RECONCILER_BROKER: &str = "reconciler";

/// How long an unacked intent is still on the wire rather than lost. A venue that echoes no ref
/// (a no-ref venue) acks only after its POST, bounded by a 10 s client
/// timeout, and a pass woken by the fill's own push lands inside that window.
const IN_FLIGHT: jiff::SignedDuration = jiff::SignedDuration::from_secs(60);

/// A venue-held instrument our ledger has no current position in and nothing
/// traded in this session. Unless `unconfirmed`, no open order or intent of ours
/// names it either: it is OUTSIDE this account's scope for the seat.
///
/// That is the multi-actor STEADY STATE, not a finding. An account has other
/// actors on it -- humans and other systems -- and their positions are their
/// business; stadium takes no action on one and never adopts it. This type
/// exists so the set is nonetheless OBSERVABLE: printed in full at boot,
/// delta-warned by a host's driver, journaled once when the set changes, and
/// shaped so an entry-time conflict gate ("is the seat about to act on an
/// instrument somebody else holds?") can consume it without a second query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutOfScopePosition {
    pub instrument_id: String,
    /// The venue's signed net, verbatim.
    pub broker_qty: Decimal,
    /// The venue's average entry price, when it reports one on a single row.
    pub avg_entry_price: Option<Decimal>,
    /// The venue's current price, when it reports one on a single row.
    pub current_price: Option<Decimal>,
    /// An unresolved order or intent of ours names this leg, so the venue may hold it off a fill
    /// nothing has tied back: an `UnconfirmedQuantity` leg, or one a lost intent names whose
    /// loss proves nothing (a staked ref the venue never echoes).
    pub unconfirmed: bool,
}

/// What one pass found. There is no verdict here: `reconcile_pass` turns `Compared` sightings
/// into lifecycle rows ([`crate::discrepancy::transitions`]), and only a confirmed break halts.
#[derive(Debug, Clone, PartialEq)]
pub enum PassFindings {
    /// Venue-reserved, no record: the pre-pass contradictions, refId forgery, journal corruption
    /// and a shrinking broker cumulative. Boot halts the named legs' owners; a running kernel
    /// reads the account failed until a pass finds none. `per_leg` is best-effort detail
    /// whose meaning depends on the stage: the pre-pass's fold-contradicted branches =>
    /// (filled_qty, leg_target_qty); its partial branches => (filled_qty, combo_qty).
    Reserved {
        reason: String,
        per_leg: BTreeMap<String, (Decimal, Decimal)>,
        /// The one intent a pre-pass contradiction names, which [`reconcile_pass`] sets aside
        /// ([`PassReport::set_aside`]); `None` reserves the whole account.
        intent: Option<uuid::Uuid>,
    },
    Compared {
        /// One per leg the pass saw disagree, with the break id left nil for `transitions`.
        sightings: Vec<(Discrepancy, QuietMark)>,
        /// Every compare-set leg and every `UnconfirmedQuantity` leg, for the sum check.
        balances: BTreeMap<String, LegBalance>,
        /// Venue-held instruments the ledger holds nothing in -- outside this account's scope,
        /// the multi-actor steady state, unless `unconfirmed`; see [`OutOfScopePosition`].
        /// Sorted by instrument id.
        out_of_scope: Vec<OutOfScopePosition>,
        patches_applied: u32,
    },
}

impl PassFindings {
    /// The venue-held positions this pass filed out of scope, or `None` when the pass never
    /// computed a set. `None` is not "empty": a `Reserved` return precedes Phase E, and
    /// reporting an empty set there would be an all-clear the pass never gave.
    #[must_use]
    pub fn out_of_scope(&self) -> Option<&[OutOfScopePosition]> {
        match self {
            PassFindings::Compared { out_of_scope, .. } => Some(out_of_scope.as_slice()),
            PassFindings::Reserved { .. } => None,
        }
    }
}

/// The fills a listing lowers that no pass has booked: `(order id, leg, bought)` -> the
/// cumulative it states. A listing may be older than one already booked, so a lowered fill waits
/// for the positions its pass read to agree, or for the next listing to state it again.
pub type Lowered = BTreeMap<(String, String, bool), Decimal>;

pub struct ReconcileResult {
    pub findings: PassFindings,
    pub synthetic_events: Vec<NewEvent>,
    pub lowered: Lowered,
}

/// An order its own fills contradict. The pass books, compares and settles no break on a symbol
/// it trades, nor on one of an order that shares such a symbol, and does the rest as ever.
#[derive(Debug, Clone, PartialEq)]
pub struct SetAside {
    pub reason: String,
    /// The symbols left out, an option's its underlying.
    pub symbols: BTreeSet<String>,
    /// As [`PassFindings::Reserved`]'s.
    pub per_leg: BTreeMap<String, (Decimal, Decimal)>,
}

/// One `reconcile_pass`: the findings over all but `set_aside`, the lifecycle transitions it
/// journaled (empty for `Reserved`), the breaks open after them, and the legs whose book does not
/// sum to the venue after them ([`crate::discrepancy::sum_check`]; each halts).
#[derive(Debug, Clone, PartialEq)]
pub struct PassReport {
    pub findings: PassFindings,
    pub set_aside: Vec<SetAside>,
    pub transitions: Vec<Transition>,
    pub open: BTreeMap<String, OpenBreak>,
    pub sum_breaches: Vec<SumBreach>,
    /// The venue's position listing this pass read.
    pub positions: Vec<InstrumentPosition>,
}

impl PassReport {
    /// Open breaks not yet confirmed.
    #[must_use]
    pub fn open_after(&self) -> usize {
        self.open.values().filter(|b| b.confirmed.is_none()).count()
    }
}

/// The next reconcile mark, offset configurable per account. Returns
/// the next instant whose second-of-minute == `offset_secs`, nanos cleared.
pub fn next_reconcile_mark(now: jiff::Timestamp, offset_secs: i8) -> jiff::Timestamp {
    use jiff::{ToSpan, Unit};
    let zoned = now.to_zoned_datetime(jiff::tz::TimeZone::UTC);
    let minute_start = zoned
        .round(
            jiff::ZonedDateTimeRound::new()
                .smallest(Unit::Minute)
                .mode(jiff::RoundMode::Trunc),
        )
        .expect("truncating a ZonedDateTime to whole minutes cannot fail to round");
    let candidate = &minute_start + (offset_secs as i64).seconds();
    let out = if candidate.timestamp() > now {
        candidate
    } else {
        &candidate + 60.seconds()
    };
    out.timestamp()
}

/// Reusable per-leg (filled_qty, leg_target_qty) projection out of a folded
/// lifecycle, for the pre-pass's fold-contradicted `Irreconcilable` branches.
fn per_leg_from_lifecycle(
    lc: &OrderLifecycle,
    qty: Decimal,
) -> BTreeMap<String, (Decimal, Decimal)> {
    lc.legs
        .iter()
        .map(|(opt, f)| {
            (
                opt.clone(),
                (f.filled_qty, qty * Decimal::from(f.target_ratio)),
            )
        })
        .collect()
}

fn reserved(
    intent: Option<uuid::Uuid>,
    reason: String,
    per_leg: BTreeMap<String, (Decimal, Decimal)>,
) -> ReconcileResult {
    ReconcileResult {
        findings: PassFindings::Reserved {
            reason,
            per_leg,
            intent,
        },
        synthetic_events: Vec::new(),
        lowered: Lowered::new(),
    }
}

// Every argument after `local_events` is DATA injected by the IO wrapper so
// this fold stays pure (the injected-data pattern); the arity is the honest cost of
// zero hidden state -- a params struct would only rename the same eight facts.
/// [`run_with_replacements`] with none, its fills `ReconcilerDiscovery` as boot's.
#[allow(clippy::too_many_arguments)]
pub fn run(
    account: &str,
    local_events: &[Event],
    broker_orders: &[OrderSnapshot],
    broker_positions: &[InstrumentPosition],
    expected_refs: &BTreeMap<uuid::Uuid, Option<String>>,
    venue_broker: &str,
    settlement_windows: &BTreeMap<jiff::civil::Date, crate::settlement::SettlementWindow>,
    leg_resolution: &BTreeMap<uuid::Uuid, BTreeMap<String, crate::reconcile::LegRef>>,
    now: jiff::Timestamp,
) -> ReconcileResult {
    run_with_replacements(
        account,
        local_events,
        broker_orders,
        broker_positions,
        expected_refs,
        venue_broker,
        settlement_windows,
        leg_resolution,
        &BTreeMap::new(),
        FillSource::ReconcilerDiscovery,
        &Lowered::new(),
        now,
    )
}

/// `listed` with each fan-out of ours folded into the one order its journaled
/// ack names, where the venue lists every member as an order of its own: one
/// that echoes no ref cannot say which composite a row belongs to.
#[must_use]
pub fn regrouped<'a>(listed: &'a [OrderSnapshot], events: &[Event]) -> Cow<'a, [OrderSnapshot]> {
    use taji_brokerage::execution::fan_out;
    let mut listed = Cow::Borrowed(listed);
    for e in events {
        let EventKind::OrderAcked { order_id, .. } = &e.kind else {
            continue;
        };
        let Some(ids) = fan_out::members(order_id) else {
            continue;
        };
        let found: Option<Vec<OrderSnapshot>> = (ids.iter())
            .map(|id| listed.iter().find(|o| o.order_id == *id).cloned())
            .collect();
        if let Some(members) = found {
            let rows = listed.to_mut();
            rows.retain(|o| !ids.contains(&o.order_id.as_str()));
            rows.push(fan_out::fan_in(order_id.clone(), None, members));
        }
    }
    listed
}

/// [`run`] with `replacements` (a listed order's id -> the id of the order it
/// replaced, [`ReconcileOps::replaced_order_of`]) as DATA, the `expected_refs`
/// pattern: a replacement of an order of ours that no `OrderReplaced` names --
/// the PATCH answer lost -- is journaled replaced rather than left foreign.
/// Every fill it journals carries `fill_source`, [`reconcile_pass`]'s. `lowered` is what the
/// listing before this one lowered.
#[allow(clippy::too_many_arguments)]
pub fn run_with_replacements(
    account: &str,
    local_events: &[Event],
    broker_orders: &[OrderSnapshot],
    broker_positions: &[InstrumentPosition],
    // Per-intent adapter-declared ref (`intent_id -> expected_ref(intent)`),
    // built by `reconcile_pass` from the journaled `IntentReceived` events. `run()`
    // stays PURE (no `ops`); the coid/ref convention enters as DATA. Every unacked
    // `IntentReceived` in `local_events` has an entry (built from the same events);
    // an acked order whose intent is MISSING here is journal corruption -> the forgery guard
    // fail-closes (Irreconcilable), never a silent skip.
    expected_refs: &BTreeMap<uuid::Uuid, Option<String>>,
    // The VENUE broker tag (`ReconcileOps::broker_id()`), entering the
    // pure `run()` as DATA exactly like `expected_refs` -- `OrderSnapshot`
    // carries no broker identity and `run()` takes no `ops`. Stamped on every
    // synthesized `OrderTerminated` (ReconcilerCorrection AND
    // ReconcilerLostIntent) so a Phase-C correction and a BrokerWire
    // terminal for the SAME order produce the SAME
    // `(broker, "terminal:{order_id}")` dedupe key -- the whole point of the
    // structural dedupe. A terminal names its VENUE; provenance stays in
    // `terminal_source`. Synthesized `LegFilled`/`OrderAcked` keep the
    // `RECONCILER_BROKER` namespace.
    venue_broker: &str,
    // Per-expiry settlement windows, built by `reconcile_pass`
    // from stadium's calendar over the distinct declared-leg expiry dates in
    // the journal stream's `IntentReceived` events -- the expected_refs pattern
    // (IO-side derivation, pure-side data). The Phase E flatten trigger
    // excludes an expiry-attributable leg while its window is open (a settled
    // expiry's venue drop is NOT a human flatten); an ABSENT window date means
    // no suppression (fail-closed). An empty map = no suppression at all.
    settlement_windows: &BTreeMap<jiff::civil::Date, crate::settlement::SettlementWindow>,
    // Per-intent declared-leg resolution (venue option_id ->
    // declared LegRef), built by `reconcile_pass` through the QUERY-ONLY
    // `OptionsLegResolver` seam for exactly the multi-leg intents the pre-pass
    // scrutinizes -- resolution-as-data, the expected_refs pattern again, so
    // `run()` stays pure. An intent ABSENT from this map (no resolver wired,
    // resolution Err, or not a candidate) keeps the fail-closed
    // `Irreconcilable` branch.
    //
    // `reconcile_pass` also resolves every UNSETTLED multi-leg
    // intent (fills irrelevant), because Phase E's ours-not-out-of-scope guard needs
    // the declared legs of an intent that may be live at the venue with ZERO
    // fills on file. An unsettled multi-leg intent ABSENT from this map means its
    // legs cannot be named, and Phase E then refuses to file ANY unaccounted leg
    // out of scope while it is outstanding (fail-closed in the ownership direction).
    leg_resolution: &BTreeMap<uuid::Uuid, BTreeMap<String, crate::reconcile::LegRef>>,
    replacements: &BTreeMap<String, String>,
    fill_source: FillSource,
    lowered: &Lowered,
    now: jiff::Timestamp,
) -> ReconcileResult {
    let broker_orders = &*regrouped(broker_orders, local_events);
    let mut synthetic_events: Vec<NewEvent> = Vec::new();
    let mut patches_applied = 0u32;

    // ── Phase A: recover pending intents (intent with no ack). Adopt the broker
    //    order whose echoed ref matches the ref THIS adapter staked on the intent
    //    (`expected_refs[intent]`); else, once past `IN_FLIGHT`, an `OrderMissing` sighting.
    //
    //    ON A `None`-REF VENUE PHASE A CANNOT ADOPT AT ALL. Where
    //    `ExecutionOps::expected_ref` returns `None` (a no-ref venue's futures and options;
    //    equity's `place_order` reads an unanswered POST back itself) the `want.as_deref().and_then(..)` below short-circuits,
    //    `matched` is ALWAYS `None`, and EVERY unacked intent takes the LOST arm.
    //    The `Unknown`/`ReconcilerLostIntent` terminal an adopted `OrderMissing`
    //    writes is a FABRICATION -- "this reconciler could not resolve the intent",
    //    never "the venue says no such order exists" -- and downstream consumers
    //    must treat it that way: Phase E's unsettled-intent set ignores it when
    //    deciding whether an intent still owns a venue leg. Coids are
    //    deliberately
    //    NON-unique per intent (a coid venue's (session, leg, symbol) is stable across a
    //    re-emit), and the venue holds at most ONE order per coid, so a broker
    //    order is CONSUMED by the OLDEST journaled matching intent -- `local_events`
    //    is ordered by journal id ASC (Journal::events_since), so the first
    //    matching intent this loop reaches is the oldest -- and every younger
    //    same-ref intent then finds no unconsumed match and is sighted LOST.
    //    Never two OrderAcked for one broker order_id. ──
    let acked: BTreeSet<uuid::Uuid> = local_events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderAcked { intent_id, .. } => Some(*intent_id),
            _ => None,
        })
        .collect();
    // Keyed by `TerminalSource` so the
    // terminated-skip below can distinguish a WIRE terminal (the actor's own
    // `OrderRejected` handling, `actor.rs`'s `Err(BrokerageError::
    // OrderRejected(..))` arm) from a `ReconcilerLostIntent` terminal a PRIOR
    // reconcile pass adopted. A LOST terminal never joins another terminal of
    // its intent: this loop's own terminated-skip keeps it from being produced
    // (a LOST terminal is only written for an intent this loop sighted, i.e.
    // one NOT already in this map), so the `.collect()` cannot silently drop a
    // LOST source behind a second row (an aged-out `Unknown` and the venue
    // terminal that upgrades it).
    let terminated: BTreeMap<uuid::Uuid, TerminalSource> = local_events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderTerminated {
                intent_id,
                terminal_source,
                ..
            } => Some((*intent_id, *terminal_source)),
            _ => None,
        })
        .collect();
    // An intent rejected after its `IntentReceived` (the 429 arm, an adapter's shape refusal,
    // the pre-dispatch halt re-check) placed nothing, so it is closed, not lost.
    let rejected: BTreeSet<uuid::Uuid> = local_events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::IntentRejected { intent_id, .. } => Some(*intent_id),
            _ => None,
        })
        .collect();
    // Broker order_ids already ours -- enforces the oldest-adopts collision rule
    // (a coid maps to at most one venue order; the first matching intent in
    // journal order consumes it). Seeded from the journal's acks, not only this
    // pass's: a collision loser stays unacked until its `OrderMissing` break
    // confirms, and must not adopt on a later pass the order the winner holds.
    let mut adopted_orders: BTreeSet<String> = local_events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderAcked { order_id, .. } => Some(order_id.clone()),
            _ => None,
        })
        .collect();
    let mut lost: Vec<&taji_brokerage::intent::OrderIntent> = Vec::new();
    // Unadoptable and younger than `IN_FLIGHT`: the actor has not had its ack back yet.
    let mut in_flight: Vec<&taji_brokerage::intent::OrderIntent> = Vec::new();
    for e in local_events {
        if let EventKind::IntentReceived { intent } = &e.kind {
            if rejected.contains(&intent.intent_id) {
                continue;
            }
            if acked.contains(&intent.intent_id) || terminated.contains_key(&intent.intent_id) {
                // The gap `RejectReason::VenueRefused`'s doc names
                // (`src/gate.rs`): this terminated-skip is the ONLY
                // place in the machine that ever holds BOTH facts at once --
                // a journaled WIRE terminal (`ReconcilerCorrection` implies an
                // ack and never reaches this unacked branch, and
                // `HumanReported`/`Settlement` never produce an
                // `OrderTerminated` at all), and the venue's OWN order list
                // still carrying the order OPEN. PAGE ONLY: no adoption (the
                // `continue` below), no halt, no journal write (pinned by
                // `place_rejected_error_journals_terminal_no_halt_no_retention`).
                // Narrowly scoped to a WIRE terminal on purpose: a
                // `ReconcilerLostIntent` terminal is this reconciler's OWN
                // prior admission that it could not resolve the intent (its
                // own `None` arm below), not a claim about the venue, so a
                // later-arriving matching order there is expected recovery,
                // not a contract violation.
                //
                // The `venue_is_done` filter is load-bearing, not a
                // refinement. `BrokerWire` is the GENERIC wire-dispatch
                // variant (`event.rs`), so an ordinary cancel wears it too,
                // and a broker keeps returning a just-cancelled order in its
                // list for seconds afterwards, so a sweep two seconds after a
                // cancel would page with `broker_order_state=canceled` -- the
                // page's own evidence contradicting its "may be LIVE" premise.
                // A terminal broker order cannot be live at the venue, so it is
                // not a match here.
                if terminated.get(&intent.intent_id) == Some(&TerminalSource::BrokerWire)
                    && let Some(want) = expected_refs
                        .get(&intent.intent_id)
                        .and_then(|w| w.as_deref())
                    && let Some(bo) = broker_orders
                        .iter()
                        .find(|bo| bo.ref_id.as_deref() == Some(want) && !venue_is_done(&bo.state))
                {
                    let iid = intent.intent_id;
                    let ref_id = want;
                    let order_id = &bo.order_id;
                    let order_state = &bo.state;
                    tracing::error!(
                        target: "stadium_reconcile",
                        intent = %iid,
                        venue_broker = %venue_broker,
                        broker_order_id = %order_id,
                        broker_order_state = %order_state,
                        "PAGE venue-refused-but-live: intent {iid} was journaled \
                         OrderTerminated{{BrokerWire}} -- a wire terminal, so this venue holds \
                         the order finished -- but a broker order matching this adapter's \
                         staked ref ({ref_id}) is STILL OPEN in {venue_broker}'s order list \
                         (order_id={order_id}, state={order_state}). The terminal source is \
                         generic wire dispatch, so WHICH producer wrote it is not established \
                         here; if it was the adapter's OrderRejected path then that contract \
                         (see RejectReason::VenueRefused, stadium/src/gate.rs) was violated. \
                         The order is live at the venue either way, and this reconciler adopts \
                         NOTHING for a terminated intent (unchanged) -- the position, if any, \
                         is live, unmonitored, and unannounced. Manual reconciliation required."
                    );
                }
                continue;
            }
            // The ref THIS adapter staked on this intent. Present by
            // construction: `reconcile_pass` builds `expected_refs` from these
            // same IntentReceived events, so a Phase-A intent always has an entry
            // -- a MISSING one is a caller/journal-corruption bug, loud like the
            // `acked_intent_of.expect()` in the fill patch below. `Some(w)` adopts
            // the venue order echoing `w`; `None` (adapter stakes no echoable ref)
            // is unadoptable.
            let want = expected_refs.get(&intent.intent_id).expect(
                "reconcile Phase A: every unacked IntentReceived must have an expected_refs entry (reconcile_pass builds the map from the same IntentReceived events)",
            );
            let matched = want.as_deref().and_then(|w| {
                broker_orders.iter().find(|bo| {
                    bo.ref_id.as_deref() == Some(w) && !adopted_orders.contains(&bo.order_id)
                })
            });
            match matched {
                Some(bo) => {
                    adopted_orders.insert(bo.order_id.clone());
                    synthetic_events.push(NewEvent::new(
                        account,
                        now,
                        EventKind::OrderAcked {
                            intent_id: intent.intent_id,
                            broker: RECONCILER_BROKER.into(),
                            order_id: bo.order_id.clone(),
                            native_id: bo.native_id.clone(),
                        },
                    ));
                    patches_applied += 1;
                }
                // Unadoptable (adapter stakes no ref, OR no unconsumed venue order
                // echoes it -- the collision loser): an `OrderMissing` sighting,
                // not a terminal. The owner's policy decides at confirmation:
                // `Adopt` writes the LOST terminal (`discrepancy::to_events`;
                // `Rejected` where a ref was staked, see [`unplaced`]),
                // `Halt` writes none and leaves the intent to the operator. An intent still inside
                // `IN_FLIGHT` is not sighted yet: its ack is on the way.
                None if now.duration_since(e.ts) < IN_FLIGHT => in_flight.push(intent),
                None => lost.push(intent),
            }
        }
    }

    // A replacement of an order of ours that no `OrderReplaced` names (its
    // PATCH answer was lost) is journaled replaced here, so every set below
    // takes it as ours, as it takes a Phase-A adoption.
    let lineage: BTreeMap<String, uuid::Uuid> = local_events
        .iter()
        .map(|e| &e.kind)
        .chain(synthetic_events.iter().map(|e| &e.kind))
        .filter_map(|kind| match kind {
            EventKind::OrderAcked {
                intent_id,
                order_id,
                ..
            } => Some((order_id.clone(), *intent_id)),
            EventKind::OrderReplaced {
                intent_id,
                new_order_id,
                ..
            } => Some((new_order_id.clone(), *intent_id)),
            _ => None,
        })
        .collect();
    for bo in broker_orders {
        let Some(old) = replacements.get(&bo.order_id) else {
            continue;
        };
        let Some(&intent_id) = lineage.get(old) else {
            continue;
        };
        if lineage.contains_key(&bo.order_id) || venue_is_done(&bo.state) {
            continue;
        }
        let asked = bo.asked.as_ref();
        let basis = crate::event::replace_basis(
            local_events
                .iter()
                .map(|e| &e.kind)
                .chain(synthetic_events.iter().map(|e| &e.kind)),
            intent_id,
        );
        synthetic_events.push(NewEvent::new(
            account,
            now,
            EventKind::OrderReplaced {
                intent_id,
                old_order_id: old.clone(),
                new_order_id: bo.order_id.clone(),
                new_ref: bo.ref_id.clone(),
                basis,
                limit_price: asked.and_then(|a| a.limit),
                stop_price: asked.and_then(|a| a.stop),
                broker: RECONCILER_BROKER.into(),
            },
        ));
        patches_applied += 1;
    }
    // ── Phase B/C: build OURS set (order_ids we have an ack for) + patch
    //    missing terminals from broker truth. ──
    // An `OrderReplaced.new_order_id` is OURS as surely as an ack is: the row is
    // journaled BEFORE any pass can read the venue, so a replacement is never a
    // foreign order to a later pass. Its intent is the SAME intent -- a replace
    // re-orders one, it does not open another.
    let ours_orders: BTreeSet<String> = local_events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderAcked { order_id, .. } => Some(order_id.clone()),
            EventKind::OrderReplaced { new_order_id, .. } => Some(new_order_id.clone()),
            _ => None,
        })
        .chain(synthetic_events.iter().filter_map(|e| match &e.kind {
            EventKind::OrderAcked { order_id, .. } => Some(order_id.clone()),
            EventKind::OrderReplaced { new_order_id, .. } => Some(new_order_id.clone()),
            _ => None,
        }))
        .collect();
    // Ids a replace RETIRED. The venue still reports them (a coid venue leaves the
    // original readable as `"replaced"`), and every such report is about an order
    // that no longer exists: it must not be patched to a terminal and must not
    // name a leg as unconfirmed. Their own fills are unaffected -- those ride the
    // `(broker, execution_id)` dedupe, not this set.
    let superseded_orders = crate::event::superseded_order_ids(
        local_events
            .iter()
            .map(|e| &e.kind)
            .chain(synthetic_events.iter().map(|e| &e.kind)),
    );
    let locally_terminated: BTreeSet<String> = local_events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderTerminated { order_id, .. } => Some(order_id.clone()),
            _ => None,
        })
        .collect();
    // Orders whose local terminal is final. An `Unknown` (an age-out) is the
    // lattice bottom the venue's own terminal still upgrades, so it is not here.
    let concluded: BTreeSet<&str> = local_events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderTerminated {
                order_id, state, ..
            } if *state != TerminalState::Unknown => Some(order_id.as_str()),
            _ => None,
        })
        .collect();

    // ── RefId-forgery guard on ACKED orders -- the
    //    DURABLE, crash-surviving leg of the forgery defense. The comparand is
    //    `expected_refs[intent]` (the ref THIS adapter staked), NOT `intent_id`:
    //    The invariant was never `ref == intent_id`
    //    but "the venue echoes the ref this adapter staked". Crash-survivability is
    //    preserved WITHOUT persistence: `expected_refs` is recomputed on demand
    //    from the journaled `IntentReceived` (a deterministic pure function of the
    //    intent), so nothing in-memory is load-bearing across a crash -- the exact
    //    property that rejected Design B. A broker order whose `order_id` is ONE OF
    //    OURS but whose echoed `ref_id` != the ref we staked is a foreign/recycled
    //    order masquerading as ours; patching its terminal/fills as ours would be a
    //    silent misattribution. `acked_intent_of` is built from the SAME
    //    `OrderAcked` events as `ours_orders` (local + Phase-A synthetic), so
    //    membership in `ours_orders` <=> a key here. `None` on EITHER side (broker
    //    echoed none, OR the adapter stakes no ref) is not forgeable -> skip; an
    //    acked intent MISSING from `expected_refs` is corruption -> fail-closed
    //    (never a silent skip). Runs BEFORE the Phase B/C patch below so a foreign
    //    ref HALTS (`Irreconcilable`, immediate) rather than being
    //    patched, and thereby GATES the fill patch. Returns empty synthetics -- an
    //    immediate halt supersedes any Phase A recovery, consistent with the
    //    pre-pass's other `Irreconcilable` early returns.
    //
    //    WHAT THIS GUARD IS WORTH ON A `None`-REF VENUE: nothing. Stated plainly
    //    rather than left as protection a reader would assume is universal. It is the "DURABLE, crash-surviving leg of the forgery defense"
    //    only where the adapter stakes a ref the venue ECHOES. Where
    //    `ExecutionOps::expected_ref` returns `None` (a no-ref venue's futures and options --
    //    no `/orders` row carries a client order id) `want` is
    //    `None` for every intent, the `let (Some(y), Some(w))` below never binds,
    //    and this guard is INERT for the WHOLE VENUE -- as is its in-process
    //    sibling (`actor.rs` ack-time), which skips on the same `None`. On such a
    //    venue the forgery defense is therefore not "durable rather than
    //    in-process": it is absent at both sites.
    let acked_intent_of: BTreeMap<String, uuid::Uuid> = local_events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderAcked {
                intent_id,
                order_id,
                ..
            } => Some((order_id.clone(), *intent_id)),
            // Keeps `ours_orders <=> acked_intent_of` total over the replacement
            // ids added above, which the Phase B/C `expect` below relies on.
            EventKind::OrderReplaced {
                intent_id,
                new_order_id,
                ..
            } => Some((new_order_id.clone(), *intent_id)),
            _ => None,
        })
        .chain(synthetic_events.iter().filter_map(|e| match &e.kind {
            EventKind::OrderAcked {
                intent_id,
                order_id,
                ..
            } => Some((order_id.clone(), *intent_id)),
            EventKind::OrderReplaced {
                intent_id,
                new_order_id,
                ..
            } => Some((new_order_id.clone(), *intent_id)),
            _ => None,
        }))
        .collect();
    // The ref authority for a REPLACED-lineage id
    // is not `expected_refs[intent]`. That map predicts the ref the ADAPTER staked
    // at PLACE time, and a replacement's ref is a new one (a coid venue's replace stakes
    // `taji-r-<replaced id>`, `coid::replace_client_order_id`). Comparing a
    // replacement against the place-time prediction would report a forgery on
    // every replaced order and halt the account. The journaled
    // `OrderReplaced.new_ref` is the only authority for these ids, and
    // `OrderAdopted.ref_id` for an order another client placed and Taji adopted;
    // `None` inside is the existing not-forgeable skip, never a fallback to the
    // prediction.
    let journaled_refs: BTreeMap<&str, Option<&str>> = local_events
        .iter()
        .map(|e| &e.kind)
        .chain(synthetic_events.iter().map(|e| &e.kind))
        .filter_map(|kind| match kind {
            EventKind::OrderReplaced {
                new_order_id: order_id,
                new_ref: ref_id,
                ..
            }
            | EventKind::OrderAdopted {
                order_id, ref_id, ..
            } => Some((order_id.as_str(), ref_id.as_deref())),
            _ => None,
        })
        .collect();
    for bo in broker_orders {
        if let Some(journaled) = journaled_refs.get(bo.order_id.as_str()) {
            if let (Some(y), Some(w)) = (&bo.ref_id, journaled)
                && y != w
            {
                return reserved(
                    None,
                    format!(
                        "refId forgery on our replaced or adopted order {}: broker echoed ref_id {y:?} but the journal staked {w:?}",
                        bo.order_id
                    ),
                    BTreeMap::new(),
                );
            }
            continue;
        }
        if let Some(expected_intent) = acked_intent_of.get(&bo.order_id) {
            // Fail-closed: an acked intent MISSING from `expected_refs`
            // means an `OrderAcked` with no `IntentReceived` anywhere in the
            // account's stream -- impossible under intent-before-wire plus
            // `reconcile_pass`'s complete-stream journal read (`[UNIX_EPOCH,
            // now)`), so it is journal corruption or a caller bug. Never skip
            // silently.
            let Some(want) = expected_refs.get(expected_intent) else {
                return reserved(
                    None,
                    format!(
                        "reconcile corruption: acked intent {expected_intent} for order {} is missing from expected_refs (an OrderAcked with no IntentReceived in the account's journal stream) -- refusing to reconcile",
                        bo.order_id
                    ),
                    BTreeMap::new(),
                );
            };
            // Forgery: the venue echoes a ref that is NOT the one this adapter
            // staked for the acked intent. `None` on either side -> not forgeable.
            if let (Some(y), Some(w)) = (&bo.ref_id, want)
                && y != w
            {
                return reserved(
                    None,
                    format!(
                        "refId forgery on our order {}: broker echoed ref_id {y:?} but this adapter staked {w:?} for acked intent {expected_intent}",
                        bo.order_id
                    ),
                    BTreeMap::new(),
                );
            }
        }
    }

    // ── Phase B/C patch. Use the REAL intent_id from the forgery-guard map
    //    and ALSO synthesize `LegFilled` from the snapshot's
    //    executions. A patch of ONLY `OrderTerminated` with ZERO
    //    `LegFilled` would patch a filled-while-down order to Filled while Phase
    //    D's `expected` (built solely from `LegFilled`, below) missed the
    //    position -> misclassification. The synthetic `LegFilled` is
    //    committed by `reconcile_pass`; the NEXT reconcile tick reads it back
    //    into `local_events`, so Phase D then includes the position -- the same
    //    commit-then-reread path by which the synthetic terminal becomes
    //    `locally_terminated`. `LegFilled` dedupes by `(broker, execution_id)` at
    //    the journal and every synthesized fill wears the VENUE broker,
    //    so an execution already journaled COLLIDES structurally: the
    //    patch re-submits every execution the venue reports and the journal keeps
    //    one row per execution id. What that alone loses is the REMAINDER of a
    //    cumulative re-report (a cumulative venue mints one execution per order, id = order
    //    id, quantity = filled_qty, so a later poll's larger cumulative dedupes
    //    against the smaller row on file); `halt::cumulative_increments` books
    //    that remainder under `{execution_id}@{quantity}` in this patch, ahead
    //    of the order's terminal, so no fold reads the terminal over the smaller
    //    fill, and a smaller cumulative (a bust) as `FillCorrected` rows, as
    //    `halt::unlisted_busts` does a chain a cumulative leg no longer lists. The
    //    single `OrderTerminated` fires regardless of what the fills did.
    //    The fill-patch is GATED behind the forgery ref check above (a foreign ref
    //    already returned `Irreconcilable`).
    //
    // The fill loop runs for an order Taji already closed too -- by its own
    // terminal, by a replace, or by an age-out to `Unknown` -- because a venue
    // can report an execution after any of them, and only this loop journals
    // it. Such an order's executions already on file are not re-submitted. Its
    // terminal is written only over no local terminal or an `Unknown`, never
    // on a superseded id.
    //
    // The fill loop runs for EVERY mapped terminal, not only `Filled`. A
    //    `Filled`-only loop would drop the executions of auction orders that
    //    filled PARTIALLY at the closing cross and then expired: the venue
    //    reports them terminal with `filled_qty > 0` and the snapshot carries
    //    the executions, yet the journal would record zero-fill terminals
    //    against real position, and Phase E would find venue legs it could not
    //    account for and halt (`unconfirmed_venue_state`) -- the correct
    //    fail-closed direction but not a correct ledger. ANY terminal can carry
    //    executions, a cancel racing a fill most of all, so a terminal the
    //    venue reports with executions has its executions journaled, full stop.
    //
    // The fill loop runs for a WORKING order too, so a partial is
    // journaled on the pass that reads it, not when the order ends; only the
    // `OrderTerminated` waits for a mapped terminal: `terminal_of`, so a
    // group's waits for its last member.
    let chains = crate::halt::chains(local_events);
    let filed = crate::event::filed_executions(local_events.iter().map(|e| &e.kind));
    let is_filed = |id: &str| filed.contains(&(venue_broker.to_string(), id.to_string()));
    let intents: BTreeMap<uuid::Uuid, &taji_brokerage::intent::OrderIntent> = local_events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::IntentReceived { intent } => Some((intent.intent_id, intent)),
            _ => None,
        })
        .collect();
    // Venue leg ids no `Instrument` spells: never journaled, sighted `UnspelledLeg` below.
    let mut unspelled: BTreeSet<String> = BTreeSet::new();
    // Each patched order's rows in `synthetic_events`.
    let mut rows_of: BTreeMap<&str, std::ops::Range<usize>> = BTreeMap::new();
    for bo in broker_orders {
        if ours_orders.contains(&bo.order_id) {
            let closed = superseded_orders.contains(&bo.order_id)
                || concluded.contains(bo.order_id.as_str());
            // `ours_orders` <=> `acked_intent_of` by construction (both from the
            // same `OrderAcked` events), so `get` is always `Some` here. Fail
            // LOUDLY rather than fall back to `Uuid::nil()`: a nil intent
            // would silently mistrack held stops and miskey Phase D.
            let intent_id = acked_intent_of.get(&bo.order_id).copied().expect(
                "ours_orders <=> acked_intent_of by construction: every ours_orders entry has an OrderAcked-derived intent_id",
            );
            let terminal = terminal_of(bo);
            let before = synthetic_events.len();
            let kind = intents.get(&intent_id).map(|i| &i.kind);
            let mut spelled = true;
            // Every execution the venue reports, working or terminal: a working
            // order's partial is journaled on this pass, not when the order ends.
            // `chains` spares a working or closed order's every pass re-submitting it.
            for leg in &bo.legs {
                if crate::projection::leg_instrument(kind, &leg.instrument_id).is_none() {
                    unspelled.insert(leg.instrument_id.clone());
                    spelled = false;
                    continue;
                }
                for ex in &leg.executions {
                    let Some(exec_id) = &ex.execution_id else {
                        continue;
                    };
                    if (terminal.is_none() || closed)
                        && chains
                            .get(&(venue_broker, exec_id.as_str()))
                            .is_some_and(|c| c.booked() == ex.quantity)
                    {
                        continue;
                    }
                    // The VENUE broker on the synthesized fill, so this
                    // fill and an earlier pass's for the SAME execution
                    // collide on the journal's `(broker, execution_id)` key;
                    // provenance lives in `fill_source`, not a broker namespace.
                    synthetic_events.push(NewEvent::new(
                        account,
                        now,
                        crate::event::fill_row(
                            intent_id,
                            venue_broker,
                            &bo.order_id,
                            leg,
                            ex,
                            exec_id,
                            fill_source,
                            is_filed,
                        ),
                    ));
                }
            }
            synthetic_events.extend(crate::halt::unlisted_busts(
                bo,
                venue_broker,
                account,
                now,
                &chains,
            ));
            let owed = crate::halt::cumulative_increments(&synthetic_events[before..], &chains);
            synthetic_events.extend(owed);
            // An order with an unspelled leg stays open, so every pass re-sights the leg.
            let Some(state) = terminal.filter(|_| spelled && !closed) else {
                if synthetic_events.len() > before {
                    patches_applied += 1;
                    rows_of.insert(&bo.order_id, before..synthetic_events.len());
                }
                continue;
            };
            // Stamped with the VENUE broker so this correction and a
            // BrokerWire terminal for the same order collide on
            // `(broker, "terminal:{order_id}")` -- same-state race deduped
            // silently; different-state escalates at the commit site
            // (`reconcile_pass`).
            synthetic_events.push(NewEvent::new(
                account,
                now,
                EventKind::OrderTerminated {
                    intent_id,
                    order_id: bo.order_id.clone(),
                    state,
                    terminal_source: TerminalSource::ReconcilerCorrection,
                    broker: venue_broker.to_string(),
                    why: bo.why.clone(),
                },
            ));
            patches_applied += 1;
            rows_of.insert(&bo.order_id, before..synthetic_events.len());
        }
    }

    // ── An acked order the venue no longer lists, past `IN_FLIGHT`: the venue
    //    once named it (a native id on file), so it aged out of the lists and
    //    ends `Unknown` here, never re-sent, its book the positions pass's;
    //    else the venue never confirmed it, a lost intent. A native id the ack
    //    lacked is journaled the first time a listed row carries it. ──
    let native = crate::event::native_ids(local_events.iter().map(|e| &e.kind));
    for bo in broker_orders {
        if let (Some(n), Some(intent_id)) = (&bo.native_id, acked_intent_of.get(&bo.order_id))
            && !native.contains_key(&bo.order_id)
        {
            synthetic_events.push(NewEvent::new(
                account,
                now,
                EventKind::NativeIdLearned {
                    intent_id: *intent_id,
                    broker: venue_broker.to_string(),
                    order_id: bo.order_id.clone(),
                    native_id: n.clone(),
                },
            ));
        }
    }
    let listed: BTreeSet<&str> = broker_orders
        .iter()
        .map(|bo| bo.order_id.as_str())
        .collect();
    let mut current_of: BTreeMap<uuid::Uuid, Option<String>> = BTreeMap::new();
    for e in local_events {
        let (intent_id, order_id) = match &e.kind {
            EventKind::OrderAcked {
                intent_id,
                order_id,
                ..
            } => (intent_id, order_id),
            EventKind::OrderReplaced {
                intent_id,
                new_order_id,
                ..
            } => (intent_id, new_order_id),
            _ => continue,
        };
        // A leg replace names the child, which a venue may list only inside its
        // parent: only the intent's current order can age out.
        let current = current_of.entry(*intent_id).or_insert_with(|| {
            crate::event::current_order(local_events.iter().map(|e| &e.kind), *intent_id)
                .map(|c| c.order_id)
        });
        if current.as_deref() != Some(order_id.as_str())
            || listed.contains(order_id.as_str())
            || locally_terminated.contains(order_id)
            || superseded_orders.contains(order_id)
            || terminated.contains_key(intent_id)
            || now.duration_since(e.ts) < IN_FLIGHT
        {
            continue;
        }
        match native.get(order_id) {
            Some(n) => {
                synthetic_events.push(NewEvent::new(
                    account,
                    now,
                    EventKind::OrderTerminated {
                        intent_id: *intent_id,
                        order_id: order_id.clone(),
                        state: TerminalState::Unknown,
                        terminal_source: TerminalSource::ReconcilerCorrection,
                        broker: venue_broker.to_string(),
                        why: Some(format!("aged out of the venue's lists (native id {n})")),
                    },
                ));
                patches_applied += 1;
            }
            None => {
                if let Some(intent) = intents.get(intent_id)
                    && !lost.iter().any(|l| l.intent_id == *intent_id)
                {
                    lost.push(intent);
                }
            }
        }
    }

    // ── Fail-closed pre-pass: fold each intent's OWN local
    //    history through the neutral lifecycle fold BEFORE trusting it to
    //    Phase D's local-vs-broker compare. See module doc for the two
    //    properties this holds. ──
    let mut by_intent: BTreeMap<uuid::Uuid, Vec<EventKind>> = BTreeMap::new();
    let mut intent_kind: BTreeMap<uuid::Uuid, OrderKind> = BTreeMap::new();
    for e in local_events {
        match &e.kind {
            EventKind::IntentReceived { intent } => {
                intent_kind.insert(intent.intent_id, intent.kind.clone());
                by_intent
                    .entry(intent.intent_id)
                    .or_default()
                    .push(e.kind.clone());
            }
            EventKind::OrderAcked { intent_id, .. }
            | EventKind::LegFilled { intent_id, .. }
            | EventKind::OrderTerminated { intent_id, .. }
            // `OrderReplaced` joins so the fold below sees the swap and can
            // apply the superseded-id rule; `ReplaceRequested` joins so the
            // per-intent slice is the intent's WHOLE history rather than a
            // filtered one (it folds to `Ignored` either way).
            | EventKind::ReplaceRequested { intent_id, .. }
            | EventKind::OrderReplaced { intent_id, .. } => {
                by_intent
                    .entry(*intent_id)
                    .or_default()
                    .push(e.kind.clone());
            }
            _ => {}
        }
    }
    for (intent_id, events) in &by_intent {
        // An intent-less history (no IntentReceived on file) has nothing to
        // fold N/ratios/qty from -- falls through to Phase A/D unchanged.
        let Some(kind) = intent_kind.get(intent_id) else {
            continue;
        };
        let Some((legs, qty)) = option_spread(kind) else {
            // Every other kind folds as the read model folds it. A notional
            // order has no quantity until it fills, so nothing to judge.
            if matches!(
                kind,
                OrderKind::Order {
                    notional: Some(_),
                    ..
                }
            ) {
                continue;
            }
            let entry: Vec<EventKind> = (events.iter())
                .filter(|k| {
                    !matches!(
                        k,
                        EventKind::LegFilled {
                            role: Some(LegRole::Take | LegRole::Stop),
                            ..
                        }
                    )
                })
                .cloned()
                .collect();
            let lc = OrderLifecycle::fold(
                kind.qty(),
                &leg_ratios(kind, &entry),
                &entry,
                !kind.tranches().is_empty(),
            );
            if lc.is_contradicted() {
                return reserved(
                    Some(*intent_id),
                    format!(
                        "intent {intent_id} lifecycle contradicted: {:?}",
                        lc.anomalies
                    ),
                    per_leg_from_lifecycle(&lc, kind.qty()),
                );
            }
            continue;
        };
        let n = legs.len() as u32;
        let all_ratio_1 = legs.iter().all(|l| l.ratio == 1);
        let q = *qty;

        // Dedup LegFilled by execution_id (first occurrence wins) BEFORE
        // computing D (distinct filled instrument_ids) and per_oid (summed qty
        // per distinct instrument_id) — mirrors the fold's `seen_executions`
        // (lifecycle.rs `apply_fill`), so a re-delivered execution can
        // neither fake atomic completeness nor false-halt a clean fill.
        let mut seen_exec: BTreeSet<&str> = BTreeSet::new();
        let mut per_oid: BTreeMap<&str, Decimal> = BTreeMap::new();
        for k in events {
            if let EventKind::LegFilled {
                instrument_id,
                quantity,
                execution_id,
                ..
            } = k
                && seen_exec.insert(execution_id.as_str())
            {
                *per_oid.entry(instrument_id.as_str()).or_default() += *quantity;
            }
        }
        let d = per_oid.len() as u32;
        let has_filled_claim = events.iter().any(|k| {
            matches!(
                k,
                EventKind::OrderTerminated {
                    state: TerminalState::Filled,
                    ..
                }
            )
        });
        let terminal_present = events
            .iter()
            .any(|k| matches!(k, EventKind::OrderTerminated { .. }));
        let provably_atomic = all_ratio_1 && d == n && per_oid.values().all(|v| *v == q);

        // ALWAYS fold (total, pure, cheap) so seeding-independent
        // anomalies (ConflictingAck, claim-vs-claim ConflictingTerminalClaim)
        // surface even on zero-fill or still-working histories.
        let leg_ratios: BTreeMap<String, u32> = per_oid
            .keys()
            .map(|oid| ((*oid).to_string(), 1u32))
            .collect();
        let lc = OrderLifecycle::fold(q, &leg_ratios, events, false);

        if per_oid.is_empty() {
            if lc.is_contradicted() {
                return reserved(
                    Some(*intent_id),
                    format!(
                        "intent {intent_id} lifecycle contradicted: {:?}",
                        lc.anomalies
                    ),
                    per_leg_from_lifecycle(&lc, q),
                );
            }
            if has_filled_claim {
                return reserved(
                    Some(*intent_id),
                    format!("intent {intent_id}: Filled terminal with zero leg fills"),
                    BTreeMap::new(),
                );
            }
            continue; // still working, or a clean no-fill cancel/reject/expire
        }
        if !terminal_present {
            if all_ratio_1 && lc.is_contradicted() {
                return reserved(
                    Some(*intent_id),
                    format!(
                        "intent {intent_id} lifecycle contradicted: {:?}",
                        lc.anomalies
                    ),
                    per_leg_from_lifecycle(&lc, q),
                );
            }
            continue; // mid-flight; ratio>1 overfill unreliable here, moot here
        }
        if provably_atomic {
            if lc.is_contradicted() {
                return reserved(
                    Some(*intent_id),
                    format!(
                        "intent {intent_id} lifecycle contradicted: {:?}",
                        lc.anomalies
                    ),
                    per_leg_from_lifecycle(&lc, q),
                );
            }
            continue;
        }
        // Fills present, terminal present, NOT provably atomic. Fills that
        // name the intent's own declared legs (`Instrument::id`'s spelling)
        // classify without a resolver: every declared leg at `fq * ratio`,
        // `0 < fq <= Q`, is a qty-partial proportional combo, folded against
        // the declared ratios like the atomic branch above.
        if let Some(ratios) = declared_ratios(legs, &per_oid) {
            let fq = (per_oid.iter())
                .next()
                .map_or(Decimal::ZERO, |(oid, f)| *f / Decimal::from(ratios[*oid]));
            let proportional = ratios.len() == legs.len()
                && per_oid
                    .iter()
                    .all(|(oid, f)| *f == fq * Decimal::from(ratios[*oid]))
                && fq > Decimal::ZERO
                && fq <= q;
            if !proportional {
                return reserved(
                    Some(*intent_id),
                    format!(
                        "intent {intent_id}: fills on {} of {n} declared legs are not a proportional partial",
                        ratios.len()
                    ),
                    per_oid
                        .iter()
                        .map(|(oid, filled)| ((*oid).to_string(), (*filled, q)))
                        .collect(),
                );
            }
            let lc = OrderLifecycle::fold(q, &ratios, events, false);
            if lc.is_contradicted() {
                return reserved(
                    Some(*intent_id),
                    format!(
                        "intent {intent_id} lifecycle contradicted: {:?}",
                        lc.anomalies
                    ),
                    per_leg_from_lifecycle(&lc, q),
                );
            }
            continue;
        }
        // A fill names no declared leg (an opaque venue leg id, or a
        // misattribution). WITH a declared-leg resolution for
        // this intent, the bridge can classify what would otherwise be blanket-
        // unverifiable:
        //
        //   1. A fill on an option_id NOT in the declared set is a detected
        //      MISATTRIBUTION -> Irreconcilable. This RETIRES the module-doc
        //      residual assumption for resolved intents: cross-attribution
        //      is caught, not assumed away.
        //   2. All N declared legs present with EQUAL per-leg filled qty fq,
        //      0 < fq < Q, ratio-1 -> a VALID qty-partial proportional combo:
        //      NOT Irreconcilable, NO synthetic events (the journaled fills
        //      and terminal already state the position; Phase D's `expected`
        //      computes fq per leg and agrees with venue). Adopt-and-manage
        //      is thereby a CLASSIFICATION change, not a synthesis; the
        //      page-INFO duty sits on the seat, not reconcile.
        //   3. Anything else (leg-asymmetric, ratio>1, unequal per-leg qtys)
        //      -> Irreconcilable with per-leg detail (existing halt+page
        //      plumbing).
        //
        // WITHOUT a resolution (no resolver wired, resolution Err, mixed
        // shapes) the branch below fails
        // closed. Do NOT fold-report here (the fold over the
        // observed subset would fabricate a false ConflictingTerminalClaim).
        if let Some(resolution) = leg_resolution.get(intent_id) {
            if let Some((oid, _)) = per_oid
                .iter()
                .find(|(oid, _)| !resolution.contains_key(**oid))
            {
                return reserved(
                    Some(*intent_id),
                    format!(
                        "intent {intent_id}: fill attributed to an UNDECLARED leg {oid} (declared-leg resolution has no such option_id) -- misattribution detected"
                    ),
                    per_oid
                        .iter()
                        .map(|(oid, filled)| ((*oid).to_string(), (*filled, q)))
                        .collect(),
                );
            }
            let covered: BTreeSet<crate::reconcile::LegRef> =
                per_oid.keys().map(|oid| resolution[*oid]).collect();
            let fq = per_oid.values().next().copied().unwrap_or(Decimal::ZERO);
            let proportional = all_ratio_1
                && per_oid.len() == n as usize
                && covered.len() == n as usize
                && per_oid.values().all(|v| *v == fq)
                && fq > Decimal::ZERO
                && fq < q;
            if proportional {
                continue; // valid qty-partial: adopt-and-manage (no synthetics)
            }
            let per_leg: BTreeMap<String, (Decimal, Decimal)> = per_oid
                .iter()
                .map(|(oid, filled)| ((*oid).to_string(), (*filled, q)))
                .collect();
            return reserved(
                Some(*intent_id),
                format!(
                    "intent {intent_id}: resolved multi-leg fill pattern is NOT a proportional qty-partial ({} of {n} declared legs filled, ratio-1 {all_ratio_1}) -- leg-asymmetric or non-proportional",
                    covered.len()
                ),
                per_leg,
            );
        }
        let per_leg: BTreeMap<String, (Decimal, Decimal)> = per_oid
            .iter()
            .map(|(oid, filled)| ((*oid).to_string(), (*filled, q)))
            .collect();
        return reserved(
            Some(*intent_id),
            format!(
                "intent {intent_id}: partial or ratio>1 multi-leg combo unverifiable without option_instruments bridge"
            ),
            per_leg,
        );
    }

    // ── Phase D: per-leg expected vs broker, keyed by instrument_id. Dedup
    //    LegFilled by (broker, execution_id) — cross-intent scope — before
    //    summing, for the same reason as the pre-pass: a re-delivered
    //    execution must not double-count `expected` against broker truth. ──
    let mut seen_exec_global: BTreeSet<(String, String)> = BTreeSet::new();
    let mut expected: BTreeMap<String, Decimal> = BTreeMap::new();
    // The instant of the most recent event that CONTRIBUTED to `expected[key]`
    // -- the input to the same-session compare set below. A deduped
    // re-delivery is skipped here exactly as it is skipped in the sum: it
    // contributed nothing, so it is not activity.
    let mut last_activity: BTreeMap<String, jiff::Timestamp> = BTreeMap::new();
    for e in local_events {
        if let EventKind::LegFilled {
            broker,
            instrument_id,
            side,
            quantity,
            fee_in_kind,
            execution_id,
            ..
        } = &e.kind
        {
            if !seen_exec_global.insert((broker.clone(), execution_id.clone())) {
                continue; // benign re-delivery, mirrors lifecycle.rs seen_executions
            }
            let received = match side {
                Side::Buy => *quantity - fee_in_kind.unwrap_or_default(),
                Side::Sell => *quantity,
            };
            *expected.entry(instrument_id.clone()).or_default() += signed(*side, received);
            note_activity(&mut last_activity, instrument_id, e.ts);
        }
    }
    // Fold prior `PositionAdjusted` deltas into the SAME
    // string-keyed `expected` frame, so the reconciler's string-keyed net and
    // the projection's typed-key net (which folds the delta onto the resolved
    // `instrument` key) converge TOGETHER -- after a `LegOffset` adjustment
    // commits, `expected[leg]` nets to zero and the classify loop below hits the
    // `*ours == broker` continue rather than re-firing. The journal's
    // `("reconciler", adjustment_id)` unique index prevents a duplicate here.
    for e in local_events {
        if let EventKind::PositionAdjusted { body, .. } = &e.kind {
            // Per-provenance by body. LegOffset adds ONE leg's delta for
            // its instrument_id ; ComboSettlement adds
            // EACH settled leg's delta for its instrument_id -- the string-keyed
            // reconcile frame converges together with the typed-key projection
            // frame (both fold the same deltas).
            match body {
                AdjustmentBody::LegOffset {
                    instrument_id,
                    quantity_delta,
                    ..
                }
                | AdjustmentBody::VenueAdopted {
                    instrument_id,
                    quantity_delta,
                    ..
                }
                | AdjustmentBody::Split {
                    instrument_id,
                    quantity_delta,
                    ..
                } => {
                    *expected.entry(instrument_id.clone()).or_default() += *quantity_delta;
                    note_activity(&mut last_activity, instrument_id, e.ts);
                }
                AdjustmentBody::ComboSettlement { legs, .. } => {
                    for leg in legs {
                        *expected.entry(leg.instrument_id.clone()).or_default() +=
                            leg.quantity_delta;
                        note_activity(&mut last_activity, &leg.instrument_id, e.ts);
                    }
                }
            }
        }
    }
    let mut broker_by_leg: BTreeMap<String, Decimal> = BTreeMap::new();
    for p in broker_positions {
        *broker_by_leg.entry(p.instrument_id.clone()).or_default() += p.side_quantity;
    }

    // ── Phase E: classify. ──
    //
    // FOREIGN ORDERS ARE NOT COMPUTED. An account is multi-actor by premise --
    // humans and other systems trade it -- so the list of broker orders that
    // are not ours is other people's business, and a verdict computed over it
    // says more about the account's past than about our book (on a no-ref
    // account it would fire on every pass while the account is empty and
    // clean). An order of somebody else's has exactly one
    // consequence a reconciler can act on -- a POSITION -- and positions are
    // what this phase compares.
    //
    // THE COMPARE SET: which instruments this seat's book makes a claim about,
    // per account, derived from the journal alone (no registry surface, none
    // exists). Two clauses, and they are the two ways a claim can exist:
    //
    //   (1) `expected[k] != 0` -- we believe we HOLD it right now.
    //   (2) `last_activity[k] >= current_session_anchor(now)` -- we TRADED it
    //       this session, and its net is currently zero. The window is open
    //       because a same-session contradiction (venue holds what we just
    //       flattened) impeaches OUR order/fill bookkeeping, and that must
    //       fail closed even though the net is flat.
    //
    // Everything else the venue holds is out of the seat's scope: a position we
    // have no current claim on and did not touch this session. It is named or
    // it is somebody else's, and the trichotomy below decides which.
    let session_anchor = current_session_anchor(now);
    let compare_set: BTreeSet<&String> = expected
        .iter()
        .filter(|(_, v)| **v != Decimal::ZERO)
        .map(|(k, _)| k)
        .chain(
            last_activity
                .iter()
                .filter(|(_, ts)| **ts >= session_anchor)
                .map(|(k, _)| k),
        )
        .collect();

    // Legs for which THIS pass's fill patch synthesized a LegFilled: OUR OWN fills
    // being discovered (e.g. an opening-auction CLOSING fill), provably ours and
    // converging into `expected` on the next tick. The flatten trigger does not
    // needs the exclusion -- the credit above is computed from the venue's
    // cumulative and explains those legs by quantity -- but the out-of-scope
    // trichotomy below still does: without it a just-discovered leg counts as
    // unattributable for exactly one pass and writes a spurious summary row.
    let discovered_fill_legs: BTreeSet<String> = synthetic_events
        .iter()
        .filter_map(|ne| match &ne.kind {
            EventKind::LegFilled { instrument_id, .. } => Some(instrument_id.clone()),
            _ => None,
        })
        .collect();

    // Executions the venue reports and the journal has not absorbed yet, signed,
    // per leg. A compare-set delta this explains to the share is our own fill in
    // flight, not a hole (an opening-auction sell of 2 that crossed 1 must not
    // halt the seat for every pass until the order expires).
    //
    // BY QUANTITY, NEVER BY EXECUTION ID. "Is this execution already
    // journaled?" is answered wrongly by a cumulative venue's wire shape: it
    // mints ONE execution per order (`execution_id = order.id`,
    // `quantity = filled_qty`), so the venue's later report of a larger
    // cumulative under the id already on file would count as absorbed and credit
    // NOTHING -- the remainder of every partially-then-fully filled order would be
    // invisible, on the working path and the terminal path alike. `C - J` per
    // `(order, leg)` -- the venue's cumulative minus what is on file for it --
    // is the same number on a per-execution venue and the right one on a
    // cumulative venue. `venue_cum` is the unsigned half, the quiet test's input
    // (see `QuietMark`).
    //
    // C counts only executions CARRYING an id, because J can hold nothing else:
    // a web equity adapter reports one aggregate execution with
    // `execution_id: None`, which the fill patch cannot synthesize and
    // the journal can never absorb, so counting it in C would mint a credit that
    // never clears and would hide a real gap on that leg forever. A leg's own
    // `filled` is the venue's cumulative, so C is that where it exceeds what the
    // leg lists: an execution aged out of the venue's executions window is still
    // counted, and one it has not listed yet is credited in flight.
    //
    // A venue cumulative BELOW what we hold on file is a bust this pass's
    // `FillCorrected` rows book: J after them is the floor, and `C - J` the
    // (negative) credit until the journal holds them, or nothing while the bust
    // waits (`Lowered`). Below that floor is
    // venue-reserved (a leg that states no `filled` and stopped listing an
    // execution): empty synthetics, no record -- the same posture as the
    // pre-pass's other early returns.
    //
    // Keyed by side as well, and by the member order a leg names: a group's
    // parent snapshot carries its entry and each exit on the same instrument.
    //
    // A replacement may report an execution of the order it replaced under that order's id
    // (Alpaca carries a replaced order's fills): what is on file for it under the replaced order
    // counts toward the replacement's leg too, else the leg holds a credit the journal already has.
    // `(on file, after this pass's corrections)`.
    type Tally = (Decimal, Decimal);
    let mut journaled_by_order_leg: BTreeMap<(&str, &str, bool), Tally> = BTreeMap::new();
    let mut journaled_by_exec: BTreeMap<&str, Vec<(&str, &str, bool, Tally)>> = BTreeMap::new();
    let mut seen_exec_credit: BTreeSet<(&str, &str)> = BTreeSet::new();
    let correcting: BTreeMap<(&str, &str), Decimal> = (synthetic_events.iter())
        .filter_map(|ne| match &ne.kind {
            EventKind::FillCorrected {
                broker,
                replaces,
                quantity,
                ..
            } => Some(((broker.as_str(), replaces.as_str()), *quantity)),
            _ => None,
        })
        .collect();
    // `local_events` carries a corrected fill under its correction's id.
    let journaled_as: BTreeMap<(&str, &str), &str> = (local_events.iter())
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
    for e in local_events {
        if let EventKind::LegFilled {
            broker,
            order_id,
            instrument_id,
            side,
            quantity,
            execution_id,
            ..
        } = &e.kind
            && seen_exec_credit.insert((broker.as_str(), execution_id.as_str()))
        {
            // A cumulative venue's growth is on file as `{id}@{qty}`: one execution.
            let reported = execution_id
                .split_once('@')
                .map_or(execution_id.as_str(), |(id, _)| id);
            let journaled = (journaled_as.get(&(broker.as_str(), execution_id.as_str())))
                .copied()
                .unwrap_or(execution_id);
            let after = (correcting.get(&(broker.as_str(), journaled)))
                .copied()
                .unwrap_or(*quantity);
            journaled_by_exec.entry(reported).or_default().push((
                order_id.as_str(),
                instrument_id.as_str(),
                *side == Side::Buy,
                (*quantity, after),
            ));
            let tally = journaled_by_order_leg
                .entry((
                    order_id.as_str(),
                    instrument_id.as_str(),
                    *side == Side::Buy,
                ))
                .or_default();
            tally.0 += *quantity;
            tally.1 += after;
        }
    }
    let mut unabsorbed: BTreeMap<String, Decimal> = BTreeMap::new();
    let mut venue_cum: BTreeMap<String, Decimal> = BTreeMap::new();
    // The orders this listing lowers: each its lowered legs, and all it credits.
    type Credits<'a> = Vec<(&'a str, Decimal)>;
    let mut lowering: Vec<(&str, Lowered, Credits<'_>)> = Vec::new();
    for bo in broker_orders {
        // Every order of ours, closed ones included: the fill patch journals
        // their late executions too, on this pass.
        if ours_orders.contains(&bo.order_id) {
            let (mut lower, mut credits) = (Lowered::new(), Vec::new());
            for leg in &bo.legs {
                let listed: Decimal = leg
                    .executions
                    .iter()
                    .filter(|ex| ex.execution_id.is_some())
                    .map(|ex| ex.quantity)
                    .sum();
                let c = leg.filled.map_or(listed, |filled| filled.max(listed));
                *venue_cum.entry(leg.instrument_id.clone()).or_default() += c;
                let order = leg.order_id.as_deref().unwrap_or(&bo.order_id);
                let key = (order, leg.instrument_id.as_str(), leg.side == Side::Buy);
                let (carried, carried_after) = (leg.executions.iter())
                    .filter_map(|ex| journaled_by_exec.get(ex.execution_id.as_deref()?))
                    .flatten()
                    .filter(|(o, i, b, ..)| *o != order && (*i, *b) == (key.1, key.2))
                    .fold((Decimal::ZERO, Decimal::ZERO), |(q, a), (.., (fq, fa))| {
                        (q + fq, a + fa)
                    });
                let (j, j_after) = journaled_by_order_leg
                    .get(&key)
                    .copied()
                    .unwrap_or_default();
                let (j, j_after) = (j + carried, j_after + carried_after);
                if c < j_after {
                    return reserved(
                        None,
                        format!(
                            "broker cumulative shrank on our order {}: leg {} reports {c} executed while the journal holds {j_after}",
                            bo.order_id, leg.instrument_id
                        ),
                        BTreeMap::new(),
                    );
                }
                if c != j {
                    let credit = signed(leg.side, c - j);
                    *unabsorbed.entry(leg.instrument_id.clone()).or_default() += credit;
                    credits.push((leg.instrument_id.as_str(), credit));
                }
                if c < j {
                    lower.insert((key.0.to_string(), key.1.to_string(), key.2), c);
                }
            }
            if !lower.is_empty() {
                lowering.push((&bo.order_id, lower, credits));
            }
        }
    }
    // All an order of a waiting fill would book waits with it: half of a bust and its
    // replacement, or one leg of a spread, would contradict the order.
    lowering.retain(|(_, lower, _)| {
        lower.iter().any(|(key, c)| {
            let at = |of: &BTreeMap<String, Decimal>| of.get(&key.1).copied().unwrap_or_default();
            lowered.get(key) != Some(c) && at(&expected) + at(&unabsorbed) != at(&broker_by_leg)
        })
    });
    let mut waiting = Lowered::new();
    let mut unbooked: BTreeSet<usize> = BTreeSet::new();
    for (order, lower, credits) in lowering {
        waiting.extend(lower);
        for (leg, credit) in credits {
            *unabsorbed.entry(leg.to_string()).or_default() -= credit;
        }
        if let Some(rows) = rows_of.remove(order) {
            unbooked.extend(rows);
            patches_applied -= 1;
        }
    }

    // What our working orders may still execute, per leg and side. A venue's order read can
    // lag its positions read (Alpaca: two passes 0.27 s and 0.67 s after a fill read
    // the order short of it), so a gap this room covers may be our own fill the next read shows.
    let mut working_room: BTreeMap<(String, bool), Decimal> = BTreeMap::new();
    for bo in broker_orders {
        if !ours_orders.contains(&bo.order_id)
            || locally_terminated.contains(&bo.order_id)
            || superseded_orders.contains(&bo.order_id)
            || terminal_of(bo).is_some()
        {
            continue;
        }
        let Some(OrderKind::Order { qty, .. }) = acked_intent_of
            .get(&bo.order_id)
            .and_then(|i| intents.get(i))
            .map(|i| &i.kind)
        else {
            continue;
        };
        // A group's exits are alternatives: an order's room on a side is its largest leg's.
        let mut room: BTreeMap<(String, bool), Decimal> = BTreeMap::new();
        for leg in &bo.legs {
            if map_broker_terminal(leg.state.as_deref().unwrap_or(&bo.state)).is_some() {
                continue;
            }
            let done: Decimal = leg.executions.iter().map(|ex| ex.quantity).sum();
            let r = room
                .entry((leg.instrument_id.clone(), leg.side == Side::Buy))
                .or_default();
            *r = (*r).max(*qty - done);
        }
        for (key, r) in room {
            *working_room.entry(key).or_default() += r;
        }
    }

    // An in-flight intent's order is at the venue but not yet ours, so the loop above cannot
    // credit its fill. Credit the executions on unowned orders on that intent's instrument and
    // side, capped at its quantity; once the ack lands the loop above takes over.
    let mut in_flight_room: BTreeMap<(String, bool), Decimal> = BTreeMap::new();
    for intent in &in_flight {
        let (symbol, side, qty) = match &intent.kind {
            OrderKind::Order {
                instrument,
                side,
                qty,
                ..
            } if matches!(
                instrument.class(),
                InstrumentClass::Equity | InstrumentClass::Future
            ) =>
            {
                (instrument.id(), side, qty)
            }
            _ => continue,
        };
        *in_flight_room
            .entry((symbol, *side == Side::Buy))
            .or_default() += *qty;
    }
    for bo in broker_orders {
        if ours_orders.contains(&bo.order_id) || superseded_orders.contains(&bo.order_id) {
            continue;
        }
        for leg in &bo.legs {
            let Some(room) =
                in_flight_room.get_mut(&(leg.instrument_id.clone(), leg.side == Side::Buy))
            else {
                continue;
            };
            let c: Decimal = leg
                .executions
                .iter()
                .filter(|ex| ex.execution_id.is_some())
                .map(|ex| ex.quantity)
                .sum();
            let credit = c.min(*room);
            *room -= credit;
            *unabsorbed.entry(leg.instrument_id.clone()).or_default() += signed(leg.side, credit);
        }
    }

    // ── Phase E leg trichotomy ──
    // A broker-held leg is exactly one of THREE things, not two:
    //
    //  1. IN THE COMPARE SET   -- this seat claims it (nonzero net, or traded
    //                             this session). Compared quantity-for-quantity
    //                             by the loop below.
    //  2. OURS-WITH-UNCONFIRMED-QUANTITY (this block) -- outside the compare
    //                             set, but NAMED by an order or intent of ours
    //                             whose fate is not settled. We may hold it and
    //                             not know it.
    //  3. OUT OF SCOPE         -- outside the compare set and named by nothing
    //                             of ours. Somebody else's position in a
    //                             multi-actor account: reported, never adopted,
    //                             never halted on, and never acted on.
    //
    // A DICHOTOMY (1 and 3) would silently sort class 2 into class 3 -- and
    // class 3 is non-halting, so a leg we genuinely held with no fill on file
    // would produce no halt of any kind.
    //
    // The lost-ack shape is the reason this matters: a 4-leg 0DTE condor whose
    // ack was lost has `expected` EMPTY (no fill was ever journaled), so the
    // per-leg loop below -- which iterates the compare set -- never compares
    // those legs at all. Excluding them from class 3 alone would only MOVE the
    // silence; they need their own loud classification, which is what the
    // `UnconfirmedQuantity` sightings below produce.
    //
    // # Why class 3 is a steady state and not a verdict
    //
    // Treating class 3 as a verdict assumes an account is ours alone, so anything
    // unattributable is an anomaly. That premise is false: accounts inherently
    // carry activity outside a given seat. So class 3 rides
    // `Compared { out_of_scope }` as data, with its own observables (a boot
    // print in full, a driver warn ON CHANGE, one journaled ownership
    // declaration per change of the SET).
    //
    // What that costs, exactly, stated rather than implied. Class 2's DETECTION
    // is unaffected: its candidate set is built from the positions snapshot
    // minus the compare set, and no broker order row participates in it. Its
    // naming arms are unaffected: arm (b) reads the journal only, and arm (a)
    // reads the listing every pass. One residual shape is genuinely degraded: an ACKED
    // order of ours whose venue row fails to DECODE, with zero journaled fills,
    // cannot show arm (a) a `venue_is_done` state, so its leg lands in class 3
    // -- a delta-warn and a boot print rather than (in the with-fill-history
    // subcase) a halt. The true close is the adapter's
    // skip-vs-refuse decode policy.
    //
    // # Why an intent, and not only an order, names a leg
    // `ours_orders` is built from `OrderAcked`. On a venue whose adapter stakes
    // no echoable ref (`ExecutionOps::expected_ref -> None`; a no-ref venue's futures and
    // options) an intent that reached the wire but lost its ack
    // can NEVER be adopted by Phase A, so it never enters `ours_orders` at all.
    // The `IntentReceived` is the only record that we tried, and it is journaled
    // BEFORE the POST is attempted -- so it is the correct, and on such a venue
    // the ONLY, evidence of ownership. It carries complete leg identity for a
    // option `Spread` (`legs`: instrument/side/ratio).
    //
    // # Which intents can still own a venue leg
    // Exactly one population: an intent that reconcile ITSELF has already looked
    // at and failed to resolve, on a venue where that failure carries NO
    // information about what the venue actually holds. Three conjuncts, each of
    // which removes a class of false halt:
    //
    // (i) It carries a `ReconcilerLostIntent` terminal. That terminal is not
    //     evidence the order is gone -- it is Phase A's `OrderMissing` break,
    //     confirmed and adopted -- but it IS evidence that PRIOR passes already looked. An
    //     intent with no terminal at all is `in_flight`: journaled microseconds
    //     before the POST and normally acked within one round trip
    //     (`fillpath.rs` documents the state as "transient by nature"). Guarding
    //     on it would turn an ordinary reconcile-races-the-actor
    //     interleaving into a latched halt for EVERY seat. It costs the
    //     `OrderMissing` confirmation's reconcile intervals of latency, during which the
    //     seat's side is already held non-triggerable by the abort machinery.
    //
    // (ii) `expected_refs[intent]` is `None` -- the adapter stakes no echoable
    //     ref. This is the conjunct that confines the whole mechanism to the
    //     venue class that has the defect. Where the adapter DOES stake a ref
    //     the venue echoes, a LOST terminal means "we asked the venue for an order
    //     echoing our ref and there was none", which is genuine venue-backed
    //     evidence of absence, and honouring it settles the intent exactly as
    //     before. Without this conjunct the guard would latch forever on every
    //     venue: a LOST terminal is permanent, so an intent could never become
    //     settled and a seat would halt on its first lost intent and stay
    //     halted for the life of the journal.
    //
    // (iii) For an option `Spread`, at least one declared expiry has NOT finished
    //     settling. An expired option is not a tradeable instrument and cannot be
    //     a live venue position, so a stale intent from a past session must stop
    //     participating -- otherwise its permanently-unresolvable legs (a past
    //     expiry's chain lookup fails forever) would make the OUT-OF-SCOPE class
    //     unreachable on the account for good via the fallback below, converting
    //     every position another actor holds into a halt. `settlement_windows` is the
    //     same calendar data the expiry-aware flatten guard uses; `deadline_ts` is the
    //     next session's open, so the intent stops owning legs once the venue has
    //     had a full session boundary to drop them. An expiry with no window (a
    //     non-trading date -- no real option has one) counts as NOT settled, the
    //     fail-closed direction.
    //
    // A gate `IntentRejected` is not treated as settling, mirroring
    // `walk::classify_rung`'s precedence, where `IntentReceived` outranks
    // `IntentRejected` for the same id -- "possibly wired" beats "never wired"
    // whenever both are on file.
    let venue_settled_intents: BTreeSet<uuid::Uuid> = local_events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderTerminated {
                intent_id,
                terminal_source,
                ..
            } if !matches!(terminal_source, TerminalSource::ReconcilerLostIntent) => {
                Some(*intent_id)
            }
            _ => None,
        })
        .collect();
    // Keyed to the EARLIEST lost terminal per intent, because the timestamp is
    // load-bearing for the non-expiring arms' bound (below), not just membership.
    let mut reconciler_lost_intents: BTreeMap<uuid::Uuid, jiff::Timestamp> = BTreeMap::new();
    for e in local_events {
        if let EventKind::OrderTerminated {
            intent_id,
            terminal_source: TerminalSource::ReconcilerLostIntent,
            ..
        } = &e.kind
        {
            reconciler_lost_intents
                .entry(*intent_id)
                .and_modify(|t| {
                    if e.ts < *t {
                        *t = e.ts;
                    }
                })
                .or_insert(e.ts);
        }
    }

    // leg id -> the ours-orders / ours-intents that name it (sorted, dedup'd by
    // the map+set shape so the halt reason is deterministic).
    let mut named_by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    // (a) A broker order that IS one of ours, is TERMINAL at the venue, and has
    //     no local terminal: the venue is done with it and our ledger still has
    //     no fill for the legs it touched. That is an accounting hole that does
    //     not close by itself.
    //
    //     The `venue_is_done(..)` conjunct is load-bearing: without it a
    //     still-WORKING order with a venue partial we have not journaled yet
    //     would be classified unconfirmed and halt the
    //     source on first occurrence. That is normal operation, not a defect --
    //     `FillPathSummary::working` documents a nonzero count as expected
    //     mid-session, and the fill patch journals the executions the venue reports for it on
    //     the pass that reads them, working or not. It is reachable from any fill
    //     landing while the order still works and from the plain
    //     orders-then-positions REST race, and a closing-auction basket (many
    //     orders, partials at the auction) is the worst case. That case is for a leg OUTSIDE the compare set, which is the only
    //     one this arm sees; a HELD leg's in-flight partial is a compare-set delta
    //     and is credited by the `unabsorbed` map above. A leg this arm names is
    //     sighted as `UnconfirmedQuantity` and confirms like any other break; the
    //     lost-ack case is what it is for. The mechanism distinction is
    //     sharper than a timer -- a working order's
    //     un-journaled partial is the fill path doing its job; a DONE order's
    //     un-journaled fill is a hole.
    //
    //     WHY `venue_is_done` AND NOT `map_broker_terminal(..).is_some()`.
    //     `map_broker_terminal` decides "which of stadium's `TerminalState`s is
    //     this", and a venue state it cannot map falls to its `_ => None` arm --
    //     see `venue_is_done` for the mechanism and the citations. Keyed on it,
    //     this arm would exclude precisely the class it exists to catch: a
    //     venue-terminal order holding real contracts with NO journaled fill and
    //     no further venue event coming. The legs would fall through to the third
    //     class below and the pass would report clean -- our own position, called
    //     somebody else's, with no halt.
    //
    //     What ALSO reaches this arm: a terminal order whose executions carry no
    //     `execution_id` (the fill patch's fill loop requires one, so it
    //     synthesizes nothing), which leaves a venue position with no journaled
    //     fill and no further venue event. A `canceled`/`expired` partial with
    //     ids does NOT: the fill loop runs for every mapped terminal, so the fill
    //     patch journals its executions.
    for bo in broker_orders {
        if ours_orders.contains(&bo.order_id)
            && !locally_terminated.contains(&bo.order_id)
            && !superseded_orders.contains(&bo.order_id)
            && venue_is_done(&bo.state)
        {
            for leg in &bo.legs {
                named_by
                    .entry(leg.instrument_id.clone())
                    .or_default()
                    .insert(format!(
                        "our order {} ({} at the venue, no local terminal, no fill on file)",
                        bo.order_id, bo.state
                    ));
            }
        }
    }
    // (b) A reconciler-lost intent on a no-ref venue (the three conjuncts above).
    //     Leg identity comes from the intent's own `OrderKind`:
    //     - option `Spread` -> the venue `option_id`s from the declared-leg
    //       resolution (`OptionsLegResolver`, resolved in
    //       `reconcile_pass` and injected here as data). This is the tree's ONE
    //       declared-leg -> venue-id mapping; no second one is invented here.
    //     - `Equity`/`Future` -> the declared `symbol`/`contract`. VERIFIED to be
    //       the position key for `SimBroker` and for the journal's own key space
    //       (`Instrument::id`). NOT verified against every live
    //       adapter: a venue position's `instrument_id` is adapter-defined, and
    //       a no-ref venue returns the venue `Symbol`, which need not equal the
    //       contract string a seat submits. Where they differ this arm simply
    //       fails to name the leg, so the leg stays FOREIGN -- fail-open in the
    //       ownership direction, never a false halt, but also not a guarantee.
    //       It requires `expected_ref -> None`, which only futures on a no-ref
    //       venue have, so treat futures coverage here as UNPROVEN.
    //     - `Crypto` is declared-not-implemented (no seat emits it); it names
    //       nothing rather than guessing at a key shape never observed on a wire.
    //
    // The same naming, bounded the same way, also marks `untied` the legs of an intent this pass
    // sighted lost (Phase A's `OrderMissing`, not yet confirmed) and of a reconciler-lost one
    // that fails (ii) only: neither may claim a break, but no fill of theirs is tied back either,
    // and an adapter that stakes a ref the venue never echoes (a no-ref venue's equity)
    // fails (ii) while its loss proves nothing. Such a leg stays out of scope, marked unconfirmed.
    // A mark is bounded from the intent's first `OrderMissing` sighting by `attribution_expired`,
    // and clears once the venue lists the order its staked ref names finished unfilled.
    let mut unresolvable_option_intents: BTreeSet<uuid::Uuid> = BTreeSet::new();
    let mut untied: BTreeSet<String> = BTreeSet::new();
    let sighted_lost: BTreeSet<uuid::Uuid> = lost.iter().map(|i| i.intent_id).collect();
    let first_sighted = first_sighted_lost(local_events);
    for e in local_events {
        let EventKind::IntentReceived { intent } = &e.kind else {
            continue;
        };
        let iid = intent.intent_id;
        // (i), and (ii) deciding whether the claim is a break or only a mark.
        let (lost_at, breaks) = match reconciler_lost_intents.get(&iid) {
            Some(_) if venue_settled_intents.contains(&iid) => continue,
            Some(at) if matches!(expected_refs.get(&iid), Some(None)) => (*at, true),
            Some(at) => (
                first_sighted.get(&iid).map_or(*at, |s| (*s).min(*at)),
                false,
            ),
            None if sighted_lost.contains(&iid) => {
                (first_sighted.get(&iid).copied().unwrap_or(now), false)
            }
            None => continue,
        };
        if !breaks
            && (attribution_expired(lost_at, now)
                || listed_unfilled(broker_orders, expected_refs.get(&iid)))
        {
            continue;
        }
        let mut claimed: Vec<String> = Vec::new();
        let label = format!(
            "our intent {iid}, terminalized by the RECONCILER (not the venue) on an adapter that \
             stakes no echoable ref -- Phase A could not adopt it, so its fate is unknown"
        );
        match (&intent.kind, intent.kind.class()) {
            (_, InstrumentClass::Option) => {
                let instruments: Vec<&Instrument> = match &intent.kind {
                    OrderKind::Order { instrument, .. } => vec![instrument],
                    OrderKind::Spread { legs, .. } => legs.iter().map(|l| &l.instrument).collect(),
                };
                let expiries: Vec<jiff::civil::Date> =
                    instruments.iter().copied().filter_map(expiry_of).collect();
                // (iii) every declared expiry finished settling -> the legs no
                // longer exist as instruments and this intent owns nothing.
                let all_settled = !expiries.is_empty()
                    && expiries.iter().all(|expiry| {
                        settlement_windows
                            .get(expiry)
                            .is_some_and(|w| now >= w.deadline_ts)
                    });
                if all_settled {
                    continue;
                }
                match leg_resolution.get(&iid) {
                    Some(resolution) => claimed.extend(resolution.keys().cloned()),
                    // No resolution for a still-unexpired lost multi-leg intent
                    // (no resolver bound, or a transient resolution `Err`). We
                    // cannot name its legs, so we cannot PROVE any given
                    // broker-held leg is not one of them. Fail closed: while such
                    // an intent is outstanding, no leg may be filed out of scope.
                    // Bounded by (iii), so this cannot persist past settlement.
                    None if breaks => {
                        unresolvable_option_intents.insert(iid);
                    }
                    // A mark only: the legs as the intent spells them, the OCC key a ref-staking
                    // venue's positions carry.
                    None => claimed.extend(instruments.iter().map(|i| i.id())),
                }
            }
            // The two NON-EXPIRING arms, and their own bound.
            //
            // Conjunct (iii) above bounds the multi-leg arm PHYSICALLY: an expired
            // option is not a live position, so the intent provably stops owning
            // its legs. Equity and futures positions never self-extinguish, so that
            // bound has no analogue here -- and without SOME bound this arm latches
            // forever, which is the exact failure (iii) exists to prevent.
            //
            // The failure is concrete, not hypothetical. Suppose a lost futures
            // intent never actually wired, and the venue holds that contract
            // because a HUMAN opened it. The leg is genuinely out of this seat's
            // scope, but this arm claims it, the pass halts, and nothing ever
            // changes: the lost terminal is permanent, the human's position
            // persists, and every subsequent pass re-latches. A real out-of-scope
            // holding becomes a permanent false halt.
            //
            // So these arms are bounded by ATTRIBUTION AGE rather than by the
            // instrument's life: a reconciler-lost intent may claim a venue leg
            // only until the next session open after the reconciler declared it
            // lost (`settlement::next_session_open`, the same calendar and the same
            // `deadline_ts` shape conjunct (iii) uses -- for a 0DTE option the two
            // bounds coincide exactly). The claim expires; the POSITION may well
            // still be there.
            //
            // That calendar is NYSE and this arm's futures consumer trades CME.
            // The mismatch is real, measured, and deliberately kept -- see
            // `attribution_expired`'s doc for the direction, the magnitude, why
            // neither direction can change a decision, and why a CME anchor is
            // rejected rather than merely deferred. Do not re-derive it here.
            //
            // Why that is safe rather than a silent hole: if this arm fired, the
            // operator was already paged and the sentinel is already on disk. The
            // bound stops the guard RE-firing on a claim that can no longer be
            // substantiated; a halt it latched releases only on a later pass that
            // compares with no confirmed break or sum breach on its owner
            // (`boot::lift_cleared`).
            //
            // Reachability: the futures arm is reachable. A futures seat that
            // submits the chain ticker verbatim, against a chain that stores the
            // venue's own `symbol` verbatim, matches a position row keyed on that
            // same `Symbol` (e.g. `MNQU26` on both sides). Futures on a no-ref
            // venue are a `None`-ref pairing, so the arm is LIVE. Its key mapping remains UNPROVEN end-to-end
            // rather than absent: it is guaranteed only for SimBroker, which echoes
            // the submitted contract verbatim (the placement carries `contract` through
            // verbatim and the leg is built with `instrument_id: contract`) and
            // which conjunct (ii) excludes anyway; on the live venue the equality
            // above is read off fixtures, not off a wire spike.
            //
            // `Equity` is bounded identically, though nothing reaches it: no
            // `None`-ref equities adapter exists in this tree (equity venues
            // stake a ref, so conjunct (ii) excludes them).
            // Bounding it now rather than leaving a note means the day one appears,
            // it arrives bounded instead of arriving as a latch.
            (
                OrderKind::Order { instrument, .. },
                InstrumentClass::Equity | InstrumentClass::Future | InstrumentClass::FutureOption,
            ) if attribution_expired(lost_at, now) => {
                let symbol = instrument.id();
                tracing::debug!(
                    target: "stadium_reconcile",
                    intent = %iid,
                    leg = %symbol,
                    "phase E: a reconciler-lost non-expiring intent may no longer claim this leg \
                     (past the session boundary after it was declared lost); any halt it already \
                     raised is latched and unaffected"
                );
            }
            // A protective group claims the parent's symbol exactly as a simple
            // equity order does -- the venue-minted legs trade the same instrument.
            (
                OrderKind::Order { instrument, .. },
                InstrumentClass::Equity | InstrumentClass::Future | InstrumentClass::FutureOption,
            ) => claimed.push(instrument.id()),
            (OrderKind::Spread { .. }, _) if attribution_expired(lost_at, now) => {}
            (OrderKind::Spread { legs, .. }, _) => {
                claimed.extend(legs.iter().map(|leg| leg.instrument.id()));
            }
            // A crypto order claims nothing here.
            (OrderKind::Order { .. }, _) => {}
        }
        for leg in claimed {
            if breaks {
                named_by.entry(leg).or_default().insert(label.clone());
            } else {
                untied.insert(leg);
            }
        }
    }

    // The account's order-event high-water mark, the same for every gap this
    // pass sights: if it moved, the account was not quiet between two passes
    // and no break on it may be confirmed. A count, not an id: boot reassigns
    // ids, and the count of the stream's own rows is what replay keeps.
    let last_order_event = local_events
        .iter()
        .filter(|e| {
            matches!(
                &e.kind,
                EventKind::IntentReceived { .. }
                    | EventKind::OrderAcked { .. }
                    | EventKind::LegFilled { .. }
                    | EventKind::OrderTerminated { .. }
                    | EventKind::ReplaceRequested { .. }
                    | EventKind::OrderReplaced { .. }
                    | EventKind::PositionAdjusted { .. }
            )
        })
        .count() as i64;
    // (leg, kind, expected, actual) per disagreeing leg; owner and structure are
    // attached below, once, from one projection fold.
    let mut gaps: Vec<(String, DiscrepancyKind, Decimal, Decimal)> = Vec::new();
    let mut balances: BTreeMap<String, LegBalance> = BTreeMap::new();

    // A leg the broker holds that is OUTSIDE the compare set -- this seat makes
    // no claim about it, so the quantity comparison below has nothing to say and
    // the question is ownership instead. `discovered_fill_legs` is excluded from
    // BOTH buckets: this pass just synthesized its fill, so it is provably ours
    // and converges into `expected` on the next tick.
    let unaccounted: Vec<(&String, Decimal)> = broker_by_leg
        .iter()
        .filter(|(k, v)| {
            !compare_set.contains(*k)
                && v.abs() > Decimal::ZERO
                && !discovered_fill_legs.contains(*k)
        })
        .map(|(k, v)| (k, *v))
        .collect();
    let mut out_of_scope: Vec<OutOfScopePosition> = Vec::new();
    for (leg, qty) in unaccounted {
        if unspelled.contains(leg) {
            tracing::warn!(
                target: "stadium_reconcile",
                leg = %leg,
                venue_net = %qty,
                "phase E: the venue filled our order on a leg id no instrument spells; not journaled"
            );
            gaps.push((
                leg.clone(),
                DiscrepancyKind::UnspelledLeg,
                Decimal::ZERO,
                qty,
            ));
            balances.insert(
                leg.clone(),
                LegBalance {
                    ours: Decimal::ZERO,
                    credit: Decimal::ZERO,
                    broker: qty,
                    suppressed: false,
                },
            );
            continue;
        }
        let mut names: Vec<String> = named_by
            .get(leg)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default();
        if names.is_empty() && !unresolvable_option_intents.is_empty() {
            names = unresolvable_option_intents
                .iter()
                .map(|iid| {
                    format!(
                        "our unsettled multi-leg intent {iid}, whose declared legs could NOT be \
                         resolved to venue ids this pass -- ownership of this leg is unprovable \
                         either way, so it is not filed out of scope"
                    )
                })
                .collect();
        }
        let (avg_entry_price, current_price) = listed_row(broker_positions, leg)
            .map_or((None, None), |p| (p.avg_entry_price, p.current_price));
        // A claimed leg rides here too, marked: the venue holds it whoever owns it, and its
        // break is a record of the doubt, never a second count of the quantity.
        out_of_scope.push(OutOfScopePosition {
            instrument_id: leg.clone(),
            broker_qty: qty,
            avg_entry_price,
            current_price,
            unconfirmed: !names.is_empty() || untied.contains(leg),
        });
        if !names.is_empty() {
            tracing::warn!(
                target: "stadium_reconcile",
                leg = %leg,
                venue_net = %qty,
                named_by = %names.join("; "),
                "phase E: the venue holds a leg with NO fill on file that our own order/intent names"
            );
            gaps.push((
                leg.clone(),
                DiscrepancyKind::UnconfirmedQuantity,
                Decimal::ZERO,
                qty,
            ));
            balances.insert(
                leg.clone(),
                LegBalance {
                    ours: Decimal::ZERO,
                    credit: Decimal::ZERO,
                    broker: qty,
                    suppressed: false,
                },
            );
        }
    }

    // Per-leg conflict check over the COMPARE SET -- the instruments this seat
    // claims. Iterating every key `expected` had ever seen would compare a
    // long-flat instrument's zero against whatever the account holds today and
    // call another actor's position a per-leg mismatch. A key with
    // no `expected` entry at all can only be here via the session clause, and
    // reads as zero -- which is what "we traded it flat this session" means.
    for leg in &compare_set {
        let leg: &String = leg;
        let ours = expected.get(leg).copied().unwrap_or(Decimal::ZERO);
        let broker = broker_by_leg.get(leg).copied().unwrap_or(Decimal::ZERO);
        let credit = unabsorbed.get(leg).copied().unwrap_or(Decimal::ZERO);
        let balance = balances.entry(leg.clone()).or_insert(LegBalance {
            ours,
            credit,
            broker,
            suppressed: false,
        });
        // A credit is our own execution the journal will hold, so the book a sighting states
        // (and an adopt or operator offsets against) includes it.
        let expected = ours + credit;
        let Some(kind) = classify(expected, broker) else {
            if credit != Decimal::ZERO {
                tracing::info!(
                    target: "stadium_reconcile",
                    leg = %leg,
                    %ours,
                    %broker,
                    %credit,
                    "phase E: delta explained by our own un-absorbed execution(s); converges when journaled"
                );
            }
            continue;
        };
        if kind == DiscrepancyKind::PositionMissing {
            // Expiry-aware guard: a leg attributable (journal-only --
            // EVERY intent touching it via fills is a single-expiry
            // option Spread on file) to expiries whose settlement windows ALL
            // contain `now` is a SETTLED expiry the venue dropped, not a human
            // flatten -- the settlement step is the named converger. Outside
            // the window the trigger is live (pre-settlement: a
            // venue-flat unexpired leg IS a possible human flatten;
            // post-deadline: the fail-closed backstop resumes, so a dead
            // settlement step still fails loudly). Unattributable legs are
            // NEVER suppressed. Suppressed legs are tracing-visible; the pass
            // computes normally over the remaining legs. This guard lives in
            // pure `run()` (not host ordering) because BOOT reconcile runs
            // before any settlement driver -- without it, every settled-night restart
            // halts the node before catch-up can run.
            let suppressed = crate::settlement::leg_expiry_attribution(local_events, leg)
                .is_some_and(|dates| {
                    !dates.is_empty()
                        && dates
                            .iter()
                            .all(|d| settlement_windows.get(d).is_some_and(|w| w.contains(now)))
                });
            if suppressed {
                balance.suppressed = true;
                tracing::info!(
                    target: "stadium_reconcile",
                    leg = %leg,
                    "phase E: venue-flat leg suppressed from the flatten trigger \
                     (expiry-attributable, settlement window open; the settlement \
                     step is the converger)"
                );
                continue;
            }
        }
        gaps.push((leg.clone(), kind, expected, broker));
    }

    let mut sightings: Vec<(Discrepancy, QuietMark)> = if gaps.is_empty() {
        Vec::new()
    } else {
        let proj = Projections::from_events(local_events);
        let held = proj.positions(account);
        let mut structure: BTreeMap<&str, Vec<uuid::Uuid>> = BTreeMap::new();
        let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
        for e in local_events {
            if let EventKind::LegFilled {
                intent_id,
                broker,
                instrument_id,
                execution_id,
                ..
            } = &e.kind
                && seen.insert((broker.as_str(), execution_id.as_str()))
            {
                let intents = structure.entry(instrument_id.as_str()).or_default();
                if !intents.contains(intent_id) {
                    intents.push(*intent_id);
                }
            }
        }
        let fees = crate::discrepancy::in_kind_fees(local_events, account);
        gaps.into_iter()
            .map(|(leg, kind, expected, actual)| {
                // The typed key the fills folded under, resolved as `boot::scopes_for` does:
                // the unique nonzero `filled` key for this leg id, else no owner.
                let id = canonical_id(&leg);
                let mut keys = held.iter().filter(|p| p.instrument.id() == id);
                let owner = match (keys.next(), keys.next()) {
                    (Some(p), None) => proj
                        .owner_of_instrument(account, &p.instrument)
                        .map(str::to_string),
                    _ => None,
                };
                let structure = match kind {
                    DiscrepancyKind::UnconfirmedQuantity => Vec::new(),
                    _ => structure.get(leg.as_str()).cloned().unwrap_or_default(),
                };
                // A crypto buy's fee is taken in the asset, so the leg falls short of the book by
                // at most the ceiling on the buys no adoption has measured yet, whatever a sell has
                // left of the net; the venue truncates each execution's net in its favour, hence
                // one [`CRYPTO_QUANTITY_UNIT`] per such buy.
                let unmeasured = fees
                    .unmeasured
                    .get(leg.as_str())
                    .map_or(&[][..], Vec::as_slice);
                let bought: Decimal = unmeasured.iter().map(|(_, q)| *q).sum();
                let kind = if matches!(
                    kind,
                    DiscrepancyKind::QuantityShort | DiscrepancyKind::PositionMissing
                ) && expected > actual
                    && actual >= Decimal::ZERO
                    && !structure.is_empty()
                    && structure.iter().all(|id| {
                        proj.intent_record(id)
                            .is_some_and(|r| r.kind.class() == InstrumentClass::Crypto)
                    })
                    && !unmeasured.is_empty()
                    && expected - actual
                        <= bought * CRYPTO_FEE_CEILING
                            + CRYPTO_QUANTITY_UNIT * Decimal::from(unmeasured.len())
                {
                    DiscrepancyKind::CryptoFee
                } else {
                    kind
                };
                let quiet = QuietMark {
                    last_order_event,
                    venue_cum: venue_cum.get(&leg).copied().unwrap_or(Decimal::ZERO),
                    in_flight: working_room
                        .get(&(leg.clone(), actual > expected))
                        .copied()
                        .unwrap_or(Decimal::ZERO),
                };
                (
                    Discrepancy {
                        break_id: uuid::Uuid::nil(),
                        account: account.to_string(),
                        instrument: leg,
                        owner,
                        kind,
                        expected,
                        actual,
                        structure,
                    },
                    quiet,
                )
            })
            .collect()
    };
    // One break per key: a quantity sighting outranks a lost intent on the same key, and the
    // oldest lost intent outranks a younger one; the loser is re-sighted once the key clears.
    for intent in lost {
        let instrument = crate::projection::underlying_key(&intent.kind);
        if sightings.iter().any(|(d, _)| d.instrument == instrument) {
            continue;
        }
        sightings.push((
            Discrepancy {
                break_id: uuid::Uuid::nil(),
                account: account.to_string(),
                instrument,
                owner: Some(crate::projection::source_key(&intent.source)),
                kind: DiscrepancyKind::OrderMissing,
                expected: Decimal::ZERO,
                actual: Decimal::ZERO,
                structure: vec![intent.intent_id],
            },
            QuietMark {
                last_order_event,
                venue_cum: Decimal::ZERO,
                in_flight: Decimal::ZERO,
            },
        ));
    }

    let synthetic_events = (synthetic_events.into_iter().enumerate())
        .filter(|(i, _)| !unbooked.contains(i))
        .map(|(_, row)| row)
        .collect();
    // No verdict here: `reconcile_pass` journals these sightings' lifecycle.
    ReconcileResult {
        findings: PassFindings::Compared {
            sightings,
            balances,
            out_of_scope,
            patches_applied,
        },
        synthetic_events,
        lowered: waiting,
    }
}

/// Has a reconciler-lost intent's claim on a venue leg expired?
///
/// The bound on a reconciler-lost intent's claim on a venue leg, a break's and an
/// unconfirmed mark's alike. A mark counts from the intent's first `OrderMissing`
/// sighting (or its declaration, if earlier). See the Phase E arm that calls this for
/// why an attribution bound is the right shape and a physical one is not available.
///
/// `true` once `now` has reached the first NYSE session open STRICTLY AFTER the
/// ET date on which the reconciler declared the intent lost. That is the same
/// calendar and the same `deadline_ts` shape `SettlementWindow` uses for the
/// options arm, so the two bounds coincide exactly for a 0DTE option and this one
/// is simply the general case.
///
/// FAIL-CLOSED on a calendar hole: an unresolvable date (no session open found
/// within the bounded scan -- no real date produces one) returns `false`, keeping
/// the claim alive rather than silently releasing it.
///
/// # The NYSE anchor is a DELIBERATE PROXY, and its only consumer is CME
///
/// Recorded here so the next reader does not re-derive it, and does not "fix" it.
///
/// Reachability needs three conjuncts: a reconciler-LOST terminal, an adapter whose
/// `expected_ref` is `None`, and an instrument that does not self-extinguish. Exactly
/// one pairing satisfies all three -- futures (e.g. NQ/MNQ) on a no-ref venue, a
/// **CME** instrument. Equities on a ref-staking venue are excluded STRUCTURALLY (a
/// `Some` coid ref fails the second conjunct), and options are excluded by ORDER
/// KIND (option `Spread`s take the settlement-window bound instead). Both exclusions
/// are one-adapter-change fragile, which is why they are named here.
///
/// **Only the OPEN divergence reaches this function.** NYSE opens 09:30 on full and
/// half days alike, so CME's 13:00/13:15 early-close divergences are invisible here --
/// those reach `session_end_utc` consumers (`SettlementWindow::settlement_ts`, the
/// options arm, where the NYSE anchor is the correct one). What does reach this: the
/// seven NYSE holidays on which CME trades a shortened session have no NYSE open at
/// all, so the deadline skips whole CME trading days.
///
/// Magnitude against a trade-date-consistent CME reading: **+15.5h late** typical,
/// **+87.5h late** across a July-4-observed weekend, **-8.5h early** only for a loss
/// declared in the 18:00-24:00 ET window. Minimum claim life under the current anchor
/// is ~9.5h; it can never expire inside the declaring session.
///
/// **Neither direction can change a decision.** Expiry toggles exactly one thing: the
/// leg classified `unconfirmed` (Source-scoped LATCHED halt) versus `out of scope` (carried
/// as data on a clean pass, no halt). Phase E synthesizes nothing on either side, and no placement,
/// flatten or fund movement sits downstream. Late over-halts -- fail-closed, an
/// availability cost only. Early needs a crash, an evening reboot, a LOST declaration,
/// and a second death within roughly one reconcile tick, and even then lands on the
/// posture the design already accepts.
///
/// # Why a CME anchor is REJECTED, not merely deferred
///
/// A naive port is worse in the risky direction. CME reopens 18:00 ET the same evening,
/// so "next session open after the lost date" read literally against CME shrinks the
/// minimum claim life from ~9.5h toward minutes (a 17:55 loss expiring at 18:00), and
/// for evening losses the "next open on a later date" instant can precede `lost_at`
/// itself under trade-date keying. Every natural CME reading TIGHTENS a bound whose
/// purpose is latch-prevention -- spending margin to buy nothing.
///
/// The dependency direction forbids it besides, and the shape is wrong even if it did
/// not: a CME calendar lives with the futures seat and carries closure DATES and
/// close MINUTES only. There is no session-open
/// representation anywhere in it for this function to consume. Reaching it from
/// `stadium` would take a core->seat inversion, or hoisting one venue's measured
/// hours into the OMS core, or threading an injectable calendar through three crates.
///
/// An injectable anchor becomes right only if some future consumer's expiry boundary
/// ever gates a SYNTHESIZING or UN-HALTING action. Today none does.
fn attribution_expired(lost_at: jiff::Timestamp, now: jiff::Timestamp) -> bool {
    let tz = jiff::tz::TimeZone::get("America/New_York").expect("tzdb has America/New_York");
    let lost_date = lost_at.to_zoned_datetime(tz).date();
    crate::settlement::next_session_open(lost_date).is_some_and(|deadline| now >= deadline)
}

/// Each intent's first `OrderMissing` sighting: the earliest lifecycle row naming it, which
/// survives a restart and a re-sighting alike.
fn first_sighted_lost(events: &[Event]) -> BTreeMap<uuid::Uuid, jiff::Timestamp> {
    let mut first: BTreeMap<uuid::Uuid, jiff::Timestamp> = BTreeMap::new();
    for e in events {
        if let EventKind::DiscrepancyOpened { discrepancy, .. }
        | EventKind::DiscrepancySighted { discrepancy, .. } = &e.kind
            && discrepancy.kind == DiscrepancyKind::OrderMissing
        {
            for iid in &discrepancy.structure {
                let at = first.entry(*iid).or_insert(e.ts);
                *at = (*at).min(e.ts);
            }
        }
    }
    first
}

/// The venue lists the order the `staked` ref names as finished with nothing filled: proof its
/// intent holds no venue quantity.
fn listed_unfilled(broker_orders: &[OrderSnapshot], staked: Option<&Option<String>>) -> bool {
    let Some(Some(staked)) = staked else {
        return false;
    };
    broker_orders.iter().any(|bo| {
        bo.ref_id.as_deref() == Some(staked.as_str())
            && matches!(
                terminal_of(bo),
                Some(TerminalState::Canceled | TerminalState::Rejected | TerminalState::Expired)
            )
            && bo.legs.iter().all(|leg| leg.executions.is_empty())
    })
}

/// Record the instant of an event that CONTRIBUTED to one instrument's
/// `expected` net. Max wins: the question the compare set asks is "was this
/// instrument touched THIS session", so only the most recent contribution can
/// answer it.
fn note_activity(
    last_activity: &mut BTreeMap<String, jiff::Timestamp>,
    instrument_id: &str,
    ts: jiff::Timestamp,
) {
    last_activity
        .entry(instrument_id.to_string())
        .and_modify(|t| {
            if ts > *t {
                *t = ts;
            }
        })
        .or_insert(ts);
}

/// How far a CME equity-index-futures trade date opens AHEAD of the NYSE open of
/// the same trade date: 18:00 ET on the previous day vs 09:30 ET, so 15h30m.
///
/// MEASURED, not assumed: the NQ overnight bars on two
/// RTH-closed dates count as 570 minutes of 00:00-09:29 ET plus 360 of 18:00-23:59 ET -- the
/// overnight session runs up to the RTH open, stops, and "did not resume until the 18:00 ET
/// Globex reopen". The week
/// shape it belongs to is ("CME equity-index futures trade Sun 18:00 -> Fri 17:00 ET").
///
/// A fixed offset rather than a second calendar because BOTH ends are ET WALL times and NYSE
/// opens 09:30 on full and half days alike (`taji_brokerage::calendar::session_open_utc`'s doc), so the
/// gap is constant. It is also DST-safe: the only ET clock change lands at 02:00 on a SUNDAY,
/// and the interval this offset spans -- 18:00 ET the day before a SESSION day to 09:30 ET on
/// it -- never contains a Sunday 02:00.
///
/// # The MAGNITUDE is pinned from below at the exact value, and only from below
///
/// `the_conflict_matrix_classifies_row_by_row` row 4d (`stadium/tests/reconcile_golden.rs`)
/// puts a fill at 18:00 ET Monday to the second and asserts it is still compared at 10:00 ET
/// Tuesday, so any SHORTENING of this constant turns that row red. Without it the other
/// futures pins (row 4b, `an_overnight_futures_conflict_...`) hold only for a lead >= 13h30m,
/// leaving a two-hour band in which this value is wrong and the suite is green -- and a lead
/// in that band shuts the compare-set window on the first ninety minutes after the Globex
/// reopen, which is the defect those pins exist to prevent, one notch smaller.
///
/// There is deliberately NO upper-bound pin; row 4d states why (the symmetric test would
/// need a fill in the 17:00-18:00 ET CME maintenance halt, a state the venue cannot produce,
/// and a too-large lead errs toward comparing MORE). Verified as a negative control: a lead
/// of 20h leaves the suite green.
const CME_SESSION_LEAD: jiff::SignedDuration = jiff::SignedDuration::from_secs(15 * 3600 + 30 * 60);

/// The start of the session `now` is inside, on the EARLIEST calendar this venue
/// serves -- the lower bound of the compare set's SAME-SESSION clause (Phase E).
///
/// An instrument this seat traded since that instant stays in the quantity
/// comparison even at a zero net, because a venue position in it contradicts
/// bookkeeping we did THIS session and that must fail closed. An instrument
/// last touched before it, and flat, is no longer something this seat claims.
///
/// # Why it is not simply the NYSE open
///
/// `run()` takes no calendar and is keyed by ACCOUNT, so whatever this returns is
/// applied to every account -- including a CME equity-index futures book. A CME
/// trade date opens 18:00 ET the previous day, so anchoring on 09:30 ET would not
/// merely run the window short: it would close the window DISCONTINUOUSLY IN THE
/// MIDDLE OF A LIVE SESSION. The same unreconciled overnight state would halt at
/// 08:00 ET and read clean-with-an-out-of-scope-position at 09:35 ET, on identical
/// inputs. A window that shuts mid-morning is worse than a uniformly narrow one,
/// and it shuts exactly the impeachment window the clause exists for.
/// `an_overnight_futures_conflict_reads_the_same_on_both_sides_of_the_equities_open`
/// (`tests/reconcile_golden.rs`) pins it.
///
/// # Why the `attribution_expired` adjudication does NOT transfer, though it looks like it should
///
/// That doc rejects a CME anchor, and it is still right THERE. The two functions
/// sit at opposite ends of the same divergence and both want the fail-closed end:
///
/// | | what the anchor bounds | fail-closed direction | so the right calendar is |
/// |---|---|---|---|
/// | `attribution_expired` | when a lost intent STOPS claiming a leg | LATER (claim longer, halt more) | NYSE 09:30 -- CME's 18:00 reopen would shrink the claim toward minutes |
/// | this function | when an instrument LEAVES the compare set | EARLIER (compare more, halt more) | the earliest, which is CME's 18:00 the prior day |
///
/// So they disagree about the calendar and agree about the principle. Citing the
/// other function's reasoning here would import a verdict about a bound that moves the
/// other way.
///
/// # What it returns, and the invariant that makes it correct
///
/// The EARLIEST of the two candidate session starts at or before `now`: the most
/// recent NYSE open, and the most recent CME trade-date open (the same scan,
/// shifted by [`CME_SESSION_LEAD`]). Taking the minimum is what buys the
/// invariant: **for any `now`, the anchor is at or before the start of the
/// session `now` is inside on BOTH calendars**, so no activity from the session
/// in progress can leave the compare set while that session is still running.
/// It is also, by construction, never later than the NYSE-only answer -- the
/// compare set is a strict superset of what shipped, so this can only add halts.
///
/// Width is bounded by roughly one session plus the non-trading gap before it
/// (~3 days over a holiday weekend), NOT by the account's life -- this does not
/// walk back toward the "compare every key `expected` ever saw" behaviour that
/// is gone.
///
/// FAIL-CLOSED on a calendar miss: `UNIX_EPOCH`, which puts EVERY key the
/// journal has ever touched back in the compare set. That WIDENS the halting
/// surface rather than narrowing it -- the direction an unreadable calendar
/// must err in.
fn current_session_anchor(now: jiff::Timestamp) -> jiff::Timestamp {
    [
        session_start_at_or_before(now, jiff::SignedDuration::ZERO),
        session_start_at_or_before(now, CME_SESSION_LEAD),
    ]
    .into_iter()
    .flatten()
    .min()
    .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
}

/// The most recent `session_open_utc(date) - lead` at or before `now`, scanning
/// back from `now`'s own ET date.
///
/// Backward-only from today's ET date is deliberate: at 18:30 ET a new CME trade
/// date has begun, and looking FORWARD to tomorrow's NYSE date would narrow the
/// anchor to that new session's start and drop the session that ended ninety
/// minutes earlier -- while its bookkeeping is the freshest thing on file. The
/// backward scan answers with the previous boundary instead, which is one session
/// wide and errs toward comparing more.
fn session_start_at_or_before(
    now: jiff::Timestamp,
    lead: jiff::SignedDuration,
) -> Option<jiff::Timestamp> {
    let tz = jiff::tz::TimeZone::get("America/New_York").expect("tzdb has America/New_York");
    let mut d = now.to_zoned_datetime(tz).date();
    // 15 days covers the longest NYSE holiday-plus-weekend gap several times
    // over; the loop is bounded so a calendar hole cannot spin.
    for _ in 0..15 {
        if let Some(open) = taji_brokerage::calendar::session_open_utc(d)
            && let Ok(start) = open.checked_sub(lead)
            && start <= now
        {
            return Some(start);
        }
        let prev = d.yesterday().ok()?;
        d = prev;
    }
    None
}

/// The five wire strings an adapter may report for an order the venue is DONE
/// with, and the [`TerminalState`] each maps to. Anything else is `None` --
/// "still working, keep asking" -- which is why the set is deliberately small
/// and why nothing is added to it without a wire capture behind it.
///
/// `"terminal_partial"` is the fifth: a done order with part filled whose own
/// word cannot carry the fill (a rejection over one, TradeStation's `FLL` short
/// of its legs, a fill the snapshot lists no execution for). A cancel or an
/// expiry over a fill keeps its own word, and the fold reads it over the
/// executions as `OrderState::TerminalPartial`. The TradeStation, Alpaca,
/// Schwab and Robinhood adapters declare the word as their own constant:
/// each adapter's `TERMINAL_PARTIAL_STATE`. It is duplicated here
/// as a literal rather than imported, because `stadium/Cargo.toml` deps
/// `taji-brokerage` and `taji-types` only -- the NEUTRAL surface, by design, and
/// taking an edge to vendor crates to share a `&'static str` would invert
/// that. The drift is named rather than left implicit: the `#[cfg(test)]` pin
/// `the_venue_terminal_partial_string_is_still_what_the_adapter_reports` reads
/// each of those sources and fails if any respells its constant. It is a test
/// pin and is stated as one: it fails a `cargo test` run, it
/// is absent from every shipped binary, and it protects nothing at run time.
/// What it buys is that the drift cannot land silently in a commit.
///
/// Citations to those crates are by SYMBOL, not `file:line`: line offsets move.
///
/// **`"partially_filled"` is NOT here and must never be added.** It is the
/// still-WORKING status on both a venue adapter's REST passthrough and
/// [`crate::sim::SimBroker`]'s `Script::PerLegPartials`, and terminalizing it
/// would kill live orders that are still resting on the book. That homonym is
/// exactly why the terminal word is spelled differently.
fn map_broker_terminal(state: &str) -> Option<TerminalState> {
    match state {
        "filled" => Some(TerminalState::Filled),
        "cancelled" | "canceled" => Some(TerminalState::Canceled),
        "rejected" => Some(TerminalState::Rejected),
        "expired" => Some(TerminalState::Expired),
        // Journals hold `PartiallyFilled`, and `TerminalState` is append-only.
        "terminal_partial" => Some(TerminalState::PartiallyFilled),
        _ => None,
    }
}

/// Whether a still-working wire `state` says the venue is carrying out a
/// cancel it took: Alpaca's `pending_cancel`, IBKR's and Tradovate's
/// `pendingcancel`, Robinhood's `pending_cancelled`. Read beside
/// [`map_broker_terminal`], the one other reading of the same word.
#[must_use]
pub fn cancel_pending(state: &str) -> bool {
    matches!(
        state,
        "pending_cancel" | "pendingcancel" | "pending_cancelled"
    )
}

/// The composite's terminal: the parent's mapped state, `None` while any member
/// leg's state maps to none (a working child keeps the group open). A plain
/// order has no member legs, so this is [`map_broker_terminal`].
pub(crate) fn terminal_of(bo: &OrderSnapshot) -> Option<TerminalState> {
    let working = bo.legs.iter().any(|leg| {
        leg.order_id.is_some() && leg.state.as_deref().and_then(map_broker_terminal).is_none()
    });
    if working {
        return None;
    }
    map_broker_terminal(&bo.state)
}

/// Is the VENUE finished with this order, as reported on the reconcile read
/// path? Exactly the question [`map_broker_terminal`] answers, so it is exactly
/// that predicate.
///
/// Whether the venue is DONE with an order: exactly the states
/// [`map_broker_terminal`] maps, a terminal partial (`TerminalState::PartiallyFilled`)
/// included.
fn venue_is_done(state: &str) -> bool {
    map_broker_terminal(state).is_some()
}

/// A leg quantity as a signed position delta: a buy adds, a sell subtracts.
fn signed(side: Side, qty: Decimal) -> Decimal {
    match side {
        Side::Buy => qty,
        Side::Sell => -qty,
    }
}

/// How a transient reconcile EXECUTION failure is retried. It is never given up on.
///
/// The two-path adjudication is what this type is not: a
/// `PassFindings::Reserved` finding or a confirmed break halts IMMEDIATELY with no retry
/// window — "divergence beyond tolerance is a halt, never a warning". (A quantity
/// gap reaches that verdict only on its second identical sighting; see `reconcile_pass`. The
/// no-retry-window rule is about the VERDICT, not about the sighting.) That is a
/// statement about the BOOK.
/// This type covers the other path only: an `Err` out of `reconcile_pass`, which is a
/// transient broker-fetch or journal-read fault and a statement about the NETWORK.
///
/// # Why there is no attempt budget
///
/// A budget such as `RetryBudget { max_attempts: 4 }` (four consecutive failing ticks raising a
/// GLOBAL halt) would fire after about twenty seconds on a 5 s cadence, so any twenty-second
/// network outage would stop a seat for the rest of the session — and, because the
/// sentinel is durable, for the NEXT session too. A weekend venue outage, one anomalous
/// broker read or a host network loss are failures of that class, and none is a book
/// divergence. A budget answers "has the network been down a while?" with an action —
/// halt trading — scaled to a different question. A retry that backs off answers it with
/// the action it deserves.
///
/// # How it is retried
///
/// Exponential backoff, capped, and unbounded in attempts: `base * 2^(n-1)` for the n-th
/// consecutive failure, clamped to `cap`. A completed pass resets `n` to zero. Nothing halts,
/// and a driver that has been failing for an hour is still trying — which is the correct
/// behaviour for a venue whose broker is unreachable, because the broker coming back is the
/// event it is waiting for.
///
/// **The property this gives up, stated rather than buried.** A count-based halt would carry a real
/// signal: the periodic reconcile is the only thing that discovers an auction order's fill
/// (an auction order outlives `StadiumHandle::submit`'s 12 s wait), so a reconcile that is dead for long enough while a
/// position is held means the venue's book silently diverges from the broker's. Backoff does
/// not restore that; it only stops punishing a blip. The honest replacement is a rail on time
/// SINCE THE LAST COMPLETED PASS rather than on consecutive failures — a weekend outage with
/// a flat book is harmless, and a twenty-minute blackout while holding is not, and an attempt
/// counter cannot tell those apart either.
///
/// **That rail exists.** (It is keyed to a duration, not a failure count, which would smuggle the
/// failure mode straight back.) A host's reconcile driver evaluates it when a tick fails
/// and raises `HaltTaxonomy::ReconcileStalled` scoped `Source(seat:...)`, never
/// `Global`. Its predicate is SECONDS SINCE THE LAST COMPLETED PASS (anchored on the first
/// observed failure for a driver that has never completed one) past
/// `RECONCILE_STALL_THRESHOLD_SECS` = 900, gated on a non-flat book — the canonical
/// `Projections` fold of this account's own journal showing a nonzero net or an
/// acked-not-terminated order — and it fails CLOSED, treating a journal that will not answer
/// as non-flat. Nothing in it reads `consecutive_failures`, and nothing may: the table above
/// is why.
#[derive(Debug, Clone, Copy)]
pub struct RetryPolicy {
    /// The delay added after the FIRST consecutive failure. Doubles from there.
    pub base: jiff::SignedDuration,
    /// The ceiling the doubling clamps to, so a long outage settles into a steady poll rather
    /// than drifting toward never retrying at all.
    pub cap: jiff::SignedDuration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            // 5 s: one reconcile poll period, so the first retry is the next
            // ordinary tick and a single dropped request costs nothing measurable.
            base: jiff::SignedDuration::from_secs(5),
            // 5 min: the outer bound. Reached at the 7th consecutive failure (5·2^6 = 320 s,
            // clamped), i.e. after ~10 min of continuous failure. Chosen against the thing
            // that must not be missed rather than picked round: opening-auction and EOD
            // flattens are scheduled events, and a 5-minute worst-case
            // rediscovery latency keeps the fill state feeding them at most one poll stale
            // once the network returns.
            cap: jiff::SignedDuration::from_secs(300),
        }
    }
}

impl RetryPolicy {
    /// The delay to hold off before retrying, after `consecutive_failures` failed passes.
    ///
    /// Zero when nothing has failed — the ordinary cadence is untouched, which is what keeps
    /// this policy invisible on a healthy venue.
    #[must_use]
    pub fn backoff(&self, consecutive_failures: u32) -> jiff::SignedDuration {
        if consecutive_failures == 0 {
            return jiff::SignedDuration::ZERO;
        }
        // Saturating on BOTH the shift and the multiply. `1u64 << 63` is the last shift that
        // is defined, and a failure count reaching 64 is a venue that has been failing for
        // years -- but an overflow panic on the reconcile path would turn an outage into a
        // crash, which is the one outcome worse than the outage.
        let doublings = consecutive_failures.saturating_sub(1).min(62);
        let factor = 1i64 << doublings;
        let scaled = self.base.as_secs().saturating_mul(factor);
        jiff::SignedDuration::from_secs(scaled.min(self.cap.as_secs()))
    }
}

/// The unacked intents that staked a ref, on a venue whose listing carries every placed ref
/// ([`ReconcileOps::lists_every_placed_ref`]): a Phase A `OrderMissing` on one is the venue
/// listing no order under that ref, so it was never placed, and its adopted terminal is final
/// ([`crate::discrepancy::to_events`]). Elsewhere the sighting says nothing of absence, and the
/// terminal stays `Unknown`.
#[must_use]
pub fn unplaced(
    local_events: &[Event],
    expected_refs: &BTreeMap<uuid::Uuid, Option<String>>,
    lists_every_placed_ref: bool,
) -> BTreeSet<uuid::Uuid> {
    if !lists_every_placed_ref {
        return BTreeSet::new();
    }
    let acked: BTreeSet<uuid::Uuid> = local_events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderAcked { intent_id, .. } => Some(*intent_id),
            _ => None,
        })
        .collect();
    (expected_refs.iter())
        .filter(|(id, staked)| staked.is_some() && !acked.contains(id))
        .map(|(id, _)| *id)
        .collect()
}

/// Per equity a quantity break this pass may confirm (open, unconfirmed), the split `source`
/// states since the leg's last fill or adjustment.
async fn splits_asked(
    source: &dyn SplitSource,
    local: &[Event],
    open: &BTreeMap<String, OpenBreak>,
    sightings: &[(Discrepancy, QuietMark)],
    adoptable: &BTreeMap<String, Instrument>,
    now: jiff::Timestamp,
) -> BTreeMap<String, SplitRatio> {
    let mut out = BTreeMap::new();
    for (d, _) in sightings.iter().filter(|(d, _)| {
        matches!(
            d.kind,
            DiscrepancyKind::QuantityShort | DiscrepancyKind::QuantityExcess
        ) && open
            .get(&d.instrument)
            .is_some_and(|b| b.confirmed.is_none())
    }) {
        let Some(Instrument::Equity { symbol }) = adoptable.get(&canonical_id(&d.instrument))
        else {
            continue;
        };
        let since = (local.iter())
            .filter(|e| match &e.kind {
                EventKind::LegFilled { instrument_id, .. }
                | EventKind::PositionAdjusted {
                    body:
                        AdjustmentBody::LegOffset { instrument_id, .. }
                        | AdjustmentBody::VenueAdopted { instrument_id, .. }
                        | AdjustmentBody::Split { instrument_id, .. },
                    ..
                } => *instrument_id == d.instrument,
                _ => false,
            })
            .map(|e| e.ts)
            .max()
            .unwrap_or(jiff::Timestamp::UNIX_EPOCH);
        if let Some(ratio) = source.split_since(symbol, since, now).await {
            out.insert(d.instrument.clone(), ratio);
        }
    }
    out
}

/// [`reconcile_pass`] over a listing read just before it: what boot runs, so a
/// fill it journals was made while no pass ran, `ReconcilerDiscovery`.
pub async fn listed_pass<J: Journal>(
    account: &str,
    journal: &Arc<J>,
    ops: &Arc<dyn ReconcileOps>,
    resolver: Option<&Arc<dyn crate::reconcile::OptionsLegResolver>>,
    token: &str,
    now: jiff::Timestamp,
    halt: &crate::halt::HaltController<J>,
) -> Result<PassReport, StadiumError> {
    let orders = ops
        .orders_since(token, account, jiff::Timestamp::UNIX_EPOCH)
        .await
        .map_err(StadiumError::from_venue)?;
    reconcile_pass(
        account,
        journal,
        ops,
        &orders,
        resolver,
        token,
        FillSource::ReconcilerDiscovery,
        None,
        &mut Lowered::new(),
        now,
        halt,
    )
    .await
}

/// The symbol `leg` counts against: an option's underlying, else its own id.
fn symbol_of(leg: &str) -> String {
    Instrument::of_symbol(leg).map_or_else(
        || leg.to_string(),
        |i| crate::projection::instrument_underlying_key(&i),
    )
}

/// What a contradicted order takes out of a pass: the symbols it trades, and each order on one
/// of them with all of that order's own symbols, so no leg is compared without its fills.
struct Aside {
    symbols: BTreeSet<String>,
    intents: BTreeSet<uuid::Uuid>,
}

impl Aside {
    fn of(events: &[Event], intent: uuid::Uuid) -> Self {
        let mut traded: BTreeMap<uuid::Uuid, BTreeSet<String>> = BTreeMap::new();
        for e in events {
            match &e.kind {
                EventKind::IntentReceived { intent } => {
                    let legs = crate::actor::order_legs(&intent.kind);
                    (traded.entry(intent.intent_id).or_default()).extend(
                        (legs.iter()).map(|(i, _)| crate::projection::instrument_underlying_key(i)),
                    );
                }
                EventKind::LegFilled {
                    intent_id,
                    instrument_id,
                    ..
                } => {
                    (traded.entry(*intent_id).or_default()).insert(symbol_of(instrument_id));
                }
                _ => {}
            }
        }
        let mut symbols = traded.remove(&intent).unwrap_or_default();
        let mut intents = BTreeSet::from([intent]);
        while let Some(id) = (traded.iter())
            .find(|(_, on)| !on.is_disjoint(&symbols))
            .map(|(id, _)| *id)
        {
            symbols.extend(traded.remove(&id).unwrap_or_default());
            intents.insert(id);
        }
        Self { symbols, intents }
    }

    fn holds(&self, e: &Event) -> bool {
        match &e.kind {
            EventKind::PositionAdjusted { body, .. } => match body {
                AdjustmentBody::LegOffset { instrument_id, .. }
                | AdjustmentBody::VenueAdopted { instrument_id, .. }
                | AdjustmentBody::Split { instrument_id, .. } => self.names(instrument_id),
                AdjustmentBody::ComboSettlement { legs, .. } => {
                    legs.iter().any(|leg| self.names(&leg.instrument_id))
                }
            },
            kind => (crate::event::index_keys(kind).ref_intent_id)
                .is_some_and(|id| self.intents.contains(&id)),
        }
    }

    fn names(&self, leg: &str) -> bool {
        self.symbols.contains(&symbol_of(leg))
    }
}

/// One reconcile pass: fetch broker truth (orders + per-leg positions), run
/// the pure `run()` fold, commit any synthetic events it produced, then journal
/// the discrepancy lifecycle its sightings imply. The caller (`ReconcileDriver::tick`,
/// boot) adjudicates on two SEPARATE paths, not one shared retry budget: a
/// `Reserved` finding (see its doc) or an open break confirmed `Halt` (`PassReport::open`) acts at once, while an
/// `Err` (this function's own IO failing, or an unfoldable lifecycle) is what
/// the `RetryPolicy` backs off and retries indefinitely, halting nothing --
/// see that type for why there is no attempt budget that halts here.
///
/// One contradicted order never holds the rest up: the pass runs again without it
/// ([`SetAside`]) until none is left, the breaks open on its symbols kept as they are.
///
/// A QUANTITY GAP IS NOT A FIRST-SIGHT VERDICT. The lifecycle lives in the
/// journal, not in the caller: a sighting opens a break, and only an identical
/// sighting on a quiet account confirms it, on this process or the next one
/// ([`crate::discrepancy::transitions`]).
///
/// The reconcile LOGIC stays entirely in the pure `run()` above — this
/// function only performs IO (fetch, commit) around it.
///
/// # The snapshot invariant
///
/// Position classification compares two ABSOLUTE CURRENT states in the same
/// reference frame: the venue side is `ReconcileOps::positions` (fail-closed,
/// absolute), and the DB side is the fold of the COMPLETE journal stream --
/// hence the `events_since(account, None)` below, hardcoded here rather than
/// passed in, and never bounded by `now`: a clock stepped back would hide the
/// newest fills. No windowed delta is ever compared against an
/// absolute snapshot, and there is no `since` parameter left to roll (a rolling
/// one was the pre-2026-08 defect shape: a windowed `LegFilled` delta against an
/// absolute position read, which misclassified a merely-HELD position).
///
/// The broker ORDERS listing is a RECOVERY input, not part of that
/// comparison: the caller fetches it whole (`orders_since(UNIX_EPOCH)`) once per
/// pass, and it feeds only recovery -- Phase A adoption, the forgery check, the
/// fill patch (late fills and busts on closed orders too) -- and Phase E's
/// arm-(a) naming of unconfirmed legs, never the position compare.
///
/// The journal stream is per-deployment and ours, so "complete stream" is
/// bounded by deployment age.
// Arity mirrors `run()`: every argument is an explicit capability or frame
// bound (defaulting any of them is banned); a params struct would rename,
// not remove, the same facts.
#[allow(clippy::too_many_arguments)]
pub async fn reconcile_pass<J: Journal>(
    account: &str,
    journal: &Arc<J>,
    // The QUERY-ONLY view (`positions`/`expected_ref` are all a pass
    // touches; `run()` stays pure), so no holder of it can place or cancel.
    ops: &Arc<dyn ReconcileOps>,
    // The caller's one listing for this pass (`orders_since(UNIX_EPOCH)`), read
    // before the pass so the same rows also seat the venue-held orders.
    orders: &[OrderSnapshot],
    // The OPTIONAL declared-leg resolution seam. `None` for
    // futures/equity accounts -- the pre-pass then keeps its fail-closed
    // branch. Explicit at every call site -- no default.
    resolver: Option<&Arc<dyn crate::reconcile::OptionsLegResolver>>,
    token: &str,
    // Who observed each fill the pass journals: `BrokerWire` on a running
    // kernel's refresh pass, which reads the venue's answer to its own orders;
    // `ReconcilerDiscovery` at boot, for a fill made while it was down.
    fill_source: FillSource,
    // Where a quantity break about to confirm learns of a split; `None` adopts no split.
    splits: Option<&dyn SplitSource>,
    // The fills the caller's last pass left waiting, replaced by this one's.
    lowered: &mut Lowered,
    now: jiff::Timestamp,
    // This function is the WRITER of `run()`'s synthesized
    // terminals, so it carries the writer-side contradiction escalation --
    // a dedupe-hit whose existing row disagrees on `TerminalState` latches a
    // GLOBAL `ProtocolContradiction` halt (`halt::escalate_terminal_contradictions`).
    // This is the ONLY halt this function can latch -- a confirmed break is
    // halted by the CALLER (`boot::halt_confirmed`) from `PassReport::open`, a
    // sum breach from `PassReport::sum_breaches`.
    halt: &crate::halt::HaltController<J>,
) -> Result<PassReport, StadiumError> {
    let mut local = crate::event::corrected(&journal.events_since(account, None).await?);
    let mut open = open_breaks(&local)
        .map_err(|e| StadiumError::Brokerage(format!("discrepancy fold: {e}")))?;
    // Compute-on-demand `expected_refs` -- fold the journaled
    // `IntentReceived` events out of the journal stream and ask the adapter what
    // ref it stakes on each. This is the ONLY new `ops` touch and it stays in the
    // IO wrapper; the pure `run()` receives the mapping as DATA. Re-derivable
    // post-crash (fresh process, same binary, journal replay), so nothing
    // in-memory is load-bearing across a crash.
    let expected_refs: BTreeMap<uuid::Uuid, Option<String>> = local
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::IntentReceived { intent } => {
                Some((intent.intent_id, ops.expected_ref(intent)))
            }
            _ => None,
        })
        .collect();
    // Every pass reads the whole listing, closed orders of ours included: a bust
    // on a filled order is the venue's word on it, and its listing window is the
    // only bound (`OrderSnapshot` carries no submit time).
    let broker_orders = orders;
    let broker_positions = ops
        .positions(token, account)
        .await
        .map_err(StadiumError::from_venue)?;
    // Settlement windows over the distinct declared-leg expiry
    // dates in the stream's IntentReceived events, from stadium's own NYSE
    // calendar -- the same IO-side-derivation/pure-side-data shape as
    // `expected_refs`. A non-trading expiry date (no real option has one)
    // simply gets no window, which the guard treats as no-suppression.
    let mut settlement_windows: BTreeMap<jiff::civil::Date, crate::settlement::SettlementWindow> =
        BTreeMap::new();
    for e in &local {
        if let EventKind::IntentReceived { intent } = &e.kind
            && let Some((legs, _)) = option_spread(&intent.kind)
        {
            for expiry in legs.iter().filter_map(|l| expiry_of(&l.instrument)) {
                if !settlement_windows.contains_key(&expiry)
                    && let Some(w) = crate::settlement::SettlementWindow::for_expiry(expiry)
                {
                    settlement_windows.insert(expiry, w);
                }
            }
        }
    }
    // Build the per-intent declared-leg resolution as DATA for
    // TWO populations, both multi-leg + single-expiry:
    //   (i)  the pre-pass population (fills + terminal present, NOT provably
    //        atomic); and
    //   (ii) every RECONCILER-LOST intent, WHETHER OR NOT it has
    //        fills. Phase E's ours-not-out-of-scope guard needs the declared legs of
    //        an intent that may be live at the venue with ZERO fills on file --
    //        the lost-ack shape -- and (i) can never supply them because
    //        it is keyed off `fills`. It mirrors Phase E's own
    //        three conjuncts exactly, so the two cannot drift: a lost terminal, a
    //        `None`-ref adapter, and at least one expiry still unsettled. The
    //        expiry conjunct matters HERE too and not only for classification:
    //        `resolve_declared_legs` for a past 0DTE expiry returns `Err`
    //        permanently (the empty filtered instrument list is memoized), so
    //        without it every pass would burn a chain + instruments round trip
    //        on an intent that can never resolve, forever.
    // Over-resolving is harmless (unused data); a resolution `Err` or any
    // ambiguity leaves the intent ABSENT from the map -> the pre-pass keeps
    // today's fail-closed branch (the "fail-closed remains the fallback"
    // pin), and Phase E treats an absent resolution as unprovable ownership and
    // refuses to file any leg out of scope while one is outstanding.
    let mut leg_resolution: BTreeMap<uuid::Uuid, BTreeMap<String, crate::reconcile::LegRef>> =
        BTreeMap::new();
    if let Some(resolver) = resolver {
        // Per-intent deduped fills + terminal presence (mirrors the pre-pass
        // fold; a drift here only changes WHICH intents get resolved, never
        // the classification -- absent stays fail-closed).
        let mut intents_by_id: BTreeMap<uuid::Uuid, &taji_brokerage::intent::OrderIntent> =
            BTreeMap::new();
        let mut fills: BTreeMap<uuid::Uuid, BTreeMap<String, Decimal>> = BTreeMap::new();
        let mut terminal: std::collections::BTreeSet<uuid::Uuid> = Default::default();
        let mut venue_settled: std::collections::BTreeSet<uuid::Uuid> = Default::default();
        let mut reconciler_lost: std::collections::BTreeSet<uuid::Uuid> = Default::default();
        let mut seen_exec: std::collections::BTreeSet<(String, String)> = Default::default();
        for e in &local {
            match &e.kind {
                EventKind::IntentReceived { intent } => {
                    intents_by_id.insert(intent.intent_id, intent);
                }
                EventKind::LegFilled {
                    intent_id,
                    broker,
                    instrument_id,
                    quantity,
                    execution_id,
                    ..
                } if seen_exec.insert((broker.clone(), execution_id.clone())) => {
                    *fills
                        .entry(*intent_id)
                        .or_default()
                        .entry(instrument_id.clone())
                        .or_default() += *quantity;
                }
                EventKind::OrderTerminated {
                    intent_id,
                    terminal_source,
                    ..
                } => {
                    terminal.insert(*intent_id);
                    // Population (ii) keys off a WIRE-BACKED terminal only, for the
                    // reason spelled out at Phase E: a `ReconcilerLostIntent`
                    // terminal is this reconciler's own admission that it could not
                    // resolve the intent, so honouring it as settled would stop
                    // resolving exactly the intents the guard exists for.
                    if matches!(terminal_source, TerminalSource::ReconcilerLostIntent) {
                        reconciler_lost.insert(*intent_id);
                    } else {
                        venue_settled.insert(*intent_id);
                    }
                }
                _ => {}
            }
        }
        // Population (i): fills + terminal present, not provably atomic.
        let mut to_resolve: BTreeSet<uuid::Uuid> = BTreeSet::new();
        for (iid, per_oid) in &fills {
            if !terminal.contains(iid) {
                continue;
            }
            let Some(intent) = intents_by_id.get(iid) else {
                continue;
            };
            let Some((legs, qty)) = option_spread(&intent.kind) else {
                continue;
            };
            let provably_atomic = legs.iter().all(|l| l.ratio == 1)
                && per_oid.len() == legs.len()
                && per_oid.values().all(|v| v == qty);
            if provably_atomic {
                continue; // pre-pass never scrutinizes it
            }
            to_resolve.insert(*iid);
        }
        // Population (ii): reconciler-lost, no-ref, not-yet-settled multi-leg
        // intents -- the SAME three conjuncts Phase E applies (see its comment
        // for why each one is there). Kept in lockstep deliberately: resolving a
        // superset would be harmless but would keep making the doomed REST call,
        // and resolving a subset would silently push Phase E onto its
        // unprovable-ownership fallback.
        for (iid, intent) in &intents_by_id {
            let Some((legs, _)) = option_spread(&intent.kind) else {
                continue;
            };
            if venue_settled.contains(iid) || !reconciler_lost.contains(iid) {
                continue;
            }
            if expected_refs.get(iid).is_none_or(Option::is_some) {
                continue;
            }
            let all_settled = !legs.is_empty()
                && legs.iter().all(|l| {
                    expiry_of(&l.instrument).is_some_and(|expiry| {
                        settlement_windows
                            .get(&expiry)
                            .is_some_and(|w| now >= w.deadline_ts)
                    })
                });
            if !all_settled {
                to_resolve.insert(*iid);
            }
        }
        for iid in &to_resolve {
            let Some(intent) = intents_by_id.get(iid) else {
                continue;
            };
            let Some((legs, _)) = option_spread(&intent.kind) else {
                continue;
            };
            let Some(Instrument::Option {
                root: underlying,
                expiry,
                ..
            }) = legs.first().map(|l| &l.instrument)
            else {
                continue;
            };
            let expiry = *expiry;
            if !legs
                .iter()
                .all(|l| expiry_of(&l.instrument) == Some(expiry))
            {
                continue; // mixed-expiry: outside the single-expiry seam -> fail-closed
            }
            match resolver
                .resolve_declared_legs(token, underlying, expiry, legs)
                .await
            {
                Ok(map) => {
                    // Invert LegRef -> option_id into option_id -> LegRef; an
                    // option_id claimed by TWO declared legs is ambiguity ->
                    // leave the intent unresolved (fail-closed).
                    let mut inverted: BTreeMap<String, crate::reconcile::LegRef> = BTreeMap::new();
                    let mut ambiguous = false;
                    for (leg_ref, option_id) in map {
                        if inverted.insert(option_id, leg_ref).is_some() {
                            ambiguous = true;
                        }
                    }
                    if ambiguous {
                        tracing::warn!(
                            target: "stadium_reconcile",
                            intent = %iid,
                            "leg resolution maps one option_id to multiple declared legs -- ignoring (fail-closed)"
                        );
                    } else {
                        leg_resolution.insert(*iid, inverted);
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        target: "stadium_reconcile",
                        intent = %iid,
                        error = %e,
                        "declared-leg resolution failed -- pre-pass stays fail-closed for this intent"
                    );
                }
            }
        }
    }
    let replacements: BTreeMap<String, String> = broker_orders
        .iter()
        .filter_map(|bo| {
            let old = ops.replaced_order_of(bo.ref_id.as_deref()?)?;
            Some((bo.order_id.clone(), old))
        })
        .collect();
    let mut positions = broker_positions.clone();
    let mut set_aside: Vec<SetAside> = Vec::new();
    let mut open_aside: BTreeMap<String, OpenBreak> = BTreeMap::new();
    let res = loop {
        let res = run_with_replacements(
            account,
            &local,
            broker_orders,
            &positions,
            &expected_refs,
            // The venue broker enters the pure run() as DATA (the
            // expected_refs pattern); this is an existing `ops` read in the IO
            // wrapper, not a new capability.
            ops.broker_id(),
            &settlement_windows,
            &leg_resolution,
            &replacements,
            fill_source,
            lowered,
            now,
        );
        let PassFindings::Reserved {
            reason,
            per_leg,
            intent: Some(intent),
        } = res.findings
        else {
            break res;
        };
        let aside = Aside::of(&local, intent);
        local.retain(|e| !aside.holds(e));
        positions.retain(|p| !aside.names(&p.instrument_id));
        let (theirs, rest) = open.into_iter().partition(|(key, _)| aside.names(key));
        open_aside.extend::<BTreeMap<_, _>>(theirs);
        open = rest;
        set_aside.push(SetAside {
            reason,
            symbols: aside.symbols,
            per_leg,
        });
    };
    *lowered = res.lowered;
    if !res.synthetic_events.is_empty() {
        let outcomes = journal
            .append_money_reporting(&res.synthetic_events)
            .await?;
        // A same-state dedupe hit (a terminal already journaled
        // by another writer) is the benign absorbed race -- silent. A
        // DIFFERENT-state hit is a protocol contradiction: the second terminal
        // was never journaled; halt + page, per contradicted event.
        crate::halt::escalate_terminal_contradictions(halt, &res.synthetic_events, &outcomes).await;
    }
    let (transitions, mut open, sum_breaches) = match &res.findings {
        PassFindings::Compared {
            sightings,
            balances,
            ..
        } => {
            let policies = declared_policies(&local);
            let adoptable = adoptable_keys(&local, account);
            let splits = match splits {
                Some(source) => {
                    splits_asked(source, &local, &open, sightings, &adoptable, now).await
                }
                None => BTreeMap::new(),
            };
            let t = transitions(
                account, &open, sightings, now, &policies, &adoptable, &positions, &splits,
            );
            // One batch, one transaction: an adopt's Confirmed, ledger row and Resolved land
            // together or not at all. The adopted lost-intent terminal rides this plain append:
            // Phase A wrote the same row through the same path earlier, and nothing else writes
            // a `terminal-intent:` key for it to contradict.
            if !t.is_empty() {
                let unplaced = unplaced(&local, &expected_refs, ops.lists_every_placed_ref());
                journal
                    .append_money(&to_events(account, now, &t, ops.broker_id(), &unplaced))
                    .await?;
            }
            let after = apply(&open, &t, now);
            let sum_breaches = sum_check(balances, &after, &t);
            for b in &sum_breaches {
                tracing::error!(
                    target: "stadium_reconcile",
                    account,
                    instrument = %b.instrument,
                    ours = %b.ours,
                    credit = %b.credit,
                    adopted = %b.adopted,
                    error = %b.error,
                    broker = %b.broker,
                    break_id = ?b.break_id,
                    "sum invariant breached: book + credit + adopted + error != venue"
                );
            }
            let suppressed: Vec<&str> = balances
                .iter()
                .filter(|(_, b)| b.suppressed)
                .map(|(k, _)| k.as_str())
                .collect();
            if !suppressed.is_empty() {
                tracing::info!(
                    target: "stadium_reconcile",
                    account,
                    legs = %suppressed.join(", "),
                    "sum invariant: settlement-suppressed legs not checked"
                );
            }
            (t, after, sum_breaches)
        }
        // Nothing was compared: the open breaks stand.
        PassFindings::Reserved { .. } => (Vec::new(), open, Vec::new()),
    };
    open.extend(open_aside);
    Ok(PassReport {
        findings: res.findings,
        set_aside,
        transitions,
        open,
        sum_breaches,
        positions: broker_positions,
    })
}

/// `leg`'s row of the venue's listing when it lists exactly one: one row's figures are not the
/// basis of a net summed across several.
#[must_use]
pub fn listed_row<'a>(
    listed: &'a [InstrumentPosition],
    leg: &str,
) -> Option<&'a InstrumentPosition> {
    let mut rows = listed.iter().filter(|p| p.instrument_id == leg);
    match (rows.next(), rows.next()) {
        (Some(p), None) => Some(p),
        _ => None,
    }
}

/// Leg id -> the typed key an adopt offsets: only a leg with exactly one nonzero filled key.
#[must_use]
pub fn adoptable_keys(
    events: &[Event],
    account: &str,
) -> BTreeMap<String, taji_brokerage::intent::Instrument> {
    let mut keys: BTreeMap<String, Vec<taji_brokerage::intent::Instrument>> = BTreeMap::new();
    for p in Projections::from_events(events).positions(account) {
        keys.entry(p.instrument.id())
            .or_default()
            .push(p.instrument);
    }
    keys.into_iter()
        .filter_map(|(id, mut ks)| (ks.len() == 1).then(|| (id, ks.remove(0))))
        .collect()
}

/// An option spread's legs and qty: the multi-leg shape the pre-pass and the
/// declared-leg resolution read.
fn option_spread(kind: &OrderKind) -> Option<(&[Leg], &Decimal)> {
    match kind {
        OrderKind::Spread { legs, qty, .. } if kind.class() == InstrumentClass::Option => {
            Some((legs, qty))
        }
        _ => None,
    }
}

/// Each filled instrument id -> its declared leg's ratio, when every fill names
/// a distinct declared leg by [`canonical_id`]; `None` when one names none.
fn declared_ratios(
    legs: &[Leg],
    per_oid: &BTreeMap<&str, Decimal>,
) -> Option<BTreeMap<String, u32>> {
    let declared: BTreeMap<String, u32> =
        legs.iter().map(|l| (l.instrument.id(), l.ratio)).collect();
    let named: BTreeSet<String> = per_oid.keys().map(|oid| canonical_id(oid)).collect();
    if declared.len() != legs.len() || named.len() != per_oid.len() {
        return None;
    }
    per_oid
        .keys()
        .map(|oid| Some(((*oid).to_string(), *declared.get(&canonical_id(oid))?)))
        .collect()
}

/// A spread's declared ratios, each keyed by the id its fills land under (the one
/// [`canonical_id`] spells as the leg's), else the leg's own id; a fill no leg
/// spells stays out, so the fold reads it `UnknownLeg`. Any other order is one
/// instrument at ratio 1, under whatever id the venue fills it. The read model's
/// fold keys its ratios the same way.
fn leg_ratios(kind: &OrderKind, kinds: &[EventKind]) -> BTreeMap<String, u32> {
    let filled: BTreeSet<&str> = kinds
        .iter()
        .filter_map(|k| match k {
            EventKind::LegFilled { instrument_id, .. } => Some(instrument_id.as_str()),
            _ => None,
        })
        .collect();
    let OrderKind::Spread { legs, .. } = kind else {
        return filled.into_iter().map(|id| (id.to_string(), 1)).collect();
    };
    legs.iter()
        .map(|leg| {
            let id = leg.instrument.id();
            let key = filled
                .iter()
                .find(|f| canonical_id(f) == id)
                .map_or(id, |f| (*f).to_string());
            (key, leg.ratio)
        })
        .collect()
}

fn expiry_of(instrument: &Instrument) -> Option<jiff::civil::Date> {
    match instrument {
        Instrument::Option { expiry, .. } => Some(*expiry),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::EventId;
    use taji_brokerage::execution::{Execution, LegState};

    fn now() -> jiff::Timestamp {
        "2026-07-06T14:40:00Z".parse().unwrap()
    }

    /// The pass's sightings as `leg -> (kind, expected, actual)`; panics on `Reserved`.
    fn sighted(f: &PassFindings) -> BTreeMap<String, (DiscrepancyKind, Decimal, Decimal)> {
        match f {
            PassFindings::Compared { sightings, .. } => sightings
                .iter()
                .map(|(d, _)| (d.instrument.clone(), (d.kind, d.expected, d.actual)))
                .collect(),
            PassFindings::Reserved { reason, .. } => {
                panic!("expected Compared, got Reserved: {reason}")
            }
        }
    }

    /// Compared, and nothing disagreed.
    fn clean(f: &PassFindings) -> bool {
        matches!(f, PassFindings::Compared { sightings, .. } if sightings.is_empty())
    }

    /// The one kind every sighting carries, `None` if there are none or they differ.
    fn only_kind(f: &PassFindings) -> Option<DiscrepancyKind> {
        let kinds: BTreeSet<DiscrepancyKind> = sighted(f).values().map(|v| v.0).collect();
        (kinds.len() == 1).then(|| *kinds.first().unwrap())
    }

    fn reserved_reason(f: &PassFindings) -> &str {
        match f {
            PassFindings::Reserved { reason, .. } => reason,
            other => panic!("expected Reserved, got {other:?}"),
        }
    }

    fn ev(id: i64, kind: EventKind) -> Event {
        Event {
            id: EventId(id),
            stream_id: "5RH00000".into(),
            ts: "2026-07-06T14:30:00Z".parse().unwrap(),
            committed_at: "2026-07-06T14:30:00Z".parse().unwrap(),
            kind,
        }
    }

    fn acked(iid: uuid::Uuid, order_id: &str) -> EventKind {
        EventKind::OrderAcked {
            native_id: None,
            intent_id: iid,
            broker: "third".into(),
            order_id: order_id.into(),
        }
    }

    fn snapshot(
        order_id: &str,
        ref_id: Option<&str>,
        state: &str,
        legs: Vec<LegState>,
    ) -> OrderSnapshot {
        OrderSnapshot {
            native_id: None,
            order_id: order_id.into(),
            ref_id: ref_id.map(Into::into),
            state: state.into(),
            cancelable: false,
            legs,
            asked: None,
            why: None,
        }
    }

    fn leg_state(instrument_id: &str, side: Side, exec_id: &str, qty: Decimal) -> LegState {
        LegState {
            instrument_id: instrument_id.into(),
            side,
            executions: vec![Execution {
                corrects: None,
                price: Decimal::new(2100000, 2),
                quantity: qty,
                timestamp: "2026-07-06T14:31:00Z".into(),
                fee: None,
                fee_in_kind: None,
                execution_id: Some(exec_id.into()),
            }],
            role: None,
            order_id: None,
            state: None,
            tranche: None,
            price: None,
            filled: None,
            limit: None,
        }
    }

    fn leg_pos(instrument_id: &str, qty: i64) -> InstrumentPosition {
        InstrumentPosition {
            instrument_id: instrument_id.into(),
            side_quantity: Decimal::new(qty, 0),
            avg_entry_price: None,
            current_price: None,
        }
    }

    /// A leg carrying NO executions.
    ///
    /// No shipping adapter reports this for a terminal partial (each carries the
    /// executions that traded). The SHAPE still has to be handled: an adapter that reports a
    /// terminal we cannot quantify must still fail closed, and
    /// `a_venue_terminal_partial_with_no_executions_still_halts` is that pin.
    fn leg_state_no_execs(instrument_id: &str, side: Side) -> LegState {
        LegState {
            instrument_id: instrument_id.into(),
            side,
            executions: vec![],
            role: None,
            order_id: None,
            state: None,
            tranche: None,
            price: None,
            filled: None,
            limit: None,
        }
    }

    /// A venue-terminal
    /// partial whose snapshot carries NO executions must still reach a HALT,
    /// never a clean pass that files the leg as somebody else's.
    ///
    /// The venue fills 2 of 4 MNQ and
    /// cancels the rest; the order is terminal at the venue, and the adapter
    /// reports it with EMPTY per-leg executions. Our `order_status` call errored,
    /// so NOTHING is journaled: local history is one `OrderAcked` and no
    /// `LegFilled`.
    ///
    /// **No shipping adapter produces this shape** -- each carries the
    /// executions -- and the happy path is pinned separately by
    /// `a_terminal_partial_with_executions_journals_the_fills_and_reconciles_clean`.
    /// This test keeps the FAIL-CLOSED half: a terminal we cannot quantify is
    /// still a halt, so a future adapter that reports one does not silently file
    /// two real contracts as another actor's.
    ///
    /// Every other net misses it, which is why Phase E arm (a) has to catch it:
    /// - the Phase B/C patch synthesizes the TERMINAL (the state maps now) but no
    ///   `LegFilled`, because the snapshot carries no executions to journal;
    /// - Phase D's per-leg loop iterates `expected`, which is built from
    ///   `LegFilled` and is EMPTY, so a leg with no journaled fill is never
    ///   compared;
    /// - Phase E arm (b) is for a RECONCILER-lost intent; this intent was acked.
    ///
    /// MUTATION-TESTED: deleting
    /// `"terminal_partial" => Some(TerminalState::PartiallyFilled)` from
    /// `map_broker_terminal` makes this test fail with a clean pass with
    /// `out_of_scope: [OutOfScopePosition { instrument_id: "MNQZ26", broker_qty: 2 }]`
    /// -- two real contracts on the book, our own, filed as another actor's, on
    /// an arm no host driver halts on.
    /// A replacement is tied to its intent by the PATCH
    /// answer alone; lost, the new order was foreign for good. The venue names
    /// the order it replaced in its coid (`taji-r-<old id>`), so the pass
    /// journals the `OrderReplaced` the answer would have.
    #[test]
    fn a_listed_replacement_of_ours_is_journaled_replaced() {
        let x = taji_brokerage::ids::mint("intent");
        let local = vec![ev(1, acked(x, "old"))];
        let mut new = snapshot("new", Some("taji-r-old"), "new", vec![]);
        new.asked = Some(taji_brokerage::execution::Asked {
            symbol: "AMD".into(),
            side: Side::Buy,
            qty: Decimal::ONE,
            limit: Some(Decimal::new(19800, 2)),
            stop: None,
            tif: None,
            group: Vec::new(),
            algo: None,
            volatility: None,
            effect: None,
            legs: Vec::new(),
            net: None,
            fixed: None,
        });
        let broker = vec![
            snapshot("old", Some(&x.to_string()), "replaced", vec![]),
            new,
            snapshot("stray", Some("taji-r-unknown"), "new", vec![]),
        ];
        let replacements = BTreeMap::from([
            ("new".to_string(), "old".to_string()),
            ("stray".to_string(), "unknown".to_string()),
        ]);
        let expected_refs = BTreeMap::from([(x, Some(x.to_string()))]);
        let pass = |local: &[Event]| {
            run_with_replacements(
                "5RH00000",
                local,
                &broker,
                &[],
                &expected_refs,
                "first",
                &BTreeMap::new(),
                &BTreeMap::new(),
                &replacements,
                FillSource::ReconcilerDiscovery,
                &Lowered::new(),
                now(),
            )
        };

        let res = pass(&local);
        let replaced: Vec<&EventKind> = res
            .synthetic_events
            .iter()
            .map(|e| &e.kind)
            .filter(|k| matches!(k, EventKind::OrderReplaced { .. }))
            .collect();
        assert_eq!(
            replaced,
            [&EventKind::OrderReplaced {
                intent_id: x,
                old_order_id: "old".into(),
                new_order_id: "new".into(),
                new_ref: Some("taji-r-old".into()),
                basis: 0,
                limit_price: Some(Decimal::new(19800, 2)),
                stop_price: None,
                broker: RECONCILER_BROKER.into(),
            }]
        );
        assert!(
            matches!(res.findings, PassFindings::Compared { .. }),
            "the replacement's own ref is no forgery"
        );

        let mut journaled = local.clone();
        journaled.push(ev(2, (*replaced[0]).clone()));
        let again = pass(&journaled);
        assert!(
            !again
                .synthetic_events
                .iter()
                .any(|e| matches!(e.kind, EventKind::OrderReplaced { .. })),
            "{:?}",
            again.synthetic_events
        );
    }

    #[test]
    fn a_venue_terminal_partial_with_no_executions_still_halts() {
        let x = taji_brokerage::ids::mint("intent");
        // Local history: the ack, and nothing else. `order_status` errored.
        let local = vec![ev(1, acked(x, "O"))];
        let broker = vec![snapshot(
            "O",
            Some(&x.to_string()), // ref echoes OUR intent -- not a forgery
            "terminal_partial",
            vec![leg_state_no_execs("MNQZ26", Side::Buy)],
        )];
        // The venue holds the 2 contracts that DID trade.
        let positions = vec![leg_pos("MNQZ26", 2)];
        let expected_refs = BTreeMap::from([(x, Some(x.to_string()))]);

        let res = run(
            "5RH00000",
            &local,
            &broker,
            &positions,
            &expected_refs,
            "second",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );

        assert_eq!(
            sighted(&res.findings),
            BTreeMap::from([(
                "MNQZ26".to_string(),
                (
                    DiscrepancyKind::UnconfirmedQuantity,
                    Decimal::ZERO,
                    Decimal::new(2, 0)
                )
            )]),
            "a venue-terminal partial with no journaled fill must be sighted unconfirmed"
        );
        // The TERMINAL is journaled -- it is a true statement about the venue
        // ("done, and it executed some of this") and it claims no quantity. NO
        // `LegFilled` is: there are no executions in the snapshot to journal, and
        // synthesizing one would invent a quantity nobody reported. The halt is
        // the remedy for the quantity, not the terminal.
        assert_eq!(res.synthetic_events.len(), 1, "{:?}", res.synthetic_events);
        assert!(
            matches!(
                &res.synthetic_events[0].kind,
                EventKind::OrderTerminated {
                    state: TerminalState::PartiallyFilled,
                    terminal_source: TerminalSource::ReconcilerCorrection,
                    ..
                }
            ),
            "{:?}",
            res.synthetic_events[0].kind
        );
    }

    /// A leg carrying ONE aggregate execution, priced -- the shape
    /// a cumulative adapter's equity-leg builder synthesizes for any
    /// order with `filled_qty > 0` (`execution_id = order.id`, since the venue
    /// reports no per-execution id).
    fn leg_state_priced(
        instrument_id: &str,
        side: Side,
        exec_id: &str,
        qty: Decimal,
        price: Decimal,
    ) -> LegState {
        LegState {
            instrument_id: instrument_id.into(),
            side,
            executions: vec![Execution {
                corrects: None,
                price,
                quantity: qty,
                timestamp: "2026-08-27T19:59:58Z".into(),
                fee: None,
                fee_in_kind: None,
                execution_id: Some(exec_id.into()),
            }],
            role: None,
            order_id: None,
            state: None,
            tranche: None,
            price: None,
            filled: None,
            limit: None,
        }
    }

    /// A discovered execution keeps the fee the venue reported on it.
    #[test]
    fn a_discovered_fill_keeps_its_fee() {
        let x = taji_brokerage::ids::mint("intent");
        let local = vec![ev(1, acked(x, "order-a1"))];
        let mut leg = leg_state("NTAP", Side::Buy, "order-a1", Decimal::new(20, 0));
        leg.executions[0].fee = Some(Decimal::new(100, 2));
        let broker = vec![snapshot(
            "order-a1",
            Some(&x.to_string()),
            "filled",
            vec![leg],
        )];
        let res = run(
            "5RH00000",
            &local,
            &broker,
            &[leg_pos("NTAP", 20)],
            &BTreeMap::from([(x, Some(x.to_string()))]),
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        let fees: Vec<_> = res
            .synthetic_events
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::LegFilled { fee, .. } => Some(*fee),
                _ => None,
            })
            .collect();
        assert_eq!(fees, [Some(Decimal::new(100, 2))]);
    }

    #[test]
    fn a_terminal_partial_with_executions_journals_the_fills_and_reconciles_clean() {
        let x = taji_brokerage::ids::mint("intent");
        let local = vec![ev(1, acked(x, "order-a1"))];
        let broker = vec![snapshot(
            "order-a1",
            Some(&x.to_string()),
            "terminal_partial",
            vec![leg_state_priced(
                "NTAP",
                Side::Buy,
                "order-a1",
                Decimal::new(20, 0),
                Decimal::new(19062, 2),
            )],
        )];
        let positions = vec![leg_pos("NTAP", 20)];
        let expected_refs = BTreeMap::from([(x, Some(x.to_string()))]);

        let res = run(
            "5RH00000",
            &local,
            &broker,
            &positions,
            &expected_refs,
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );

        assert_eq!(res.synthetic_events.len(), 2, "{:?}", res.synthetic_events);
        match &res.synthetic_events[0].kind {
            EventKind::LegFilled {
                broker,
                instrument_id,
                quantity,
                price,
                execution_id,
                fill_source,
                ..
            } => {
                assert_eq!(broker, "first", "the VENUE broker, not 'reconciler'");
                assert_eq!(instrument_id, "NTAP");
                assert_eq!(*quantity, Decimal::new(20, 0), "20 of the 25 ordered");
                assert_eq!(*price, Decimal::new(19062, 2));
                assert_eq!(execution_id, "order-a1");
                assert_eq!(*fill_source, FillSource::ReconcilerDiscovery);
            }
            other => panic!("the executed 20 shares must be journaled: {other:?}"),
        }
        assert!(
            matches!(
                &res.synthetic_events[1].kind,
                EventKind::OrderTerminated {
                    state: TerminalState::PartiallyFilled,
                    terminal_source: TerminalSource::ReconcilerCorrection,
                    ..
                }
            ),
            "the terminal must say PARTIALLY filled, not Expired: {:?}",
            res.synthetic_events[1].kind
        );
        // The first pass halts NOTHING on its own account either -- the leg is
        // named by our order and its quantity is now journaled, so Phase E has
        // nothing unconfirmed.
        assert!(clean(&res.findings), "{:?}", res.findings);

        // The SECOND pass: the synthesized events are now local history (the
        // commit-then-reread path `reconcile_pass` runs), the venue still holds
        // 20 shares, and the order is `locally_terminated` so B/C skips it.
        let mut local2 = local.clone();
        for (n, e) in res.synthetic_events.iter().enumerate() {
            local2.push(ev(2 + n as i64, e.kind.clone()));
        }
        let res2 = run(
            "5RH00000",
            &local2,
            &broker,
            &positions,
            &expected_refs,
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        assert!(
            res2.synthetic_events.is_empty(),
            "a locally-terminated order is never re-patched: {:?}",
            res2.synthetic_events
        );
        assert!(
            clean(&res2.findings),
            "the ledger now agrees with the venue -- this is the halt that does NOT \\
             happen: {:?}",
            res2.findings
        );
    }

    /// The guard was never about partials. `Canceled` and `Rejected` terminals
    /// can carry executions too -- a cancel racing a fill is the ordinary way it
    /// happens, and the CLS after-hours sweep's own cancel leg will produce that
    /// shape by design -- and their executions are journaled
    /// for exactly the same reason as a partial's. Pinned per state.
    #[test]
    fn every_terminal_state_journals_the_executions_it_carries() {
        for (wire, want) in [
            ("canceled", TerminalState::Canceled),
            ("rejected", TerminalState::Rejected),
            ("filled", TerminalState::Filled),
            ("expired", TerminalState::Expired),
            ("terminal_partial", TerminalState::PartiallyFilled),
        ] {
            let x = taji_brokerage::ids::mint("intent");
            let local = vec![ev(1, acked(x, "O"))];
            let broker = vec![snapshot(
                "O",
                Some(&x.to_string()),
                wire,
                vec![leg_state("MNQZ26", Side::Buy, "e-1", Decimal::new(2, 0))],
            )];
            let res = run(
                "5RH00000",
                &local,
                &broker,
                &[leg_pos("MNQZ26", 2)],
                &BTreeMap::from([(x, Some(x.to_string()))]),
                "second",
                &BTreeMap::new(),
                &BTreeMap::new(),
                now(),
            );
            assert_eq!(
                res.synthetic_events.len(),
                2,
                "{wire}: {:?}",
                res.synthetic_events
            );
            assert!(
                matches!(&res.synthetic_events[0].kind, EventKind::LegFilled { quantity, .. }
                    if *quantity == Decimal::new(2, 0)),
                "{wire}: the executions the venue reported must be journaled: {:?}",
                res.synthetic_events[0].kind
            );
            assert!(
                matches!(&res.synthetic_events[1].kind,
                    EventKind::OrderTerminated { state, .. } if *state == want),
                "{wire}: {:?}",
                res.synthetic_events[1].kind
            );
        }
    }

    /// The unchanged half, pinned: tonight's DELL. A zero-fill expiry carries no
    /// executions, so the de-gated loop synthesizes no `LegFilled` -- only the
    /// `Expired` terminal, exactly as before. If this drifts, the fix has started
    /// manufacturing fills out of ordinary expiries.
    #[test]
    fn a_zero_fill_expiry_synthesizes_the_terminal_and_no_fill() {
        let x = taji_brokerage::ids::mint("intent");
        let local = vec![ev(1, acked(x, "order-a2"))];
        let broker = vec![snapshot(
            "order-a2",
            Some(&x.to_string()),
            "expired",
            vec![leg_state_no_execs("DELL", Side::Buy)],
        )];
        let res = run(
            "5RH00000",
            &local,
            &broker,
            &[],
            &BTreeMap::from([(x, Some(x.to_string()))]),
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        assert_eq!(res.synthetic_events.len(), 1, "{:?}", res.synthetic_events);
        assert!(matches!(
            &res.synthetic_events[0].kind,
            EventKind::OrderTerminated {
                state: TerminalState::Expired,
                ..
            }
        ));
        assert!(clean(&res.findings), "{:?}", res.findings);
    }

    /// An execution an earlier pass already journaled IS re-synthesized by the
    /// de-gated loop, and must collide with the row on file: same
    /// `execution_id`, same VENUE broker tag, so the journal's
    /// `(broker, execution_id)` key absorbs it and the position is counted once.
    /// An id-based skip would be wrong here -- it cannot tell a re-delivery from
    /// a GROWN cumulative under the same id, and would drop the remainder of
    /// every partially-then-fully filled order.
    #[test]
    fn an_already_journaled_execution_is_resynthesized_under_a_colliding_key() {
        let x = taji_brokerage::ids::mint("intent");
        let local = vec![
            ev(1, acked(x, "O")),
            ev(
                2,
                EventKind::LegFilled {
                    intent_id: x,
                    broker: "first".into(),
                    order_id: "O".into(),
                    instrument_id: "NTAP".into(),
                    side: Side::Buy,
                    price: Decimal::new(19062, 2),
                    quantity: Decimal::new(20, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "order-a1".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        ];
        let broker = vec![snapshot(
            "O",
            Some(&x.to_string()),
            "terminal_partial",
            vec![leg_state_priced(
                "NTAP",
                Side::Buy,
                "order-a1",
                Decimal::new(20, 0),
                Decimal::new(19062, 2),
            )],
        )];
        let res = run(
            "5RH00000",
            &local,
            &broker,
            &[leg_pos("NTAP", 20)],
            &BTreeMap::from([(x, Some(x.to_string()))]),
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        assert_eq!(res.synthetic_events.len(), 2, "{:?}", res.synthetic_events);
        assert!(
            matches!(
                &res.synthetic_events[0].kind,
                EventKind::LegFilled { broker, execution_id, quantity, .. }
                    if broker == "first"
                        && execution_id == "order-a1"
                        && *quantity == Decimal::new(20, 0)
            ),
            "the re-synthesis must carry the venue broker and the venue's id, so the journal \
             dedupes it against the earlier row: {:?}",
            res.synthetic_events[0].kind
        );
        assert!(matches!(
            &res.synthetic_events[1].kind,
            EventKind::OrderTerminated {
                state: TerminalState::PartiallyFilled,
                ..
            }
        ));
        assert!(
            clean(&res.findings),
            "the credit is by quantity: venue cumulative 20 == 20 on file, nothing owed"
        );
    }

    /// The other half of the predicate, so the widening cannot quietly become "anything
    /// unrecognized is done". A genuinely WORKING order with an un-journaled venue partial
    /// must still NOT halt -- that is what the conjunct is for (a closing-auction basket is
    /// the worst case).
    ///
    /// `"confirmed"` is what `SimBroker`'s `orders_since` equity projection reports for a
    /// pre-cross auction order (`equity_status_for` in `src/sim.rs`).
    ///
    /// The outcome is the CLEAN one carrying the leg as out-of-scope, which the driver's match
    /// arm explicitly does not halt on. The leg reads as another actor's
    /// for the pass or two before the venue reports the executions and the fill patch journals them,
    /// which is the convergence chosen over halting on first
    /// occurrence. Asserting the exact variant AND the leg it carries
    /// (rather than "did not halt") is what makes a future widening of `venue_is_done` show up
    /// as a failure in THIS test rather than only in a live session.
    #[test]
    fn a_working_order_with_an_unjournaled_partial_still_does_not_halt() {
        let x = taji_brokerage::ids::mint("intent");
        let local = vec![ev(1, acked(x, "O"))];
        let broker = vec![snapshot(
            "O",
            Some(&x.to_string()),
            "confirmed",
            vec![leg_state_no_execs("MNQZ26", Side::Buy)],
        )];
        let positions = vec![leg_pos("MNQZ26", 2)];
        let expected_refs = BTreeMap::from([(x, Some(x.to_string()))]);

        let res = run(
            "5RH00000",
            &local,
            &broker,
            &positions,
            &expected_refs,
            "second",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        match &res.findings {
            // The leg lands OUT OF SCOPE: non-halting, same leg id, with
            // observables (boot print, delta warn, one journal row on change).
            // A working order's un-journaled partial must not reach a halting
            // outcome.
            PassFindings::Compared {
                sightings,
                out_of_scope,
                ..
            } if sightings.is_empty() => {
                assert_eq!(
                    out_of_scope,
                    &vec![OutOfScopePosition {
                        instrument_id: "MNQZ26".to_string(),
                        broker_qty: Decimal::new(2, 0),
                        avg_entry_price: None,
                        current_price: None,
                        unconfirmed: false,
                    }]
                );
            }
            other => panic!(
                "a still-working order's un-journaled partial is the fill path doing its \
                 job, not a hole -- it must not reach a halting outcome: {other:?}"
            ),
        }
    }

    /// The MRNA opening-auction shape, shared by the five tests below.
    ///
    /// We HOLD 2 MRNA: buy order `B` (intent `y`) filled 2 and is locally
    /// terminated, so `expected["MRNA"] == +2`. The overnight opening-auction SELL order
    /// `O` (intent `x`) is acked for 2 and is what each test varies -- its venue
    /// state, its executions, and what the venue says the account holds.
    fn mrna_held_two(x: uuid::Uuid, y: uuid::Uuid) -> Vec<Event> {
        vec![
            ev(1, acked(y, "B")),
            ev(
                2,
                EventKind::LegFilled {
                    intent_id: y,
                    broker: "first".into(),
                    order_id: "B".into(),
                    instrument_id: "MRNA".into(),
                    side: Side::Buy,
                    price: Decimal::new(2500, 2),
                    quantity: Decimal::new(2, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "B".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            ev(
                3,
                EventKind::OrderTerminated {
                    intent_id: y,
                    order_id: "B".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "first".into(),
                    why: None,
                },
            ),
            ev(4, acked(x, "O")),
        ]
    }

    /// MRNA, PASSES 1-3.
    ///
    /// The overnight opening-auction sell of 2 crossed 1 at the auction and the order is
    /// still WORKING at the venue (`partially_filled`). Phase E arm (a) requires
    /// `venue_is_done` and correctly declines, and `expected` is folded from the
    /// journal as it stood at pass start, so without the credit the compare-set loop
    /// would see 2 against a broker position of 1 and file a `per_leg_mismatch` ->
    /// Source halt, every pass, with nothing wrong with the book. The venue's
    /// OWN order row reports the executed 1 the whole time; `unabsorbed` is what
    /// reads it on the pass that journals it.
    #[test]
    fn a_working_orders_unabsorbed_partial_on_a_held_leg_does_not_halt() {
        let x = taji_brokerage::ids::mint("intent");
        let y = taji_brokerage::ids::mint("intent");
        let local = mrna_held_two(x, y);
        let broker = vec![snapshot(
            "O",
            Some(&x.to_string()),
            "partially_filled",
            vec![leg_state_priced(
                "MRNA",
                Side::Sell,
                "O",
                Decimal::ONE,
                Decimal::new(2600, 2),
            )],
        )];
        let positions = vec![leg_pos("MRNA", 1)];
        let expected_refs = BTreeMap::from([(x, Some(x.to_string())), (y, Some(y.to_string()))]);

        let res = run(
            "5RH00000",
            &local,
            &broker,
            &positions,
            &expected_refs,
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );

        match &res.findings {
            PassFindings::Compared {
                sightings,
                out_of_scope,
                ..
            } if sightings.is_empty() => {
                assert!(
                    out_of_scope.is_empty(),
                    "MRNA is IN the compare set (we claim it) -- it is never somebody \
                     else's: {out_of_scope:?}"
                );
            }
            other => panic!(
                "our own working order's executed 1 explains 2-vs-1 to the share; that is \
                 a fill in flight, not a hole: {other:?}"
            ),
        }
        assert!(
            matches!(
                &res.synthetic_events[..],
                [NewEvent { kind: EventKind::LegFilled { execution_id, quantity, .. }, .. }]
                    if execution_id == "O" && *quantity == Decimal::ONE
            ),
            "a WORKING order's executed 1 is journaled, with no terminal: {:?}",
            res.synthetic_events
        );
    }

    /// MRNA, PASS 4. The discovery pass, and the reason the credit reads
    /// `synthetic_events` as well as the venue's working orders.
    ///
    /// The order has gone `terminal_partial`, so the fill patch synthesizes the `LegFilled`
    /// for the executed 1 THIS pass -- but `expected` is folded from
    /// `local_events` only, so the compare-set loop still sees 2 against 1 and
    /// would halt exactly as passes 1-3 would. The
    /// `discovered_fill_legs` guard does not reach it: that guard lives inside the
    /// `broker == ZERO` (human-flatten) branch and the venue holds 1, not 0.
    #[test]
    fn a_terminal_partials_discovery_pass_on_a_held_leg_does_not_halt() {
        let x = taji_brokerage::ids::mint("intent");
        let y = taji_brokerage::ids::mint("intent");
        let local = mrna_held_two(x, y);
        let broker = vec![snapshot(
            "O",
            Some(&x.to_string()),
            "terminal_partial",
            vec![leg_state_priced(
                "MRNA",
                Side::Sell,
                "O",
                Decimal::ONE,
                Decimal::new(2600, 2),
            )],
        )];
        let positions = vec![leg_pos("MRNA", 1)];
        let expected_refs = BTreeMap::from([(x, Some(x.to_string())), (y, Some(y.to_string()))]);

        let res = run(
            "5RH00000",
            &local,
            &broker,
            &positions,
            &expected_refs,
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );

        assert!(
            clean(&res.findings),
            "the executed 1 is journaled THIS pass and explains the delta: {:?}",
            res.findings
        );
        assert_eq!(res.synthetic_events.len(), 2, "{:?}", res.synthetic_events);
        match &res.synthetic_events[0].kind {
            EventKind::LegFilled {
                instrument_id,
                side,
                quantity,
                execution_id,
                fill_source,
                ..
            } => {
                assert_eq!(instrument_id, "MRNA");
                assert_eq!(*side, Side::Sell);
                assert_eq!(*quantity, Decimal::ONE);
                assert_eq!(execution_id, "O");
                assert_eq!(*fill_source, FillSource::ReconcilerDiscovery);
            }
            other => panic!("the crossed 1 must be journaled: {other:?}"),
        }
        assert!(
            matches!(
                &res.synthetic_events[1].kind,
                EventKind::OrderTerminated {
                    state: TerminalState::PartiallyFilled,
                    terminal_source: TerminalSource::ReconcilerCorrection,
                    ..
                }
            ),
            "{:?}",
            res.synthetic_events[1].kind
        );
    }

    /// The credit is a QUANTITY, not an ownership predicate: a working order of
    /// ours on the leg does not license whatever delta the venue reports. The
    /// venue's executions explain 1 share; the position is off by 1 in the other
    /// direction; the halt stands, sighted against the book the credit lands in.
    #[test]
    fn a_delta_the_venues_executions_do_not_explain_still_halts() {
        let x = taji_brokerage::ids::mint("intent");
        let y = taji_brokerage::ids::mint("intent");
        let local = mrna_held_two(x, y);
        let broker = vec![snapshot(
            "O",
            Some(&x.to_string()),
            "partially_filled",
            vec![leg_state_priced(
                "MRNA",
                Side::Sell,
                "O",
                Decimal::ONE,
                Decimal::new(2600, 2),
            )],
        )];
        // The venue holds 3 -- 2 + credit(-1) = 1, which is not 3.
        let positions = vec![leg_pos("MRNA", 3)];
        let expected_refs = BTreeMap::from([(x, Some(x.to_string())), (y, Some(y.to_string()))]);

        let res = run(
            "5RH00000",
            &local,
            &broker,
            &positions,
            &expected_refs,
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );

        assert_eq!(
            sighted(&res.findings),
            BTreeMap::from([(
                "MRNA".to_string(),
                (
                    DiscrepancyKind::QuantityExcess,
                    Decimal::ONE,
                    Decimal::new(3, 0)
                )
            )]),
            "a credit that does not explain the delta suppresses nothing: OURS + CREDIT against BROKER"
        );
    }

    /// The fail-closed direction, stated as a test: a working order the venue
    /// reports with NO executions credits nothing. There is no venue report of a
    /// fill, so there is no evidence the delta is ours, and the halt stands --
    /// which is also what keeps `a_working_order_with_an_unjournaled_partial_still_does_not_halt`'s
    /// out-of-scope leg reachable for a leg NOBODY claims.
    #[test]
    fn a_working_order_with_no_executions_credits_nothing() {
        let x = taji_brokerage::ids::mint("intent");
        let y = taji_brokerage::ids::mint("intent");
        let local = mrna_held_two(x, y);
        let broker = vec![snapshot(
            "O",
            Some(&x.to_string()),
            "partially_filled",
            vec![leg_state_no_execs("MRNA", Side::Sell)],
        )];
        let positions = vec![leg_pos("MRNA", 1)];
        let expected_refs = BTreeMap::from([(x, Some(x.to_string())), (y, Some(y.to_string()))]);

        let res = run(
            "5RH00000",
            &local,
            &broker,
            &positions,
            &expected_refs,
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );

        assert_eq!(
            sighted(&res.findings),
            BTreeMap::from([(
                "MRNA".to_string(),
                (
                    DiscrepancyKind::QuantityShort,
                    Decimal::new(2, 0),
                    Decimal::ONE
                )
            )]),
            "no reported execution is no evidence -- the sighting is the fail-closed direction"
        );
    }

    /// The anti-double-count half of population (ii), the execution dedupe's analogue for
    /// the credit: an execution an earlier pass already journaled is already inside
    /// `expected`, so crediting it again would net 2 - 1 - 1 = 0 against a broker
    /// 1 and turn a clean pass into a mismatch. Here `expected` is 1 and the plain
    /// `ours == broker` continue is what carries the pass -- the credit must be
    /// zero.
    #[test]
    fn an_execution_already_journaled_is_not_credited_twice() {
        let x = taji_brokerage::ids::mint("intent");
        let y = taji_brokerage::ids::mint("intent");
        let mut local = mrna_held_two(x, y);
        local.push(ev(
            5,
            EventKind::LegFilled {
                intent_id: x,
                broker: "first".into(),
                order_id: "O".into(),
                instrument_id: "MRNA".into(),
                side: Side::Sell,
                price: Decimal::new(2600, 2),
                quantity: Decimal::ONE,
                fee: None,
                fee_in_kind: None,
                execution_id: "O".into(),
                fill_source: FillSource::BrokerWire,
                role: None,
                tranche: None,
            },
        ));
        let broker = vec![snapshot(
            "O",
            Some(&x.to_string()),
            "partially_filled",
            vec![leg_state_priced(
                "MRNA",
                Side::Sell,
                "O",
                Decimal::ONE,
                Decimal::new(2600, 2),
            )],
        )];
        let positions = vec![leg_pos("MRNA", 1)];
        let expected_refs = BTreeMap::from([(x, Some(x.to_string())), (y, Some(y.to_string()))]);

        let res = run(
            "5RH00000",
            &local,
            &broker,
            &positions,
            &expected_refs,
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );

        assert!(
            clean(&res.findings),
            "expected is already 1 and the venue holds 1: {:?}",
            res.findings
        );
    }

    /// The value pin for the `"terminal_partial"` arm of [`map_broker_terminal`].
    ///
    /// `stadium` cannot import an adapter's constant (it deps the neutral
    /// `taji-brokerage`, not an adapter crate), so the string is
    /// duplicated -- and an unpinned duplicate guarding a money path is exactly
    /// the drift to loud-fail on. This reads each adapter's declaration
    /// and fails if any is no longer the value this map assumes. A respelling
    /// in an adapter would silently revert a terminal partial to an unrecognized
    /// state that the Phase B/C patch skips on every pass, forever.
    ///
    /// The adapters are crates in this tree, read from
    /// `CARGO_MANIFEST_DIR`, so the pin needs no external checkout.
    ///
    /// A missing file is a FAILURE, not a skip: silently passing when the pin cannot be
    /// read is the drift going unnoticed.
    #[test]
    fn the_venue_terminal_partial_string_is_still_what_the_adapter_reports() {
        let declaration = format!(
            "pub const TERMINAL_PARTIAL_STATE: &str = {:?};",
            map_broker_terminal_wire_word_for(TerminalState::PartiallyFilled)
        );
        let pin = |crate_name: &str, source: &std::path::Path| {
            let text = std::fs::read_to_string(source).unwrap_or_else(|e| {
                panic!(
                    "reading the {crate_name} adapter source at {} to pin the \
                     \"terminal_partial\" arm of map_broker_terminal: {e}. This is a \
                     crate stadium's reconcile read path consumes; if it has moved, re-verify \
                     the constant by hand rather than deleting this pin.",
                    source.display()
                )
            });
            assert!(
                text.contains(&declaration),
                "{crate_name} no longer declares `{declaration}`. \
                 stadium::reconcile::map_broker_terminal's \"terminal_partial\" arm is a \
                 DUPLICATE of that constant, and the moment the two disagree a venue-terminal \
                 partial stops being terminalized at all: the fill patch loop skips the row on \
                 every pass, its executions are never journaled, and Phase E arm (a) files the \
                 legs as FOREIGN -- re-derive it, do not relax this pin."
            );
        };

        pin(
            "taji-tradestation",
            std::path::Path::new(concat!(
                env!("TAJI_CHECKOUT"),
                "/plugins/tradestation/src/orders.rs"
            )),
        );
        pin(
            "taji-alpaca",
            std::path::Path::new(concat!(
                env!("TAJI_CHECKOUT"),
                "/plugins/alpaca/src/exec/broker.rs"
            )),
        );
        pin(
            "taji-schwab",
            std::path::Path::new(concat!(
                env!("TAJI_CHECKOUT"),
                "/plugins/schwab/src/accounts.rs"
            )),
        );
        pin(
            "taji-robinhood",
            std::path::Path::new(concat!(
                env!("TAJI_CHECKOUT"),
                "/plugins/robinhood-agentic/src/mcp/broker.rs"
            )),
        );
    }

    /// The inverse of [`map_broker_terminal`] for the ONE state the pin above
    /// checks, so the pin cannot drift from the map by transcribing the literal
    /// twice. Panics on anything else: it exists for the pin, not as an API.
    fn map_broker_terminal_wire_word_for(want: TerminalState) -> &'static str {
        for word in [
            "filled",
            "canceled",
            "cancelled",
            "rejected",
            "expired",
            "terminal_partial",
        ] {
            if map_broker_terminal(word) == Some(want) {
                return word;
            }
        }
        panic!("no wire word maps to {want:?}");
    }

    /// Fold no-op: a `CancelRequested` in an
    /// otherwise-fixed event stream changes NOTHING in `positions()`,
    /// `position_contracts()`, `open_orders()`, the `OrderLifecycle` state, or
    /// reconcile `run()` output. Byte-compared both ways: the stream WITH the
    /// cancel folds identically to the stream WITHOUT it.
    #[test]
    fn cancel_requested_is_fold_inert_across_projection_lifecycle_and_reconcile() {
        use crate::lifecycle::OrderLifecycle;
        use crate::projection::Projections;
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{
            Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
            PositionIntentEffect, Tif,
        };

        let iid = taji_brokerage::ids::mint("intent");
        let leg_ids = [
            "XSP260706P09022000",
            "XSP260706P09023000",
            "XSP260706C09016000",
            "XSP260706C09017000",
        ];
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: (0..4)
                    .map(|k| Leg {
                        instrument: Instrument::Option {
                            root: "XSP".into(),
                            expiry: jiff::civil::date(2026, 7, 6),
                            strike: Decimal::new(480 + k, 0),
                            right: if k < 2 {
                                OptionRight::Put
                            } else {
                                OptionRight::Call
                            },
                        },
                        side: if k % 2 == 0 { Side::Sell } else { Side::Buy },
                        ratio: 1,
                        effect: Some(PositionIntentEffect::Open),
                    })
                    .collect(),
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        let fill = |i: usize| EventKind::LegFilled {
            intent_id: iid,
            broker: "third".into(),
            order_id: "o-1".into(),
            instrument_id: leg_ids[i].into(),
            side: if i.is_multiple_of(2) {
                Side::Sell
            } else {
                Side::Buy
            },
            price: Decimal::new(20, 2),
            quantity: Decimal::ONE,
            fee: None,
            fee_in_kind: None,
            execution_id: format!("e-{}", leg_ids[i]),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        };
        let terminal = EventKind::OrderTerminated {
            intent_id: iid,
            order_id: "o-1".into(),
            state: TerminalState::Filled,
            terminal_source: TerminalSource::BrokerWire,
            broker: "third".into(),
            why: None,
        };
        // BASE: intent + ack + 4 fills + Filled terminal (ids skip 7).
        let base = vec![
            ev(1, EventKind::IntentReceived { intent }),
            ev(2, acked(iid, "o-1")),
            ev(3, fill(0)),
            ev(4, fill(1)),
            ev(5, fill(2)),
            ev(6, fill(3)),
            ev(8, terminal.clone()),
        ];
        // WITH_CANCEL: identical, plus a CancelRequested spliced in (id 7, before
        // the terminal) — the walk's real ordering (cancel request, then the
        // wire-confirmed terminal).
        let mut with_cancel = base.clone();
        with_cancel.insert(
            6,
            ev(
                7,
                EventKind::CancelRequested {
                    intent_id: iid,
                    order_id: "o-1".into(),
                    broker: "third".into(),
                    reason: "walk rung 3 timeout".into(),
                },
            ),
        );

        // Projection surfaces: byte-identical.
        let p_base = Projections::from_events(&base);
        let p_cancel = Projections::from_events(&with_cancel);
        assert_eq!(p_base.positions("5RH00000"), p_cancel.positions("5RH00000"));
        assert_eq!(
            p_base.position_contracts("5RH00000", "XSP"),
            p_cancel.position_contracts("5RH00000", "XSP")
        );
        assert_eq!(
            p_base.open_orders("5RH00000"),
            p_cancel.open_orders("5RH00000")
        );
        // A concrete anchor: the Filled condor held == 1, open empty (terminated).
        assert_eq!(p_cancel.position_contracts("5RH00000", "XSP"), Decimal::ONE);
        assert!(p_cancel.open_orders("5RH00000").is_empty());

        // OrderLifecycle state: byte-identical (the `_ => Ignored` arm).
        let ratios: BTreeMap<String, u32> = leg_ids.iter().map(|l| ((*l).into(), 1u32)).collect();
        let kinds_base: Vec<EventKind> = base.iter().map(|e| e.kind.clone()).collect();
        let kinds_cancel: Vec<EventKind> = with_cancel.iter().map(|e| e.kind.clone()).collect();
        assert_eq!(
            OrderLifecycle::fold(Decimal::ONE, &ratios, &kinds_base, false).state,
            OrderLifecycle::fold(Decimal::ONE, &ratios, &kinds_cancel, false).state,
        );

        // Reconcile run(): identical outcome + synthetic events (run ignores
        // CancelRequested in every phase). Same venue truth for both — a matching
        // filled order + held legs, so the pass is clean; equality is the point.
        let broker = vec![snapshot(
            "o-1",
            Some(&iid.to_string()),
            "filled",
            leg_ids
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    leg_state(
                        l,
                        if i.is_multiple_of(2) {
                            Side::Sell
                        } else {
                            Side::Buy
                        },
                        &format!("e-{l}"),
                        Decimal::ONE,
                    )
                })
                .collect(),
        )];
        let positions: Vec<InstrumentPosition> = leg_ids
            .iter()
            .enumerate()
            .map(|(i, l)| leg_pos(l, if i.is_multiple_of(2) { -1 } else { 1 }))
            .collect();
        let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);
        let r_base = run(
            "5RH00000",
            &base,
            &broker,
            &positions,
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        let r_cancel = run(
            "5RH00000",
            &with_cancel,
            &broker,
            &positions,
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        assert_eq!(
            r_base.findings, r_cancel.findings,
            "reconcile outcome unchanged"
        );
        assert_eq!(
            r_base.synthetic_events, r_cancel.synthetic_events,
            "reconcile synthesized events unchanged"
        );
    }

    /// The `ReplaceRequested` half of the fold contract, and the same property
    /// `cancel_requested_is_fold_inert_...` pins for its twin: a request row
    /// changes NOTHING. The order it names is still working exposure -- which is
    /// the fail-closed direction, and the one that matters, because the gate
    /// counts open orders and a replace-pending stop is a stop that can still
    /// execute.
    #[test]
    fn a_replace_request_is_fold_inert_and_leaves_the_order_open() {
        use crate::lifecycle::{Disposition, OrderLifecycle};
        use crate::projection::Projections;

        let iid = taji_brokerage::ids::mint("intent");
        let base = vec![
            ev(
                1,
                EventKind::IntentReceived {
                    intent: equity(iid),
                },
            ),
            ev(2, acked(iid, "o-1")),
        ];
        let mut with_request = base.clone();
        with_request.push(ev(
            3,
            EventKind::ReplaceRequested {
                intent_id: iid,
                order_id: "o-1".into(),
                leg: None,
                tranche: None,
                basis: 0,
                limit_price: None,
                stop_price: Some(Decimal::new(95, 0)),
                broker: "third".into(),
                reason: "trail_moved".into(),
            },
        ));

        let p_base = Projections::from_events(&base);
        let p_req = Projections::from_events(&with_request);
        assert_eq!(p_base.positions("5RH00000"), p_req.positions("5RH00000"));
        assert_eq!(
            p_base.open_orders("5RH00000"),
            p_req.open_orders("5RH00000")
        );
        assert!(
            p_req.open_orders("5RH00000").contains(&iid),
            "a replace-pending order still counts as working exposure"
        );

        let kinds: Vec<EventKind> = with_request.iter().map(|e| e.kind.clone()).collect();
        let mut lc = OrderLifecycle::fold(
            Decimal::ONE,
            &BTreeMap::new(),
            &base.iter().map(|e| e.kind.clone()).collect::<Vec<_>>(),
            false,
        );
        let before = lc.clone();
        assert_eq!(lc.apply(&kinds[2]), Disposition::Ignored);
        assert_eq!(lc, before, "not one field of the fold moved");

        let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);
        let venue = vec![snapshot("o-1", Some(&iid.to_string()), "new", vec![])];
        let r_base = run(
            "5RH00000",
            &base,
            &venue,
            &[],
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        let r_req = run(
            "5RH00000",
            &with_request,
            &venue,
            &[],
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        assert_eq!(r_base.findings, r_req.findings);
        assert_eq!(r_base.synthetic_events, r_req.synthetic_events);
    }

    /// The swap's continuity property, asserted the only way that means
    /// anything: over EVERY PREFIX of the stream. There must be no fold step at
    /// which the intent reads closed, because that is precisely the window in
    /// which the gate would stop counting an order that is live at the venue.
    #[test]
    fn an_order_replaced_never_closes_the_intent_at_any_prefix() {
        use crate::projection::Projections;

        let iid = taji_brokerage::ids::mint("intent");
        let stream = [
            ev(
                1,
                EventKind::IntentReceived {
                    intent: equity(iid),
                },
            ),
            ev(2, acked(iid, "o-1")),
            ev(3, replace_requested_at(iid, "o-1", 95)),
            ev(4, replaced(iid, "o-1", "o-2", Some("venue-2"), 95)),
            ev(5, replace_requested_at(iid, "o-2", 98)),
            ev(6, replaced(iid, "o-2", "o-3", Some("venue-3"), 98)),
        ];
        for n in 2..=stream.len() {
            let p = Projections::from_events(&stream[..n]);
            assert!(
                p.open_orders("5RH00000").contains(&iid),
                "the intent read CLOSED after {n} events -- a reprice must be continuous"
            );
        }
        // And the lineage the journal resolves is the last id minted.
        let kinds: Vec<EventKind> = stream.iter().map(|e| e.kind.clone()).collect();
        let current = crate::event::current_order(kinds.iter(), iid).expect("acked");
        assert_eq!(current.order_id, "o-3");
        assert_eq!(
            current.ref_expectation,
            crate::event::RefExpectation::Replaced(Some("venue-3".into()))
        );
    }

    /// The superseded-id rule, at both folds. A terminal on an order a replace
    /// retired is benign: it installs no claim, records no anomaly, and above all
    /// does not close an intent whose replacement is still working.
    #[test]
    fn a_terminal_on_a_superseded_id_is_benign_and_closes_nothing() {
        use crate::lifecycle::{Disposition, OrderLifecycle};
        use crate::projection::Projections;

        let iid = taji_brokerage::ids::mint("intent");
        let stream = vec![
            ev(
                1,
                EventKind::IntentReceived {
                    intent: equity(iid),
                },
            ),
            ev(2, acked(iid, "o-1")),
            ev(3, replaced(iid, "o-1", "o-2", Some("venue-2"), 95)),
            // The venue reports the RETIRED order canceled -- a real shape, and
            // one no writer here produces, which is why the fold must absorb it.
            ev(
                4,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "o-1".into(),
                    state: TerminalState::Canceled,
                    terminal_source: TerminalSource::ReconcilerCorrection,
                    broker: "third".into(),
                    why: None,
                },
            ),
        ];
        let p = Projections::from_events(&stream);
        assert!(
            p.open_orders("5RH00000").contains(&iid),
            "the replacement is still working, so the intent stays open"
        );

        let kinds: Vec<EventKind> = stream.iter().map(|e| e.kind.clone()).collect();
        let mut lc = OrderLifecycle::fold(Decimal::ONE, &BTreeMap::new(), &kinds[..3], false);
        assert_eq!(lc.apply(&kinds[3]), Disposition::BenignDuplicate);
        assert!(!lc.is_contradicted(), "{:?}", lc.anomalies);
        assert_eq!(lc.terminal_claim, None, "no claim installs off a dead id");
        assert!(!lc.is_terminal());

        // A terminal on the CURRENT id still terminates, so the rule is scoped to
        // the superseded set rather than blanket-ignoring terminals.
        let live = EventKind::OrderTerminated {
            intent_id: iid,
            order_id: "o-2".into(),
            state: TerminalState::Canceled,
            terminal_source: TerminalSource::BrokerWire,
            broker: "third".into(),
            why: None,
        };
        assert_eq!(lc.apply(&live), Disposition::Applied);
        assert!(lc.is_terminal());
    }

    /// Reconcile's side of the same rule. The venue reports the retired order
    /// `"replaced"` and the replacement working: neither must produce a patch,
    /// and the replacement must not read as somebody else's order.
    #[test]
    fn reconcile_ignores_a_superseded_id_and_owns_the_replacement() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ev(
                1,
                EventKind::IntentReceived {
                    intent: equity(iid),
                },
            ),
            ev(2, acked(iid, "o-1")),
            ev(3, replaced(iid, "o-1", "o-2", Some("venue-2"), 95)),
        ];
        let venue = vec![
            snapshot("o-1", Some(&iid.to_string()), "canceled", vec![]),
            snapshot("o-2", Some("venue-2"), "new", vec![]),
        ];
        let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);
        let res = run(
            "5RH00000",
            &evs,
            &venue,
            &[],
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        assert!(clean(&res.findings), "{:?}", res.findings);
        assert!(
            res.synthetic_events.is_empty(),
            "a venue report about a retired order must patch NOTHING: {:?}",
            res.synthetic_events
        );
    }

    /// A venue that modifies in place answers
    /// the replace with the same id, so the order is retired and current at
    /// once: its venue terminal closes the intent, at reconcile and at both folds.
    #[test]
    fn an_in_place_modify_retires_nothing_and_its_terminal_closes_the_intent() {
        use crate::projection::Projections;

        let iid = taji_brokerage::ids::mint("intent");
        let mut evs = vec![
            ev(
                1,
                EventKind::IntentReceived {
                    intent: equity(iid),
                },
            ),
            ev(2, acked(iid, "order-a3")),
            ev(
                3,
                replaced(iid, "order-a3", "order-a3", Some(&iid.to_string()), 95),
            ),
        ];
        let venue = vec![snapshot(
            "order-a3",
            Some(&iid.to_string()),
            "canceled",
            vec![],
        )];
        let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);
        let res = run(
            "5RH00000",
            &evs,
            &venue,
            &[],
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        let terminal = res
            .synthetic_events
            .iter()
            .find_map(|e| match &e.kind {
                k @ EventKind::OrderTerminated {
                    state: TerminalState::Canceled,
                    order_id,
                    ..
                } if order_id == "order-a3" => Some(k.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no Canceled terminal: {:?}", res.synthetic_events));

        evs.push(ev(4, terminal));
        assert!(
            !Projections::from_events(&evs)
                .open_orders("5RH00000")
                .contains(&iid),
            "the terminal closes the intent"
        );
    }

    /// The forgery-guard half of the forgery-guard scope correction. A replacement's ref is
    /// the VENUE's, not the one this adapter staked at place time, so the guard
    /// must compare it against the journaled `new_ref`. Without this the FIRST
    /// reconcile pass after any replace halts the account `Irreconcilable` on a
    /// ref nothing did wrong -- and the guard must still catch a genuine forgery
    /// on the replacement, which the second half asserts.
    #[test]
    fn the_forgery_guard_reads_a_replaced_id_against_its_journaled_ref() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ev(
                1,
                EventKind::IntentReceived {
                    intent: equity(iid),
                },
            ),
            ev(2, acked(iid, "o-1")),
            ev(3, replaced(iid, "o-1", "o-2", Some("venue-2"), 95)),
        ];
        let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);

        let honest = vec![snapshot("o-2", Some("venue-2"), "new", vec![])];
        let ok = run(
            "5RH00000",
            &evs,
            &honest,
            &[],
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        assert!(
            clean(&ok.findings),
            "the venue's own minted ref is not a forgery: {:?}",
            ok.findings
        );

        let forged = vec![snapshot("o-2", Some("SOMEBODY-ELSE"), "new", vec![])];
        let bad = run(
            "5RH00000",
            &evs,
            &forged,
            &[],
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        let reason = reserved_reason(&bad.findings);
        assert!(
            reason.contains("forgery") && reason.contains("SOMEBODY-ELSE"),
            "{reason}"
        );
        assert!(bad.synthetic_events.is_empty());
    }

    fn equity(iid: uuid::Uuid) -> taji_brokerage::intent::OrderIntent {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{Instrument, OrderIntent, OrderKind, OrderSource, Tif};
        OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "5RH00000".into(),
            source: OrderSource::Exit(Box::new(OrderSource::Human)),
            ref_price: Decimal::new(90, 0),
            ref_price_asof: "2026-09-01T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AAPL".into(),
                },
                side: Side::Sell,
                qty: Decimal::ONE,
                entry: Some(taji_brokerage::intent::Exec::Stop(Decimal::new(90, 0))),
                exits: vec![],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    fn replace_requested_at(iid: uuid::Uuid, order_id: &str, stop: i64) -> EventKind {
        EventKind::ReplaceRequested {
            intent_id: iid,
            order_id: order_id.into(),
            leg: None,
            tranche: None,
            basis: 0,
            limit_price: None,
            stop_price: Some(Decimal::new(stop, 0)),
            broker: "third".into(),
            reason: "trail_moved".into(),
        }
    }

    fn replaced(
        iid: uuid::Uuid,
        old: &str,
        new: &str,
        new_ref: Option<&str>,
        stop: i64,
    ) -> EventKind {
        EventKind::OrderReplaced {
            intent_id: iid,
            old_order_id: old.into(),
            new_order_id: new.into(),
            new_ref: new_ref.map(str::to_string),
            basis: 0,
            limit_price: None,
            stop_price: Some(Decimal::new(stop, 0)),
            broker: "third".into(),
        }
    }

    /// We acked intent X for order O; the broker
    /// later reports O carrying a FOREIGN ref_id Y != X -- a recycled/foreign
    /// order aliased onto our order_id. The reconcile refId-forgery guard must
    /// halt `Irreconcilable` and synthesize NOTHING (no Phase B/C patch).
    #[test]
    fn foreign_ref_on_acked_order_is_irreconcilable() {
        let x = taji_brokerage::ids::mint("intent");
        let evs = vec![ev(1, acked(x, "O"))];
        let broker = vec![snapshot("O", Some("FOREIGN-Y"), "filled", vec![])];
        // The adapter staked intent_id.to_string() for x (Sim convention); the
        // venue echoed FOREIGN-Y -- a forgery, not a corruption/map-miss.
        let expected_refs = BTreeMap::from([(x, Some(x.to_string()))]);
        let res = run(
            "5RH00000",
            &evs,
            &broker,
            &[],
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        assert!(
            res.synthetic_events.is_empty(),
            "a forged ref must NOT synthesize any OrderTerminated / patch"
        );
        let reason = reserved_reason(&res.findings);
        assert!(
            reason.contains("forgery") && reason.contains("FOREIGN-Y"),
            "reason must name the breach + foreign ref: {reason}"
        );
    }

    /// An order that FILLED WHILE STADIUM WAS DOWN. Local
    /// history is only OrderAcked{X, O} (no pass saw the fill); the
    /// broker now reports O Filled with one executed leg AND holds the resulting
    /// MNQZ26 position. A patch of ONLY OrderTerminated + ZERO LegFilled would
    /// leave Phase D `expected` missing MNQZ26 and the broker leg misclassified
    /// as somebody else's. The fill patch synthesizes the real-intent LegFilled;
    /// once committed and re-read, Phase D reconciles.
    #[test]
    fn filled_while_down_patch_synthesizes_legfilled_and_reconciles() {
        let x = taji_brokerage::ids::mint("intent");
        let local1 = vec![ev(1, acked(x, "O"))];
        let broker = vec![snapshot(
            "O",
            Some(&x.to_string()), // ref echoes OUR intent -- not a forgery
            "filled",
            vec![leg_state("MNQZ26", Side::Buy, "exec-1", Decimal::new(2, 0))],
        )];
        let positions = vec![leg_pos("MNQZ26", 2)]; // broker holds the filled position
        // The adapter staked intent_id.to_string() for x (Sim convention); the
        // broker echoes it back (not a forgery), so the patch proceeds.
        let expected_refs = BTreeMap::from([(x, Some(x.to_string()))]);

        // Pass 1: the patch fires. Assert the synthesized real-intent LegFilled
        // + OrderTerminated. The single tick is already clean
        // -- see the findings assertion below.
        let res1 = run(
            "5RH00000",
            &local1,
            &broker,
            &positions,
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        let synth_fill = res1.synthetic_events.iter().find_map(|ne| match &ne.kind {
            EventKind::LegFilled {
                intent_id,
                broker,
                instrument_id,
                quantity,
                execution_id,
                fill_source,
                ..
            } => Some((
                *intent_id,
                broker.clone(),
                instrument_id.clone(),
                *quantity,
                execution_id.clone(),
                *fill_source,
            )),
            _ => None,
        });
        assert_eq!(
            synth_fill,
            Some((
                x,
                // The VENUE broker (run()'s venue_broker arg), never
                // "reconciler" -- the dedupe key must collide with a wire
                // row for the same execution.
                "third".to_string(),
                "MNQZ26".to_string(),
                Decimal::new(2, 0),
                "exec-1".to_string(),
                // Provenance in its own dimension.
                FillSource::ReconcilerDiscovery,
            )),
            "patch must synthesize a LegFilled with the REAL intent_id, the VENUE broker, and ReconcilerDiscovery provenance"
        );
        let synth_terminal = res1.synthetic_events.iter().find_map(|ne| match &ne.kind {
            EventKind::OrderTerminated {
                intent_id, state, ..
            } => Some((*intent_id, *state)),
            _ => None,
        });
        assert_eq!(
            synth_terminal,
            Some((x, TerminalState::Filled)),
            "patched terminal carries the REAL intent_id, never Uuid::nil"
        );
        // Phase E excludes a leg whose fill THIS
        // pass synthesized (`discovered_fill_legs`) from the unattributable set
        // -- the leg is provably ours, we just wrote its fill, and it lands in
        // `expected` on the next tick. The exclusion already existed for the
        // PositionMissing sighting and the out-of-scope set alike, which
        // removes a one-tick lie. The EMPTY `out_of_scope` below is that assertion.
        assert_eq!(
            res1.findings,
            PassFindings::Compared {
                sightings: vec![],
                balances: BTreeMap::new(),
                out_of_scope: vec![],
                patches_applied: 1,
            },
            "the leg whose fill this pass synthesized is OURS, not out of scope"
        );

        // Pass 2: commit the synthetics into local history (what reconcile_pass
        // does) -- the NEXT reconcile tick sees the position in Phase D
        // `expected` and the pass is clean with nothing out of scope.
        let mut local2 = local1.clone();
        local2.extend(
            res1.synthetic_events
                .iter()
                .enumerate()
                .map(|(i, ne)| Event {
                    id: EventId(100 + i as i64),
                    stream_id: ne.stream_id.clone(),
                    ts: ne.ts,
                    committed_at: ne.ts,
                    kind: ne.kind.clone(),
                }),
        );
        let res2 = run(
            "5RH00000",
            &local2,
            &broker,
            &positions,
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        assert!(
            clean(&res2.findings),
            "with the LegFilled committed, Phase D sees the position -> clean: {:?}",
            res2.findings
        );
    }

    /// The anti-double-count proof, at the KEY. An order fills NON-ATOMICALLY --
    /// a pass journaled exec-1 while the order still worked, leaving it OPEN
    /// (no local terminal). A later reconcile tick sees the order `filled` and
    /// re-synthesizes exec-1. What keeps the position from doubling is that the
    /// synthesis wears the VENUE broker, so it carries the SAME
    /// `(broker, execution_id)` key the earlier row wrote and the journal refuses
    /// the second row (an id-based skip could not tell a re-delivery from a grown
    /// cumulative). The journal-level
    /// proof is `reconcile_pass_journals_the_cumulative_remainder_once`
    /// (tests/reconcile_golden.rs); this one pins the key.
    #[test]
    fn filled_while_down_with_a_prior_fill_reuses_the_venue_key() {
        use crate::projection::Projections;
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderSource, Tif};

        let x = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: x,
            account: "5RH00000".into(),
            source: OrderSource::Seat("beta".into()),
            ref_price: Decimal::new(2100000, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 12,
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Ioc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        // Local history: intent + ack + an earlier pass's LegFilled for exec-1
        // (the venue's broker tag), and then NO local terminal -- the order
        // was still working.
        let local = vec![
            ev(1, EventKind::IntentReceived { intent }),
            ev(2, acked(x, "O")),
            ev(
                3,
                EventKind::LegFilled {
                    intent_id: x,
                    broker: "third".into(),
                    order_id: "O".into(),
                    instrument_id: "MNQZ26".into(),
                    side: Side::Buy,
                    price: Decimal::new(2100000, 2),
                    quantity: Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "exec-1".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        ];
        // Broker now reports O filled with the SAME single execution exec-1;
        // ref echoes OUR intent (not a forgery, so the forgery guard passes).
        let broker = vec![snapshot(
            "O",
            Some(&x.to_string()),
            "filled",
            vec![leg_state("MNQZ26", Side::Buy, "exec-1", Decimal::ONE)],
        )];
        let positions = vec![leg_pos("MNQZ26", 1)];
        // Intent x is journaled (IntentReceived above); the adapter staked
        // intent_id.to_string() and the broker echoes it back (not a forgery).
        let expected_refs = BTreeMap::from([(x, Some(x.to_string()))]);

        let res = run(
            "5RH00000",
            &local,
            &broker,
            &positions,
            &expected_refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );

        // The patch re-synthesizes exec-1 under the key the earlier row already
        // wrote, which is what the journal drops.
        assert!(
            res.synthetic_events.iter().any(|ne| matches!(
                &ne.kind,
                EventKind::LegFilled { broker, execution_id, .. }
                    if broker == "third" && execution_id == "exec-1"
            )),
            "the re-synthesis must collide with the earlier row: {:?}",
            res.synthetic_events
        );
        // ... but must STILL terminalize the order exactly once, with the real intent.
        let terminals: Vec<_> = res
            .synthetic_events
            .iter()
            .filter_map(|ne| match &ne.kind {
                EventKind::OrderTerminated {
                    intent_id, state, ..
                } => Some((*intent_id, *state)),
                _ => None,
            })
            .collect();
        assert_eq!(
            terminals,
            vec![(x, TerminalState::Filled)],
            "the filled-at-broker order must terminalize locally exactly once (real intent)"
        );

        // Anti-double-count proof: fold local ++ the synthetics the JOURNAL would
        // keep (the colliding fill is refused) -- the Future position is 1, not 2.
        let mut all = local.clone();
        all.extend(
            res.synthetic_events
                .iter()
                .filter(|ne| {
                    !matches!(&ne.kind, EventKind::LegFilled { broker, execution_id, .. }
                        if local.iter().any(|e| matches!(&e.kind,
                            EventKind::LegFilled { broker: b, execution_id: x, .. }
                                if b == broker && x == execution_id)))
                })
                .enumerate()
                .map(|(i, ne)| Event {
                    id: EventId(100 + i as i64),
                    stream_id: ne.stream_id.clone(),
                    ts: ne.ts,
                    committed_at: ne.ts,
                    kind: ne.kind.clone(),
                }),
        );
        let proj = Projections::from_events(&all);
        let fut_key = Instrument::Future {
            root: "MNQ".into(),
            year: 2026,
            month: 12,
        };
        assert_eq!(
            proj.position("5RH00000", &fut_key),
            Decimal::ONE,
            "exec-1 counted ONCE (single real fill), not double-counted by the patch"
        );
    }

    #[test]
    fn next_mark_is_the_next_offset_second() {
        let now: jiff::Timestamp = "2026-07-06T14:30:15Z".parse().unwrap();
        assert_eq!(
            next_reconcile_mark(now, 40),
            "2026-07-06T14:30:40Z".parse().unwrap()
        );
        let past: jiff::Timestamp = "2026-07-06T14:30:45Z".parse().unwrap();
        assert_eq!(
            next_reconcile_mark(past, 40),
            "2026-07-06T14:31:40Z".parse().unwrap()
        );
    }

    /// Extended to ComboSettlement: the Phase D
    /// string-keyed `expected` frame and the typed-key projection frame converge
    /// TOGETHER through a Settlement `ComboSettlement`. A filled 4-leg condor
    /// with the venue flat (expired legs dropped) sights PositionMissing
    /// WITHOUT the settlement event; WITH it, every leg's `expected` nets to
    /// zero -> clean, ZERO synthetics -- and the projection agrees
    /// (positions() empty, position_contracts 0).
    #[test]
    fn combo_settlement_converges_phase_d_and_projection_frames_together() {
        use crate::projection::Projections;
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{
            Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
            PositionIntentEffect, Tif,
        };

        let iid = taji_brokerage::ids::mint("intent");
        let leg_ids = [
            "XSP260706P09022000",
            "XSP260706P09023000",
            "XSP260706C09016000",
            "XSP260706C09017000",
        ];
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: (0..4)
                    .map(|k| Leg {
                        instrument: Instrument::Option {
                            root: "XSP".into(),
                            expiry: jiff::civil::date(2026, 7, 6),
                            strike: Decimal::new(480 + k, 0),
                            right: if k < 2 {
                                OptionRight::Put
                            } else {
                                OptionRight::Call
                            },
                        },
                        side: if k % 2 == 0 { Side::Sell } else { Side::Buy },
                        ratio: 1,
                        effect: Some(PositionIntentEffect::Open),
                    })
                    .collect(),
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        let fill = |i: usize| EventKind::LegFilled {
            intent_id: iid,
            broker: "third".into(),
            order_id: "o-1".into(),
            instrument_id: leg_ids[i].into(),
            side: if i.is_multiple_of(2) {
                Side::Sell
            } else {
                Side::Buy
            },
            price: Decimal::new(20, 2),
            quantity: Decimal::ONE,
            fee: None,
            fee_in_kind: None,
            execution_id: format!("e-{}", leg_ids[i]),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        };
        let terminal = EventKind::OrderTerminated {
            intent_id: iid,
            order_id: "o-1".into(),
            state: TerminalState::Filled,
            terminal_source: TerminalSource::BrokerWire,
            broker: "third".into(),
            why: None,
        };
        let mut events = vec![
            ev(1, EventKind::IntentReceived { intent }),
            ev(2, acked(iid, "o-1")),
        ];
        for (k, i) in (0..4).enumerate() {
            events.push(ev(3 + k as i64, fill(i)));
        }
        events.push(ev(7, terminal));
        let refs = BTreeMap::new();

        // WITHOUT the settlement: venue flat (expired legs dropped) + nonzero
        // local nets -> PositionMissing on every leg (the leak shape).
        let before = run(
            "5RH00000",
            &events,
            &[],
            &[],
            &refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        assert_eq!(
            only_kind(&before.findings),
            Some(DiscrepancyKind::PositionMissing),
            "without settlement, venue-flat expired legs read as a flatten"
        );
        assert_eq!(sighted(&before.findings).len(), 4);
        assert!(
            before.synthetic_events.is_empty(),
            "a sighting writes nothing"
        );

        // The ONE ComboSettlement: per-leg deltas = -net (sells net -1 -> +1,
        // buys net +1 -> -1), held_release = combo qty 1.
        events.push(ev(
            8,
            EventKind::PositionAdjusted {
                source: TerminalSource::Settlement,
                reason: "XSP 2026-07-06 settled".into(),
                adjustment_id: "expiry:XSP:2026-07-06:0".into(),
                body: AdjustmentBody::ComboSettlement {
                    underlying: "XSP".into(),
                    settlement_date: jiff::civil::date(2026, 7, 6),
                    held_release: Decimal::ONE,
                    legs: leg_ids
                        .iter()
                        .enumerate()
                        .map(|(i, leg)| crate::event::SettledLeg {
                            instrument_id: (*leg).into(),
                            instrument: taji_brokerage::intent::Instrument::of_symbol(leg).unwrap(),
                            quantity_delta: if i % 2 == 0 {
                                Decimal::ONE
                            } else {
                                -Decimal::ONE
                            },
                        })
                        .collect(),
                },
            },
        ));

        // WITH the settlement: Phase D string frame nets every leg to zero ->
        // clean, ZERO synthetics.
        let after = run(
            "5RH00000",
            &events,
            &[],
            &[],
            &refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        );
        assert!(
            clean(&after.findings),
            "the settlement's Phase D fold converges the string-keyed frame"
        );
        assert!(
            after.synthetic_events.is_empty(),
            "zero synthetics on the settled pass"
        );

        // The typed-key projection frame agrees: no nonzero nets, held released.
        let proj = Projections::from_events(&events);
        assert!(
            proj.positions("5RH00000").is_empty(),
            "typed-key frame: no nonzero filled nets remain"
        );
        assert_eq!(
            proj.position_contracts("5RH00000", "XSP"),
            Decimal::ZERO,
            "typed-key frame: held released to zero"
        );
    }

    /// A venue fill whose leg id names no `Instrument` is never journaled: the pass sights the
    /// venue's quantity on it as an `UnspelledLeg` break, and the next pass still does.
    #[test]
    fn an_unspelled_leg_is_a_break_never_a_fill() {
        use crate::discrepancy::{open_breaks, to_events, transitions};
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{
            Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
            PositionIntentEffect, Tif,
        };

        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![Leg {
                    instrument: Instrument::Option {
                        root: "XSP".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(480, 0),
                        right: OptionRight::Put,
                    },
                    side: Side::Buy,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                }],
                qty: Decimal::ONE,
                net: NetPrice::Debit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        let mut journal = vec![
            ev(1, EventKind::IntentReceived { intent }),
            ev(2, acked(iid, "o-1")),
        ];
        let broker = vec![snapshot(
            "o-1",
            None,
            "filled",
            vec![leg_state("opt-uuid-1", Side::Buy, "e-1", Decimal::ONE)],
        )];
        let positions = vec![leg_pos("opt-uuid-1", 1)];
        let refs = BTreeMap::from([(iid, None)]);
        for pass in 0..2 {
            let res = run(
                "5RH00000",
                &journal,
                &broker,
                &positions,
                &refs,
                "third",
                &BTreeMap::new(),
                &BTreeMap::new(),
                now(),
            );
            assert!(
                !res.synthetic_events
                    .iter()
                    .any(|e| matches!(e.kind, EventKind::LegFilled { .. })),
                "pass {pass}: {:?}",
                res.synthetic_events
            );
            for e in &res.synthetic_events {
                journal.push(ev(journal.len() as i64 + 1, e.kind.clone()));
            }
            let PassFindings::Compared { sightings, .. } = &res.findings else {
                panic!("pass {pass}: {:?}", res.findings);
            };
            let open = open_breaks(&journal).unwrap();
            let t = transitions(
                "5RH00000",
                &open,
                sightings,
                now(),
                &BTreeMap::new(),
                &adoptable_keys(&journal, "5RH00000"),
                &[],
                &BTreeMap::new(),
            );
            for ne in to_events("5RH00000", now(), &t, "third", &BTreeSet::new()) {
                journal.push(ev(journal.len() as i64 + 1, ne.kind));
            }
            let open = open_breaks(&journal).unwrap();
            assert_eq!(open.len(), 1, "pass {pass}: {open:?}");
            let d = &open["opt-uuid-1"].current;
            assert_eq!(
                (d.instrument.as_str(), d.kind, d.expected, d.actual),
                (
                    "opt-uuid-1",
                    DiscrepancyKind::UnspelledLeg,
                    Decimal::ZERO,
                    Decimal::ONE
                ),
                "pass {pass}"
            );
        }
    }

    /// Guard battery: the Phase E expiry-aware guard.
    /// Shared fixture: a filled single-expiry (2026-07-06) XSP condor whose
    /// legs the venue has dropped (venue flat), with the expiry's settlement
    /// window injected as data. The guard must suppress the flatten trigger
    /// ONLY inside [settlement_ts, deadline) and ONLY for expiry-attributable
    /// legs.
    fn expired_condor_events() -> Vec<Event> {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{
            Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
            PositionIntentEffect, Tif,
        };
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![Leg {
                    instrument: Instrument::Option {
                        root: "XSP".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(480, 0),
                        right: OptionRight::Put,
                    },
                    side: Side::Sell,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                }],
                qty: Decimal::new(4, 0),
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        vec![
            ev(1, EventKind::IntentReceived { intent }),
            ev(2, acked(iid, "o-exp")),
            ev(
                3,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o-exp".into(),
                    instrument_id: "XSP260706P09004000".into(),
                    side: Side::Sell,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::new(4, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e-exp".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            ev(
                4,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "o-exp".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
        ]
    }

    fn windows_for_jul6() -> BTreeMap<jiff::civil::Date, crate::settlement::SettlementWindow> {
        let d = jiff::civil::date(2026, 7, 6);
        BTreeMap::from([(
            d,
            crate::settlement::SettlementWindow::for_expiry(d).unwrap(),
        )])
    }

    /// (a) Inside the window: an expired-attributable venue-flat leg is NOT a
    /// PositionMissing sighting -- the pass is clean, ZERO synthetics, no halt (the
    /// settlement step is the named converger). This is the corridor that
    /// forced the guard into pure run(): a settled-night restart's BOOT
    /// reconcile would otherwise halt GLOBAL before catch-up could run.
    #[test]
    fn guard_a_suppresses_expired_leg_inside_window() {
        let events = expired_condor_events();
        let refs = BTreeMap::new();
        let res = run(
            "5RH00000",
            &events,
            &[],
            &[], // venue flat
            &refs,
            "third",
            &windows_for_jul6(),
            &BTreeMap::new(),
            "2026-07-06T20:05:00Z".parse().unwrap(), // in [20:00Z, Jul-7 13:30Z)
        );
        assert!(clean(&res.findings), "suppressed: not a human flatten");
        assert!(res.synthetic_events.is_empty(), "zero synthetics");
    }

    /// (b) At/after the deadline the guard EXPIRES and the fail-closed backstop
    /// resumes: PositionMissing is sighted (a dead settlement step fails loudly).
    #[test]
    fn guard_b_expires_at_deadline_humanflatten_fires() {
        let events = expired_condor_events();
        let refs = BTreeMap::new();
        let res = run(
            "5RH00000",
            &events,
            &[],
            &[],
            &refs,
            "third",
            &windows_for_jul6(),
            &BTreeMap::new(),
            "2026-07-07T13:30:00Z".parse().unwrap(), // == next session open
        );
        assert_eq!(
            only_kind(&res.findings),
            Some(DiscrepancyKind::PositionMissing),
            "past the deadline the trigger is live again"
        );
    }

    /// (c) Guard scope: an UNEXPIRED leg flattened on the same account in the
    /// same pass is still sighted PositionMissing (the suppression is
    /// per-leg, attribution-scoped -- never account-wide).
    #[test]
    fn guard_c_unexpired_leg_still_triggers() {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{
            Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
            PositionIntentEffect, Tif,
        };
        let mut events = expired_condor_events();
        let iid2 = taji_brokerage::ids::mint("intent");
        let unexpired = OrderIntent {
            hedge_ref: None,
            intent_id: iid2,
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![Leg {
                    instrument: Instrument::Option {
                        root: "XSP".into(),
                        expiry: jiff::civil::date(2026, 7, 7),
                        strike: Decimal::new(470, 0),
                        right: OptionRight::Put,
                    },
                    side: Side::Sell,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                }],
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        events.push(ev(10, EventKind::IntentReceived { intent: unexpired }));
        events.push(ev(11, acked(iid2, "o-unexp")));
        events.push(ev(
            12,
            EventKind::LegFilled {
                intent_id: iid2,
                broker: "third".into(),
                order_id: "o-unexp".into(),
                instrument_id: "XSP260706P09002000".into(),
                side: Side::Sell,
                price: Decimal::new(20, 2),
                quantity: Decimal::ONE,
                fee: None,
                fee_in_kind: None,
                execution_id: "e-unexp".into(),
                fill_source: FillSource::BrokerWire,
                role: None,
                tranche: None,
            },
        ));
        events.push(ev(
            13,
            EventKind::OrderTerminated {
                intent_id: iid2,
                order_id: "o-unexp".into(),
                state: TerminalState::Filled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "third".into(),
                why: None,
            },
        ));
        let refs = BTreeMap::new();
        let res = run(
            "5RH00000",
            &events,
            &[],
            &[], // venue flat for BOTH legs
            &refs,
            "third",
            &windows_for_jul6(),
            &BTreeMap::new(),
            "2026-07-06T20:05:00Z".parse().unwrap(),
        );
        assert_eq!(
            sighted(&res.findings),
            BTreeMap::from([(
                "XSP260706P09002000".to_string(),
                (
                    DiscrepancyKind::PositionMissing,
                    Decimal::NEGATIVE_ONE,
                    Decimal::ZERO
                )
            )]),
            "ONLY the unexpired leg triggers; the expired one is suppressed"
        );
    }

    /// (d) Before settlement_ts the trigger is live as today: a venue-flat leg
    /// pre-close IS a possible human flatten even if its expiry is TODAY.
    #[test]
    fn guard_d_preclose_flatten_still_triggers() {
        let events = expired_condor_events();
        let refs = BTreeMap::new();
        let res = run(
            "5RH00000",
            &events,
            &[],
            &[],
            &refs,
            "third",
            &windows_for_jul6(),
            &BTreeMap::new(),
            "2026-07-06T15:00:00Z".parse().unwrap(), // pre-close
        );
        assert_eq!(
            only_kind(&res.findings),
            Some(DiscrepancyKind::PositionMissing),
            "pre-window the flatten trigger is live"
        );
    }

    /// Guard fail-closed: an UNATTRIBUTABLE venue-flat leg (intent-less fills)
    /// is NEVER suppressed, even inside a window.
    #[test]
    fn guard_never_suppresses_unattributable_legs() {
        // A fill with no IntentReceived on file: Phase E sees expected != 0,
        // broker flat, and no attribution -> PositionMissing.
        let iid = taji_brokerage::ids::mint("intent");
        let events = vec![ev(
            1,
            EventKind::LegFilled {
                intent_id: iid,
                broker: "third".into(),
                order_id: "o-orphan".into(),
                instrument_id: "XSP260706P09021000".into(),
                side: Side::Sell,
                price: Decimal::new(20, 2),
                quantity: Decimal::ONE,
                fee: None,
                fee_in_kind: None,
                execution_id: "e-orphan".into(),
                fill_source: FillSource::BrokerWire,
                role: None,
                tranche: None,
            },
        )];
        let refs = BTreeMap::new();
        let res = run(
            "5RH00000",
            &events,
            &[],
            &[],
            &refs,
            "third",
            &windows_for_jul6(),
            &BTreeMap::new(),
            "2026-07-06T20:05:00Z".parse().unwrap(),
        );
        assert_eq!(
            only_kind(&res.findings),
            Some(DiscrepancyKind::PositionMissing),
            "no attribution -> no suppression (fail-closed)"
        );
    }

    /// Bridge/split battery (run()-level, resolution as data).
    /// Fixture: a 4-leg XSP condor intent (qty 4, ratio 1) with per-leg fills
    /// at `fill_qty` on `filled_legs`, Filled terminal.
    fn bridge_events(fill_qty: i64, filled_legs: &[&str]) -> (uuid::Uuid, Vec<Event>) {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{
            Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
            PositionIntentEffect, Tif,
        };
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: (0..4)
                    .map(|k| Leg {
                        instrument: Instrument::Option {
                            root: "XSP".into(),
                            expiry: jiff::civil::date(2026, 7, 6),
                            strike: Decimal::new(480 + k, 0),
                            right: if k < 2 {
                                OptionRight::Put
                            } else {
                                OptionRight::Call
                            },
                        },
                        side: if k % 2 == 0 { Side::Sell } else { Side::Buy },
                        ratio: 1,
                        effect: Some(PositionIntentEffect::Open),
                    })
                    .collect(),
                qty: Decimal::new(4, 0),
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        let mut events = vec![
            ev(1, EventKind::IntentReceived { intent }),
            ev(2, acked(iid, "o-b")),
        ];
        for (k, leg) in filled_legs.iter().enumerate() {
            events.push(ev(
                3 + k as i64,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o-b".into(),
                    instrument_id: (*leg).into(),
                    side: if k % 2 == 0 { Side::Sell } else { Side::Buy },
                    price: Decimal::new(20, 2),
                    quantity: Decimal::new(fill_qty, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: format!("e-b-{leg}"),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ));
        }
        events.push(ev(
            9,
            EventKind::OrderTerminated {
                intent_id: iid,
                order_id: "o-b".into(),
                state: TerminalState::Filled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "third".into(),
                why: None,
            },
        ));
        (iid, events)
    }

    /// The four venue leg ids and their declared-leg resolution (strikes
    /// 480..483, puts then calls -- mirrors `bridge_events`).
    fn bridge_resolution(
        iid: uuid::Uuid,
        legs: &[&str],
    ) -> BTreeMap<uuid::Uuid, BTreeMap<String, crate::reconcile::LegRef>> {
        use taji_brokerage::intent::OptionRight;
        let map: BTreeMap<String, crate::reconcile::LegRef> = legs
            .iter()
            .enumerate()
            .map(|(k, leg)| {
                (
                    (*leg).to_string(),
                    crate::reconcile::LegRef {
                        strike: Decimal::new(480 + k as i64, 0),
                        right: if k < 2 {
                            OptionRight::Put
                        } else {
                            OptionRight::Call
                        },
                    },
                )
            })
            .collect();
        BTreeMap::from([(iid, map)])
    }

    const BRIDGE_LEGS: [&str; 4] = [
        "XSP260706P09012000",
        "XSP260706P09013000",
        "XSP260706P09014000",
        "XSP260706P09015000",
    ];

    /// Qty-partial PROPORTIONAL (all 4 legs at q=2 of Q=4, ratio-1,
    /// terminal) WITH resolution -> NOT Irreconcilable; Phase D agrees with the
    /// venue at q -> clean, ZERO synthetics (adopt-and-manage is a
    /// classification change, not a synthesis).
    #[test]
    fn bridge_qty_partial_proportional_reconciles() {
        let (iid, events) = bridge_events(2, &BRIDGE_LEGS);
        let resolution = bridge_resolution(iid, &BRIDGE_LEGS);
        let refs = BTreeMap::new();
        let broker_positions: Vec<InstrumentPosition> = BRIDGE_LEGS
            .iter()
            .enumerate()
            .map(|(k, leg)| InstrumentPosition {
                instrument_id: (*leg).to_string(),
                side_quantity: Decimal::new(if k % 2 == 0 { -2 } else { 2 }, 0),
                avg_entry_price: None,
                current_price: None,
            })
            .collect();
        let res = run(
            "5RH00000",
            &events,
            &[],
            &broker_positions,
            &refs,
            "third",
            &BTreeMap::new(),
            &resolution,
            "2026-07-06T15:00:00Z".parse().unwrap(),
        );
        assert!(
            clean(&res.findings),
            "proportional qty-partial adopts: {:?}",
            res.findings
        );
        assert!(res.synthetic_events.is_empty(), "no synthetics");
    }

    /// Leg-asymmetric (3 of 4 declared legs filled) WITH resolution
    /// -> Irreconcilable naming the asymmetry.
    #[test]
    fn bridge_leg_asymmetric_irreconcilable() {
        let (iid, events) = bridge_events(2, &BRIDGE_LEGS[..3]);
        let resolution = bridge_resolution(iid, &BRIDGE_LEGS);
        let refs = BTreeMap::new();
        let res = run(
            "5RH00000",
            &events,
            &[],
            &[],
            &refs,
            "third",
            &BTreeMap::new(),
            &resolution,
            "2026-07-06T15:00:00Z".parse().unwrap(),
        );
        match &res.findings {
            PassFindings::Reserved {
                reason, per_leg, ..
            } => {
                assert!(
                    reason.contains("3 of 4 declared legs"),
                    "reason names the asymmetry: {reason}"
                );
                assert_eq!(per_leg.len(), 3, "per-leg detail for the filled legs");
            }
            other => panic!("expected Reserved, got {other:?}"),
        }
        assert!(res.synthetic_events.is_empty());
    }

    /// A fill on an option_id NOT in the declared
    /// resolution -> Irreconcilable naming the undeclared leg. Misattribution
    /// is DETECTED for resolved intents, not assumed away.
    #[test]
    fn bridge_undeclared_leg_fill_irreconcilable() {
        let (iid, events) = bridge_events(
            2,
            &[
                "XSP260706P09012000",
                "XSP260706P09013000",
                "XSP260706P09014000",
                "XSP260706P09010000",
            ],
        );
        let resolution = bridge_resolution(iid, &BRIDGE_LEGS); // declares b1..b4, not ROGUE
        let refs = BTreeMap::new();
        let res = run(
            "5RH00000",
            &events,
            &[],
            &[],
            &refs,
            "third",
            &BTreeMap::new(),
            &resolution,
            "2026-07-06T15:00:00Z".parse().unwrap(),
        );
        let reason = reserved_reason(&res.findings);
        assert!(
            reason.contains("UNDECLARED") && reason.contains("XSP260706P09010000"),
            "names the undeclared leg: {reason}"
        );
    }

    /// Resolver ABSENT (empty resolution map) -> the fail-closed
    /// branch keeps its exact reason string.
    #[test]
    fn bridge_absent_resolution_fail_closed_byte_identical() {
        let (_iid, events) = bridge_events(2, &BRIDGE_LEGS);
        let refs = BTreeMap::new();
        let res = run(
            "5RH00000",
            &events,
            &[],
            &[],
            &refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(), // no resolution
            "2026-07-06T15:00:00Z".parse().unwrap(),
        );
        match &res.findings {
            PassFindings::Reserved {
                reason, per_leg, ..
            } => {
                assert!(
                    reason.contains("unverifiable without option_instruments bridge"),
                    "the legacy fail-closed reason, byte-identical: {reason}"
                );
                assert_eq!(per_leg.len(), 4);
            }
            other => panic!("expected the legacy Reserved, got {other:?}"),
        }
        assert!(res.synthetic_events.is_empty());
    }

    /// Unequal per-leg quantities WITH resolution -> Irreconcilable
    /// (not a proportional partial).
    #[test]
    fn bridge_unequal_quantities_irreconcilable() {
        let (iid, mut events) = bridge_events(2, &BRIDGE_LEGS[..3]);
        // Fourth leg at a DIFFERENT qty (3 instead of 2).
        events.insert(
            events.len() - 1,
            ev(
                8,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o-b".into(),
                    instrument_id: "XSP260706P09015000".into(),
                    side: Side::Buy,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::new(3, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e-b-opt-b4".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        );
        let resolution = bridge_resolution(iid, &BRIDGE_LEGS);
        let refs = BTreeMap::new();
        let res = run(
            "5RH00000",
            &events,
            &[],
            &[],
            &refs,
            "third",
            &BTreeMap::new(),
            &resolution,
            "2026-07-06T15:00:00Z".parse().unwrap(),
        );
        reserved_reason(&res.findings);
    }

    // ── Phase A terminated-skip PAGE (no adoption/halt/journal-write) ──
    //
    // A minimal hand-rolled `Subscriber` rather than a `tracing-subscriber` dev-
    // dependency: `stadium/Cargo.toml` carries only bare `tracing`, and the page
    // this reconciler emits (`tracing::error!` in the loop above) is the only
    // externally observable effect of the fix -- these tests exist to see it.

    struct MessageVisitor(String);
    impl tracing::field::Visit for MessageVisitor {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "message" {
                self.0 = format!("{value:?}");
            }
        }
    }

    struct CapturingSubscriber {
        lines: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }
    impl tracing::Subscriber for CapturingSubscriber {
        fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut visitor = MessageVisitor(String::new());
            event.record(&mut visitor);
            self.lines.lock().unwrap().push(visitor.0);
        }
        fn enter(&self, _span: &tracing::span::Id) {}
        fn exit(&self, _span: &tracing::span::Id) {}
    }

    /// Run `run()` under a subscriber that captures every event's rendered
    /// message, returning the outcome alongside the captured lines.
    fn run_capturing(
        account: &str,
        local_events: &[Event],
        broker_orders: &[OrderSnapshot],
        broker_positions: &[InstrumentPosition],
        expected_refs: &BTreeMap<uuid::Uuid, Option<String>>,
        venue_broker: &str,
        now: jiff::Timestamp,
    ) -> (ReconcileResult, Vec<String>) {
        let lines: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let subscriber = CapturingSubscriber {
            lines: lines.clone(),
        };
        let res = tracing::subscriber::with_default(subscriber, || {
            run(
                account,
                local_events,
                broker_orders,
                broker_positions,
                expected_refs,
                venue_broker,
                &BTreeMap::new(),
                &BTreeMap::new(),
                now,
            )
        });
        let captured = lines.lock().unwrap().clone();
        (res, captured)
    }

    /// A minimal single-leg equity intent -- Phase A's matching logic (ref_id
    /// vs. `expected_refs`) does not care about `OrderKind`, so the simplest
    /// shape suffices.
    fn equity_intent(iid: uuid::Uuid) -> taji_brokerage::intent::OrderIntent {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderSource, Tif};
        OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "5RH00000".into(),
            source: OrderSource::Seat("test".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "QQQ".into(),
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

    fn brokerwire_terminated(iid: uuid::Uuid) -> EventKind {
        EventKind::OrderTerminated {
            intent_id: iid,
            order_id: iid.to_string(),
            state: TerminalState::Rejected,
            terminal_source: TerminalSource::BrokerWire,
            broker: "sim".into(),
            why: None,
        }
    }

    /// The page fires for a `BrokerWire`-terminated
    /// intent (the actor's own `OrderRejected` handling) with a matching LIVE
    /// broker order -- the exact fixture shape
    /// `place_rejected_error_journals_terminal_no_halt_no_retention` (`stadium/
    /// tests/actor_e2e.rs`) hardens: a broker order whose `ref_id` echoes the
    /// terminated intent's staked ref.
    #[test]
    fn pages_for_brokerwire_terminated_intent_with_matching_live_order() {
        let iid = taji_brokerage::ids::mint("intent");
        let local = vec![
            ev(
                1,
                EventKind::IntentReceived {
                    intent: equity_intent(iid),
                },
            ),
            ev(2, brokerwire_terminated(iid)),
        ];
        let broker = vec![snapshot(
            "venue-ord-rejected-1",
            Some(&iid.to_string()),
            "confirmed",
            vec![],
        )];
        let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);

        let (res, lines) = run_capturing(
            "5RH00000",
            &local,
            &broker,
            &[],
            &expected_refs,
            "sim",
            now(),
        );

        // No adoption. Phase A's terminated-skip is
        // UNCHANGED -- it adopts nothing even though a matching order exists.
        assert!(
            res.synthetic_events.is_empty(),
            "the terminated-skip must adopt nothing even with a matching order present: {:?}",
            res.synthetic_events
        );
        // No journal write that changes reconcile's classification. A
        // refused-but-live order of somebody else's
        // making is not a verdict, and this venue holds no POSITION in it here,
        // so the pass is clean with nothing out of scope. The page is what
        // carries the fact, which is the point of this test -- and the
        // classification stays page-independent (the `if` block above reads
        // `terminated`/`expected_refs`/`broker_orders` and writes only to
        // `tracing`, never to a variable this match consumes).
        assert_eq!(
            res.findings,
            PassFindings::Compared {
                sightings: vec![],
                balances: BTreeMap::new(),
                out_of_scope: vec![],
                patches_applied: 0
            },
            "classification must stay page-independent and non-halting: {:?}",
            res.findings
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("PAGE venue-refused-but-live:")
                    && l.contains(&iid.to_string())
                    && l.contains("venue-ord-rejected-1")),
            "expected a PAGE naming the intent and the matching live order, got: {lines:?}"
        );
    }

    /// The ordinary case -- a `BrokerWire`-terminated
    /// intent with NO matching broker order (the overwhelming common case,
    /// since every producer audited in this repo honors the `OrderRejected`
    /// contract) -- must NOT page. A page that fires on every reject is worse
    /// than no page.
    #[test]
    fn does_not_page_for_ordinary_terminated_intent_with_no_matching_order() {
        let iid = taji_brokerage::ids::mint("intent");
        let local = vec![
            ev(
                1,
                EventKind::IntentReceived {
                    intent: equity_intent(iid),
                },
            ),
            ev(2, brokerwire_terminated(iid)),
        ];
        let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);

        let (res, lines) =
            run_capturing("5RH00000", &local, &[], &[], &expected_refs, "sim", now());

        assert!(res.synthetic_events.is_empty());
        assert!(
            !lines
                .iter()
                .any(|l| l.starts_with("PAGE venue-refused-but-live:")),
            "no matching order -- must not page: {lines:?}"
        );
    }

    /// Narrow-condition guard: a `ReconcilerLostIntent`
    /// terminal is THIS reconciler's own prior admission that it could not
    /// resolve the intent (Phase A's `None` arm), never a claim the venue
    /// definitively refused -- so a matching order there must NOT page, even
    /// though the same terminated-skip `continue` still applies.
    #[test]
    fn does_not_page_for_reconciler_lost_intent_even_with_a_matching_order() {
        let iid = taji_brokerage::ids::mint("intent");
        let local = vec![
            ev(
                1,
                EventKind::IntentReceived {
                    intent: equity_intent(iid),
                },
            ),
            ev(
                2,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: iid.to_string(),
                    state: TerminalState::Unknown,
                    terminal_source: TerminalSource::ReconcilerLostIntent,
                    broker: "sim".into(),
                    why: None,
                },
            ),
        ];
        let broker = vec![snapshot(
            "venue-ord-1",
            Some(&iid.to_string()),
            "confirmed",
            vec![],
        )];
        let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);

        let (res, lines) = run_capturing(
            "5RH00000",
            &local,
            &broker,
            &[],
            &expected_refs,
            "sim",
            now(),
        );

        assert!(res.synthetic_events.is_empty());
        assert!(
            !lines
                .iter()
                .any(|l| l.starts_with("PAGE venue-refused-but-live:")),
            "a ReconcilerLostIntent terminal is this reconciler's own admission, not a venue \
             refusal -- must not page: {lines:?}"
        );
    }

    /// The false positive this pins: `BrokerWire` is the
    /// generic wire-dispatch variant, so an ordinary cancel wears it, and the
    /// broker's order list still returned the just-cancelled order on the
    /// sweep two seconds later. A terminal broker order cannot be LIVE at the
    /// venue, which is the whole premise of the page.
    #[test]
    fn a_cancelled_order_still_in_the_list_is_not_a_refusal() {
        let iid = taji_brokerage::ids::mint("intent");
        let local = vec![
            ev(
                1,
                EventKind::IntentReceived {
                    intent: equity_intent(iid),
                },
            ),
            ev(2, brokerwire_terminated(iid)),
        ];
        let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);

        // Every state the venue calls done, not just the cancel that was
        // observed -- the guard is `venue_is_done`, so it must hold for all of
        // its wire words.
        for state in [
            "canceled",
            "cancelled",
            "filled",
            "rejected",
            "expired",
            "terminal_partial",
        ] {
            let broker = vec![snapshot(
                "venue-ord-done-1",
                Some(&iid.to_string()),
                state,
                vec![],
            )];
            let (res, lines) = run_capturing(
                "5RH00000",
                &local,
                &broker,
                &[],
                &expected_refs,
                "sim",
                now(),
            );

            assert!(res.synthetic_events.is_empty());
            assert!(
                !lines
                    .iter()
                    .any(|l| l.starts_with("PAGE venue-refused-but-live:")),
                "broker order state {state:?} is terminal -- the order cannot be live, so this \
                 must not page: {lines:?}"
            );
        }
    }

    /// A filled buy of `qty` on `instrument` under `kind`, as a pass journals it.
    fn bought(iid: uuid::Uuid, instrument: &str, qty: Decimal, kind: OrderKind) -> Vec<Event> {
        let mut intent = equity_intent(iid);
        intent.kind = kind;
        vec![
            ev(1, EventKind::IntentReceived { intent }),
            ev(2, acked(iid, "B")),
            ev(
                3,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "first".into(),
                    order_id: "B".into(),
                    instrument_id: instrument.into(),
                    side: Side::Buy,
                    price: Decimal::new(8433910, 2),
                    quantity: qty,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "B".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            ev(
                4,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "B".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "first".into(),
                    why: None,
                },
            ),
        ]
    }

    fn crypto_buy(qty: Decimal) -> OrderKind {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{Exec, Instrument, Tif};
        OrderKind::Order {
            instrument: Instrument::Crypto {
                pair: "BTC/USD".into(),
            },
            side: Side::Buy,
            qty,
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    fn one_pass(local: &[Event], instrument: &str, venue: Decimal) -> ReconcileResult {
        let iid = match &local[0].kind {
            EventKind::IntentReceived { intent } => intent.intent_id,
            _ => unreachable!(),
        };
        run(
            "5RH00000",
            local,
            &[],
            &[InstrumentPosition {
                instrument_id: instrument.into(),
                side_quantity: venue,
                avg_entry_price: None,
                current_price: None,
            }],
            &BTreeMap::from([(iid, Some(iid.to_string()))]),
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        )
    }

    /// A paper account's 0.0002 BTC/USD buy fills gross and the venue
    /// holds 0.0001995 -- the fee in kind. That is `CryptoFee`, and two identical passes adopt
    /// it with no policy declared: book offset -0.0000005, break resolved.
    #[test]
    fn an_in_kind_crypto_fee_is_sighted_and_adopted() {
        use crate::discrepancy::{AdoptLedger, Resolution, Transition, to_events, transitions};
        use taji_brokerage::intent::Instrument;
        let gross = Decimal::new(2, 4);
        let net = Decimal::new(199_500, 9);
        let local = bought(
            taji_brokerage::ids::mint("intent"),
            "BTC/USD",
            gross,
            crypto_buy(gross),
        );
        let res = one_pass(&local, "BTC/USD", net);
        assert_eq!(
            sighted(&res.findings),
            BTreeMap::from([(
                "BTC/USD".to_string(),
                (DiscrepancyKind::CryptoFee, gross, net)
            )])
        );
        let PassFindings::Compared { sightings, .. } = &res.findings else {
            unreachable!()
        };
        let adoptable = BTreeMap::from([(
            "BTC/USD".to_string(),
            Instrument::Crypto {
                pair: "BTC/USD".into(),
            },
        )]);
        let first = transitions(
            "5RH00000",
            &BTreeMap::new(),
            sightings,
            now(),
            &BTreeMap::new(),
            &adoptable,
            &[],
            &BTreeMap::new(),
        );
        let open = apply(&BTreeMap::new(), &first, now());
        let second = transitions(
            "5RH00000",
            &open,
            sightings,
            now(),
            &BTreeMap::new(),
            &adoptable,
            &[],
            &BTreeMap::new(),
        );
        assert!(
            second.iter().any(|t| matches!(
                t,
                Transition::Adopted {
                    ledger: AdoptLedger::LegOffset { .. },
                    ..
                }
            )),
            "{second:?}"
        );
        let rows = to_events("5RH00000", now(), &second, "first", &BTreeSet::new());
        assert!(rows.iter().any(|r| matches!(
            &r.kind,
            EventKind::PositionAdjusted {
                body: crate::event::AdjustmentBody::LegOffset { quantity_delta, .. },
                reason,
                ..
            } if *quantity_delta == Decimal::new(-500, 9) && reason.starts_with("in-kind crypto fee")
        )));
        assert!(rows.iter().any(|r| matches!(
            &r.kind,
            EventKind::DiscrepancyResolved {
                resolution: Resolution::Adopted,
                ..
            }
        )));
    }

    /// Measured: the venue truncates each execution, so three executions may hold
    /// three units under the ceiling's net; the same gap on one execution is short.
    #[test]
    fn the_fee_slack_is_one_unit_per_execution() {
        let gross = Decimal::new(1, 3);
        let held = Decimal::new(997_498, 9);
        let mut local = bought(
            taji_brokerage::ids::mint("intent"),
            "BTC/USD",
            Decimal::new(11_702, 8),
            crypto_buy(gross),
        );
        let terminal = local.pop().unwrap();
        for (id, qty) in [(4, Decimal::new(11_702, 8)), (5, Decimal::new(76_596, 8))] {
            let mut fill = local[2].clone();
            fill.id = EventId(id);
            if let EventKind::LegFilled {
                quantity,
                execution_id,
                ..
            } = &mut fill.kind
            {
                *quantity = qty;
                *execution_id = format!("B{id}");
            }
            local.push(fill);
        }
        local.push(Event {
            id: EventId(6),
            ..terminal
        });
        assert_eq!(
            only_kind(&one_pass(&local, "BTC/USD", held).findings),
            Some(DiscrepancyKind::CryptoFee)
        );
        let one = bought(
            taji_brokerage::ids::mint("intent"),
            "BTC/USD",
            gross,
            crypto_buy(gross),
        );
        assert_eq!(
            only_kind(&one_pass(&one, "BTC/USD", held).findings),
            Some(DiscrepancyKind::QuantityShort)
        );
    }

    /// The same buy journaled with its fee in kind books the net the venue holds: no break.
    #[test]
    fn a_fee_in_kind_on_file_sights_nothing() {
        let gross = Decimal::new(2, 4);
        let net = Decimal::new(199_500, 9);
        let mut local = bought(
            taji_brokerage::ids::mint("intent"),
            "BTC/USD",
            gross,
            crypto_buy(gross),
        );
        if let EventKind::LegFilled { fee_in_kind, .. } = &mut local[2].kind {
            *fee_in_kind = Some(gross - net);
        }
        let res = one_pass(&local, "BTC/USD", net);
        assert!(clean(&res.findings), "{:?}", res.findings);
    }

    /// Nothing books a fee before it is measured, so a venue holding more than booked is an
    /// excess, never a fee.
    #[test]
    fn a_crypto_excess_within_the_ceiling_is_not_a_fee() {
        let booked = Decimal::new(9_975, 7);
        let local = bought(
            taji_brokerage::ids::mint("intent"),
            "BTC/USD",
            booked,
            crypto_buy(booked),
        );
        assert_eq!(
            only_kind(&one_pass(&local, "BTC/USD", Decimal::new(9_985, 7)).findings),
            Some(DiscrepancyKind::QuantityExcess)
        );
    }

    /// A crypto buy of `buy`, then a sell of `sell` on a second intent, journaled gross.
    fn bought_and_sold(buy: Decimal, sell: Decimal) -> Vec<Event> {
        let mut local = bought(
            taji_brokerage::ids::mint("intent"),
            "BTC/USD",
            buy,
            crypto_buy(buy),
        );
        let mut kind = crypto_buy(sell);
        if let OrderKind::Order { side, .. } = &mut kind {
            *side = Side::Sell;
        }
        for (n, mut e) in bought(taji_brokerage::ids::mint("intent"), "BTC/USD", sell, kind)
            .into_iter()
            .enumerate()
        {
            e.id = EventId(5 + n as i64);
            match &mut e.kind {
                EventKind::OrderAcked { order_id, .. }
                | EventKind::OrderTerminated { order_id, .. } => *order_id = "S".into(),
                EventKind::LegFilled {
                    order_id,
                    execution_id,
                    side,
                    ..
                } => {
                    *order_id = "S".into();
                    *execution_id = "S".into();
                    *side = Side::Sell;
                }
                _ => {}
            }
            local.push(e);
        }
        local
    }

    /// C3: the buy's fee is the dust its sell leaves, whatever the leg's net is now: a flat
    /// venue is the fee, not a missing position.
    #[test]
    fn the_dust_a_sell_leaves_is_a_fee() {
        let local = bought_and_sold(Decimal::new(1_000_000, 9), Decimal::new(998_000, 9));
        assert_eq!(
            only_kind(&one_pass(&local, "BTC/USD", Decimal::ZERO).findings),
            Some(DiscrepancyKind::CryptoFee)
        );
    }

    /// The fee is bounded by the buys it belongs to, not the net a partial sell leaves.
    #[test]
    fn a_partial_sell_short_by_the_buys_fee_is_a_fee() {
        let local = bought_and_sold(Decimal::ONE, Decimal::new(9, 1));
        assert_eq!(
            only_kind(&one_pass(&local, "BTC/USD", Decimal::new(975, 4)).findings),
            Some(DiscrepancyKind::CryptoFee)
        );
    }

    /// C9: a person's leg has no owner by design (only a seat claims a key), and every pass
    /// re-runs the fold, so an unclaimed key's adjustment is no warning.
    #[test]
    fn the_fold_says_nothing_of_an_unclaimed_keys_adjustment() {
        let gross = Decimal::new(2, 4);
        let mut local = bought(
            taji_brokerage::ids::mint("intent"),
            "BTC/USD",
            gross,
            crypto_buy(gross),
        );
        if let EventKind::IntentReceived { intent } = &mut local[0].kind {
            intent.source = taji_brokerage::intent::OrderSource::Human;
        }
        local.push(ev(
            5,
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "in-kind crypto fee".into(),
                adjustment_id: "adopt:fee".into(),
                body: AdjustmentBody::LegOffset {
                    instrument_id: "BTC/USD".into(),
                    instrument: Instrument::Crypto {
                        pair: "BTC/USD".into(),
                    },
                    quantity_delta: Decimal::new(-500, 9),
                },
            },
        ));
        let lines: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let subscriber = CapturingSubscriber {
            lines: lines.clone(),
        };
        tracing::subscriber::with_default(subscriber, || Projections::from_events(&local));
        let lines = lines.lock().unwrap();
        assert!(
            !lines
                .iter()
                .any(|l| l.contains("source-less filled adjustment")),
            "{lines:?}"
        );
    }

    /// Once a buy's fee is adopted no fee is left to measure: the leg short again, with no new
    /// buy, is an ordinary shortfall.
    #[test]
    fn a_measured_leg_short_again_is_no_fee() {
        let gross = Decimal::new(2, 4);
        let mut local = bought(
            taji_brokerage::ids::mint("intent"),
            "BTC/USD",
            gross,
            crypto_buy(gross),
        );
        let break_id = uuid::Uuid::from_u128(7);
        local.push(ev(
            5,
            EventKind::DiscrepancyOpened {
                discrepancy: Discrepancy {
                    break_id,
                    account: "5RH00000".into(),
                    instrument: "BTC/USD".into(),
                    owner: None,
                    kind: DiscrepancyKind::CryptoFee,
                    expected: gross,
                    actual: Decimal::new(199_500, 9),
                    structure: vec![],
                },
                quiet: QuietMark {
                    last_order_event: 4,
                    venue_cum: Decimal::ZERO,
                    in_flight: Decimal::ZERO,
                },
            },
        ));
        local.push(ev(
            6,
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "in-kind crypto fee".into(),
                adjustment_id: format!("adopt:{break_id}"),
                body: AdjustmentBody::LegOffset {
                    instrument_id: "BTC/USD".into(),
                    instrument: Instrument::Crypto {
                        pair: "BTC/USD".into(),
                    },
                    quantity_delta: Decimal::new(-500, 9),
                },
            },
        ));
        assert!(
            clean(&one_pass(&local, "BTC/USD", Decimal::new(199_500, 9)).findings),
            "the adopted fee leaves the leg at the venue's net"
        );
        assert_eq!(
            only_kind(&one_pass(&local, "BTC/USD", Decimal::new(199_000, 9)).findings),
            Some(DiscrepancyKind::QuantityShort)
        );
    }

    /// Boot replays the account files one after another, so an account's rows come back under
    /// other ids than the interleaved ones they were written with: the quiet mark a sighting
    /// persists must read the same across that renumbering.
    #[test]
    fn the_quiet_mark_survives_the_renumbering_of_a_replay() {
        let gross = Decimal::new(2, 4);
        let written = bought(
            taji_brokerage::ids::mint("intent"),
            "BTC/USD",
            gross,
            crypto_buy(gross),
        );
        let replayed: Vec<Event> = (written.iter().cloned())
            .map(|mut e| {
                e.id = EventId(e.id.0 * 10);
                e
            })
            .collect();
        let quiet = |local: &[Event]| match one_pass(local, "BTC/USD", Decimal::ZERO).findings {
            PassFindings::Compared { sightings, .. } => {
                sightings.into_iter().map(|(_, q)| q).collect::<Vec<_>>()
            }
            PassFindings::Reserved { reason, .. } => panic!("{reason}"),
        };
        let before = quiet(&written);
        assert_eq!(before.len(), 1, "{before:?}");
        assert_eq!(before, quiet(&replayed));
    }

    /// The per-buy allowance is the venue's finest unit, never the unit of the numbers' own
    /// scale: a whole coin, or a tenth of one, missing is no fee.
    #[test]
    fn a_coarse_gap_on_a_whole_coin_buy_is_no_fee() {
        for (bought_qty, venue, kind) in [
            (
                Decimal::ONE,
                Decimal::ZERO,
                DiscrepancyKind::PositionMissing,
            ),
            (
                Decimal::ONE,
                Decimal::new(9, 1),
                DiscrepancyKind::QuantityShort,
            ),
            (
                Decimal::from(5),
                Decimal::from(4),
                DiscrepancyKind::QuantityShort,
            ),
        ] {
            let local = bought(
                taji_brokerage::ids::mint("intent"),
                "BTC/USD",
                bought_qty,
                crypto_buy(bought_qty),
            );
            assert_eq!(
                only_kind(&one_pass(&local, "BTC/USD", venue).findings),
                Some(kind),
                "bought {bought_qty}, venue {venue}"
            );
        }
    }

    /// The fee predicate is crypto's alone and bounded: the same ratio on an equity leg, or a
    /// crypto leg 1% short, stays `QuantityShort`.
    #[test]
    fn only_a_crypto_leg_within_the_ceiling_is_a_fee() {
        let gross = Decimal::new(2, 4);
        let equity = bought(
            taji_brokerage::ids::mint("intent"),
            "QQQ",
            gross,
            equity_intent(uuid::Uuid::nil()).kind,
        );
        assert_eq!(
            only_kind(&one_pass(&equity, "QQQ", Decimal::new(199_500, 9)).findings),
            Some(DiscrepancyKind::QuantityShort)
        );
        let crypto = bought(
            taji_brokerage::ids::mint("intent"),
            "BTC/USD",
            gross,
            crypto_buy(gross),
        );
        assert_eq!(
            only_kind(&one_pass(&crypto, "BTC/USD", Decimal::new(198_000, 9)).findings),
            Some(DiscrepancyKind::QuantityShort)
        );
    }

    /// A bracket whose entry filled and is on file, no terminal, `filed` after
    /// it, read off a parent snapshot carrying the entry, the take and `stop`
    /// as named legs.
    fn group_pass(
        take_state: &str,
        stop: LegState,
        positions: &[InstrumentPosition],
        filed: Vec<EventKind>,
    ) -> ReconcileResult {
        use taji_brokerage::EquitySession;
        use taji_brokerage::execution::LegRole;
        use taji_brokerage::intent::{
            Exec, Instrument, OrderIntent, OrderKind, OrderSource, Stop, Tif, Tranche,
        };
        let x = uuid::Uuid::nil();
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: x,
            account: "5RH00000".into(),
            source: OrderSource::Human,
            ref_price: Decimal::new(100, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "KO".into(),
                },
                side: Side::Buy,
                qty: Decimal::new(10, 0),
                entry: Some(Exec::Limit(Decimal::new(100, 0))),
                exits: vec![Tranche {
                    qty: Decimal::new(10, 0),
                    take: Some(Decimal::new(110, 0)),
                    stop: Stop {
                        price: Decimal::new(90, 0),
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
        };
        let entry = LegState {
            role: Some(LegRole::Entry),
            ..leg_state("KO", Side::Buy, "P", Decimal::new(10, 0))
        };
        let mut local = vec![
            ev(1, EventKind::IntentReceived { intent }),
            ev(2, acked(x, "P")),
            ev(
                3,
                EventKind::LegFilled {
                    intent_id: x,
                    broker: "first".into(),
                    order_id: "P".into(),
                    instrument_id: "KO".into(),
                    side: Side::Buy,
                    price: Decimal::new(2100000, 2),
                    quantity: Decimal::new(10, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "P".into(),
                    fill_source: FillSource::BrokerWire,
                    role: Some(LegRole::Entry),
                    tranche: None,
                },
            ),
        ];
        local.extend(filed.into_iter().zip(4..).map(|(k, id)| ev(id, k)));
        let take = LegState {
            role: Some(LegRole::Take),
            order_id: Some("T".into()),
            state: Some(take_state.into()),
            ..leg_state_no_execs("KO", Side::Sell)
        };
        let broker = vec![snapshot("P", None, "filled", vec![entry, take, stop])];
        run(
            "5RH00000",
            &local,
            &broker,
            positions,
            &BTreeMap::from([(x, None)]),
            "first",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        )
    }

    /// A bracket's exit fills: the pass journals the stop's execution under
    /// the group's intent and the stop's order id, then the group's one
    /// terminal, and the book it reads is flat with no break.
    #[test]
    fn a_groups_terminal_waits_for_its_exit_and_journals_the_exits_fill() {
        use taji_brokerage::execution::LegRole;
        let stop = LegState {
            role: Some(LegRole::Stop),
            order_id: Some("S".into()),
            state: Some("filled".into()),
            ..leg_state("KO", Side::Sell, "S-1", Decimal::new(10, 0))
        };
        let pass = group_pass("canceled", stop, &[], vec![]);
        let stops: Vec<&EventKind> = pass
            .synthetic_events
            .iter()
            .map(|e| &e.kind)
            .filter(|k| {
                matches!(
                    k,
                    EventKind::LegFilled {
                        role: Some(LegRole::Stop),
                        ..
                    }
                )
            })
            .collect();
        assert!(
            matches!(stops.as_slice(), [EventKind::LegFilled {
                intent_id,
                order_id,
                side: Side::Sell,
                execution_id,
                ..
            }] if intent_id.is_nil() && order_id == "S" && execution_id == "S-1"),
            "one stop fill under the group: {:?}",
            pass.synthetic_events
        );
        let terminals: Vec<&EventKind> = pass
            .synthetic_events
            .iter()
            .map(|e| &e.kind)
            .filter(|k| matches!(k, EventKind::OrderTerminated { .. }))
            .collect();
        assert!(
            matches!(
                terminals.as_slice(),
                [EventKind::OrderTerminated {
                    state: TerminalState::Filled,
                    ..
                }]
            ),
            "{terminals:?}"
        );
        assert!(clean(&pass.findings), "{:?}", pass.findings);
    }

    /// An exit's fill on file under its own order id squares with the venue's
    /// leg for that member, and the canceled take's empty leg with nothing:
    /// the pass compares clean and writes the group's terminal.
    #[test]
    fn a_groups_exit_fill_on_file_under_its_member_id_squares() {
        use taji_brokerage::execution::LegRole;
        let stop = LegState {
            role: Some(LegRole::Stop),
            order_id: Some("S".into()),
            state: Some("filled".into()),
            ..leg_state("KO", Side::Sell, "S-1", Decimal::new(10, 0))
        };
        let filed = EventKind::LegFilled {
            intent_id: uuid::Uuid::nil(),
            broker: "first".into(),
            order_id: "S".into(),
            instrument_id: "KO".into(),
            side: Side::Sell,
            price: Decimal::new(2100000, 2),
            quantity: Decimal::new(10, 0),
            fee: None,
            fee_in_kind: None,
            execution_id: "S-1".into(),
            fill_source: FillSource::ReconcilerDiscovery,
            role: Some(LegRole::Stop),
            tranche: None,
        };
        let pass = group_pass("canceled", stop, &[], vec![filed]);
        assert!(clean(&pass.findings), "{:?}", pass.findings);
        assert!(
            pass.synthetic_events.iter().any(|e| matches!(
                e.kind,
                EventKind::OrderTerminated {
                    state: TerminalState::Filled,
                    ..
                }
            )),
            "{:?}",
            pass.synthetic_events
        );
    }

    /// A working stop keeps the group open: no terminal, however filled the
    /// parent reads.
    #[test]
    fn a_working_exit_keeps_its_group_open() {
        use taji_brokerage::execution::LegRole;
        let stop = LegState {
            role: Some(LegRole::Stop),
            order_id: Some("S".into()),
            state: Some("new".into()),
            ..leg_state_no_execs("KO", Side::Sell)
        };
        let pass = group_pass("new", stop, &[leg_pos("KO", 10)], vec![]);
        assert!(
            !pass
                .synthetic_events
                .iter()
                .any(|e| matches!(e.kind, EventKind::OrderTerminated { .. })),
            "{:?}",
            pass.synthetic_events
        );
        assert!(clean(&pass.findings), "{:?}", pass.findings);
    }

    fn acked_native(iid: uuid::Uuid, order_id: &str, native: Option<&str>) -> Vec<Event> {
        vec![
            ev(
                1,
                EventKind::IntentReceived {
                    intent: equity_intent(iid),
                },
            ),
            ev(
                2,
                EventKind::OrderAcked {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: order_id.into(),
                    native_id: native.map(Into::into),
                },
            ),
        ]
    }

    fn pass(local: &[Event], broker: &[OrderSnapshot]) -> ReconcileResult {
        let refs = local
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::IntentReceived { intent } => Some((intent.intent_id, None)),
                _ => None,
            })
            .collect();
        run(
            "5RH00000",
            local,
            broker,
            &[],
            &refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now(),
        )
    }

    #[test]
    fn an_acked_order_with_a_native_id_gone_from_the_lists_ages_out() {
        let iid = taji_brokerage::ids::mint("intent");
        let res = pass(&acked_native(iid, "o-1", Some("N-1")), &[]);
        let kinds: Vec<&EventKind> = res.synthetic_events.iter().map(|e| &e.kind).collect();
        assert_eq!(
            kinds,
            [&EventKind::OrderTerminated {
                intent_id: iid,
                order_id: "o-1".into(),
                state: TerminalState::Unknown,
                terminal_source: TerminalSource::ReconcilerCorrection,
                broker: "third".into(),
                why: Some("aged out of the venue's lists (native id N-1)".into()),
            }]
        );
        assert!(clean(&res.findings), "{:?}", res.findings);
    }

    fn replaced_ev(iid: uuid::Uuid, old: &str, new: &str) -> Event {
        ev(
            3,
            EventKind::OrderReplaced {
                intent_id: iid,
                old_order_id: old.into(),
                new_order_id: new.into(),
                new_ref: None,
                basis: 0,
                limit_price: None,
                stop_price: None,
                broker: "third".into(),
            },
        )
    }

    /// A held exit moved in place or re-keyed keeps the intent at its parent;
    /// a venue that lists only the parent never ages the bracket out.
    #[test]
    fn a_replaced_leg_the_venue_lists_only_inside_its_parent_never_ages_out() {
        for new in ["C", "C2"] {
            let iid = taji_brokerage::ids::mint("intent");
            let mut local = acked_native(iid, "P", Some("N-P"));
            local.push(replaced_ev(iid, "C", new));
            let res = pass(&local, &[snapshot("P", None, "new", vec![])]);
            assert!(
                !res.synthetic_events
                    .iter()
                    .any(|e| matches!(e.kind, EventKind::OrderTerminated { .. })),
                "{new}: {:?}",
                res.synthetic_events
            );
        }
    }

    /// A venue that echoes no ref lists a fan-out of ours as its members, each
    /// an order of its own: the parent its acked id names is still listed.
    #[test]
    fn a_fan_out_listed_as_its_members_never_ages_out() {
        let iid = taji_brokerage::ids::mint("intent");
        let local = acked_native(iid, "fan:A,B", Some("fan:A,B"));
        let member = |id: &str, state: &str| snapshot(id, None, state, vec![]);
        let ended = |listed: &[OrderSnapshot]| -> Vec<TerminalState> {
            (pass(&local, listed).synthetic_events.iter())
                .filter_map(|e| match &e.kind {
                    EventKind::OrderTerminated { state, .. } => Some(*state),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(ended(&[member("B", "new"), member("A", "filled")]), []);
        assert_eq!(
            ended(&[member("A", "canceled"), member("B", "canceled")]),
            [TerminalState::Canceled]
        );
    }

    #[test]
    fn a_rekeyed_entry_gone_from_the_lists_ages_out() {
        let iid = taji_brokerage::ids::mint("intent");
        let mut local = acked_native(iid, "P", Some("N-P"));
        local.push(replaced_ev(iid, "P", "P2"));
        let res = pass(&local, &[]);
        let kinds: Vec<&EventKind> = res.synthetic_events.iter().map(|e| &e.kind).collect();
        assert_eq!(
            kinds,
            [&EventKind::OrderTerminated {
                intent_id: iid,
                order_id: "P2".into(),
                state: TerminalState::Unknown,
                terminal_source: TerminalSource::ReconcilerCorrection,
                broker: "third".into(),
                why: Some("aged out of the venue's lists (native id P2)".into()),
            }]
        );
    }

    #[test]
    fn an_acked_order_without_a_native_id_gone_from_the_lists_is_lost() {
        let iid = taji_brokerage::ids::mint("intent");
        let res = pass(&acked_native(iid, "o-1", None), &[]);
        assert!(
            res.synthetic_events.is_empty(),
            "{:?}",
            res.synthetic_events
        );
        assert_eq!(
            only_kind(&res.findings),
            Some(DiscrepancyKind::OrderMissing)
        );
    }

    #[test]
    fn a_native_id_the_ack_lacked_is_journaled_once() {
        let iid = taji_brokerage::ids::mint("intent");
        let mut listed = snapshot("o-1", None, "confirmed", vec![]);
        listed.native_id = Some("N-1".into());
        let learned = EventKind::NativeIdLearned {
            intent_id: iid,
            broker: "third".into(),
            order_id: "o-1".into(),
            native_id: "N-1".into(),
        };
        let mut local = acked_native(iid, "o-1", None);
        let first = pass(&local, std::slice::from_ref(&listed));
        let kinds: Vec<&EventKind> = first.synthetic_events.iter().map(|e| &e.kind).collect();
        assert_eq!(kinds, [&learned]);
        local.push(ev(3, learned));
        assert!(pass(&local, &[listed]).synthetic_events.is_empty());
    }

    /// A single-leg order's lifecycle contradiction reserves the pass as a spread's does; a
    /// notional order has no quantity to over-fill.
    #[test]
    fn a_single_leg_orders_lifecycle_contradiction_is_reserved() {
        let iid = taji_brokerage::ids::mint("intent");
        let over = bought(iid, "BTC/USD", Decimal::TWO, crypto_buy(Decimal::ONE));
        let res = one_pass(&over, "BTC/USD", Decimal::TWO);
        assert!(
            reserved_reason(&res.findings).contains("OverFill"),
            "{:?}",
            res.findings
        );
        let mut kind = equity_intent(iid).kind;
        let OrderKind::Order { qty, notional, .. } = &mut kind else {
            unreachable!()
        };
        (*qty, *notional) = (Decimal::ZERO, Some(Decimal::new(100, 0)));
        let spent = bought(iid, "QQQ", Decimal::new(2, 1), kind);
        let res = one_pass(&spent, "QQQ", Decimal::new(2, 1));
        assert!(clean(&res.findings), "{:?}", res.findings);
    }

    fn aged_out(iid: uuid::Uuid) -> EventKind {
        EventKind::OrderTerminated {
            intent_id: iid,
            order_id: "o-1".into(),
            state: TerminalState::Unknown,
            terminal_source: TerminalSource::ReconcilerCorrection,
            broker: "third".into(),
            why: Some("aged out of the venue's lists (native id N-1)".into()),
        }
    }

    /// The venue reports a fill on an order Taji already closed: by its own terminal, by a
    /// replace, or by an age-out to `Unknown`. The fill is journaled each time; only the
    /// `Unknown` takes the venue's terminal, under a dedupe key apart from its own.
    #[test]
    fn a_fill_reported_after_the_order_closed_is_journaled() {
        fn canceled(iid: uuid::Uuid) -> EventKind {
            EventKind::OrderTerminated {
                intent_id: iid,
                order_id: "o-1".into(),
                state: TerminalState::Canceled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "third".into(),
                why: None,
            }
        }
        fn retired(iid: uuid::Uuid) -> EventKind {
            replaced_ev(iid, "o-1", "o-2").kind
        }
        let closings = [
            (canceled as fn(uuid::Uuid) -> EventKind, None),
            (retired, None),
            (aged_out, Some(TerminalState::Filled)),
        ];
        for (closing, upgrade) in closings {
            let iid = taji_brokerage::ids::mint("intent");
            let mut local = acked_native(iid, "o-1", Some("N-1"));
            local.push(ev(3, closing(iid)));
            let broker = [
                snapshot(
                    "o-1",
                    None,
                    "filled",
                    vec![leg_state("QQQ", Side::Buy, "e-1", Decimal::ONE)],
                ),
                snapshot("o-2", None, "new", vec![]),
            ];
            let res = pass(&local, &broker);
            let fills = (res.synthetic_events.iter())
                .filter(|e| matches!(&e.kind, EventKind::LegFilled { execution_id, .. } if execution_id == "e-1"))
                .count();
            assert_eq!(fills, 1, "{:?}", res.synthetic_events);
            let terminals: Vec<&NewEvent> = (res.synthetic_events.iter())
                .filter(|e| matches!(e.kind, EventKind::OrderTerminated { .. }))
                .collect();
            let states: Vec<TerminalState> = (terminals.iter())
                .filter_map(|e| match e.kind {
                    EventKind::OrderTerminated { state, .. } => Some(state),
                    _ => None,
                })
                .collect();
            assert_eq!(
                states,
                Vec::from_iter(upgrade),
                "{:?}",
                res.synthetic_events
            );
            for t in terminals {
                assert_ne!(
                    crate::event::dedupe_keys(t),
                    crate::event::dedupe_keys(&NewEvent::new("5RH00000", now(), closing(iid))),
                    "the upgrade must not dedupe against the Unknown it replaces"
                );
            }
        }
    }
}
