//! Neutral event vocabulary. Money-path events are self-contained JSONB rows
//! (internally-tagged) — a corrupted row loud-fails (deny_unknown_fields via
//! the owned taji types). `EventKind` is deliberately exhaustive: every new
//! durable kind must make downstream money-state folds fail to compile until
//! they classify it explicitly, in the same change.

use rust_decimal::Decimal;
use taji_brokerage::FillSource;
use taji_brokerage::intent::{OrderIntent, OrderSource, Side};
use uuid::Uuid;

/// Commit cursor. Commit order (`id` ASC) != business time (`ts`).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub struct EventId(pub i64);

/// Provenance of a terminal — synthesized truth is NEVER mistaken for wire
/// truth. 4 variants, so a Correction and a LostIntent stay distinct.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub enum TerminalSource {
    /// The wire dispatch call site in `AccountActor::handle`: a broker-delivered
    /// terminal (REST poll / WS) -- see [`crate::gate::RejectReason::VenueRefused`]
    /// for every producer.
    BrokerWire,
    /// Reconciler Phase C: local had an ack but no terminal; broker shows terminal.
    ReconcilerCorrection,
    /// Reconciler Phase A: intent written, no broker order materialized (LOST).
    ReconcilerLostIntent,
    /// Reconciler Phase F: a human flattened our seat position.
    HumanReported,
    /// The settlement step -- a 0DTE expiry cash-settled to flat. The
    /// provenance of a `ComboSettlement` `PositionAdjusted` body. Distinct from
    /// `HumanReported` even though both synthesize a `PositionAdjusted`: a
    /// settlement is NORMAL nightly operation (silent notify), a human
    /// flatten is a stop-the-line event (paged + halted). Never appears on an
    /// `OrderTerminated` (settlement produces no venue order -- quantities only).
    Settlement,
}

/// Neutral terminal states. `Unknown` = wire outcome indeterminate; the
/// reconciler owns resolution.
///
/// # Not a duplicate of [`OrderState`](crate::lifecycle::OrderState)
/// This is the journal-bound **claim** vocabulary: what a wire, a reconciler
/// or a human ASSERTED about an order's ending, frozen into a row the moment
/// it was written. `OrderState` is the **resolved truth** the fold derives,
/// in which executions outrank claims -- so the two legitimately disagree
/// (a `Canceled` claim over complete legs resolves to `Filled`), and that
/// disagreement is information the reconciler reads, not noise to average
/// away.
///
/// The shapes differ for the same reason: `TerminalState` is a strict subset
/// carrying only endings, because a journal row must never record a
/// non-terminal position. Merging the two would let `PendingIntent` /
/// `Acked` / `PartiallyFilled` into journal rows, and is refused. The one
/// legal bridge is `impl From<TerminalState> for OrderState`
/// (`crate::lifecycle`); there is no reverse.
///
/// Being journal-bound, this type is under the vocabulary law: serde-derived,
/// `deny_unknown_fields` on its containers, additive changes only: 0.1.0
/// retains journals. `OrderState` carries no serde at all and is
/// permanently outside that law.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub enum TerminalState {
    Filled,
    Canceled,
    Rejected,
    Expired,
    Unknown,
    /// The venue is DONE with this order and it executed strictly more than
    /// nothing and strictly less than everything, by a word that is neither a
    /// cancel nor an expiry. Adapters report it as the wire string
    /// `"terminal_partial"` (each declaring adapter's `TERMINAL_PARTIAL_STATE`),
    /// which [`crate::reconcile`]'s `map_broker_terminal` maps here.
    ///
    /// **The executed quantities are this order's `LegFilled` rows, and nowhere
    /// else.** The variant is deliberately FIELDLESS: a quantity here would be a
    /// second record of a number the fills already carry, free to disagree with
    /// them, and it would cost this enum its `Copy` at every one of its match
    /// sites. Every fold that needs quantities already computes them from fills.
    ///
    /// **A cancel or an expiry over a fill is not this variant:** it keeps
    /// `Canceled` or `Expired`, and the fold reads it over the fills as
    /// `OrderState::TerminalPartial`, the venue's word kept on its
    /// `terminal_claim`.
    /// Semantics, applied uniformly at every match site: it answers "is the
    /// venue done with this order" exactly like `Expired`, and "did everything
    /// execute" exactly like NOT-`Filled`.
    PartiallyFilled,
}

/// Money-path event vocabulary. Internally tagged so each JSONB row is
/// self-contained. Per-leg execution events (`LegFilled`); `OrderAcked` is
/// split from the intent.
///
/// THIS VOCABULARY IS APPEND-ONLY: from 0.1.0 every account's journal is a
/// retained file, `<state_dir>/journal/<account>.jsonl`, live accounts' included.
/// A recorded row is never rewritten -- there is no payload migration, no
/// `schema_version`, and no version-dispatching reader, so the payload shape
/// of every variant 0.1.0 wrote is FROZEN, and `taji-trading`'s
/// `tests/fixtures/journal-0.1.0.jsonl` replays one row of each. Changing one
/// is expressed as a new variant with a semantic name, with the old variant
/// kept in this enum, decoded only and never constructed. A reader older than
/// the journal refuses it loudly at the first variant it does not know.
///
/// Its `JsonSchema` is of the kinds a strategy's feed is told alone.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", deny_unknown_fields)]
// The journal's public event type, built and matched at some 400 sites; boxing `intent` changes them all.
#[allow(clippy::large_enum_variant)]
pub enum EventKind {
    /// Durably committed BEFORE any broker POST (intent-before-wire).
    #[schemars(skip)]
    IntentReceived { intent: OrderIntent },
    /// Broker acknowledged; `order_id` assigned. `native_id` is the venue's own
    /// id for the order (`OrderSnapshot::native_id`), `None` until the venue
    /// named one; a later [`EventKind::NativeIdLearned`] then records it.
    #[schemars(skip)]
    OrderAcked {
        intent_id: Uuid,
        broker: String,
        order_id: String,
        native_id: Option<String>,
    },
    /// The venue's own id for an acked order whose ack carried none. Once per
    /// order (dedupe `(broker, "native:{order_id}")`). Fold contract: a NO-OP on
    /// every position store; [`native_ids`] reads it.
    #[schemars(skip)]
    NativeIdLearned {
        intent_id: Uuid,
        broker: String,
        order_id: String,
        native_id: String,
    },
    /// An order the venue held and Taji never placed, adopted into `intent_id`
    /// by the act that first asked of it (its `OrderAcked` names `order_id`).
    /// `ref_id` is the venue's own echo for the order, the forgery guard's
    /// authority for `order_id` in place of the ref the adapter would stake.
    /// Once per order (dedupe `(broker, "adopted:{order_id}")`). Fold contract:
    /// a NO-OP on every position store.
    #[schemars(skip)]
    OrderAdopted {
        intent_id: Uuid,
        broker: String,
        order_id: String,
        ref_id: Option<String>,
    },
    /// One per-leg execution (dedup key `(broker, execution_id)`).
    ///
    /// `broker` is the VENUE tag on EVERY fill — including reconcile
    /// D4-synthesized ones (the venue broker enters the pure `run()` as
    /// data), so a fill-patch discovery of an execution already journaled
    /// COLLIDES on `(broker, execution_id)` instead of double-journaling
    /// under a `"reconciler"` namespace (the read-vs-commit double-count the
    /// F1 skip alone protected). PROVENANCE (who observed the fill) is
    /// `fill_source` — its own dimension, mirroring `OrderTerminated`'s
    /// `terminal_source`.
    LegFilled {
        intent_id: Uuid,
        broker: String,
        /// The member order that executed (a group's child, else the order).
        order_id: String,
        /// Broker-opaque instrument identity: an options leg id or a futures
        /// contract.
        instrument_id: String,
        side: Side,
        price: Decimal,
        quantity: Decimal,
        /// All-in fee for this fill when the broker reports one (a futures
        /// adapter reports a per-side `totalFee`). `None` for options fills,
        /// which carry no per-execution fee.
        fee: Option<Decimal>,
        /// Base units the venue withheld from the units this execution received
        /// (a crypto buy's fee taken in the asset). `quantity` stays gross; the
        /// position moves by `quantity - fee_in_kind`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fee_in_kind: Option<Decimal>,
        execution_id: String,
        /// Who observed this execution. Hard field, no serde default:
        /// the payload has one shape.
        fill_source: FillSource,
        /// The executing member's part in its group (`LegState::role`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<taji_brokerage::execution::LegRole>,
        /// The executing member's tranche index (`LegState::tranche`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tranche: Option<u32>,
    },
    /// The venue corrected the `LegFilled` journaled as `replaces` (the first
    /// execution of its chain) with `execution_id`: its price, quantity and fee
    /// replace that fill's in every position store, never adding a second.
    /// Dedupe `(broker, execution_id)`, the fills' namespace.
    #[schemars(skip)]
    FillCorrected {
        intent_id: Uuid,
        broker: String,
        order_id: String,
        execution_id: String,
        replaces: String,
        price: Decimal,
        quantity: Decimal,
        fee: Option<Decimal>,
    },
    /// Terminal for the whole (possibly multi-leg) order.
    ///
    /// Structurally deduped — at most ONE terminal per venue order, at most one LOST
    /// terminal per intent (see `dedupe_keys`). `broker` is the VENUE tag
    /// (`ops.broker_id()`: "first"/"sim"/...) stamped by EVERY writer,
    /// including reconciler-synthesized terminals (the venue broker enters the
    /// pure `run()` as data) — a terminal is a VENUE fact and names its venue;
    /// PROVENANCE (who observed it) is `terminal_source`. Identical venue tags
    /// are what make a BrokerWire terminal and a ReconcilerCorrection terminal
    /// for the same order COLLIDE on the dedupe key instead of both
    /// journaling (double `Filled` -> double `held` increment -> false
    /// `PositionLimit` lockout). Hard field, no serde
    /// default: the payload has one shape.
    ///
    /// A terminal on an intent says no member of it works at the venue; for a
    /// group that is the parent's state once every child is terminal
    /// (`reconcile::terminal_of`). It is never the entry's fill.
    OrderTerminated {
        intent_id: Uuid,
        order_id: String,
        state: TerminalState,
        terminal_source: TerminalSource,
        /// Venue broker tag (`ops.broker_id()`), matching the ack/fill rows.
        broker: String,
        /// The venue's own words on a refusal (`OrderSnapshot::why`, a
        /// refused place's text); `None` where it gave none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    /// Risk-gate rejection (carries the taxonomy tag).
    #[schemars(skip)]
    IntentRejected {
        intent_id: Uuid,
        reason: crate::gate::RejectReason,
    },
    /// A reconcile pass sighted a per-leg break no open break covers
    /// ([`crate::discrepancy`]). Fold contract for this and the four lifecycle kinds below: a
    /// NO-OP on every position store; [`crate::discrepancy::open_breaks`] is their one fold.
    #[schemars(skip)]
    DiscrepancyOpened {
        discrepancy: crate::discrepancy::Discrepancy,
        quiet: crate::discrepancy::QuietMark,
    },
    /// An open, unconfirmed break was sighted again with something changed.
    #[schemars(skip)]
    DiscrepancySighted {
        discrepancy: crate::discrepancy::Discrepancy,
        quiet: crate::discrepancy::QuietMark,
        n: u32,
    },
    /// An identical sighting on a quiet account: the break is real and `applied` was taken.
    #[schemars(skip)]
    DiscrepancyConfirmed {
        break_id: Uuid,
        account: String,
        instrument: String,
        /// Renamed on the wire: `kind` is this enum's internal tag.
        #[serde(rename = "discrepancy_kind")]
        kind: crate::discrepancy::DiscrepancyKind,
        expected: Decimal,
        actual: Decimal,
        applied: crate::discrepancy::Action,
        /// The owner rule's page (`Critical` when the venue halted in place of a refused adopt).
        page: crate::discrepancy::PageSeverity,
    },
    /// A break open `age_secs` (>= `PENDING_AGE_BOUND_SECS`) on an account that never went quiet.
    #[schemars(skip)]
    DiscrepancyOverdue {
        break_id: Uuid,
        account: String,
        instrument: String,
        #[serde(rename = "discrepancy_kind")]
        kind: crate::discrepancy::DiscrepancyKind,
        expected: Decimal,
        actual: Decimal,
        age_secs: i64,
    },
    /// A pass no longer sighted the break (`Converged`), an adopt closed it (`Adopted`), or an
    /// operator did (`Operator`, carrying the operator's reason).
    #[schemars(skip)]
    DiscrepancyResolved {
        break_id: Uuid,
        account: String,
        instrument: String,
        resolution: crate::discrepancy::Resolution,
    },
    /// A seat's discrepancy table, journaled at admission in its account's stream; the last row
    /// per `source` is the rule a confirming break on that source's book applies. Fold contract: a
    /// NO-OP on every position store; [`crate::discrepancy::declared_policies`] is its one fold.
    #[schemars(skip)]
    PolicyDeclared {
        /// `projection::source_key` form, the string `Discrepancy.owner` carries.
        source: String,
        policy: crate::discrepancy::DiscrepancyPolicy,
    },
    /// Halt (global or per-source), taxonomy-tagged.
    #[schemars(skip)]
    Halted {
        scope: crate::halt::HaltScope,
        taxonomy: crate::halt::HaltTaxonomy,
        reason: String,
    },
    /// A ledger offset that converges a leg's expected/filled net to venue truth.
    /// `LegOffset` is a confirmed break's adopt (`discrepancy::to_events`);
    /// `VenueAdopted` an operator's (`discrepancy::operator_resolution`), or a
    /// confirmed break's adopt of shares Taji never saw fill; `Split` a
    /// confirmed break's adopt of a split's ratio;
    /// `ComboSettlement` is the settlement step's.
    ///
    /// Structured per-provenance via the nested [`AdjustmentBody`] enum
    /// (`LegOffset` for HumanReported, `ComboSettlement` for Settlement). The
    /// `kind` string is "PositionAdjusted" for both bodies; the structure is
    /// entirely inside the variant's payload.
    PositionAdjusted {
        /// Provenance: `HumanReported` (`LegOffset`) or
        /// `Settlement` (the settlement step). Redundant with the body's
        /// required provenance ([`AdjustmentBody::provenance`]) and kept as the
        /// stated origin; the FOLD dispatches on `body`, never on `source`.
        /// Synthesis constructs only valid pairings (LegOffset <-> HumanReported,
        /// ComboSettlement <-> Settlement) -- pinned in the vocabulary doc and
        /// asserted in tests.
        source: TerminalSource,
        reason: String,
        /// Structural idempotency key, deterministic from the journal state the
        /// synthesizing pass read. RESERVED prefixes in the `("reconciler", ...)`
        /// dedupe namespace: `"adopt:{break_id}"` (LegOffset, VenueAdopted or Split), `"operator:{break_id}"` and
        /// `"operator:position:{instrument_id}:{as_of}"` (VenueAdopted, `discrepancy::adopt_position`)
        /// and `"expiry:{underlying}:{date}:{n}"` (ComboSettlement) --
        /// both disjoint from the fill patch's synthesized fills and from the venue-namespace
        /// `terminal:`/`terminal-unknown:`/`terminal-intent:`/`cancel:` prefixes. A re-run of the
        /// same pass output structurally dedupes on it.
        adjustment_id: String,
        /// The per-provenance body -- the FOLD's dispatch key. `LegOffset` states
        /// one leg's filled-net offset (filled store only, never held);
        /// `ComboSettlement` states one settled (account, underlying, date) whole
        /// -- per-leg filled offsets AND the gross-held combo release, applied in
        /// ONE atomic fold step.
        body: AdjustmentBody,
    },
    /// Every nonzero fold position plus every venue-held position the pass filed out of
    /// scope, and who owns each, as the reconciler saw them at the end of a pass. A position
    /// stadium never filled is declared [`Owner::Unknown`] with the venue's signed net. A
    /// DECLARATION consulted by no decision (see
    /// [`Projections::audit_declarations`](crate::projection::Projections::audit_declarations)).
    ///
    /// **It is a RECORD, never an input.** Ownership is decided per account by the fold, per
    /// `(account, claim_key)`, and across accounts by the `claims` table
    /// ([`crate::journal::claim`]); this row states the answer the fold gave. Nothing on a
    /// decision path reads it: the gate asks
    /// [`Projections::owner_of`](crate::projection::Projections::owner_of), the relay asks
    /// `owner_of_instrument`, and a seat is served `FoldView::of_source`. Reading it back into a
    /// decision would make the journal a second, staler source of truth about ownership and
    /// create a runtime winner between them, which is exactly the design that was rejected. The
    /// audit compares the two and WARNS; it never halts, because a declaration disagreeing with
    /// the fold is a reporting fault, not an unsafe position.
    ///
    /// **Written once per CHANGE**, by the reconcile pass, when the recomputed declaration
    /// differs from the last one on file. An account holding nothing declares `positions: []` --
    /// affirmative, so "flat" and "never declared" are distinct in the journal.
    ///
    /// Fold contract: a NO-OP on `filled`, `held`, `open` and `owners`. It moves no position and
    /// claims no key; it lands only in the `declared` store the audit reads.
    #[schemars(skip)]
    OwnershipDeclared {
        /// The account declared. Redundant with the stream, kept so a row lifted out of its
        /// stream still names its own subject.
        account: String,
        /// Sorted by `instrument_id` for determinism: the same book must serialize to the same
        /// row on every replay, or a re-derived declaration would differ from the recorded one
        /// on ordering alone and the audit would report a divergence that is not one.
        positions: Vec<DeclaredPosition>,
    },
    /// Journaled BEFORE the cancel POST (cancel-request-before-wire,
    /// mirroring intent-before-wire) — a durable record that stadium ASKED the
    /// venue to cancel `order_id`. Carries NO claim about the OUTCOME: the
    /// order's terminal truth stays its `OrderTerminated` (wire provenance),
    /// exactly as for submits. A request/ack pair was deliberately rejected:
    /// a two-event protocol reintroduces the partial-application-
    /// across-replay window a single-event design excludes, and the venue cancel
    /// POST returns 200-no-content, so a wire-ack event would assert nothing the
    /// terminal does not assert better. Walk state is derived state (recomputable
    /// from money events + deterministic rung ids), so no `WalkAborted` /
    /// walk-stage event exists either. Fold contract: NO-OP on the
    /// `filled` net store, the `held` gross store, and the `open` set — a
    /// cancel-pending order still counts as working exposure at the gate (the
    /// fail-closed direction, load-bearing for the backstop); folds as
    /// `OrderLifecycle::Disposition::Ignored`; reconcile ignores it in every
    /// phase; `provenance` = `"system"` (`source()` returns `None`).
    #[schemars(skip)]
    CancelRequested {
        /// The intent whose order is being canceled (journal-fold resolved).
        intent_id: Uuid,
        /// The venue order id (from the journaled `OrderAcked`). Always present:
        /// an unacked intent is refused before any wire call.
        order_id: String,
        /// The broker tag (`ops.broker_id()`), matching the ack/fill rows.
        broker: String,
        /// Why (e.g. "walk rung 3 timeout", "boot disposal"). Forensic only —
        /// the dedupe retains the FIRST row, so a re-issued cancel's reason is
        /// journal-invisible and lives in tracing only.
        reason: String,
    },
    /// Journaled BEFORE the replace PATCH (request-before-wire, the
    /// [`EventKind::CancelRequested`] twin). Carries NO claim about the OUTCOME.
    ///
    /// Fold contract: a NO-OP everywhere -- on the `filled` net store, the
    /// `held` gross store and the `open` set. A replace-pending order still
    /// counts as working exposure (fail-closed, the same direction
    /// `CancelRequested` takes); folds as `OrderLifecycle::Disposition::Ignored`;
    /// reconcile ignores it in every phase; `provenance` = `"system"`
    /// (`source()` returns `None`).
    #[schemars(skip)]
    ReplaceRequested {
        intent_id: Uuid,
        /// The acked venue order ADDRESSED -- the GROUP PARENT when `leg` is
        /// `Some`, because the child id is the adapter's to resolve.
        order_id: String,
        leg: Option<taji_brokerage::order::Leg>,
        /// The fanned-out member addressed (`ReplaceRequest::tranche`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tranche: Option<u32>,
        /// The intent's `OrderReplaced` rows on file when the ask was admitted
        /// ([`replace_basis`]): an ask re-taken after a crash keeps it, an ask
        /// after an ack does not.
        #[serde(default)]
        basis: usize,
        limit_price: Option<Decimal>,
        stop_price: Option<Decimal>,
        broker: String,
        /// Why. Forensic only -- the dedupe retains the FIRST row for a given
        /// ask, so a re-issued identical ask's reason is journal-invisible.
        reason: String,
    },
    /// The venue acked the replacement: ONE row, the atomic swap. It retires
    /// `old_order_id` and enters `new_order_id` for the SAME `intent_id` in one
    /// fold step -- simultaneously the old order's RETIREMENT (no
    /// `OrderTerminated` is ever written for it, and `TerminalState` gains no
    /// variant) and the new order's ACK.
    ///
    /// A replace is the same intent re-ordered at the venue, never a new intent,
    /// which is what keeps an `intent_id` chain intact across a reprice. A
    /// two-event request/ack protocol was rejected for
    /// [`EventKind::CancelRequested`]'s reason exactly: it reintroduces the
    /// partial-application-across-replay window a single-event design excludes.
    ///
    /// Fold contract: re-key the intent's current order id `old -> new` when
    /// `old_order_id` IS the current id; a child-leg replace (old != the current
    /// parent) leaves the current id alone and only extends the superseded set.
    /// The intent's open/working state is CONTINUOUS -- there is no fold step at
    /// which it is closed. Filled-net and held-gross are untouched: the
    /// vocabulary carries no quantity.
    ///
    /// REPLACED-ID RULE: any `old_order_id` from any row of this kind is
    /// superseded, but one equal to its `new_order_id` (a modify in place). A
    /// later FILL on a superseded id still applies (execution-id dedupe
    /// protects against double-count); a later TERMINAL on one is benign
    /// and folds to nothing -- it must never close the intent and never read as
    /// a contradiction.
    #[schemars(skip)]
    OrderReplaced {
        intent_id: Uuid,
        /// The id actually RETIRED -- the child id when a leg was addressed, so
        /// it may differ from the `ReplaceRequested` row's `order_id`.
        old_order_id: String,
        new_order_id: String,
        /// The venue's ref on the NEW order, and therefore the journal-anchored
        /// expectation for later forgery checks on `new_order_id`:
        /// `ExecutionOps::expected_ref(intent)` no longer applies to a
        /// replaced-lineage id. `None` = no echoable ref -> guards skip.
        new_ref: Option<String>,
        /// The answered `ReplaceRequested` row's `basis`, or for a swap
        /// reconcile journals, [`replace_basis`] when it does.
        #[serde(default)]
        basis: usize,
        /// The new order's prices AS ACKED -- the current-price fold basis.
        limit_price: Option<Decimal>,
        stop_price: Option<Decimal>,
        broker: String,
    },
    /// A seat-level episodic DECISION whose inputs are GONE by the next boot,
    /// so no replay can recompute it.
    ///
    /// Stadium's standing rule is that derived state is RECOMPUTED, never stored
    /// (see [`EventKind::CancelRequested`]: "walk state is derived state ... so no
    /// `WalkAborted` / walk-stage event exists either"). This variant is the
    /// narrow, principled exception, and the test for admitting a decision here is
    /// exactly that rule's contrapositive: **a decision belongs in the journal IFF
    /// replaying every money event cannot reproduce it.** A decision taken against
    /// a quote, a clock deadline, or an operator sentinel that has since changed is
    /// unrecoverable by construction — recomputing it at boot would silently
    /// substitute a DIFFERENT decision made against DIFFERENT inputs. (Example: a
    /// seat's stop-and-reload skip guards — a credit-floor skip
    /// depends on the trigger-instant quote and a cutoff skip on the trigger-instant
    /// clock; neither survives to the next boot, so without a durable row a restart
    /// re-arms a wing the seat already declined to re-sell.) A decision that IS
    /// re-derivable from money events must NOT be journaled here — recompute it.
    ///
    /// Stadium treats `decision`/`detail` as OPAQUE: it never parses, validates, or
    /// dispatches on them. The vocabulary is the owning seat's closed set, and
    /// the SEAT's own reconstruction is what loud-fails on an unknown token
    /// — so the OMS core stays seat-agnostic and a second seat reuses
    /// this seam without extending the core vocabulary.
    ///
    /// Fold contract: a NO-OP on EVERY store (`filled` net, `held` gross, the `open`
    /// set) and in every reconcile phase — it states a seat's decision, never a
    /// venue fact. It carries no `intent_id` and no venue order.
    ///
    /// # Two vocabularies live on a seat's stream, and only one is the seat's
    ///
    /// "The vocabulary is the owning seat's closed set" above describes tokens a
    /// SEAT mints for its own episodes (e.g. stop-and-reload skips). The
    /// venue also writes rows attributed to a seat that the seat never
    /// authored, because the credential-less seat cannot write to a journal at all
    /// (venue invariant: no credential, no broker client, no journal handle, no
    /// clock), so anything recorded ABOUT a seat is recorded BY the venue. Two
    /// venue-minted families exist, each with its own reserved `decision_id`
    /// prefix so the namespaces cannot collide:
    ///
    /// | Family | `decision` tokens | `decision_id` prefix | Producer |
    /// |---|---|---|---|
    /// | admission handshake | `admission_*` | `admission:` | the venue's seat admission |
    /// | trading decisions | `trigger_declined`, `trigger_unable`, `trigger_fatal` | `trigger:` | the venue's session lifecycle |
    ///
    /// The second family records a reply that is non-`Acted`
    /// on an EPISODE trigger (a scheduled alert, a session boundary, an operator
    /// command) or `Fatal` on any trigger — never `Acted`, whose money events ARE its
    /// record and which this variant's own admission test therefore forbids, and never
    /// the per-tick `Declined` a stream trigger draws, which is the wire's idle token
    /// rather than a decision.
    ///
    /// None of this weakens the opacity contract: stadium still never parses, validates
    /// or dispatches on `decision`/`detail`. It only records that the CLOSED SET is
    /// closed per PRODUCER, and that the producer of a `trigger_*` row is the venue.
    #[schemars(skip)]
    SeatDecision {
        /// The deciding seat — the SAME [`OrderSource`] its intents carry, so
        /// the journal's `provenance` column attributes the decision to the seat
        /// rather than to `system`.
        source: OrderSource,
        /// Structural idempotency key, deterministic from the decision's episode
        /// tuple (e.g. `"reload:done:call:2026-07-17"`), so a pass that re-takes the
        /// same decision after a crash structurally dedupes instead of appending a
        /// second row.
        ///
        /// SCOPE: this id names the decision WITHIN one seat on one account —
        /// it neither carries nor needs the account or the seat id, because
        /// [`dedupe_keys`] adds both when it builds the key (see the
        /// `SeatDecision` arm there for why the global index makes that
        /// mandatory). RESERVED `"decision:"` prefix, disjoint from every
        /// venue-broker key and from the reconciler's.
        decision_id: String,
        /// The decision token from the owning seat's closed vocabulary. Opaque
        /// to stadium.
        decision: String,
        /// The owning seat's typed payload, already serialized. Opaque to
        /// stadium; the seat deserializes it into its own `deny_unknown_fields`
        /// struct, which is where a stale shape loud-fails.
        detail: serde_json::Value,
    },
    /// The broker's OWN reported total account equity at one instant — the
    /// equity-curve sample the operator's reader is waiting on.
    ///
    /// **What is marked is the BROKER's number, verbatim, and the alternatives
    /// are wrong for stated reasons rather than merely worse.** P&L computed
    /// from this journal's own fills is a DIFFERENT QUANTITY and may not
    /// substitute for it: a reader that draws an equity chart refuses to without
    /// this row, and labels fills-only P&L "realized, fills-only — not account
    /// equity". A venue-side mark-to-model
    /// of cash plus positions would be a THIRD quantity, priced by a venue
    /// against marks the broker did not agree to. The audit journal records
    /// what the broker said.
    ///
    /// **Produced venue-side** by the host's per-account reconcile task
    /// after every COMPLETED pass, unconditionally — deliberately NOT behind
    /// the reconcile summary's commit gate (the host's reconcile driver,
    /// which appends a summary only when the classification
    /// is dirty or foreign legs were ignored). That gate is right for a summary
    /// and wrong for a curve: under it a CLEAN account marks less often than a
    /// dirty one, so a healthy venue would read silent. Here absence means
    /// exactly one thing — no completed reconcile pass that minute (broker
    /// unreachable, venue down, or backoff), which the driver's own escalating
    /// log already makes operator-visible.
    ///
    /// A mark the broker cannot serve is REFUSED, never fabricated: a fetch
    /// error or an unparseable value writes no row (the standing answer to
    /// "partial", and the same fail-closed contract `ReconcileOps::positions`
    /// states).
    ///
    /// Fold contract: a NO-OP on EVERY store (`filled` net, `held` gross, the
    /// `open` set) and in every reconcile phase — it states a broker
    /// observation, never a position or an order. It carries no `intent_id` and
    /// no venue order, and `source()` returns `None`, so the journal's
    /// `provenance` column reads `system`: the venue observed this, no seat
    /// decided it.
    #[schemars(skip)]
    AccountMarked {
        /// The account marked. Redundant with the stream the row is filed
        /// under, and kept so a row lifted out of its stream still names its
        /// own subject.
        account: String,
        /// Venue broker tag (the `ops.broker_id()` lineage:
        /// "first"/"second"/...), matching the ack/fill rows' broker
        /// dimension so a curve can be read per venue.
        broker: String,
        /// The broker's reported total account equity, verbatim, in the
        /// account's currency. `Decimal`, never a float — this is a money
        /// quantity and the whole journal is exact.
        equity: Decimal,
    },
    /// An exercise or do-not-exercise of a held contract, journaled BEFORE the
    /// venue is asked (request-before-wire, as [`EventKind::CancelRequested`]).
    /// Keyed by the venue's contract, not an intent: the position it changes
    /// reconciles in like any other. Fold contract: a NO-OP on every store and
    /// in every reconcile phase; `source()` is the asker.
    #[schemars(skip)]
    ExerciseRequested {
        request_id: Uuid,
        /// The asking seat or the human, as an intent's `source`.
        source: OrderSource,
        /// The contract as the venue's positions read spells it.
        contract: String,
        /// `None` = the whole held quantity.
        qty: Option<Decimal>,
        action: taji_brokerage::ExerciseAction,
        /// Regardless of the money (`ExerciseRequest::force`).
        force: bool,
    },
    /// The venue's answer to the [`EventKind::ExerciseRequested`] row
    /// `request_id`: `refused` its words, `None` when it took the ask. No row
    /// follows an ask whose answer never came. Fold contract: a NO-OP
    /// everywhere, as its request.
    #[schemars(skip)]
    ExerciseAnswered {
        request_id: Uuid,
        refused: Option<String>,
    },
}

/// One line of an [`EventKind::OwnershipDeclared`] row.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclaredPosition {
    /// The broker-opaque instrument id, the same string the reconcile pass compares on.
    pub instrument_id: String,
    /// The AGGREGATE net across every source, not one source's slice -- the quantity the venue
    /// holds, which is what an owner is being declared for.
    pub net: Decimal,
    pub owner: Owner,
}

/// Who owns a declared position. Affirmative on BOTH arms.
///
/// `Unknown` is a statement -- "stadium looked and nobody owns this" -- and never an absent
/// field: a position opened outside stadium must read
/// UNKNOWN rather than read as unattributed silence, which is indistinguishable from a row that
/// was never written.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Owner {
    Seat { source_key: String },
    Unknown,
}

/// The per-provenance body of a [`EventKind::PositionAdjusted`]. The
/// FOLD dispatches on the body shape, never on trust in `source`: each
/// provenance states exactly its fact, at its true granularity. Internally
/// tagged (`"adjustment"`) + `deny_unknown_fields` so each JSONB body is
/// self-contained and a corrupted row loud-fails (the standing single-version
/// norm -- no `#[serde(default)]`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "adjustment", deny_unknown_fields)]
pub enum AdjustmentBody {
    /// HumanReported: one leg's filled-net offset -- the reconciler's semantics
    /// VERBATIM (typed key resolved at synthesis; `filled` store only, NEVER
    /// `held`).
    LegOffset {
        /// The flattened leg's broker-opaque instrument id (the Phase-D
        /// string-keyed leg this delta offsets).
        instrument_id: String,
        /// The TYPED projection key this delta applies to, resolved at
        /// synthesis to the unique nonzero `filled` key matching `instrument_id`
        /// -- so the fold lands the delta on EXACTLY the key the fills folded
        /// under, never the intent-less option-leg fallback.
        instrument: taji_brokerage::intent::Instrument,
        /// Signed delta applied to the projection's FILLED net and to Phase D
        /// `expected` (= `-expected[leg]` at synthesis, so the leg nets to zero).
        quantity_delta: Decimal,
    },
    /// HumanReported: the venue's quantity AND basis adopted for a leg Taji
    /// never saw fill, by the operator (`discrepancy::operator_resolution`) or a
    /// policy's adopt of an excess or a flip (`discrepancy::to_events`). Folds
    /// as `LegOffset`, and resets the leg's open basis to `venue_avg`.
    VenueAdopted {
        instrument_id: String,
        /// The unique nonzero `filled` key, else the one the operator's class names.
        instrument: taji_brokerage::intent::Instrument,
        quantity_delta: Decimal,
        /// The venue's average entry price; `None` when the adopted net is zero or a policy adopt
        /// found none stated, which leaves the leg's basis unknown.
        venue_avg: Option<Decimal>,
    },
    /// HumanReported: a policy's adopt of a quantity break a split explains
    /// (`discrepancy::to_events`), every `ratio_from` shares having become
    /// `ratio_to`. Folds as `LegOffset`, and scales the leg's open basis by
    /// `ratio_from / ratio_to` in the same step, so its cost and the P&L booked
    /// against it carry across the split.
    Split {
        instrument_id: String,
        /// The unique nonzero `filled` key.
        instrument: taji_brokerage::intent::Instrument,
        quantity_delta: Decimal,
        ratio_from: Decimal,
        ratio_to: Decimal,
    },
    /// Settlement: one settled (account, underlying, session-date) stated whole
    /// -- per-leg filled offsets AND the gross-`held` combo release, applied in
    /// ONE atomic fold step.
    ComboSettlement {
        /// The intent-side underlying key (`projection::underlying_key`),
        /// byte-equal to the key entry `Filled` terminals folded `held` under.
        underlying: String,
        /// NYSE session date of the expiry (ET-derived, never a UTC date --
        /// project_taji_date_convention_traps).
        #[schemars(with = "String")]
        settlement_date: jiff::civil::Date,
        /// Gross held combo contracts released; = the `held`-fold value for
        /// (account, underlying) at synthesis ("release-to-zero"). `>= 0`;
        /// the fold applies a FLOORED subtract (the `projection.rs` all-Close
        /// decrement precedent).
        held_release: Decimal,
        /// Per-leg filled offsets; each delta = `-net(leg)` at synthesis, typed
        /// key = the exact key the fills folded under. May be EMPTY (a held-only
        /// leak with all leg nets already zero -- "release Q, no nets to offset").
        legs: Vec<SettledLeg>,
    },
}

impl AdjustmentBody {
    /// The provenance a valid [`EventKind::PositionAdjusted`] MUST carry for
    /// this body (source-body pairing). Synthesis constructs only paired
    /// events; the fold dispatches on the body, never on `source`. The pairing
    /// is asserted in tests (Q2).
    pub fn provenance(&self) -> TerminalSource {
        match self {
            AdjustmentBody::LegOffset { .. }
            | AdjustmentBody::VenueAdopted { .. }
            | AdjustmentBody::Split { .. } => TerminalSource::HumanReported,
            AdjustmentBody::ComboSettlement { .. } => TerminalSource::Settlement,
        }
    }
}

/// One expired leg's filled offset inside a [`AdjustmentBody::ComboSettlement`]
/// (same three fields as `LegOffset`, at combo-vector granularity).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettledLeg {
    /// The expired leg's broker-opaque instrument id (the Phase-D string key).
    pub instrument_id: String,
    /// The TYPED projection key this delta applies to (enumerated from
    /// `positions()` at synthesis, so never the intent-less option-leg
    /// fallback).
    pub instrument: taji_brokerage::intent::Instrument,
    /// Signed delta applied to the FILLED net and to Phase D `expected`
    /// (= `-net(leg)` at synthesis, so the leg nets to zero).
    pub quantity_delta: Decimal,
}

impl EventKind {
    pub fn discriminant(&self) -> &'static str {
        match self {
            EventKind::IntentReceived { .. } => "IntentReceived",
            EventKind::OrderAcked { .. } => "OrderAcked",
            EventKind::NativeIdLearned { .. } => "NativeIdLearned",
            EventKind::OrderAdopted { .. } => "OrderAdopted",
            EventKind::FillCorrected { .. } => "FillCorrected",
            EventKind::LegFilled { .. } => "LegFilled",
            EventKind::OrderTerminated { .. } => "OrderTerminated",
            EventKind::IntentRejected { .. } => "IntentRejected",
            EventKind::DiscrepancyOpened { .. } => "DiscrepancyOpened",
            EventKind::DiscrepancySighted { .. } => "DiscrepancySighted",
            EventKind::DiscrepancyConfirmed { .. } => "DiscrepancyConfirmed",
            EventKind::DiscrepancyOverdue { .. } => "DiscrepancyOverdue",
            EventKind::DiscrepancyResolved { .. } => "DiscrepancyResolved",
            EventKind::PolicyDeclared { .. } => "PolicyDeclared",
            EventKind::Halted { .. } => "Halted",
            EventKind::PositionAdjusted { .. } => "PositionAdjusted",
            EventKind::OwnershipDeclared { .. } => "OwnershipDeclared",
            EventKind::CancelRequested { .. } => "CancelRequested",
            EventKind::ReplaceRequested { .. } => "ReplaceRequested",
            EventKind::OrderReplaced { .. } => "OrderReplaced",
            EventKind::SeatDecision { .. } => "SeatDecision",
            EventKind::AccountMarked { .. } => "AccountMarked",
            EventKind::ExerciseRequested { .. } => "ExerciseRequested",
            EventKind::ExerciseAnswered { .. } => "ExerciseAnswered",
        }
    }

    /// The `OrderSource` this event is attributed to, when derivable.
    pub fn source(&self) -> Option<&OrderSource> {
        match self {
            EventKind::IntentReceived { intent } => Some(&intent.source),
            // A decision is attributable to the seat that took it, so the
            // journal's `provenance` column reads `seat:{id}`, not `system`.
            EventKind::SeatDecision { source, .. }
            | EventKind::ExerciseRequested { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// DB-enforceable dedupe keys (structural idempotency).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DedupeKeys {
    pub intent_id: Option<Uuid>,
    pub broker_execution: Option<(String, String)>,
}

/// Which authority a venue order id's echoed ref is checked against.
///
/// A replace mints a NEW venue order under a NEW ref (a replace that stakes
/// one off the replaced id), so
/// `ExecutionOps::expected_ref(intent)` -- which predicts the ref the ADAPTER
/// staked at PLACE time -- is simply the wrong comparand for it. Without this
/// distinction the first cancel of a replaced order trips the forgery guard on
/// a ref nothing did wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefExpectation {
    /// Placed lineage: the adapter's own `expected_ref(intent)` applies.
    Placed,
    /// Replaced lineage: the journaled `new_ref` is the ONLY authority. `None`
    /// inside means the venue echoed no ref, which is the existing skip
    /// contract, not an absent check that should be filled in from elsewhere.
    Replaced(Option<String>),
}

/// The venue order an intent CURRENTLY has working, resolved from the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentOrder {
    pub order_id: String,
    pub broker: String,
    pub ref_expectation: RefExpectation,
}

/// Resolve the intent's CURRENT venue order id and the ref authority for it:
/// start at [`EventKind::OrderAcked`], then apply every
/// [`EventKind::OrderReplaced`] whose `old_order_id` is the id reached so far.
///
/// Pure, total, commit-ordered -- `kinds` must arrive in journal order. `None`
/// means no ack on file. A child-leg replace (whose `old_order_id` is a venue
/// child, not the parent) does not match and correctly leaves the parent
/// standing as the current order.
///
/// ONE resolution, two callers (`handle_cancel`, `handle_replace`), so a second
/// replace addresses the current lineage and a cancel after a replace cancels
/// the order that actually exists.
pub fn current_order<'a>(
    kinds: impl IntoIterator<Item = &'a EventKind>,
    intent_id: Uuid,
) -> Option<CurrentOrder> {
    let mut current: Option<CurrentOrder> = None;
    for k in kinds {
        match k {
            EventKind::OrderAcked {
                intent_id: i,
                order_id,
                broker,
                ..
            } if *i == intent_id && current.is_none() => {
                current = Some(CurrentOrder {
                    order_id: order_id.clone(),
                    broker: broker.clone(),
                    ref_expectation: RefExpectation::Placed,
                });
            }
            EventKind::OrderReplaced {
                intent_id: i,
                old_order_id,
                new_order_id,
                new_ref,
                broker,
                ..
            } if *i == intent_id => {
                if let Some(c) = &mut current
                    && c.order_id == *old_order_id
                {
                    c.order_id = new_order_id.clone();
                    c.broker = broker.clone();
                    c.ref_expectation = RefExpectation::Replaced(new_ref.clone());
                }
            }
            _ => {}
        }
    }
    current
}

/// Every venue order id retired by a replace. A terminal on one of these is
/// benign; a fill on one still counts (see [`EventKind::OrderReplaced`]).
pub fn superseded_order_ids<'a>(
    kinds: impl IntoIterator<Item = &'a EventKind>,
) -> std::collections::BTreeSet<String> {
    kinds
        .into_iter()
        .filter_map(retired)
        .map(str::to_string)
        .collect()
}

/// How many times `intent_id` has been replaced: its `OrderReplaced` rows.
pub fn replace_basis<'a>(kinds: impl IntoIterator<Item = &'a EventKind>, intent_id: Uuid) -> usize {
    kinds
        .into_iter()
        .filter(|k| matches!(k, EventKind::OrderReplaced { intent_id: i, .. } if *i == intent_id))
        .count()
}

/// The id `kind` retires: a replace's old id, unless the venue modified in
/// place (a modify-in-place venue) and the old id is still the live one.
pub fn retired(kind: &EventKind) -> Option<&str> {
    match kind {
        EventKind::OrderReplaced {
            old_order_id,
            new_order_id,
            ..
        } if old_order_id != new_order_id => Some(old_order_id),
        _ => None,
    }
}

/// Has `intent_id`'s entry filled with its exits minted: an entry with exits
/// with its entry's fill on file. Callers read the
/// terminal first: a group with one on file is done, whatever this answers.
pub fn entry_filled<'a>(events: impl Iterator<Item = &'a EventKind>, intent_id: Uuid) -> bool {
    let (mut protected, mut filled) = (false, false);
    for kind in events {
        match kind {
            EventKind::IntentReceived { intent } if intent.intent_id == intent_id => {
                protected = intent.kind.entry().is_some() && !intent.kind.tranches().is_empty();
            }
            EventKind::LegFilled {
                intent_id: i,
                role: Some(taji_brokerage::execution::LegRole::Entry),
                ..
            } if *i == intent_id => filled = true,
            _ => {}
        }
    }
    protected && filled
}

/// Each acked order's native id: its ack's, else the one learned later. A
/// replacement id is the venue's own, so it is its own native id.
pub fn native_ids<'a>(
    kinds: impl IntoIterator<Item = &'a EventKind>,
) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for k in kinds {
        match k {
            EventKind::OrderAcked {
                order_id,
                native_id: Some(n),
                ..
            }
            | EventKind::NativeIdLearned {
                order_id,
                native_id: n,
                ..
            } => {
                out.entry(order_id.clone()).or_insert_with(|| n.clone());
            }
            EventKind::OrderReplaced { new_order_id, .. } => {
                out.entry(new_order_id.clone())
                    .or_insert_with(|| new_order_id.clone());
            }
            _ => {}
        }
    }
    out
}

/// `events` with every correction applied to the fill it replaces: that
/// `LegFilled` carries the correction's id, price, quantity and fee. The
/// `FillCorrected` rows stay, naming an id no fill now carries, so a
/// [`crate::projection::Projections`] over the result folds them to nothing.
pub fn corrected(events: &[Event]) -> Vec<Event> {
    let mut out = events.to_vec();
    // (stream, broker, execution id as journaled) -> its fill's index.
    let fills: std::collections::BTreeMap<(&str, &str, &str), usize> = events
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match &e.kind {
            EventKind::LegFilled {
                broker,
                execution_id,
                ..
            } => Some((
                (e.stream_id.as_str(), broker.as_str(), execution_id.as_str()),
                i,
            )),
            _ => None,
        })
        .collect();
    for e in events {
        let EventKind::FillCorrected {
            broker,
            execution_id,
            replaces,
            price,
            quantity,
            fee,
            ..
        } = &e.kind
        else {
            continue;
        };
        let Some(&i) = fills.get(&(e.stream_id.as_str(), broker.as_str(), replaces.as_str()))
        else {
            continue;
        };
        if let EventKind::LegFilled {
            execution_id: id,
            price: p,
            quantity: q,
            fee: f,
            ..
        } = &mut out[i].kind
        {
            id.clone_from(execution_id);
            *p = *price;
            *q = *quantity;
            *f = *fee;
        }
    }
    out
}

/// Every `(broker, execution id)` a fill or a correction on file names, the
/// ids a correction replaced included.
pub fn filed_executions<'a>(
    kinds: impl IntoIterator<Item = &'a EventKind>,
) -> std::collections::BTreeSet<(String, String)> {
    let mut out = std::collections::BTreeSet::new();
    for k in kinds {
        match k {
            EventKind::LegFilled {
                broker,
                execution_id,
                ..
            } => {
                out.insert((broker.clone(), execution_id.clone()));
            }
            EventKind::FillCorrected {
                broker,
                execution_id,
                replaces,
                ..
            } => {
                out.insert((broker.clone(), execution_id.clone()));
                out.insert((broker.clone(), replaces.clone()));
            }
            _ => {}
        }
    }
    out
}

/// The row an execution journals as: a `LegFilled`, but a `FillCorrected` when
/// it corrects an execution `filed` names, is not itself filed, and its leg's
/// `filled` does not cover what the leg lists. Where it does,
/// [`crate::halt::unlisted_busts`] takes the corrected one out on this same
/// pass, and a row for each would book the pair as nothing.
#[allow(clippy::too_many_arguments)]
pub fn fill_row(
    intent_id: Uuid,
    broker: &str,
    order_id: &str,
    leg: &taji_brokerage::execution::LegState,
    ex: &taji_brokerage::execution::Execution,
    execution_id: &str,
    fill_source: FillSource,
    filed: impl Fn(&str) -> bool,
) -> EventKind {
    let covered = (leg.filled)
        .is_some_and(|filled| filled >= leg.executions.iter().map(|ex| ex.quantity).sum());
    match &ex.corrects {
        Some(replaces) if !covered && filed(replaces) && !filed(execution_id) => {
            EventKind::FillCorrected {
                intent_id,
                broker: broker.to_string(),
                order_id: order_id.to_string(),
                execution_id: execution_id.to_string(),
                replaces: replaces.clone(),
                price: ex.price,
                quantity: ex.quantity,
                fee: ex.fee,
            }
        }
        _ => EventKind::LegFilled {
            intent_id,
            broker: broker.to_string(),
            order_id: leg.order_id.as_deref().unwrap_or(order_id).to_string(),
            instrument_id: leg.instrument_id.clone(),
            side: leg.side,
            price: ex.price,
            quantity: ex.quantity,
            fee: ex.fee,
            fee_in_kind: ex.fee_in_kind,
            execution_id: execution_id.to_string(),
            fill_source,
            role: leg.role,
            tranche: leg.tranche,
        },
    }
}

/// A price as a dedupe-key field: normalized so `9.50` and `9.5` are the SAME
/// ask, `-` for absent. A key that made two spellings of one number two facts
/// would journal a second row for a re-taken ask after a crash.
fn opt_px(px: &Option<Decimal>) -> String {
    match px {
        Some(p) => p.normalize().to_string(),
        None => "-".to_string(),
    }
}

/// Derive the dedupe keys for the event ABOUT TO BE APPENDED. `intent_id` unique
/// applies to `IntentReceived`; `(broker, execution_id)` unique applies to
/// `LegFilled`, `PositionAdjusted` (the `("reconciler", ...)` namespace), and
/// `OrderTerminated` (the reserved `"terminal:"`/`"terminal-unknown:"`/`"terminal-intent:"`
/// prefixes in each venue broker's execution-id namespace).
///
/// # Why the stream is an input
/// `ux_events_broker_exec` is `UNIQUE (stream_id, broker, execution_id)`, so the
/// keys this function returns are scoped by the INDEX to the stream the row is
/// written to. What that covers, and what it does not:
///
/// - `SeatDecision` embeds `{stream_id}` in the key VALUE. The index already
///   scopes by stream, so the key is doubly scoped. The embedding is defence in
///   depth for the one kind whose key the SOFTWARE mints rather than the venue,
///   and the only kind here that could collide within a single stream_id if the
///   index scoping were ever reverted. A `decision_id` is deterministic from a
///   seat's own episode tuple and carries no account, so two accounts running
///   the same seat on the same day mint the same tuple.
/// - `stream_id` remains unused for every other kind's key VALUE, and that is
///   still right -- a venue execution id is unique within its account by
///   construction, so nothing here needs to re-state the account the row is
///   already filed under.
///
/// **What the stream-scoped index does not detect.** Two accounts may hold the
/// same `(broker, execution_id)`, so a mis-attributed `OrderTerminated` is not
/// caught by [`terminal_contradiction`]. A global index would not have detected
/// it for FILLS and CANCELS either: `terminal_contradiction` returns `None` for every
/// non-terminal submitted event, so the row would be DROPPED by
/// `ON CONFLICT DO NOTHING`, and if the mis-attributed write landed first the row
/// dropped would be the correct one. A global index would also turn the
/// reconciler's `("reconciler", ...)` namespace -- whose broker string is a
/// CONSTANT, not a per-account tag -- into a cross-account data-loss bug.
///
/// `ux_events_intent_id` is untouched and is still global on `(intent_id)`,
/// correctly: an intent is one order on one account. A caller may state the id
/// (a seat derives its own), so a second stream can send one; the journal refuses
/// that row (`JournalError::IntentIdOnAnotherStream`) rather than deduping it.
///
/// # Why it takes the whole `NewEvent`
/// Separate stream and kind parameters would leave their pairing to caller
/// discipline, and a mispairing is silent: a decision keyed under the wrong
/// account either vanishes into another account's dedupe or fails to dedupe
/// against its own. Taking `&NewEvent` makes the pairing unforgeable -- the
/// stream in the key is, by construction, the stream the row is written to.
pub fn dedupe_keys(event: &NewEvent) -> DedupeKeys {
    let NewEvent {
        stream_id, kind, ..
    } = event;
    match kind {
        EventKind::IntentReceived { intent } => DedupeKeys {
            intent_id: Some(intent.intent_id),
            broker_execution: None,
        },
        EventKind::LegFilled {
            broker,
            execution_id,
            ..
        }
        | EventKind::FillCorrected {
            broker,
            execution_id,
            ..
        } => DedupeKeys {
            intent_id: None,
            broker_execution: Some((broker.clone(), execution_id.clone())),
        },
        // Reserved `"native:"` prefix, on the `"cancel:"` argument.
        EventKind::NativeIdLearned {
            broker, order_id, ..
        } => DedupeKeys {
            intent_id: None,
            broker_execution: Some((broker.clone(), format!("native:{order_id}"))),
        },
        // Reserved `"adopted:"` prefix, on the same argument.
        EventKind::OrderAdopted {
            broker, order_id, ..
        } => DedupeKeys {
            intent_id: None,
            broker_execution: Some((broker.clone(), format!("adopted:{order_id}"))),
        },
        // Reuse the reconciler dedupe namespace. `adjustment_id`
        // is deterministic from the pass's read state, so a re-run of the same
        // pass output structurally dedupes -- same mechanism as `LegFilled`.
        //
        // THE NAMESPACE IS A CONSTANT LITERAL, AND THAT IS WHY THE INDEX IS
        // STREAM-SCOPED. Every
        // other arm here keys under a per-venue broker tag or a per-seat
        // provenance string; this one keys under the fixed word "reconciler" on
        // every account. Both minting sites derive ids that carry no account
        // either -- `"adopt:{break_id}"` (`discrepancy.rs`) and
        // `"expiry:{underlying}:{date}:{n}"` (`settlement.rs`), where `n` counts
        // prior adjustments in that account's OWN history and so restarts at 0
        // per account. Under one database with N account streams, a GLOBAL
        // index would let two accounts settling the same underlying on the same
        // date mint the byte-identical key, and the second row would be
        // silently dropped: that account's ledger would never converge, while
        // the host's halt said "ledger converged (PositionAdjusted)". The index carries
        // `stream_id`, so the collision is structurally impossible rather
        // than merely unlikely; do NOT "simplify" the id into something the
        // index would have to disambiguate.
        EventKind::PositionAdjusted { adjustment_id, .. } => DedupeKeys {
            intent_id: None,
            broker_execution: Some(("reconciler".to_string(), adjustment_id.clone())),
        },
        // One row per lifecycle step of one break, in the reconciler's namespace under the
        // reserved `break:` prefix: `break_id` is minted from the pass's `now` and `n` from the
        // fold, so two writers over the same fold write one row.
        EventKind::DiscrepancyOpened { discrepancy, .. } => DedupeKeys {
            intent_id: None,
            broker_execution: Some(break_key(discrepancy.break_id, "opened")),
        },
        EventKind::DiscrepancySighted { discrepancy, n, .. } => DedupeKeys {
            intent_id: None,
            broker_execution: Some(break_key(discrepancy.break_id, &format!("sighted:{n}"))),
        },
        EventKind::DiscrepancyConfirmed { break_id, .. } => DedupeKeys {
            intent_id: None,
            broker_execution: Some(break_key(*break_id, "confirmed")),
        },
        EventKind::DiscrepancyOverdue { break_id, .. } => DedupeKeys {
            intent_id: None,
            broker_execution: Some(break_key(*break_id, "overdue")),
        },
        EventKind::DiscrepancyResolved { break_id, .. } => DedupeKeys {
            intent_id: None,
            broker_execution: Some(break_key(*break_id, "resolved")),
        },
        // Structural dedupe: at most ONE terminal per venue
        // order — `(broker, "terminal:{order_id}")` — beside at most one
        // `Unknown` — `(broker, "terminal-unknown:{order_id}")`, the lattice
        // bottom (an age-out) that the venue's own terminal for the order
        // upgrades, so the two never collide. Terminals WITHOUT a venue
        // order (Phase A LOST synthesis: the intent never acked; its
        // `order_id` is the intent_id STAND-IN string, not a venue id) key per
        // intent instead — `(broker, "terminal-intent:{intent_id}")` — so two
        // LOST intents never collide and one intent LOSTs at most once. The
        // partition is by `terminal_source` (the only field that
        // distinguishes LOST), NEVER by order_id shape: the actor's
        // wire-reject terminal also carries an intent_id stand-in order_id
        // and must key as a per-order terminal. The `"terminal:"`,
        // `"terminal-unknown:"` and `"terminal-intent:"` prefixes are RESERVED
        // in each broker's execution-id namespace (no venue mints execution ids
        // shaped like `terminal:...`).
        EventKind::OrderTerminated {
            intent_id,
            order_id,
            state,
            terminal_source,
            broker,
            ..
        } => {
            let key = match (terminal_source, state) {
                (TerminalSource::ReconcilerLostIntent, _) => format!("terminal-intent:{intent_id}"),
                (_, TerminalState::Unknown) => format!("terminal-unknown:{order_id}"),
                _ => format!("terminal:{order_id}"),
            };
            DedupeKeys {
                intent_id: None,
                broker_execution: Some((broker.clone(), key)),
            }
        }
        // At most ONE CancelRequested row per venue order —
        // `(broker, "cancel:{order_id}")`. The `"cancel:"` prefix is RESERVED
        // in each broker's execution-id namespace (same implausibility argument
        // as `"terminal:"`: no venue mints execution ids
        // shaped `cancel:...`), so it never collides with a fill/terminal key.
        // A re-issued cancel (boot disposal after a crash mid-cancel) structurally
        // dedupes at the journal while the wire POST still re-fires — re-requesting
        // a cancel is the same fact, and venue cancel is idempotent-or-rejectable,
        // never order-creating.
        EventKind::CancelRequested {
            order_id, broker, ..
        } => DedupeKeys {
            intent_id: None,
            broker_execution: Some((broker.clone(), format!("cancel:{order_id}"))),
        },
        // At most ONE row per (order, basis, ask) -- `(broker,
        // "replace:{order_id}:{basis}:{leg}:{limit}:{stop}")`, `None` spelled `-`,
        // then `:{tranche}` when the ask names one (a multibracket's stops share a
        // parent and may share a price). The ASK is in the key, unlike `cancel:`,
        // because a cancel has one shape and a reprice has infinitely many: the
        // SAME ask re-taken after a crash is the same fact and dedupes
        // structurally, while a DIFFERENT ask on the same order is a new fact and
        // journals (the trail-decision-id pattern). The basis is in it because a
        // venue that keeps the id (IBKR, Tradovate, TradeStation, the sim's
        // spread) can be asked a price it held earlier: that ask follows an ack
        // the first did not, so it is a new fact too. `replace:` joins the
        // reserved prefix family beside `cancel:`/`terminal:`, on the same
        // implausibility argument: no venue mints execution ids shaped like it.
        EventKind::ReplaceRequested {
            order_id,
            leg,
            tranche,
            basis,
            limit_price,
            stop_price,
            broker,
            ..
        } => DedupeKeys {
            intent_id: None,
            broker_execution: Some((
                broker.clone(),
                format!(
                    "replace:{order_id}:{basis}:{}:{}:{}{}",
                    match leg {
                        Some(l) => format!("{l:?}"),
                        None => "-".to_string(),
                    },
                    opt_px(limit_price),
                    opt_px(stop_price),
                    tranche.map(|t| format!(":{t}")).unwrap_or_default(),
                ),
            )),
        },
        // At most ONE per MINTED order -- `(broker, "replaced:{new_order_id}")`.
        // The new id is the venue's own and is minted once, so it keys the swap
        // exactly; keying on the OLD id would collide when a second replace
        // retires the same child twice under a re-delivered ack. A venue that
        // keeps the id mints none, so there the swap is keyed on the ask it
        // answers, `replaced:{id}:{basis}:{limit}:{stop}`: a re-delivered ack
        // is one row, and every later reprice, one back to an earlier price
        // included, is its own. Reserved `"replaced:"` prefix, disjoint from
        // `"replace:"` by the trailing `d` and from every other family by the
        // same argument they carry.
        EventKind::OrderReplaced {
            old_order_id,
            new_order_id,
            basis,
            limit_price,
            stop_price,
            broker,
            ..
        } => DedupeKeys {
            intent_id: None,
            broker_execution: Some((
                broker.clone(),
                if old_order_id == new_order_id {
                    format!(
                        "replaced:{new_order_id}:{basis}:{}:{}",
                        opt_px(limit_price),
                        opt_px(stop_price)
                    )
                } else {
                    format!("replaced:{new_order_id}")
                },
            )),
        },
        // At most ONE decision row per (DECIDING SEAT, ACCOUNT, decision_id) —
        // `(source_key(source), "decision:{stream_id}:{decision_id}")`. The
        // namespace is the same string the `provenance` column carries
        // (`projection::source_key`, e.g. "seat:demo"), which is not a
        // venue broker tag (venue tags are "first"/"sim"/...) and, via the
        // reserved `"decision:"` prefix, is disjoint from the reconciler's
        // `"adopt:"`/`"expiry:"` keys even when a decision is attributed to
        // `OrderSource::Reconciler`. So a decision key can never collide with a
        // fill, terminal, or cancel key.
        //
        // The SEAT scoping is load-bearing on its own; the ACCOUNT scoping is
        // DOUBLY held, because `stream_id` is in `ux_events_broker_exec` as well
        // (see this function's doc). The account leg is defence in depth and the
        // redundancy costs nothing. The reasons for the shape:
        //   - the ACCOUNT, because `decision_id` is deterministic from the
        //     seat's episode tuple, which is account-free: two accounts
        //     running the same seat on the same session mint the SAME id, and
        //     without the stream in the key the second account's decision would
        //     dedupe against the first's and vanish from its own stream. That wing
        //     then replays as never-decided and every restart re-decides it
        //     against new inputs -- the exact failure `SeatDecision` exists to
        //     prevent, for the second account.
        //   - the SEAT, because the variant's whole point is that a second
        //     seat reuses this seam without extending the core vocabulary; two
        //     seats that happen to pick the same `decision_id` shape must not
        //     be able to erase each other's decisions.
        // Within one (seat, account), a pass that re-takes the same decision
        // after a crash still dedupes structurally -- the SAME mechanism as
        // `PositionAdjusted`'s `adjustment_id`.
        EventKind::SeatDecision {
            source, decision_id, ..
        } => DedupeKeys {
            intent_id: None,
            broker_execution: Some((
                crate::projection::source_key(source),
                format!("decision:{stream_id}:{decision_id}"),
            )),
        },
        // EXHAUSTIVE, deliberately. The kinds below are the ONLY ones
        // that legitimately carry no structural dedupe key, and each is spelled
        // out with the reason, so that adding an `EventKind` is a COMPILE
        // ERROR here rather than a silent `DedupeKeys::default()` -- which is to
        // say, a duplicate row in a money journal, failing silently. A wildcard
        // arm made "I forgot to think about dedupe for my new event" and "this
        // event genuinely has no key" indistinguishable; only the first is a
        // defect, and only an exhaustive match can tell them apart.
        //
        // The reasons, one per kind:
        // - `OrderAcked`: an ack is a per-poll observation, not a distinct venue
        //   fact. Re-polling the same working order re-derives it, and the FOLD
        //   is idempotent over acks; a structural key would need a venue-minted
        //   id an ack does not carry.
        // - `IntentRejected`: a reject is terminal for that INTENT and is written
        //   exactly once by the actor on the admission path (which returns
        //   immediately after), so there is no re-writer to dedupe against. It
        //   also carries no venue order and no execution id to key on.
        // - `Halted`: a latch transition, written once per transition by the
        //   halting writer; repeated halts of the same scope for a NEW taxonomy
        //   are distinct facts. Same absence of a venue key.
        // - `AccountMarked`: a per-PASS observation. Two marks at two instants
        //   are two genuine facts, and a
        //   re-observation after a restart is a new fact rather than a repeat of
        //   an old one -- there is no software-minted episode to key on, and
        //   deduping would erase the very curve the kind exists to record. It
        //   deliberately does NOT key on `(broker, account)` or on the instant:
        //   the first would keep exactly one mark per account forever, and the
        //   second would be a key that never collides, which is a key that buys
        //   nothing while implying a guarantee.
        // - `ExerciseRequested`, `ExerciseAnswered`: written once per ask by the
        //   one call that asks, with no re-writer; a second ask is a new fact.
        //
        // If a future variant DOES have an idempotency key, give it an arm above
        // rather than adding it here.
        EventKind::OrderAcked { .. }
        | EventKind::ExerciseRequested { .. }
        | EventKind::ExerciseAnswered { .. }
        | EventKind::IntentRejected { .. }
        | EventKind::AccountMarked { .. }
        // Keyless for `AccountMarked`'s reason and one more: the writer already gates on
        // CHANGE, so two declarations for one account are two genuinely different books, and a
        // key on `(account)` would keep exactly one forever while a key on the content would
        // silently drop a book that returned to a shape it held before.
        | EventKind::OwnershipDeclared { .. }
        // Keyless for the same reason: every admission is a distinct fact.
        | EventKind::PolicyDeclared { .. }
        | EventKind::Halted { .. } => DedupeKeys::default(),
    }
}

/// Index columns of a row (`events.ref_intent_id`, `events.claim_keys`), read by the claim fold
/// ([`crate::journal::claim`]). Exhaustive, no wildcard.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IndexKeys {
    pub ref_intent_id: Option<Uuid>,
    pub claim_keys: Vec<String>,
}

pub fn index_keys(kind: &EventKind) -> IndexKeys {
    match kind {
        EventKind::IntentReceived { intent } => IndexKeys {
            ref_intent_id: Some(intent.intent_id),
            claim_keys: crate::projection::claim_keys(&intent.kind),
        },
        EventKind::OrderAcked { intent_id, .. }
        | EventKind::NativeIdLearned { intent_id, .. }
        | EventKind::OrderAdopted { intent_id, .. }
        | EventKind::LegFilled { intent_id, .. }
        | EventKind::FillCorrected { intent_id, .. }
        | EventKind::OrderTerminated { intent_id, .. }
        | EventKind::IntentRejected { intent_id, .. }
        | EventKind::CancelRequested { intent_id, .. }
        | EventKind::ReplaceRequested { intent_id, .. }
        | EventKind::OrderReplaced { intent_id, .. } => IndexKeys {
            ref_intent_id: Some(*intent_id),
            claim_keys: Vec::new(),
        },
        EventKind::DiscrepancyOpened { .. }
        | EventKind::DiscrepancySighted { .. }
        | EventKind::DiscrepancyConfirmed { .. }
        | EventKind::DiscrepancyOverdue { .. }
        | EventKind::DiscrepancyResolved { .. }
        | EventKind::PolicyDeclared { .. }
        | EventKind::Halted { .. }
        | EventKind::PositionAdjusted { .. }
        | EventKind::OwnershipDeclared { .. }
        | EventKind::SeatDecision { .. }
        | EventKind::AccountMarked { .. }
        | EventKind::ExerciseRequested { .. }
        | EventKind::ExerciseAnswered { .. } => IndexKeys::default(),
    }
}

fn break_key(break_id: Uuid, step: &str) -> (String, String) {
    (
        crate::reconcile::RECONCILER_BROKER.to_string(),
        format!("break:{break_id}:{step}"),
    )
}

/// Writer-side protocol-contradiction detector. A terminal append that
/// DEDUPED against an existing row (`journal::AppendOutcome::existing`) must
/// AGREE with that row on `TerminalState`:
///
/// - Same state, ANY provenance pair (BrokerWire vs ReconcilerCorrection) —
///   `None`: the benign race the structural dedupe exists to absorb; a
///   batch re-append is the same shape. Silent by design.
/// - Different `TerminalState` — `Some`: two writers assert contradictory
///   venue truth for one order. The WRITER latches a GLOBAL
///   `HaltTaxonomy::ProtocolContradiction` halt from this return (
///   fail-closed — admission gates on source keys, never venue tags); the
///   second terminal was never journaled (the dedupe already refused the row).
/// - Existing row is NOT an `OrderTerminated` — `Some`: a reserved
///   `"terminal:"`-prefix key held by a non-terminal row (implausible; would
///   mean a venue minted a reserved-shape execution id). Same escalation.
///
/// Returns `None` for any non-terminal `submitted` — fills/acks dedupe
/// benignly all the time (idempotent re-polls).
#[derive(Debug, Clone, PartialEq)]
pub struct TerminalContradiction {
    /// The contradicted VENUE's broker tag. Forensic/context only — the halt
    /// scope is `Global`; the venue is also named inside `reason`.
    pub broker: String,
    /// Preformatted halt/page reason naming venue + both states + provenances.
    pub reason: String,
}

pub fn terminal_contradiction(
    submitted: &EventKind,
    existing: &EventKind,
) -> Option<TerminalContradiction> {
    let EventKind::OrderTerminated {
        intent_id,
        order_id,
        state: attempted,
        terminal_source: attempted_source,
        broker,
        ..
    } = submitted
    else {
        return None;
    };
    match existing {
        EventKind::OrderTerminated {
            state: existing_state,
            terminal_source: existing_source,
            ..
        } => {
            if existing_state == attempted {
                None // same-state re-append: silent idempotent no-op (pin 2)
            } else {
                Some(TerminalContradiction {
                    broker: broker.clone(),
                    reason: format!(
                        "protocol contradiction on {broker} order {order_id} (intent {intent_id}): journaled terminal {existing_state:?} ({existing_source:?}), attempted {attempted:?} ({attempted_source:?}); second terminal NOT journaled"
                    ),
                })
            }
        }
        other => Some(TerminalContradiction {
            broker: broker.clone(),
            reason: format!(
                "protocol contradiction on {broker} order {order_id} (intent {intent_id}): reserved terminal dedupe key already held by a {} row; attempted terminal {attempted:?} ({attempted_source:?}) NOT journaled",
                other.discriminant()
            ),
        }),
    }
}

/// Insert-side row. Business `ts` is caller-supplied; `id`/`committed_at`
/// are assigned by the journal.
#[derive(Debug, Clone, PartialEq)]
pub struct NewEvent {
    pub stream_id: String, // account
    pub ts: jiff::Timestamp,
    pub kind: EventKind,
}

impl NewEvent {
    pub fn new(stream_id: impl Into<String>, ts: jiff::Timestamp, kind: EventKind) -> Self {
        Self {
            stream_id: stream_id.into(),
            ts,
            kind,
        }
    }
}

/// Read-side row. Both clocks present (`ts` business, `committed_at` commit).
#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct Event {
    pub id: EventId,
    pub stream_id: String,
    #[schemars(with = "String")]
    pub ts: jiff::Timestamp,
    #[schemars(with = "String")]
    pub committed_at: jiff::Timestamp,
    pub kind: EventKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The account stream every fixture below appends under. `dedupe_keys` takes it
    /// because the decision key is stream-scoped (see that function's doc); for every
    /// venue-derived key it is inert, which
    /// `a_venue_key_is_the_same_on_every_stream` asserts directly.
    const STREAM: &str = "5RH00000";

    /// Key `kind` as if it were being appended to `stream` (`dedupe_keys`
    /// takes the whole `NewEvent`, so a test states the stream by BUILDING the
    /// event on it -- there is no way to key an event against a stream
    /// it is not on). `ts` never participates in a key, so a fixed instant is
    /// used; the tests that care about stream-scoping vary `stream`.
    fn keys_on(stream: &str, kind: &EventKind) -> DedupeKeys {
        dedupe_keys(&NewEvent::new(
            stream,
            "2026-07-06T14:30:00Z".parse().unwrap(),
            kind.clone(),
        ))
    }

    #[test]
    fn event_kind_is_internally_tagged_and_self_contained() {
        let ev = EventKind::OrderAcked {
            native_id: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            broker: "third".into(),
            order_id: "ord-1".into(),
        };
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(v["kind"], "OrderAcked"); // discriminant repeated in payload
        assert_eq!(ev.discriminant(), "OrderAcked");
        let back: EventKind = serde_json::from_value(v).unwrap();
        assert_eq!(back, ev);
    }

    #[test]
    fn dedupe_keys_extracts_intent_id_and_execution() {
        let iid = taji_brokerage::ids::mint("intent");
        let intent_ev = EventKind::IntentReceived {
            intent: sample_intent(iid),
        };
        assert_eq!(keys_on(STREAM, &intent_ev).intent_id, Some(iid));
        let fill = EventKind::LegFilled {
            intent_id: iid,
            broker: "third".into(),
            order_id: "o1".into(),
            instrument_id: "XSP260706P09023000".into(),
            side: taji_brokerage::intent::Side::Sell,
            price: rust_decimal::Decimal::new(20, 2),
            quantity: rust_decimal::Decimal::ONE,
            fee: None,
            fee_in_kind: None,
            execution_id: "exec-p2".into(),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        };
        assert_eq!(
            keys_on(STREAM, &fill).broker_execution,
            Some(("third".to_string(), "exec-p2".to_string()))
        );
        assert_eq!(keys_on(STREAM, &fill).intent_id, None);
    }

    /// The kinds that legitimately carry no structural dedupe key are
    /// each spelled out in `dedupe_keys`, so this test enumerates them and
    /// asserts the empty key.
    ///
    /// The property that matters is NOT this assertion -- it is the EXHAUSTIVE
    /// match in `dedupe_keys` (no `_ => DedupeKeys::default()` wildcard), which no
    /// runtime test can observe (a variant beyond the enum does not exist to
    /// construct). It is enforced by the COMPILER: adding a variant to
    /// `EventKind` makes `dedupe_keys` fail to build with E0004 rather than
    /// silently minting a keyless row in a money journal. This test exists so the
    /// deliberate no-key kinds cannot be quietly given keys either.
    #[test]
    fn the_kinds_without_a_dedupe_key_are_enumerated_and_keyless() {
        let iid = taji_brokerage::ids::mint("intent");
        let kinds = [
            EventKind::OrderAcked {
                native_id: None,
                intent_id: iid,
                broker: "third".into(),
                order_id: "ord-1".into(),
            },
            EventKind::IntentRejected {
                intent_id: iid,
                reason: crate::gate::RejectReason::SourceKill {
                    source: "seat:t".into(),
                },
            },
            EventKind::Halted {
                scope: crate::halt::HaltScope::Global,
                taxonomy: crate::halt::HaltTaxonomy::JournalUnavailable,
                reason: "test".into(),
            },
            // Two marks at two instants are two facts, and any key here would
            // collapse the curve to one point per account.
            EventKind::AccountMarked {
                account: STREAM.into(),
                broker: "first".into(),
                equity: Decimal::new(10_234_567, 2),
            },
        ];
        for k in &kinds {
            assert_eq!(
                keys_on(STREAM, k),
                DedupeKeys::default(),
                "{} must carry no structural dedupe key",
                k.discriminant()
            );
        }
    }

    /// `dedupe_keys` takes the whole `NewEvent`, so the stream that scopes a
    /// `SeatDecision` key is BY CONSTRUCTION the stream the row is written to
    /// -- there is no separate stream parameter a caller could get wrong. Pinned
    /// by keying the SAME decision as two different `NewEvent`s and showing the
    /// keys follow the events' own streams.
    #[test]
    fn a_decision_key_follows_the_event_s_own_stream() {
        let kind = EventKind::SeatDecision {
            source: OrderSource::Seat("demo".into()),
            decision_id: "reload:done:call:2026-07-17".into(),
            decision: "reload_done".into(),
            detail: serde_json::json!({}),
        };
        let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
        let a = dedupe_keys(&NewEvent::new("ACCT_A", ts, kind.clone()));
        let b = dedupe_keys(&NewEvent::new("ACCT_B", ts, kind));
        assert_eq!(
            a.broker_execution.as_ref().map(|(_, k)| k.as_str()),
            Some("decision:ACCT_A:reload:done:call:2026-07-17")
        );
        assert_eq!(
            b.broker_execution.as_ref().map(|(_, k)| k.as_str()),
            Some("decision:ACCT_B:reload:done:call:2026-07-17")
        );
        assert_ne!(a, b, "two accounts must not erase each other's decisions");
    }

    /// `AccountMarked` round-trips through the internally-tagged JSONB shape with
    /// its `Decimal` intact.
    ///
    /// The `Decimal` is the half worth pinning: an equity is a money quantity, and
    /// the whole reason this arm takes the broker's own number is that a lossy
    /// hop would make the curve a different quantity from the one the broker
    /// reported. A value with cents and a value with none both survive.
    #[test]
    fn account_marked_round_trips_with_an_exact_equity() {
        for equity in [Decimal::new(10_234_567, 2), Decimal::new(50_000, 0)] {
            let ev = EventKind::AccountMarked {
                account: "acct-1".into(),
                broker: "first".into(),
                equity,
            };
            let v = serde_json::to_value(&ev).unwrap();
            assert_eq!(v["kind"], "AccountMarked");
            assert_eq!(ev.discriminant(), "AccountMarked");
            let back: EventKind = serde_json::from_value(v).unwrap();
            assert_eq!(back, ev, "the broker's number must survive the round trip");
        }
    }

    /// The lifecycle rows' wire shape, which a reader may query with SQL. `Confirmed`/`Overdue`
    /// carry the kind as `discrepancy_kind` because `kind` is the enum's tag.
    #[test]
    fn the_discrepancy_rows_decode_from_their_wire_json() {
        let opened: EventKind = serde_json::from_str(
            r#"{"kind":"DiscrepancyOpened","discrepancy":{"break_id":"00000000-0000-0000-0000-000000000001","account":"5RH00000","instrument":"VLO","owner":"seat:alpha","kind":"QuantityShort","expected":"26","actual":"1","structure":["00000000-0000-0000-0000-000000000002"]},"quiet":{"last_order_event":41,"venue_cum":"0"}}"#,
        )
        .unwrap();
        let EventKind::DiscrepancyOpened { discrepancy, quiet } = &opened else {
            panic!("{opened:?}");
        };
        assert_eq!(
            (
                discrepancy.kind,
                discrepancy.expected,
                quiet.last_order_event
            ),
            (
                crate::discrepancy::DiscrepancyKind::QuantityShort,
                Decimal::new(26, 0),
                41
            )
        );
        let confirmed: EventKind = serde_json::from_str(
            r#"{"kind":"DiscrepancyConfirmed","break_id":"00000000-0000-0000-0000-000000000001","account":"5RH00000","instrument":"VLO","discrepancy_kind":"PositionMissing","expected":"26","actual":"0","applied":"Halt","page":"Critical"}"#,
        )
        .unwrap();
        let v = serde_json::to_value(&confirmed).unwrap();
        assert_eq!(
            (&v["discrepancy_kind"], &v["page"]),
            (&"PositionMissing".into(), &"Critical".into())
        );
        assert!(
            serde_json::from_str::<EventKind>(
                r#"{"kind":"DiscrepancyConfirmed","break_id":"00000000-0000-0000-0000-000000000001","account":"5RH00000","instrument":"VLO","discrepancy_kind":"PositionMissing","expected":"26","actual":"0","applied":"Halt"}"#,
            )
            .is_err(),
            "page is required"
        );
        assert!(
            serde_json::from_str::<EventKind>(
                r#"{"kind":"DiscrepancyResolved","break_id":"00000000-0000-0000-0000-000000000001","account":"5RH00000","instrument":"VLO","resolution":"Converged","extra":1}"#,
            )
            .is_err(),
            "deny_unknown_fields"
        );
        let operator: EventKind = serde_json::from_str(
            r#"{"kind":"DiscrepancyResolved","break_id":"00000000-0000-0000-0000-000000000001","account":"5RH00000","instrument":"VLO","resolution":{"Operator":{"reason":"sold by hand"}}}"#,
        )
        .unwrap();
        assert!(matches!(
            &operator,
            EventKind::DiscrepancyResolved {
                resolution: crate::discrepancy::Resolution::Operator { reason },
                ..
            } if reason == "sold by hand"
        ));
        assert_eq!(
            serde_json::from_value::<EventKind>(serde_json::to_value(&operator).unwrap()).unwrap(),
            operator
        );
    }

    #[test]
    fn a_policy_declaration_round_trips_and_is_keyless() {
        use crate::discrepancy::{Action, DiscrepancyPolicy, PageSeverity, Rule};
        let halt = Rule {
            action: Action::Halt,
            page: PageSeverity::Critical,
        };
        let kind = EventKind::PolicyDeclared {
            source: "seat:alpha".into(),
            policy: DiscrepancyPolicy {
                sign_flipped: halt,
                position_missing: Rule {
                    action: Action::Adopt,
                    page: PageSeverity::Info,
                },
                quantity_short: halt,
                quantity_excess: halt,
                order_missing: Rule {
                    action: Action::Adopt,
                    page: PageSeverity::None,
                },
                unconfirmed_quantity: halt,
            },
        };
        let json = serde_json::to_string(&kind).unwrap();
        assert_eq!(serde_json::from_str::<EventKind>(&json).unwrap(), kind);
        assert_eq!(kind.discriminant(), "PolicyDeclared");
        assert!(kind.source().is_none());
        let ne = NewEvent::new("5RH00000", jiff::Timestamp::UNIX_EPOCH, kind);
        assert_eq!(dedupe_keys(&ne), DedupeKeys::default());
    }

    /// An `AccountMarked` is attributed to `system`, never to a seat.
    ///
    /// The venue OBSERVED this number; no seat decided it. `source()`
    /// returning `None` is what makes the journal's `provenance` column say so,
    /// and it is the opposite answer from `SeatDecision`'s -- the two
    /// venue-produced kinds on an account stream differ exactly here.
    #[test]
    fn an_account_mark_is_attributed_to_the_system_and_not_to_a_seat() {
        let ev = EventKind::AccountMarked {
            account: "acct-1".into(),
            broker: "first".into(),
            equity: Decimal::new(1, 0),
        };
        assert!(ev.source().is_none());
    }

    /// A futures `LegFilled` carrying a per-side `fee` round-trips through the
    /// internally-tagged JSONB shape (a futures adapter's `totalFee`;
    /// options fills leave `fee: None`).
    #[test]
    fn leg_filled_fee_round_trips_when_present() {
        let ev = EventKind::LegFilled {
            intent_id: taji_brokerage::ids::mint("intent"),
            broker: "sim".into(),
            order_id: "sim-ord-1".into(),
            instrument_id: "MNQZ26".into(),
            side: taji_brokerage::intent::Side::Buy,
            price: rust_decimal::Decimal::new(2100025, 2),
            quantity: rust_decimal::Decimal::ONE,
            fee: Some(rust_decimal::Decimal::new(52, 2)),
            fee_in_kind: None,
            execution_id: "exec-fut-1".into(),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        };
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(v["instrument_id"], "MNQZ26");
        assert_eq!(v["fee"], "0.52");
        let back: EventKind = serde_json::from_value(v).unwrap();
        assert_eq!(back, ev);
    }

    fn d(n: i64, scale: u32) -> Decimal {
        Decimal::new(n, scale)
    }

    fn replace_requested(order_id: &str, stop: Option<Decimal>) -> EventKind {
        EventKind::ReplaceRequested {
            intent_id: taji_brokerage::ids::mint("intent"),
            order_id: order_id.into(),
            leg: Some(taji_brokerage::order::Leg::Stop),
            tranche: None,
            basis: 0,
            limit_price: None,
            stop_price: stop,
            broker: "first".into(),
            reason: "rule fire tightened the stop".into(),
        }
    }

    /// Both replace kinds survive the internally-tagged JSONB shape with their
    /// `Option<Decimal>` prices and their `Option<Leg>` intact. Prices are the
    /// half worth pinning -- they are the fold's current-price basis, and a lossy
    /// hop would make the basis a different number from the one acked.
    #[test]
    fn the_replace_kinds_round_trip_with_exact_prices() {
        let iid = taji_brokerage::ids::mint("intent");
        for ev in [
            EventKind::ReplaceRequested {
                intent_id: iid,
                order_id: "parent-1".into(),
                leg: Some(taji_brokerage::order::Leg::Stop),
                tranche: None,
                basis: 0,
                limit_price: None,
                stop_price: Some(d(9550, 2)),
                broker: "first".into(),
                reason: "trail_moved".into(),
            },
            EventKind::ReplaceRequested {
                intent_id: iid,
                order_id: "ord-9".into(),
                leg: None,
                tranche: None,
                basis: 0,
                limit_price: Some(d(21075, 2)),
                stop_price: None,
                broker: "first".into(),
                reason: "human reprice".into(),
            },
            EventKind::OrderReplaced {
                intent_id: iid,
                old_order_id: "child-stop".into(),
                new_order_id: "child-stop-2".into(),
                new_ref: Some("e79a3f00-venue-minted".into()),
                basis: 0,
                limit_price: None,
                stop_price: Some(d(9550, 2)),
                broker: "first".into(),
            },
            EventKind::OrderReplaced {
                intent_id: iid,
                old_order_id: "ord-9".into(),
                new_order_id: "ord-10".into(),
                new_ref: None,
                basis: 0,
                limit_price: Some(d(21075, 2)),
                stop_price: None,
                broker: "second".into(),
            },
        ] {
            let v = serde_json::to_value(&ev).unwrap();
            assert_eq!(v["kind"], ev.discriminant());
            let back: EventKind = serde_json::from_value(v).unwrap();
            assert_eq!(back, ev, "the acked price must survive the round trip");
        }
    }

    /// Neither replace kind is attributed to a seat: the SYSTEM asked, and
    /// the venue answered. Same `provenance` column as `CancelRequested`.
    #[test]
    fn the_replace_kinds_are_attributed_to_the_system() {
        assert!(replace_requested("ord-1", Some(d(9, 0))).source().is_none());
        assert!(
            EventKind::OrderReplaced {
                intent_id: taji_brokerage::ids::mint("intent"),
                old_order_id: "a".into(),
                new_order_id: "b".into(),
                new_ref: None,
                basis: 0,
                limit_price: None,
                stop_price: Some(d(9, 0)),
                broker: "first".into(),
            }
            .source()
            .is_none()
        );
    }

    /// The ASK is in the key. The SAME ask re-taken after a crash is the same
    /// fact and dedupes structurally; a DIFFERENT ask on the same order is a new
    /// fact and journals. `9.50` and `9.5` are one ask, not two.
    #[test]
    fn a_replace_request_keys_on_the_ask_so_a_reprice_is_never_a_redelivery() {
        let same_a = keys_on(STREAM, &replace_requested("ord-1", Some(d(950, 2))));
        let same_b = keys_on(STREAM, &replace_requested("ord-1", Some(d(95, 1))));
        assert_eq!(
            same_a, same_b,
            "one ask, one key -- a re-taken ask must not append a second row"
        );
        assert_eq!(
            same_a.broker_execution.as_ref().map(|(_, k)| k.as_str()),
            Some("replace:ord-1:0:Stop:-:9.5")
        );

        let moved = keys_on(STREAM, &replace_requested("ord-1", Some(d(1000, 2))));
        assert_ne!(
            same_a, moved,
            "a different price is a different fact and must journal"
        );
        let other_order = keys_on(STREAM, &replace_requested("ord-2", Some(d(950, 2))));
        assert_ne!(same_a, other_order);

        let mut tranche = replace_requested("ord-1", Some(d(950, 2)));
        if let EventKind::ReplaceRequested { tranche: t, .. } = &mut tranche {
            *t = Some(1);
        }
        let tranche = keys_on(STREAM, &tranche);
        assert_ne!(
            same_a, tranche,
            "another tranche's stop at the same price is another fact"
        );
        assert_eq!(
            tranche.broker_execution.as_ref().map(|(_, k)| k.as_str()),
            Some("replace:ord-1:0:Stop:-:9.5:1")
        );
    }

    /// At most ONE swap row per MINTED order. Keying on the new id and not the
    /// old one is what makes that true when one order is replaced twice.
    #[test]
    fn a_swap_keys_once_per_minted_order() {
        let iid = taji_brokerage::ids::mint("intent");
        let swap = |old: &str, new: &str| EventKind::OrderReplaced {
            intent_id: iid,
            old_order_id: old.into(),
            new_order_id: new.into(),
            new_ref: Some("coid".into()),
            basis: 0,
            limit_price: None,
            stop_price: Some(d(9, 0)),
            broker: "first".into(),
        };
        let first = keys_on(STREAM, &swap("ord-1", "ord-2"));
        assert_eq!(
            first.broker_execution.as_ref().map(|(_, k)| k.as_str()),
            Some("replaced:ord-2")
        );
        assert_eq!(
            first,
            keys_on(STREAM, &swap("ord-1", "ord-2")),
            "a re-delivered ack for one minted order is one row"
        );
        assert_ne!(
            first,
            keys_on(STREAM, &swap("ord-2", "ord-3")),
            "the SECOND replace of the same lineage mints a different order"
        );
        // The two prefixes are disjoint, so a request key and a swap key can
        // never collide on one order id.
        assert_ne!(
            first.broker_execution,
            keys_on(STREAM, &replace_requested("ord-2", Some(d(9, 0)))).broker_execution
        );
    }

    /// A venue that keeps the id across a replace mints nothing, so each ask
    /// it answers is its own row, a return to an earlier price included, and a
    /// re-delivered ack is one.
    #[test]
    fn a_kept_id_swap_keys_once_per_ask() {
        let iid = taji_brokerage::ids::mint("intent");
        let swap = |basis: usize, limit: i64| EventKind::OrderReplaced {
            intent_id: iid,
            old_order_id: "111111111".into(),
            new_order_id: "111111111".into(),
            new_ref: None,
            basis,
            limit_price: Some(Decimal::new(limit, 2)),
            stop_price: None,
            broker: "second".into(),
        };
        let first = keys_on(STREAM, &swap(0, -145));
        assert_eq!(
            first.broker_execution.as_ref().map(|(_, k)| k.as_str()),
            Some("replaced:111111111:0:-1.45:-")
        );
        assert_eq!(first, keys_on(STREAM, &swap(0, -145)));
        assert_ne!(first, keys_on(STREAM, &swap(1, -140)));
        assert_ne!(first, keys_on(STREAM, &swap(2, -145)));
    }

    /// The lineage walk: an ack, then two replaces, and the current id is the
    /// last one minted -- with the ref authority switching from the adapter's
    /// prediction to the journaled `new_ref` at the first swap.
    #[test]
    fn current_order_walks_the_replace_lineage() {
        let iid = taji_brokerage::ids::mint("intent");
        let other = taji_brokerage::ids::mint("intent");
        let ack = EventKind::OrderAcked {
            native_id: None,
            intent_id: iid,
            broker: "first".into(),
            order_id: "ord-1".into(),
        };
        let swap =
            |old: &str, new: &str, r: Option<&str>, id: uuid::Uuid| EventKind::OrderReplaced {
                intent_id: id,
                old_order_id: old.into(),
                new_order_id: new.into(),
                new_ref: r.map(str::to_string),
                basis: 0,
                limit_price: None,
                stop_price: Some(d(9, 0)),
                broker: "first".into(),
            };

        // No ack on file at all.
        assert_eq!(current_order([].iter(), iid), None);

        // Ack only: placed lineage, so the adapter's own prediction applies.
        let acked = current_order([&ack], iid).unwrap();
        assert_eq!(acked.order_id, "ord-1");
        assert_eq!(acked.ref_expectation, RefExpectation::Placed);

        // Two replaces, in commit order.
        let a = swap("ord-1", "ord-2", Some("venue-2"), iid);
        let b = swap("ord-2", "ord-3", None, iid);
        let walked = current_order([&ack, &a, &b], iid).unwrap();
        assert_eq!(walked.order_id, "ord-3");
        assert_eq!(
            walked.ref_expectation,
            RefExpectation::Replaced(None),
            "the venue echoed no ref on the last mint -- guards skip, and nothing              falls back to expected_ref"
        );

        // A CHILD-leg replace retires an id the parent intent never acked, so
        // the current id is untouched and only the superseded set grows.
        let child = swap("child-stop", "child-stop-2", Some("venue-c"), iid);
        let unmoved = current_order([&ack, &child], iid).unwrap();
        assert_eq!(unmoved.order_id, "ord-1");
        assert_eq!(unmoved.ref_expectation, RefExpectation::Placed);

        // Another intent's swap never moves this one.
        let foreign = swap("ord-1", "ord-99", Some("x"), other);
        assert_eq!(
            current_order([&ack, &foreign].into_iter(), iid)
                .unwrap()
                .order_id,
            "ord-1"
        );

        assert_eq!(
            superseded_order_ids([&ack, &a, &b, &child].into_iter()),
            ["ord-1", "ord-2", "child-stop"]
                .into_iter()
                .map(str::to_string)
                .collect()
        );
    }

    #[test]
    fn terminal_source_five_variants_round_trip() {
        for ts in [
            TerminalSource::BrokerWire,
            TerminalSource::ReconcilerCorrection,
            TerminalSource::ReconcilerLostIntent,
            TerminalSource::HumanReported,
            TerminalSource::Settlement,
        ] {
            let v = serde_json::to_value(ts).unwrap();
            assert_eq!(serde_json::from_value::<TerminalSource>(v).unwrap(), ts);
        }
    }

    fn terminal(
        iid: uuid::Uuid,
        order_id: &str,
        state: TerminalState,
        source: TerminalSource,
    ) -> EventKind {
        EventKind::OrderTerminated {
            intent_id: iid,
            order_id: order_id.into(),
            state,
            terminal_source: source,
            broker: "third".into(),
            why: None,
        }
    }

    /// `LegFilled` carries its provenance (`fill_source`) and
    /// round-trips; a payload WITHOUT the field loud-fails decode (hard
    /// field, no silent defaults). Both variants round-trip.
    #[test]
    fn leg_filled_fill_source_round_trips_and_is_required() {
        for fs in [FillSource::BrokerWire, FillSource::ReconcilerDiscovery] {
            let ev = EventKind::LegFilled {
                intent_id: taji_brokerage::ids::mint("intent"),
                broker: "third".into(),
                order_id: "o1".into(),
                instrument_id: "XSP260706P09023000".into(),
                side: taji_brokerage::intent::Side::Sell,
                price: rust_decimal::Decimal::new(20, 2),
                quantity: rust_decimal::Decimal::ONE,
                fee: None,
                fee_in_kind: None,
                execution_id: "e1".into(),
                fill_source: fs,
                role: None,
                tranche: None,
            };
            let v = serde_json::to_value(&ev).unwrap();
            let back: EventKind = serde_json::from_value(v.clone()).unwrap();
            assert_eq!(back, ev);
            // Loud-fail without the provenance field (no #[serde(default)]).
            let mut stripped = v;
            stripped.as_object_mut().unwrap().remove("fill_source");
            assert!(
                serde_json::from_value::<EventKind>(stripped).is_err(),
                "a fill_source-less LegFilled payload must refuse to decode"
            );
        }
    }

    /// `OrderTerminated` carries the broker and round-trips as a
    /// self-contained internally-tagged payload (hard field — a payload
    /// WITHOUT `broker` must loud-fail decode, no silent defaults).
    #[test]
    fn order_terminated_broker_round_trips_and_is_required() {
        let ev = terminal(
            taji_brokerage::ids::mint("intent"),
            "ord-1",
            TerminalState::Filled,
            TerminalSource::BrokerWire,
        );
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(v["broker"], "third");
        let back: EventKind = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(back, ev);
        // Loud-fail without the broker field (no #[serde(default)]).
        let mut stripped = v;
        stripped.as_object_mut().unwrap().remove("broker");
        assert!(
            serde_json::from_value::<EventKind>(stripped).is_err(),
            "a broker-less OrderTerminated payload must refuse to decode"
        );
    }

    /// The dedupe key partitions by `terminal_source` — a LOST
    /// terminal (no venue order ever existed) keys per INTENT; every other
    /// terminal keys per venue ORDER. Cross-provenance same-order terminals
    /// collide (that is the point); two LOST intents never do.
    #[test]
    fn order_terminated_dedupe_partitions_by_terminal_source() {
        let iid_a = taji_brokerage::ids::mint("intent");
        let iid_b = taji_brokerage::ids::mint("intent");
        // Wire + correction for the SAME order -> IDENTICAL key.
        let wire = terminal(
            iid_a,
            "ord-1",
            TerminalState::Filled,
            TerminalSource::BrokerWire,
        );
        let corr = terminal(
            iid_a,
            "ord-1",
            TerminalState::Filled,
            TerminalSource::ReconcilerCorrection,
        );
        let expect = Some(("third".to_string(), "terminal:ord-1".to_string()));
        assert_eq!(keys_on(STREAM, &wire).broker_execution, expect);
        assert_eq!(keys_on(STREAM, &corr).broker_execution, expect);
        assert_eq!(keys_on(STREAM, &wire).intent_id, None);
        // LOST keys per intent (order_id is a stand-in, NOT consulted).
        let lost_a = terminal(
            iid_a,
            &iid_a.to_string(),
            TerminalState::Unknown,
            TerminalSource::ReconcilerLostIntent,
        );
        let lost_b = terminal(
            iid_b,
            &iid_b.to_string(),
            TerminalState::Unknown,
            TerminalSource::ReconcilerLostIntent,
        );
        assert_eq!(
            keys_on(STREAM, &lost_a).broker_execution,
            Some(("third".to_string(), format!("terminal-intent:{iid_a}")))
        );
        assert_ne!(
            keys_on(STREAM, &lost_a).broker_execution,
            keys_on(STREAM, &lost_b).broker_execution,
            "two different LOST intents must never collide"
        );
        // A wire-reject terminal (order_id = intent_id STAND-IN string) still
        // keys as a per-order terminal, NOT terminal-intent: the partition is
        // by terminal_source, never by order_id shape.
        let wire_reject = terminal(
            iid_a,
            &iid_a.to_string(),
            TerminalState::Rejected,
            TerminalSource::BrokerWire,
        );
        assert_eq!(
            keys_on(STREAM, &wire_reject).broker_execution,
            Some(("third".to_string(), format!("terminal:{iid_a}")))
        );
    }

    /// Same-state cross-provenance dedupe is SILENT (`None`);
    /// a different-`TerminalState` dedupe-hit is a protocol contradiction the
    /// writer escalates; non-terminal dedupe hits (fills re-polled) are never
    /// flagged.
    #[test]
    fn terminal_contradiction_fires_on_state_mismatch_only() {
        let iid = taji_brokerage::ids::mint("intent");
        let wire_filled = terminal(iid, "o1", TerminalState::Filled, TerminalSource::BrokerWire);
        let corr_filled = terminal(
            iid,
            "o1",
            TerminalState::Filled,
            TerminalSource::ReconcilerCorrection,
        );
        let corr_canceled = terminal(
            iid,
            "o1",
            TerminalState::Canceled,
            TerminalSource::ReconcilerCorrection,
        );
        // Same state, different provenance: the benign race — silent.
        assert_eq!(terminal_contradiction(&corr_filled, &wire_filled), None);
        // Different state: contradiction, reason names both states + the order.
        let c = terminal_contradiction(&corr_canceled, &wire_filled)
            .expect("state mismatch must be detected");
        assert_eq!(c.broker, "third");
        assert!(
            c.reason.contains("Filled")
                && c.reason.contains("Canceled")
                && c.reason.contains("o1")
                && c.reason.contains("NOT journaled"),
            "reason must name both states + order: {}",
            c.reason
        );
        // Non-terminal submitted (a re-polled fill dedupe): never flagged.
        let fill = EventKind::LegFilled {
            intent_id: iid,
            broker: "third".into(),
            order_id: "o1".into(),
            instrument_id: "XSP260706P09023000".into(),
            side: taji_brokerage::intent::Side::Sell,
            price: rust_decimal::Decimal::new(20, 2),
            quantity: rust_decimal::Decimal::ONE,
            fee: None,
            fee_in_kind: None,
            execution_id: "e1".into(),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        };
        assert_eq!(terminal_contradiction(&fill, &fill.clone()), None);
        // Reserved-prefix key held by a NON-terminal row: also a contradiction.
        let c2 = terminal_contradiction(&wire_filled, &fill)
            .expect("a non-terminal row under a terminal key must be flagged");
        assert!(c2.reason.contains("LegFilled"), "{}", c2.reason);
    }

    /// `PartiallyFilled` is variant-agnostic to
    /// [`terminal_contradiction`] and MUST be -- that is the feature, not an
    /// oversight. Two writers asserting different venue facts for one order
    /// escalate, whatever the two facts are.
    ///
    /// Both writers derive the terminal from the SAME normalization
    /// (one adapter normalization serves both
    /// `order_status` and `orders_since`), so two writers racing on a
    /// terminal partial produces the SAME state on both sides and dedupes
    /// silently. A `PartiallyFilled`-vs-`Expired` pair cannot arise benignly and
    /// is exactly the shape a half-applied fix would produce.
    #[test]
    fn a_partially_filled_terminal_dedupes_with_itself_and_contradicts_expired() {
        let iid = taji_brokerage::ids::mint("intent");
        let wire_partial = terminal(
            iid,
            "o1",
            TerminalState::PartiallyFilled,
            TerminalSource::BrokerWire,
        );
        let corr_partial = terminal(
            iid,
            "o1",
            TerminalState::PartiallyFilled,
            TerminalSource::ReconcilerCorrection,
        );
        let corr_expired = terminal(
            iid,
            "o1",
            TerminalState::Expired,
            TerminalSource::ReconcilerCorrection,
        );
        // The two-writer race the shared adapter normalization guarantees:
        // same state, different provenance -- silent.
        assert_eq!(terminal_contradiction(&corr_partial, &wire_partial), None);
        // The shape a HALF-applied fix produces: one writer says the order
        // expired empty, the other says it partly executed. Escalate.
        let c = terminal_contradiction(&corr_expired, &wire_partial)
            .expect("PartiallyFilled vs Expired must be detected");
        assert!(
            c.reason.contains("PartiallyFilled") && c.reason.contains("Expired"),
            "reason must name both venue claims: {}",
            c.reason
        );
        let c2 = terminal_contradiction(&wire_partial, &corr_expired)
            .expect("and in the other direction");
        assert!(
            c2.reason.contains("PartiallyFilled") && c2.reason.contains("Expired"),
            "{}",
            c2.reason
        );
        // A COMPLETE fill and a partial one are also different venue facts.
        assert!(
            terminal_contradiction(
                &terminal(iid, "o1", TerminalState::Filled, TerminalSource::BrokerWire),
                &wire_partial
            )
            .is_some(),
            "Filled vs PartiallyFilled is a quantity disagreement, not a benign race"
        );
    }

    /// `CancelRequested` round-trips as a self-contained internally-
    /// tagged payload, carries `"system"` provenance (`source()` == `None`), and
    /// dedupes on the reserved `(broker, "cancel:{order_id}")` key.
    #[test]
    fn cancel_requested_round_trips_and_keys_on_reserved_cancel_prefix() {
        let iid = taji_brokerage::ids::mint("intent");
        let ev = EventKind::CancelRequested {
            intent_id: iid,
            order_id: "sim-ord-7".into(),
            broker: "third".into(),
            reason: "walk rung 3 timeout".into(),
        };
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(v["kind"], "CancelRequested");
        assert_eq!(ev.discriminant(), "CancelRequested");
        let back: EventKind = serde_json::from_value(v).unwrap();
        assert_eq!(back, ev);
        // No source -> "system" provenance (system-authored, not a seat).
        assert!(ev.source().is_none());
        // Dedupe key: (broker, "cancel:{order_id}").
        assert_eq!(
            keys_on(STREAM, &ev).broker_execution,
            Some(("third".to_string(), "cancel:sim-ord-7".to_string()))
        );
        assert_eq!(keys_on(STREAM, &ev).intent_id, None);
    }

    /// `SeatDecision` round-trips as a self-contained
    /// internally-tagged payload, is attributed to the DECIDING SEAT (so the
    /// journal's `provenance` column reads `seat:{id}`, not `system`), and
    /// dedupes on the reserved
    /// `(source_key(source), "decision:{stream}:{decision_id}")` key.
    #[test]
    fn seat_decision_round_trips_and_keys_on_reserved_decision_prefix() {
        let ev = EventKind::SeatDecision {
            source: OrderSource::Seat("demo".into()),
            decision_id: "reload:call:2026-07-17".into(),
            decision: "RELOAD_FLOOR_SKIP".into(),
            detail: serde_json::json!({ "side": "call", "mid_credit": 0.05 }),
        };
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(v["kind"], "SeatDecision");
        assert_eq!(ev.discriminant(), "SeatDecision");
        let back: EventKind = serde_json::from_value(v).unwrap();
        assert_eq!(back, ev, "the decision payload is self-contained");
        // Attributed to the seat (NOT "system") — a decision has an author.
        assert_eq!(
            ev.source().map(crate::projection::source_key),
            Some("seat:demo".to_string())
        );
        // Dedupe key — re-taking the SAME decision, on the same account, after a
        // crash structurally dedupes instead of appending twice.
        assert_eq!(
            keys_on(STREAM, &ev).broker_execution,
            Some((
                "seat:demo".to_string(),
                "decision:5RH00000:reload:call:2026-07-17".to_string()
            ))
        );
        assert_eq!(keys_on(STREAM, &ev).intent_id, None);
        // The namespace column IS the provenance column's value — one string, so a
        // decision's key and its attribution can never name different authors.
        assert_eq!(
            keys_on(STREAM, &ev).broker_execution.unwrap().0,
            ev.source().map(crate::projection::source_key).unwrap()
        );
    }

    /// `decision_id` is deterministic from the seat's own episode tuple and
    /// carries no account, so two accounts running the same seat on the same
    /// session must produce DIFFERENT keys, or the second account's wing replays as
    /// never-decided and every restart re-decides it against new inputs.
    ///
    /// **This is the only test that isolates the key-value embedding.**
    /// `journal_contract.rs` section 8b asserts the same end-to-end property, but
    /// `ux_events_broker_exec` carries `stream_id`, so that
    /// assertion stays green with the embedding deleted. This white-box assertion
    /// on `dedupe_keys` output fails. Mutate HERE to learn whether the embedding
    /// still earns its place; 8b will not tell you.
    #[test]
    fn a_decision_key_is_scoped_to_its_account_and_its_seat() {
        let decision = |source: OrderSource| EventKind::SeatDecision {
            source,
            // Byte-identical ids: this is the collision the scoping must break.
            decision_id: "reload:done:call:2026-07-17".into(),
            decision: "RELOAD_NO_TRIGGER".into(),
            detail: serde_json::Value::Null,
        };
        let demo = decision(OrderSource::Seat("demo".into()));
        let a = keys_on("ACCT_A", &demo).broker_execution.unwrap();
        let b = keys_on("ACCT_B", &demo).broker_execution.unwrap();
        assert_ne!(a, b, "two accounts' identical decisions do not collide");
        // ... and the same account still dedupes a re-take (idempotency intact).
        assert_eq!(a, keys_on("ACCT_A", &demo).broker_execution.unwrap());
        // A SECOND SEAT reusing the seam is scoped too: the variant's whole point
        // is that another seat can journal decisions without extending the core
        // vocabulary, and two seats picking the same id shape must not erase each
        // other.
        let other = decision(OrderSource::Seat("alpha".into()));
        assert_ne!(
            a,
            keys_on("ACCT_A", &other).broker_execution.unwrap(),
            "two seats' identical decision ids do not collide"
        );
    }

    /// The contrapositive of the test above: a VENUE key's VALUE is stream-free.
    /// A venue execution id is unique within its account by construction, so nothing
    /// here re-states the account the row is already filed under — the structural
    /// `allow_overfills` fix works off the id alone. Pinned so a future
    /// stream-scoping sweep cannot quietly take the venue KEY VALUES with it.
    ///
    /// This pins only `dedupe_keys`, not the index: `ux_events_broker_exec`
    /// carries `stream_id`, so two
    /// streams reporting one execution id do not collide. That is deliberate: a
    /// global index would make the reconciler's constant `"reconciler"` namespace
    /// a cross-account data-loss bug, and for fills its "double-report
    /// protection" would be a silent `ON CONFLICT DO NOTHING` drop rather than any
    /// detection. `dedupe_keys` does not put the stream in a venue key's value.
    /// Scope lives in the index; do not add it here as well.
    #[test]
    fn a_venue_key_is_the_same_on_every_stream() {
        let iid = taji_brokerage::ids::mint("intent");
        let term = terminal(
            iid,
            "sim-ord-7",
            TerminalState::Filled,
            TerminalSource::BrokerWire,
        );
        assert_eq!(
            keys_on("ACCT_A", &term).broker_execution,
            keys_on("ACCT_B", &term).broker_execution,
            "a venue terminal keys identically on any stream"
        );
        let fill = EventKind::LegFilled {
            intent_id: iid,
            broker: "third".into(),
            order_id: "o1".into(),
            instrument_id: "XSP260706P09023000".into(),
            side: taji_brokerage::intent::Side::Sell,
            price: rust_decimal::Decimal::new(20, 2),
            quantity: rust_decimal::Decimal::ONE,
            fee: None,
            fee_in_kind: None,
            execution_id: "exec-1".into(),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        };
        assert_eq!(
            keys_on("ACCT_A", &fill).broker_execution,
            keys_on("ACCT_B", &fill).broker_execution,
            "a venue fill keys identically on any stream"
        );
    }

    /// The decision namespace cannot collide with a VENUE key: venue rows key under
    /// a broker tag ("first"/"sim"/...) and the reconciler under "reconciler",
    /// so even a decision_id that mimics a reserved venue prefix lands in a
    /// different namespace and stays distinct. Held even for a decision attributed
    /// to `OrderSource::Reconciler` — which DOES share the reconciler's namespace
    /// string — because the reserved `"decision:"` prefix separates it from the
    /// `"adopt:"`/`"expiry:"` keys that namespace already holds.
    #[test]
    fn seat_decision_namespace_is_disjoint_from_venue_and_reconciler() {
        let adversarial = EventKind::SeatDecision {
            source: OrderSource::Seat("demo".into()),
            // Deliberately shaped like a venue terminal key.
            decision_id: "terminal:sim-ord-7".into(),
            decision: "RELOAD_CUTOFF_SKIP".into(),
            detail: serde_json::Value::Null,
        };
        let iid = taji_brokerage::ids::mint("intent");
        let term = terminal(
            iid,
            "sim-ord-7",
            TerminalState::Canceled,
            TerminalSource::BrokerWire,
        );
        let dk = keys_on(STREAM, &adversarial).broker_execution.unwrap();
        let tk = keys_on(STREAM, &term).broker_execution.unwrap();
        assert_ne!(
            dk, tk,
            "a decision key never collides with a venue terminal key"
        );
        assert_eq!(dk.0, "seat:demo");
        assert_ne!(dk.0, tk.0, "the namespaces themselves differ");
        // The reconciler-attributed corner: same namespace string, different prefix.
        let recon_decision = EventKind::SeatDecision {
            source: OrderSource::Reconciler,
            decision_id: "expiry:XSP:2026-07-06:0".into(),
            decision: "WHATEVER".into(),
            detail: serde_json::Value::Null,
        };
        let rk = keys_on(STREAM, &recon_decision).broker_execution.unwrap();
        assert_eq!(
            rk.0, "reconciler",
            "source_key(Reconciler) is the reconciler namespace"
        );
        assert!(
            rk.1.starts_with("decision:"),
            "the reserved decision: prefix keeps it off the reconciler's own keys: {}",
            rk.1
        );
    }

    /// At the stadium boundary: the payload is `deny_unknown_fields`, so a
    /// row carrying a field this version does not know loud-fails on decode rather
    /// than silently dropping it.
    #[test]
    fn seat_decision_rejects_an_unknown_field() {
        let bad = serde_json::json!({
            "kind": "SeatDecision",
            "source": { "Seat": "demo" },
            "decision_id": "reload:call:2026-07-17",
            "decision": "RELOAD_MISSED",
            "detail": null,
            "surprise": 1
        });
        assert!(
            serde_json::from_value::<EventKind>(bad).is_err(),
            "an unknown field must loud-fail, never silently default"
        );
    }

    /// The reserved dedupe-prefix registry stays DISJOINT — a
    /// `CancelRequested`'s `"cancel:"` key can never collide with a terminal's
    /// `"terminal:"`/`"terminal-unknown:"`/`"terminal-intent:"` key, a HumanReported `PositionAdjusted`'s
    /// `"adopt:"` key, or a Settlement `PositionAdjusted`'s `"expiry:"`
    /// key (the reconciler/venue-namespace prefixes are mutually non-prefixing).
    /// Broker equal, order/keys distinct.
    #[test]
    fn reserved_dedupe_prefixes_are_pairwise_disjoint() {
        let iid = taji_brokerage::ids::mint("intent");
        let oid = "sim-ord-7";
        let cancel = EventKind::CancelRequested {
            intent_id: iid,
            order_id: oid.into(),
            broker: "third".into(),
            reason: "walk rung 1 timeout".into(),
        };
        let term = terminal(
            iid,
            oid,
            TerminalState::Canceled,
            TerminalSource::BrokerWire,
        );
        let lost = terminal(
            iid,
            oid,
            TerminalState::Unknown,
            TerminalSource::ReconcilerLostIntent,
        );
        let aged = terminal(
            iid,
            oid,
            TerminalState::Unknown,
            TerminalSource::ReconcilerCorrection,
        );
        let flatten = EventKind::PositionAdjusted {
            source: TerminalSource::HumanReported,
            reason: "flatten".into(),
            adjustment_id: format!("adopt:{oid}:0"),
            body: AdjustmentBody::LegOffset {
                instrument_id: "XSP260706P09023000".into(),
                instrument: taji_brokerage::intent::Instrument::of_symbol("XSP260706P09023000")
                    .unwrap(),
                quantity_delta: rust_decimal::Decimal::new(-1, 0),
            },
        };
        let settle = EventKind::PositionAdjusted {
            source: TerminalSource::Settlement,
            reason: "settled".into(),
            adjustment_id: "expiry:XSP:2026-07-06:0".into(),
            body: AdjustmentBody::ComboSettlement {
                underlying: "XSP".into(),
                settlement_date: jiff::civil::date(2026, 7, 6),
                held_release: rust_decimal::Decimal::new(4, 0),
                legs: vec![],
            },
        };
        // The reserved venue/reconciler dedupe keys these six events produce.
        let keys: Vec<_> = [&cancel, &term, &lost, &aged, &flatten, &settle]
            .iter()
            .map(|k| keys_on(STREAM, k).broker_execution.unwrap().1)
            .collect();
        assert_eq!(
            keys,
            vec![
                format!("cancel:{oid}"),
                format!("terminal:{oid}"),
                format!("terminal-intent:{iid}"),
                format!("terminal-unknown:{oid}"),
                format!("adopt:{oid}:0"),
                "expiry:XSP:2026-07-06:0".to_string(),
            ]
        );
        // All six are pairwise distinct: the reserved prefixes never merge two
        // different facts onto one dedupe row.
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            keys.len(),
            "reserved dedupe prefixes are disjoint"
        );
    }

    /// Both `AdjustmentBody` shapes round-trip as self-contained
    /// internally-tagged JSONB inside a `PositionAdjusted`, and a body missing a
    /// hard field loud-fails decode (no `#[serde(default)]`, deny_unknown_fields).
    #[test]
    fn position_adjusted_bodies_round_trip_and_are_required() {
        let leg_off = EventKind::PositionAdjusted {
            source: TerminalSource::HumanReported,
            reason: "flatten".into(),
            adjustment_id: "adopt:opt-p2:0".into(),
            body: AdjustmentBody::LegOffset {
                instrument_id: "XSP260706P09023000".into(),
                instrument: taji_brokerage::intent::Instrument::of_symbol("XSP260706P09023000")
                    .unwrap(),
                quantity_delta: rust_decimal::Decimal::new(-4, 0),
            },
        };
        let combo = EventKind::PositionAdjusted {
            source: TerminalSource::Settlement,
            reason: "settled".into(),
            adjustment_id: "expiry:XSP:2026-07-06:0".into(),
            body: AdjustmentBody::ComboSettlement {
                underlying: "XSP".into(),
                settlement_date: jiff::civil::date(2026, 7, 6),
                held_release: rust_decimal::Decimal::new(4, 0),
                legs: vec![SettledLeg {
                    instrument_id: "XSP260706P09004000".into(),
                    instrument: taji_brokerage::intent::Instrument::of_symbol("XSP260706P09004000")
                        .unwrap(),
                    quantity_delta: rust_decimal::Decimal::new(4, 0),
                }],
            },
        };
        let adopted = EventKind::PositionAdjusted {
            source: TerminalSource::HumanReported,
            reason: "operator desk: bought by hand".into(),
            adjustment_id: "operator:b1".into(),
            body: AdjustmentBody::VenueAdopted {
                instrument_id: "KO".into(),
                instrument: taji_brokerage::intent::Instrument::Equity {
                    symbol: "KO".into(),
                },
                quantity_delta: rust_decimal::Decimal::new(5, 0),
                venue_avg: Some(rust_decimal::Decimal::new(4210, 2)),
            },
        };
        for ev in [&leg_off, &combo, &adopted] {
            let v = serde_json::to_value(ev).unwrap();
            assert_eq!(v["kind"], "PositionAdjusted"); // kind string UNCHANGED
            let back: EventKind = serde_json::from_value(v).unwrap();
            assert_eq!(&back, ev);
        }
        // Body internally tagged on "adjustment".
        assert_eq!(
            serde_json::to_value(&leg_off).unwrap()["body"]["adjustment"],
            "LegOffset"
        );
        assert_eq!(
            serde_json::to_value(&combo).unwrap()["body"]["adjustment"],
            "ComboSettlement"
        );
        assert_eq!(
            serde_json::to_value(&adopted).unwrap()["body"]["adjustment"],
            "VenueAdopted"
        );
        // Hard field: a ComboSettlement body missing `held_release` refuses to
        // decode (no silent default — a settlement that leaked its release would
        // be a phantom-held leak).
        let mut stripped = serde_json::to_value(&combo).unwrap();
        stripped["body"]
            .as_object_mut()
            .unwrap()
            .remove("held_release");
        assert!(
            serde_json::from_value::<EventKind>(stripped).is_err(),
            "a held_release-less ComboSettlement must refuse to decode"
        );
    }

    /// Source-body pairing. Each body has exactly ONE
    /// valid provenance (LegOffset <-> HumanReported, ComboSettlement <->
    /// Settlement); synthesis constructs only paired events, and the
    /// ComboSettlement dedupe key lives in the reserved `"expiry:"` namespace.
    #[test]
    fn position_adjusted_source_body_pairing() {
        let leg = AdjustmentBody::LegOffset {
            instrument_id: "XSP260706P09023000".into(),
            instrument: taji_brokerage::intent::Instrument::of_symbol("XSP260706P09023000")
                .unwrap(),
            quantity_delta: rust_decimal::Decimal::new(-1, 0),
        };
        let combo = AdjustmentBody::ComboSettlement {
            underlying: "XSP".into(),
            settlement_date: jiff::civil::date(2026, 7, 6),
            held_release: rust_decimal::Decimal::new(4, 0),
            legs: vec![],
        };
        assert_eq!(leg.provenance(), TerminalSource::HumanReported);
        let adopted = AdjustmentBody::VenueAdopted {
            instrument_id: "KO".into(),
            instrument: taji_brokerage::intent::Instrument::Equity {
                symbol: "KO".into(),
            },
            quantity_delta: rust_decimal::Decimal::new(5, 0),
            venue_avg: None,
        };
        assert_eq!(adopted.provenance(), TerminalSource::HumanReported);
        assert_eq!(combo.provenance(), TerminalSource::Settlement);
        // A validly-constructed event carries its body's required provenance.
        let ev = EventKind::PositionAdjusted {
            source: combo.provenance(),
            reason: "settled".into(),
            adjustment_id: "expiry:XSP:2026-07-06:0".into(),
            body: combo,
        };
        if let EventKind::PositionAdjusted { source, body, .. } = &ev {
            assert_eq!(
                *source,
                body.provenance(),
                "constructor pairs source to body"
            );
        } else {
            unreachable!()
        }
        // The Settlement dedupe key is the reserved `"expiry:"`-prefixed id.
        assert_eq!(
            keys_on(STREAM, &ev).broker_execution,
            Some((
                "reconciler".to_string(),
                "expiry:XSP:2026-07-06:0".to_string()
            ))
        );
    }

    #[test]
    fn index_keys_name_the_intent_and_only_an_intent_row_carries_claim_keys() {
        let iid = taji_brokerage::ids::mint("intent");
        assert_eq!(
            index_keys(&EventKind::IntentReceived {
                intent: sample_intent(iid)
            }),
            IndexKeys {
                ref_intent_id: Some(iid),
                claim_keys: vec!["XSP:2026-07-06:P:480".to_string()],
            }
        );
        let fill = EventKind::LegFilled {
            intent_id: iid,
            broker: "third".into(),
            order_id: "o1".into(),
            instrument_id: "XSP260706P09023000".into(),
            side: taji_brokerage::intent::Side::Sell,
            price: Decimal::new(20, 2),
            quantity: Decimal::ONE,
            fee: None,
            fee_in_kind: None,
            execution_id: "exec-p2".into(),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        };
        let carrying = [
            EventKind::OrderAcked {
                native_id: None,
                intent_id: iid,
                broker: "third".into(),
                order_id: "o1".into(),
            },
            fill,
            terminal(iid, "o1", TerminalState::Filled, TerminalSource::BrokerWire),
            EventKind::IntentRejected {
                intent_id: iid,
                reason: crate::gate::RejectReason::SourceKill {
                    source: "seat:t".into(),
                },
            },
            EventKind::CancelRequested {
                intent_id: iid,
                order_id: "o1".into(),
                broker: "third".into(),
                reason: "t".into(),
            },
            EventKind::ReplaceRequested {
                intent_id: iid,
                order_id: "o1".into(),
                leg: None,
                tranche: None,
                basis: 0,
                limit_price: Some(Decimal::ONE),
                stop_price: None,
                broker: "third".into(),
                reason: "t".into(),
            },
            EventKind::OrderReplaced {
                intent_id: iid,
                old_order_id: "o1".into(),
                new_order_id: "o2".into(),
                new_ref: None,
                basis: 0,
                limit_price: Some(Decimal::ONE),
                stop_price: None,
                broker: "third".into(),
            },
        ];
        for k in &carrying {
            assert_eq!(
                index_keys(k),
                IndexKeys {
                    ref_intent_id: Some(iid),
                    claim_keys: vec![],
                },
                "{}",
                k.discriminant()
            );
        }
        let opened: EventKind = serde_json::from_str(
            r#"{"kind":"DiscrepancyOpened","discrepancy":{"break_id":"00000000-0000-0000-0000-000000000001","account":"5RH00000","instrument":"VLO","owner":"seat:alpha","kind":"QuantityShort","expected":"26","actual":"1","structure":[]},"quiet":{"last_order_event":41,"venue_cum":"0"}}"#,
        )
        .unwrap();
        let keyless = [
            EventKind::Halted {
                scope: crate::halt::HaltScope::Global,
                taxonomy: crate::halt::HaltTaxonomy::JournalUnavailable,
                reason: "t".into(),
            },
            opened,
            EventKind::OwnershipDeclared {
                account: STREAM.into(),
                positions: vec![],
            },
            EventKind::AccountMarked {
                account: STREAM.into(),
                broker: "first".into(),
                equity: Decimal::ONE,
            },
            EventKind::SeatDecision {
                source: OrderSource::Seat("demo".into()),
                decision_id: "d".into(),
                decision: "d".into(),
                detail: serde_json::json!({}),
            },
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "t".into(),
                adjustment_id: "adopt:x:0".into(),
                body: AdjustmentBody::LegOffset {
                    instrument_id: "XSP260706P09023000".into(),
                    instrument: taji_brokerage::intent::Instrument::of_symbol("XSP260706P09023000")
                        .unwrap(),
                    quantity_delta: Decimal::new(-1, 0),
                },
            },
        ];
        for k in &keyless {
            assert_eq!(index_keys(k), IndexKeys::default(), "{}", k.discriminant());
        }
    }

    fn sample_intent(iid: uuid::Uuid) -> taji_brokerage::intent::OrderIntent {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::*;
        OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: rust_decimal::Decimal::new(500, 0),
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
}
