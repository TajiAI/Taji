//! Central fail-closed pre-trade risk gate. Every intent from every source
//! passes the SAME gate, in a fixed order. The gate NEVER prices from a
//! feed — `ref_price` + `ref_price_asof` are on the intent. Every reject is
//! taxonomy-tagged (journaled by the actor as EventKind::IntentRejected).

use crate::error::StadiumError;
use crate::halt::{HaltScope, HaltTaxonomy};
use crate::hours::Hours;
use crate::projection::{Projections, source_key};
use rust_decimal::Decimal;
use std::collections::BTreeMap;
use taji_brokerage::InstrumentClass;
use taji_brokerage::facts::Facts;
use taji_brokerage::intent::{
    Exec, Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
    PositionIntentEffect, Side,
};

/// Exhaustive rejection taxonomy — a new rule adds a variant rather than a
/// string-typed reason.
///
/// # Where a variant actually surfaces
/// The surfaces that really exist are:
///
/// - the **journal**: `EventKind::IntentRejected { reason }` is serialized whole
///   into the event row's JSONB body, so the variant name and its fields are the
///   durable forensic record of WHY an order was refused;
/// - the **reader**: whatever renders a refusal for a person renders the reason with
///   `{reason:?}`, i.e. the Debug of the variant INCLUDING any `detail` string,
///   verbatim.
///
/// No consumer anywhere in this repo BRANCHES on a `RejectReason` variant
/// (verified repo-wide: the only matches are `actor.rs`'s single `if let` on
/// `AttributionContradiction` and test assertions), so adding a variant is
/// additive for readers and cannot silently change a control-flow decision. It
/// IS a change to a durable journal shape and to what an operator reads, which
/// is why the taxonomy is chosen deliberately rather than reused for
/// convenience.
///
/// **Two variants are designed to be branched on, and are not yet**:
/// [`RejectReason::OwnershipConflict`] and [`RejectReason::InstrumentPending`],
/// Their payloads are the contract a seat that substitutes another name for a
/// refused one reads, and the venue's answer is identical before and after such a seat
/// exists. Read their docs before changing their fields; unlike the rest of this
/// enum, they are a promise to a consumer as well as a forensic record.
///
/// Two variants the gate never mints: [`RejectReason::VenueRefused`], the
/// adapter's or the venue's refusal, and [`RejectReason::Cutoff`], the auction window's.
/// Whether `VenueRefused` reaches the two surfaces above depends on WHICH of its producers
/// minted it -- its own doc says which and why. Read this enum's
/// name as "why an intent produced no position", not "what the gate decided".
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub enum RejectReason {
    SourceKill {
        source: String,
    },
    /// Rule 1: the gate's `now` is at or past the row's [`SourceConfig::expires`].
    Expired {
        source: String,
        #[schemars(with = "String")]
        at: jiff::Timestamp,
    },
    NotAllowlisted {
        source: String,
        account: String,
        class: InstrumentClass,
    },
    RateLimited {
        source: String,
        max_per_minute: u32,
    },
    StaleRefPrice {
        age_ms: i64,
        max_age_ms: i64,
    },
    NotionalCap {
        notional: Decimal,
        cap: Decimal,
    },
    /// The gate could not COMPLETE a money-path computation — a
    /// `Decimal` operation overflowed. A DIFFERENT FAILURE CLASS from every other
    /// variant here: those say "a bound was exceeded" (`NotionalCap`,
    /// `DefinedRiskCap`, `MaxContracts`, `PositionLimit`) or "the shape is
    /// unrecognized" (`OptionShapeUnrecognized`) — i.e. the gate REACHED a verdict
    /// about the order. This one says the gate could not reach one, so it refuses.
    /// Keeping that class single-named is why ONE variant covers BOTH arithmetic
    /// sites on the money path rather than each borrowing a neighbouring reason:
    ///
    /// 1. rule 4's scalar notional `qty * ref_price` — spans Equity / Crypto and
    ///    the all-Close options rule 4a exempts,
    ///    so `OptionShapeUnrecognized` would be a lie for most of them;
    /// 2. the rule-4a defined-risk self-compute — [`gate_checked_sub`] /
    ///    [`gate_checked_mul`] in both shape arms, the points-to-dollars multiply,
    ///    and bound (ii)'s `M * qty`. Typing bound (ii) as
    ///    `OptionShapeUnrecognized` would blur `DefinedRiskCap`'s doc — that
    ///    variant exists precisely to say WHICH bound fired, and "the exposure was
    ///    not computable" is not a bound firing.
    ///
    /// **Direction-safe by construction, and this is the property to preserve.**
    /// Every overflow occurs while COMPUTING the value that BOUNDS the risk,
    /// strictly BEFORE the comparison that could admit — so no input reaches an
    /// admission through this path. The alternative, a panic at the same point,
    /// would unwind the account actor into the silent-zombie-process failure the
    /// `AttributionContradiction` note below exists to prevent.
    ArithmeticOverflow {
        detail: String,
    },
    /// The intent's declared legs are NOT a recognized defined-risk
    /// shape the gate can self-price -- not a 4-leg non-inverted iron condor on
    /// open (wrong leg count, a non-Open effect, a non-unit ratio, mismatched
    /// expiries, a wing that is not exactly one short + one long, an
    /// inverted/fly body, a non-positive-Credit net, or an impossible
    /// "guaranteed-profit" M<=0 construction), OR an underlying that is not a
    /// standard OCC root (an adjusted or mini contract). Fail-closed: the gate will not admit an option whose max-loss
    /// it cannot INDEPENDENTLY bound from the legs (never trusting the seat's
    /// `ref_price` scalar). Open-side ONLY; all-Close / mixed-effect closes are
    /// governed by rule 5 and never reach this reject.
    ///
    /// SHAPE ONLY. An arithmetic overflow inside the self-compute is NOT this
    /// variant — it is [`RejectReason::ArithmeticOverflow`]. The
    /// distinction is real: this variant means the gate READ the legs and found
    /// a structure it will not price; that one means the gate could not finish
    /// the computation at all. "An option whose risk the gate cannot bound" does
    /// not cover rule 4's scalar notional multiply (which has no legs and no
    /// option), and would make a computability failure indistinguishable from a
    /// shape failure in the journal.
    OptionShapeUnrecognized {
        detail: String,
    },
    /// The seat-stamped `ref_price` (per share)
    /// times the multiplier is STRICTLY LESS than the max-loss (dollars per
    /// combo) the gate recomputed from the declared legs+net -- the seat understated its
    /// own defined risk. Understatement-only, exact Decimal, zero epsilon
    /// (overstatement is conservative and passes). A bug-detector, not a sizing
    /// rule.
    RefPriceUnderstatesMaxLoss {
        ref_price: Decimal,
        max_loss: Decimal,
    },
    /// A future option's `ref_price` (dollars per contract, the premium times
    /// the point value) under the highest price per point its own kind
    /// states, or a future spread's (dollars per spread) under its net in
    /// points: a price passed as `ref_price` would understate the notional by
    /// the point value.
    RefPriceNotDollarsPerContract {
        ref_price: Decimal,
        limit: Decimal,
    },
    /// The gate-recomputed defined-risk exposure
    /// (`max_loss_per_contract * qty`, dollars) exceeds the source
    /// `notional_cap`. DISTINCT from `NotionalCap` (which bounds the seat's
    /// scalar `qty * ref_price`) so a journaled reject disambiguates WHICH bound
    /// fired -- the independent max-loss cap vs the scalar notional cap.
    DefinedRiskCap {
        max_loss_per_contract: Decimal,
        exposure: Decimal,
        cap: Decimal,
    },
    MaxContracts {
        requested: Decimal,
        max: Decimal,
    },
    PositionLimit {
        projected: Decimal,
        limit: Decimal,
    },
    /// Rule 5 under [`SourceConfig::capped_only`]: the row names no position limit for `key`
    /// (`"<account>/<underlying>"`, [`position_limit_key`]'s spelling), so the gate refuses
    /// rather than admitting the order uncapped. Open and close sides alike.
    NoPositionLimit {
        key: String,
    },
    /// Rule 2a: the row's [`SourceConfig::hours`] do not admit the order at the gate's `now`
    /// ([`crate::hours::admitted`], the seat's own check). Its word is `hours`, the seat
    /// screen's word for the same refusal.
    Hours {
        hours: Hours,
    },
    /// The close side of the two-sided rule 5. An all-Close intent is
    /// exempt from the open-side additive check; instead it must fit the
    /// position it is closing: `requested + working_close <= capacity`
    /// (`capacity = max(held, max attributed |leg net|)`,
    /// `projection::close_capacity`). Rejects close-when-flat and over-close
    /// stacking WITHOUT relying on the venue's options `position_effect=close`
    /// validation (unverified).
    CloseExceedsPosition {
        requested: Decimal,
        working_close: Decimal,
        capacity: Decimal,
    },
    /// The OWNERSHIP rule (rule 6) refused this intent. A seat may act
    /// only on a claim key it owns, or on one that is unowned AND flat -- see
    /// [`RiskGate::evaluate`]'s rule 6 for the rule and for why every non-seat
    /// source bypasses it.
    ///
    /// # The payload is a contract, not a log line
    ///
    /// Today the rule is "no conflicts allowed": a seat treats this as fatal and
    /// stops. A later seat could instead CATCH it and substitute -- dropping
    /// the refused name from its basket and reaching for the next one, or
    /// reweighting what is left. **The venue's answer is identical in both**, so
    /// substituting needs no venue change; that is why the fields are these:
    ///
    /// - `claim_key` -- the unit of substitution. It is `underlying_key` of the
    ///   refused intent (a symbol, a futures contract, an option underlying, a
    ///   crypto pair), which is the same string ownership is keyed on, so a seat
    ///   can exclude it from a candidate set by string equality with no
    ///   re-derivation. NOT the leg id and NOT the account: the account is on the
    ///   intent the seat already holds by `intent_id`, and repeating it here would
    ///   be a second copy that can disagree.
    /// - `owner` -- WHICH refusal, so a seat can act differently:
    ///   `Some(source_key)` is "another seat owns this key", in this account or
    ///   in ANOTHER account of this venue (`journal::claim`) -- substituting is
    ///   correct and the venue is healthy; `None` is "unowned, but a non-zero
    ///   position nobody opened is sitting on it" -- substituting is still
    ///   correct, but the account has an unattended position and the venue has
    ///   already paged (`unowned_positions`, at admission).
    ///
    /// **No quantity, deliberately.** The refusal is BINARY: ownership is a claim
    /// on the whole key, so there is no partial size a resubmit could fit under,
    /// and a quantity here would invite exactly that retry loop. A seat that wants
    /// to know what is on the key reads its own served book, which is a
    /// coherent frame; a number stapled to a rejection is not.
    OwnershipConflict {
        claim_key: String,
        owner: Option<String>,
    },
    /// Sizing the close cap hit a projection-corruption
    /// contradiction -- `projection::close_capacity` found a single leg id
    /// attributed to MORE THAN ONE underlying (`projection::AttributionContradiction`).
    /// The gate REJECTS the intent (fail-closed: it will not size a close cap
    /// from contradictory attribution) and the actor latches a GLOBAL
    /// `ProtocolContradiction` halt off this reason (a corrupt attribution store
    /// is wholesale distrust of the account's journal coherence). A bare
    /// `assert!` in `close_capacity` would instead panic on the live path and
    /// unwind the actor mailbox to a silent zombie process.
    AttributionContradiction {
        account: String,
        leg: String,
        underlyings: Vec<String>,
    },
    ProjectionUnavailable,
    Validation(String),
    /// Admission/pre-dispatch refusal because `scope` is currently
    /// halted. Carries the taxonomy that triggered the halt so a journaled
    /// `IntentRejected` row is self-explanatory without a HALTED-sentinel
    /// cross-reference.
    Halted {
        scope: HaltScope,
        taxonomy: HaltTaxonomy,
    },
    /// `instrument` on this account has an open discrepancy (`discrepancy::open_breaks`) and
    /// the intent is not a reduce-only close of it. Minted by the actor between the projection fold
    /// and the gate; journaled as `IntentRejected`; halts nothing. Lifts on `DiscrepancyResolved`.
    /// A seat may drop `instrument` from its decision and resubmit the rest; nothing sized fits under
    /// a doubted book, so no quantity is carried.
    InstrumentPending {
        instrument: String,
        break_id: uuid::Uuid,
    },
    /// `instrument` carries a place the venue did not confirm (`intent_id` journaled
    /// `IntentReceived` with no ack, no reject and no terminal), and the intent is not a
    /// reduce-only close of it: `unconfirmed <intent_id> on <instrument>: wait for reconcile`.
    /// Minted beside [`Self::InstrumentPending`]; lifts when reconcile Phase A adopts the
    /// intent or ends it lost.
    IntentUnconfirmed {
        instrument: String,
        intent_id: uuid::Uuid,
    },
    /// **The only variant in this enum the pre-wire gate never produces.**
    /// Every other variant is minted ABOVE `ops.place_order` and journaled as
    /// `EventKind::IntentRejected`. This one is minted BELOW it, by
    /// `AccountActor::handle`'s `BrokerageError::OrderRejected` / `Refused` arm, and is
    /// journaled as nothing at all -- that arm's durable record is
    /// `EventKind::OrderTerminated{ state: Rejected, terminal_source: BrokerWire }`,
    /// It rides
    /// [`crate::actor::SubmitOutcome::WireRejected`] to the caller purely so it
    /// has a typed reason to receive; it is NOT on the journal (a reader renders a
    /// reason only off an `IntentRejected` row).
    ///
    /// It reuses this taxonomy rather than a parallel one because the CONSUMER
    /// contract is identical: a rejection means "no position exists for
    /// this intent; unwind anything you booked speculatively", and that is
    /// exactly as true for a pre-wire gate refusal (a different `RejectReason`
    /// variant, minted ABOVE `ops.place_order`) as it is for THIS variant's
    /// producer: a venue wire refusal, `OrderRejected` or `Refused { status, body }` for a
    /// determinate 4xx, returned by the adapter after its own POST. The variant name and the
    /// journal label (`OrderTerminated{Rejected, BrokerWire}`) describe the wire
    /// DISPATCH CALL SITE in `AccountActor::handle`.
    ///
    /// # The precondition this variant rests on, stated plainly
    /// Routing a wire refusal to that hook is sound ONLY while
    /// `taji_brokerage::error::BrokerageError::OrderRejected` means *no order
    /// exists*: the venue definitively refused a POST it received. If any adapter
    /// ever returns `OrderRejected` for an outcome it could not decide, this
    /// variant becomes an instruction to unwind a book row whose order is LIVE.
    ///
    /// That is not hypothetical: a duplicate-`OrderConfirmID` refusal names an
    /// order the SAME key already placed, which may be RESTING at the venue. A
    /// venue adapter's `resolve_duplicate_refusal` (its futures and options
    /// brokers) decides it on the axis that matters: **how many POSTs left
    /// the process under one `OrderConfirmID`.** Read as the code stands:
    ///
    /// - a refusal whose `RejectReason` parses as a duplicate ADOPTS the named
    ///   original and returns `Ok` -- never a rejection;
    /// - `attempts == 1` -- one send, refused -- returns `OrderRejected`, and it
    ///   is honest: the venue answered about the only POST this call made, so
    ///   nothing landed;
    /// - anything else (a retried transport failure, or an unobserved send count)
    ///   returns `BrokerageError::Provider` naming MANUAL RECONCILIATION, because
    ///   an earlier send may be live.
    ///
    /// That third case is the one this variant would otherwise mishandle, and it
    /// does NOT reach here: `Provider` is a `StadiumError::Brokerage` at the
    /// seam's `Some(Err(_))` arm, which deliberately notifies no seat. The
    /// division of labour is worth naming plainly -- **the adapter owns "did
    /// anything land", and this variant owns "so unwind the book". Neither can
    /// answer the other's question.** No line citations into that crate on
    /// purpose: line offsets move.
    ///
    /// # A violating adapter is SILENT, and nothing downstream catches it
    ///
    /// It does not make the seat UNDER-book against a journal that holds the
    /// fill: **the journal does not hold the fill.** An
    /// `OrderRejected` reply journals a terminal and NO `OrderAcked`, so no
    /// pass adopts it and no `LegFilled` is ever written. The seat
    /// reads 0, the journal reads 0, and nothing halts.
    ///
    /// Reconcile does not recover it either. Phase A's terminated-skip refuses
    /// to adopt even when a matching broker order is present -- pinned by
    /// `tests/actor_e2e.rs`'s
    /// `place_rejected_error_journals_terminal_no_halt_no_retention`. Phase E
    /// builds its `named_by` set ONLY from reconciler-LOST intents (the
    /// `reconciler_lost_intents` lookup that `continue`s otherwise), so a
    /// `BrokerWire`-terminated intent never names its leg; the venue position
    /// is therefore sorted OUT OF SCOPE (`OutOfScopePosition` on the clean
    /// outcome), which the driver does not halt on -- it warns on a change of
    /// the set and journals one row, and that is the whole of it.
    ///
    /// So **the adapter contract is the only line of defence here**: a kept
    /// mirror row that desynced from the journal would halt on the next event,
    /// and this variant trades that accidental containment away.
    ///
    /// The trade is deliberate and worth taking: every `OrderRejected` producer
    /// reachable in this repo was audited and none can emit it while an order
    /// may be live, so the honest-producer case -- which is every case that
    /// exists -- is strictly better. But do NOT read this variant as
    /// self-guarding. If a future adapter lies, the position is live,
    /// unmonitored, and unannounced.
    ///
    /// The one compensating control:
    /// reconcile Phase A's terminated-skip (`src/reconcile.rs`) is the
    /// one place that ever holds both facts -- this journaled terminal and the
    /// venue's own order list -- at the same time, and it now pages loudly
    /// (`tracing::error!`, target `stadium_reconcile`, message prefixed `PAGE
    /// venue-refused-but-live:`) whenever a `BrokerWire`-terminated intent has a
    /// matching broker order in the venue's own order list (matched by staked
    /// ref) that the venue is NOT itself done with (`reconcile::venue_is_done`).
    /// Presence alone is not the signal: `BrokerWire` also tags an ordinary
    /// cancel, and a broker keeps listing a just-cancelled order for seconds
    /// afterwards, so an unfiltered presence test would page on routine cancels. It
    /// does not adopt, halt, or self-heal the position -- it only ends the
    /// silence.
    /// A RESUBMIT of an intent whose journal already holds a terminal establishing that **no
    /// order exists** — today only `TerminalState::Rejected`. Nothing was placed by the call that
    /// produced this, and nothing will be.
    ///
    /// # Why it is not [`Self::VenueRefused`]
    ///
    /// Same consequence for a seat's book (no position exists, so unwind what was booked
    /// speculatively), different provenance — and the provenance is load-bearing here.
    /// `VenueRefused`'s own doc pins it to a mint BELOW the wire POST, and
    /// `SubmitOutcome::WireRejected` is likewise minted only below it: a pre-wire refusal has
    /// its own variant, `Rejected`. This refusal is minted ABOVE the POST, from the journal alone, so it rides
    /// `SubmitOutcome::Rejected` and needed a reason that does not claim a POST happened. Reusing
    /// `VenueRefused` would have made that variant's own doc false at a new call site.
    ///
    /// # Why this exists at all
    ///
    /// A re-derived intent id is identical, so a resubmit reaches the replay guard.
    /// `Accepted` on a `Rejected` terminal would route the dispatch seam to
    /// `on_submit_accepted` (typically log-only), leaving a speculatively-booked mirror
    /// row alive for an order that does not exist.
    ///
    /// **Not journaled.** Unlike every gate refusal, this writes no `IntentRejected` row: the
    /// intent already carries a terminal, and a second row would add a contradicting record of an
    /// outcome the journal has already settled.
    AlreadyTerminal {
        /// The journaled terminal state that establishes no order exists.
        state: String,
        /// Its `TerminalSource`, so an operator can tell a venue refusal from a reconciler's
        /// terminal without re-reading the stream.
        terminal_source: String,
        /// The venue tag the terminal row carries.
        broker: String,
    },
    /// A RESUBMIT of an `intent_id` the journal already holds an intent under -- committed and not
    /// yet acked, acked, or ended in any terminal -- from a DIFFERENT `OrderSource` than the
    /// `IntentReceived` row that placed it. Nothing was placed by this call, and nothing will be.
    ///
    /// The replay guard's `Accepted` means "this order is yours and already accounted for". That
    /// holds for a source re-deriving its own id (a seat's derived id after a restart), and
    /// is false for anyone else: a caller that placed first under a seat's derived id would make the
    /// seat's real order vanish behind a green answer. So the guard compares the sources first.
    ///
    /// **Not journaled**, for [`Self::AlreadyTerminal`]'s reason and one more: every row under
    /// this `intent_id` describes the journaled source's order, and an `IntentRejected` here would
    /// attach the resubmitter's refusal to it.
    IntentIdTaken {
        /// The id both sources placed under.
        intent_id: uuid::Uuid,
        /// The journaled `IntentReceived`'s source, `None` when the stream holds an ack or a
        /// terminal for the id and no `IntentReceived` (an incoherent stream; refused alike).
        journaled_source: Option<String>,
        /// The resubmitted intent's source.
        submitted_source: String,
    },
    /// An `intent_id` another account's journal already holds an intent under. An intent is one
    /// order on one account, so nothing was placed on this one, and nothing will be.
    ///
    /// **Not journaled**, for [`Self::IntentIdTaken`]'s reason: every row under this `intent_id`
    /// describes the other account's order.
    IntentIdOnAnotherAccount {
        /// The id both accounts were sent.
        intent_id: uuid::Uuid,
        /// The account whose journal holds it.
        account: String,
    },
    /// A RESUBMIT of an `intent_id` from the SAME source as its journaled `IntentReceived`, naming
    /// a DIFFERENT order: another instrument, or another side (a spread's legs compared as a set
    /// of instrument and side). Nothing was placed by this call, and nothing will be.
    ///
    /// A seat derives its id from the order's POSITION in the seat's out list
    /// (the derivation's `index`), so after a restart a seat that emits a different order
    /// in the same slot re-derives the same id. Answering it `Accepted` would swallow the new
    /// order: told it stands, never placed. Quantity, prices and `ref_price` are not compared --
    /// a seat re-sizes off a fold that moved and the seat re-stamps prices, and that is the same
    /// order.
    ///
    /// **Not journaled**, for [`Self::IntentIdTaken`]'s reason: every row under this `intent_id`
    /// describes the journaled order.
    IntentIdReused {
        /// The id both orders were placed under.
        intent_id: uuid::Uuid,
        /// The journaled order's side and instrument (`buy AAPL`; a spread's legs joined by `/`).
        journaled: String,
        /// The resubmitted order's, spelled alike.
        submitted: String,
    },
    /// The venue or its adapter refused and no order exists. Five producers, differing in
    /// where they sit and what they leave behind:
    ///
    /// | Producer | Where | `SubmitOutcome` | Durable row |
    /// |---|---|---|---|
    /// | `BrokerageError::OrderRejected`, `BrokerageError::Refused` (a determinate 4xx) | below the POST | `WireRejected` | `OrderTerminated{Rejected, BrokerWire}` -- so this reason is NOT journaled |
    /// | `BrokerageError::RateLimited` | below the POST | `Rejected` | `IntentRejected{reason}` -- journaled |
    /// | `BrokerageError::Unsupported` / `NotSent` | the adapter, before any request is written | `Rejected` | `IntentRejected{reason}` |
    /// | The declaration guard | `place_admitted`, above the POST | `Rejected` | `IntentRejected{reason}` |
    ///
    /// The 429 row exists so a caller can tell a RETRYABLE refusal from an ambiguous one: a
    /// 429 that survived the adapter's own backoff created nothing, so the id is closed and
    /// a fresh submit is safe. Every `Rejected` row is journaled as a reject rather than a
    /// terminal because no order was ever minted to terminalize.
    VenueRefused {
        /// `ExecutionOps::broker_id` of the adapter that refused -- the same
        /// string the `OrderTerminated` row carries in its `broker` field.
        broker: String,
        /// The refusal's words verbatim: the venue's payload, the adapter's
        /// `does not send <shape>`, `"429 rate limited, retry after N s"`, or the
        /// guard's `<account> does not hold <words>`.
        detail: String,
    },
    /// An equity `Moc`/`Moo`/`Loc`/`Loo` submitted in the dead window `[cutoff, 19:00 ET)`
    /// of a session day (`auction::assign_auction`): refused above the POST on every venue,
    /// under the backtest's word.
    Cutoff {
        /// `assign_auction`'s reason verbatim.
        detail: String,
    },
    /// A `Replace` named an `intent_id` the venue has no record of. The
    /// commander is re-pricing an order this venue never accepted -- a stale id,
    /// a restart that lost the correlation, or a bug.
    ///
    /// Distinct from [`Self::ReplaceTargetTerminal`] because the operator action
    /// differs: unknown means the commander's own bookkeeping is wrong, terminal
    /// means the market moved first. Reusing one arm for both would make a
    /// commander's post-mortem guess which.
    ReplaceTargetUnknown {
        /// Forensic, for the operator; nothing branches on it.
        detail: String,
    },
    /// A `Replace` named an intent that has already filled or reached a
    /// terminal state. Refused rather than re-placed: a replace that degraded
    /// into a fresh order here would enter the same position twice, which is the
    /// exact hazard the `Replace` verb exists to remove from the cancel-then-place
    /// path.
    ReplaceTargetTerminal {
        /// Forensic, for the operator; nothing branches on it.
        detail: String,
    },
    /// The target is genuinely RESTING and the venue still will not work the
    /// replace, because no broker-side replace seam exists -- `taji_brokerage`'s
    /// execution surface carries no amend verb.
    ///
    /// This arm is an honesty rail, not a bound: the other two say the venue
    /// evaluated the request and the answer is no, this one says the venue cannot
    /// evaluate it at all. Kept DISTINCT from both because the operator action is
    /// different again -- build the seam -- and because collapsing it into
    /// `ReplaceTargetUnknown` would tell a commander its own bookkeeping was wrong
    /// when the bookkeeping was right and the venue is the thing that is missing.
    ///
    /// The alternative the venue deliberately does NOT take is cancel-then-place:
    /// that is the window a replace exists to remove, and substituting it here
    /// would reintroduce the double-entry hazard under the name of the fix for it.
    ReplaceUnsupported {
        /// Forensic, for the operator; nothing branches on it.
        detail: String,
    },
}

/// The reason as a sentence a person reads: what an order's refusal says on the
/// wire (`order_node`'s `answer`, a `failed` frame), never the `Debug` shape.
impl std::fmt::Display for RejectReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SourceKill { source } => write!(f, "{source} is switched off"),
            Self::Expired { source, at } => write!(f, "{source}'s row expired at {at}"),
            Self::NotAllowlisted {
                source,
                account,
                class,
            } => write!(f, "{source} may not trade {} on {account}", class.wire()),
            Self::RateLimited {
                source,
                max_per_minute,
            } => write!(
                f,
                "{source} sent more than {max_per_minute} orders a minute"
            ),
            Self::StaleRefPrice { age_ms, max_age_ms } => write!(
                f,
                "the price is {} s old, over the {} s allowed",
                age_ms / 1000,
                max_age_ms / 1000
            ),
            Self::NotionalCap { notional, cap } => {
                write!(f, "the order's value {notional} is over the {cap} cap")
            }
            Self::ArithmeticOverflow { detail } => {
                write!(f, "the order's risk could not be computed: {detail}")
            }
            Self::OptionShapeUnrecognized { detail } => {
                write!(f, "Taji cannot bound this option order's risk: {detail}")
            }
            Self::RefPriceUnderstatesMaxLoss {
                ref_price,
                max_loss,
            } => write!(
                f,
                "the stated price {ref_price} is under the order's max loss {max_loss}"
            ),
            Self::RefPriceNotDollarsPerContract { ref_price, limit } => write!(
                f,
                "the stated price {ref_price} is not dollars per contract (over {limit})"
            ),
            Self::DefinedRiskCap {
                max_loss_per_contract,
                exposure,
                cap,
            } => write!(
                f,
                "the order risks {exposure} ({max_loss_per_contract} a contract), over the {cap} cap"
            ),
            Self::MaxContracts { requested, max } => {
                write!(f, "{requested} contracts is over the {max} allowed")
            }
            Self::PositionLimit { projected, limit } => write!(
                f,
                "the position would be {projected}, over the {limit} limit"
            ),
            Self::NoPositionLimit { key } => write!(f, "{key} has no position limit"),
            Self::Hours { hours } => write!(f, "outside the seat's {hours} hours"),
            Self::CloseExceedsPosition {
                requested,
                working_close,
                capacity,
            } => write!(
                f,
                "closing {requested} with {working_close} already closing is more than the {capacity} held"
            ),
            Self::OwnershipConflict { claim_key, owner } => match owner {
                Some(owner) => write!(f, "{claim_key} is {owner}'s"),
                None => write!(f, "{claim_key} is claimed"),
            },
            Self::AttributionContradiction {
                account,
                leg,
                underlyings,
            } => write!(
                f,
                "{leg} on {account} names more than one underlying ({})",
                underlyings.join(", ")
            ),
            Self::ProjectionUnavailable => write!(f, "the account's positions are not read yet"),
            Self::Validation(words) => write!(f, "{words}"),
            Self::Halted { scope, .. } => match scope {
                HaltScope::Global => write!(f, "trading is halted"),
                HaltScope::Source(source) => write!(f, "{source} is halted"),
            },
            Self::InstrumentPending { instrument, .. } => {
                write!(f, "{instrument} has an open break at the venue")
            }
            Self::IntentUnconfirmed { instrument, .. } => write!(
                f,
                "an earlier order on {instrument} is not confirmed by the venue yet"
            ),
            Self::AlreadyTerminal { state, .. } => write!(f, "the order is already {state}"),
            Self::IntentIdTaken {
                intent_id,
                journaled_source,
                submitted_source,
            } => match journaled_source {
                Some(journaled) => write!(
                    f,
                    "{intent_id} is already {journaled}'s order, not {submitted_source}'s"
                ),
                None => write!(
                    f,
                    "{intent_id} already has an order with no intent on file, not {submitted_source}'s"
                ),
            },
            Self::IntentIdOnAnotherAccount { intent_id, account } => {
                write!(f, "{intent_id} is {account}'s order")
            }
            Self::IntentIdReused {
                intent_id,
                journaled,
                submitted,
            } => write!(
                f,
                "{intent_id} is already the order to {journaled}, not {submitted}"
            ),
            Self::Cutoff { detail } => write!(f, "past the auction cutoff: {detail}"),
            Self::VenueRefused { detail, .. }
            | Self::ReplaceTargetUnknown { detail }
            | Self::ReplaceTargetTerminal { detail }
            | Self::ReplaceUnsupported { detail } => write!(f, "{detail}"),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceConfig {
    pub kill: bool,
    /// Rule 1: from this instant the gate refuses every order of the source
    /// ([`RejectReason::Expired`]), judged on the `now` it is given, the actor's clock; no
    /// hold, release or timer enters into it. Absent is no expiry, `hours`' reason for the default.
    #[serde(default)]
    pub expires: Option<jiff::Timestamp>,
    pub max_intents_per_minute: u32,
    /// Per-order dollar ceiling `qty * ref_price` (rule 4). REQUIRED.
    pub notional_cap: Decimal,
    /// Allow-list entries: `"<account>/<InstrumentClass>"` (deny by default).
    pub allow: Vec<String>,
    /// Per-(account, underlying) cumulative contract cap (rule 5), keyed
    /// `"<account>/<underlying>"`. REQUIRED; an explicitly-empty map (`{}` in
    /// JSON / an empty `[..position_limits]` table in TOML) means "no
    /// per-underlying cumulative cap" -- a deliberate, visible choice, never a
    /// silent default. Coverage of what actually trades is a per-seat
    /// responsibility (the traded key set is unknowable at parse time -- an
    /// equity roster rotates nightly, a futures contract key rolls quarterly,
    /// so a static map cannot be a coverage guarantee).
    pub position_limits: BTreeMap<String, Decimal>,
    /// Rule 5's coverage switch. When true, an underlying with no `position_limits` entry is
    /// REFUSED ([`RejectReason::NoPositionLimit`]) rather than uncapped, on the open and close
    /// sides alike: the lookup is the cap's own ([`position_limit_key`], `position_limit`), so a
    /// key whose spelling drifts refuses instead of silently removing the ceiling. False is the
    /// rotating-key-set shape (a key set no static map covers): a miss applies no cap.
    /// REQUIRED, no serde default, for `max_contracts`' reason: which of the two a row means is
    /// a choice its author makes, never one the parser makes for it.
    pub capped_only: bool,
    /// Rule 2a: the hours a seat may act in, judged by [`crate::hours::admitted`],
    /// the check the seat screens with, so a caller placing under this source outside them
    /// is refused at the door ([`RejectReason::Hours`]), not only by the seat above it.
    /// Absent is no hours rule, every row but a seat's: unlike `capped_only` it
    /// takes a default, because TOML cannot spell `None` and absent is the row as it was.
    #[serde(default)]
    pub hours: Option<Hours>,
    /// Per-order contract/share ceiling (rule 4b). REQUIRED and ALWAYS enforced
    /// -- there is no unlimited state. (A `#[serde(default)]` `Option<Decimal>`
    /// would silently default to `None` == unlimited when a config omitted it,
    /// a size-firewall bypass. A required `Decimal` -- mirroring `notional_cap`
    /// above -- renders the unlimited state unrepresentable rather than merely
    /// validated-away.) A
    /// source that must not trade uses `kill`, never a zero cap;
    /// `GateConfig::validate_live_caps` refuses a non-positive cap.
    pub max_contracts: Decimal,
    /// Per-order contract ceiling for an `Order` on a future, in place of `notional_cap` and
    /// `max_contracts` (rule 4). REQUIRED, for `max_contracts`' reason, and refused
    /// non-positive by `GateConfig::validate_live_caps`.
    pub max_future_contracts: Decimal,
    /// Rule 4's freshness bound: the maximum age, in milliseconds, of the
    /// `ref_price_asof` an intent from THIS source prices itself against.
    /// REQUIRED, no serde default -- `notional_cap`/`max_contracts`' reason
    /// verbatim: a money-path bound that appears by default is one nobody chose.
    ///
    /// # Why it is per-source and not one venue-wide slot
    ///
    /// **The bound is denominated in how each SOURCE's `ref_price_asof` is
    /// dated, not in how fresh the venue's marks are**, and sources are dated
    /// differently:
    ///
    /// - a seat states no price. The kernel stamps its single-instrument order
    ///   off the vendor's book, dated by the book's own instant, else its last
    ///   print's, floored to the second; a spread at the instant the kernel
    ///   stamps it. A replay keeps its journaled stamp. The floor adds up to
    ///   1 s of apparent age on top of the book's own, so a seat's row needs at
    ///   least 2000.
    /// - a person's or an agent's order carries the `ref_price_asof` its door
    ///   stated, so its row is sized to that door's convention.
    ///
    /// One venue-wide slot set to "the LOOSEST requirement of every enabled
    /// source" must not be reintroduced: taking the loosest silently weakens
    /// rule 4 for the tightest source in the set the moment another shares the
    /// venue, a money-path regression introduced by consolidating processes
    /// rather than by any source change.
    ///
    /// # What a wrong value looks like live
    ///
    /// It does not look like an error. The gate refuses EVERY intent from the
    /// source and a seat presents as one that is quietly not trading: a seat's
    /// row under about 2000 refuses `StaleRefPrice` whenever its book's
    /// second has turned.
    /// This is the same failure shape [`allow_entry`]'s doc names for rule 2,
    /// and it is why `GateConfig::validate_live_caps` refuses a non-positive value.
    pub max_ref_price_age_ms: i64,
}

impl SourceConfig {
    /// Rule (2): whether this row's allow-list admits `class` on `account`.
    #[must_use]
    pub fn admits(&self, account: &str, class: InstrumentClass) -> bool {
        let want = allow_entry(account, class);
        self.allow.iter().any(|a| a == &want)
    }
}

/// The canonical spelling of one [`SourceConfig::allow`] entry: `"<account>/<InstrumentClass>"`.
///
/// ONE function, because rule 2 compares this string for exact equality and there is no partial
/// failure mode. A producer that spells the entry with its own `format!` agrees with the gate
/// until either side changes, and then EVERY intent from that source misses the allow-list and
/// rejects `NotAllowlisted` — which presents not as an error but as a seat that quietly
/// never trades. Both the gate's own rule 2 lookup and a
/// caller building a `GateConfig` (`taji-trading`'s rows) call this.
///
/// The `{:?}` on [`InstrumentClass`] is load-bearing and deliberate: it is what the config files
/// already in production spell (`"5RH00000/Option"`, `"{account}/Equity"`), so this formats the
/// EXISTING convention rather than introducing one. Changing it is a config-schema break.
pub fn allow_entry(account: &str, class: InstrumentClass) -> String {
    format!("{account}/{class:?}")
}

/// The canonical spelling of one [`SourceConfig::position_limits`] key: `"<account>/<underlying>"`.
///
/// [`allow_entry`]'s argument applied to the rule where getting it wrong is WORSE, and the
/// asymmetry is the whole reason this function exists separately rather than being left as two
/// agreeing `format!`s:
///
/// - Rule 2's drift fails CLOSED. A mis-spelled allow entry misses the list, every intent rejects
///   `NotAllowlisted`, and the operator sees a seat that visibly never trades.
/// - Rule 5's drift fails OPEN (unless the row sets `capped_only`). `position_limits.get(&key)` returning `None` is indistinguishable
///   from "this underlying has no configured limit" — the gate cannot tell an absent key from an
///   absent policy. So a producer whose spelling drifts rejects nothing: it silently removes the
///   cumulative position ceiling, and the seat keeps trading, uncapped, looking healthy.
///
/// That is the defaulted-cap class (a cap that reads as "unset" removes the restriction instead of binding
/// it) landing in the one rule whose failure leaves a real position unbounded. A row opts out of
/// failing open with [`SourceConfig::capped_only`]: then a miss, drift included, refuses
/// [`RejectReason::NoPositionLimit`] naming the key; without it the above holds. Both the gate's own
/// rule 5 lookup and a caller building a `GateConfig` call this.
///
/// `underlying` is what [`crate::projection::underlying_key`] returns for the intent's
/// `OrderKind`: the symbol for equities, the contract for futures, the pair for crypto, and the
/// UNDERLYING (not the OCC symbol) for multi-leg options — so an options limit binds the whole
/// structure rather than one leg.
pub fn position_limit_key(account: &str, underlying: &str) -> String {
    format!("{account}/{underlying}")
}

/// A `position_limits` key with its instrument part as the instrument's id, so `MNQZ6` and
/// `MNQZ26` are one key; a part that names no instrument stays as spelled.
fn canonical_limit_key(key: &str) -> String {
    match key.split_once('/') {
        Some((account, rest)) => match Instrument::of_symbol(rest) {
            Some(i) => position_limit_key(account, &i.id()),
            None => key.to_string(),
        },
        None => key.to_string(),
    }
}

/// Rule 5's limit for `key`, matched on both sides through [`canonical_limit_key`]: a config
/// spelled in another year form must bind, not read as no limit.
pub fn position_limit<'a>(limits: &'a BTreeMap<String, Decimal>, key: &str) -> Option<&'a Decimal> {
    let want = canonical_limit_key(key);
    limits
        .iter()
        .find(|(k, _)| canonical_limit_key(k) == want)
        .map(|(_, v)| v)
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateConfig {
    /// One entry per admitted source. Every per-source BOUND lives inside the
    /// [`SourceConfig`], including rule 4's freshness bound -- see
    /// [`SourceConfig::max_ref_price_age_ms`] for why that one in particular
    /// cannot be a venue-wide slot.
    pub sources: BTreeMap<String, SourceConfig>,
}

/// Token-bucket state per source (owned by the actor; passed in mutably).
#[derive(Debug, Default)]
pub struct RateState {
    /// source_key -> (window_start_epoch_ms, count_in_window).
    pub windows: BTreeMap<String, (i64, u32)>,
}

pub struct RiskGate {
    cfg: GateConfig,
}

impl RiskGate {
    pub fn new(cfg: GateConfig) -> Self {
        Self { cfg }
    }

    /// `source`'s row, which rule (1) reads first.
    pub fn row(&self, source: &OrderSource) -> Option<&SourceConfig> {
        self.cfg.sources.get(&source_key(source))
    }

    /// Rules (1) and (2): the row `intent`'s source trades it under at `now`.
    fn in_force(
        &self,
        intent: &OrderIntent,
        now: jiff::Timestamp,
    ) -> Result<&SourceConfig, RejectReason> {
        let skey = source_key(&intent.source);
        let sc = self
            .row(&intent.source)
            .ok_or_else(|| RejectReason::NotAllowlisted {
                source: skey.clone(),
                account: intent.account.clone(),
                class: intent.kind.class(),
            })?;
        if sc.kill {
            return Err(RejectReason::SourceKill { source: skey });
        }
        if let Some(at) = sc.expires
            && now >= at
        {
            return Err(RejectReason::Expired { source: skey, at });
        }
        // 2. allow-list (deny by default). The lookup key is built by `allow_entry`, the same
        // function every PRODUCER of an `allow` entry must call -- see its doc for why this is
        // one function and not two agreeing `format!`s.
        let class = intent.kind.class();
        if !sc.admits(&intent.account, class) {
            return Err(RejectReason::NotAllowlisted {
                source: skey,
                account: intent.account.clone(),
                class,
            });
        }
        // A hedged option also trades the underlying's stock.
        if intent.kind.hedged() && !sc.admits(&intent.account, InstrumentClass::Equity) {
            return Err(RejectReason::NotAllowlisted {
                source: skey,
                account: intent.account.clone(),
                class: InstrumentClass::Equity,
            });
        }
        Ok(sc)
    }

    /// A seat's replace of its own resting `intent`. One that `widens` what the order risks
    /// (not tightening, or underivable) is held to rules (1), (2) and (4) at `now`, at the
    /// price the order was stamped and admitted at: a killed, expired or rowless seat widens
    /// nothing, and a cap lowered since the order was placed binds it. The stamp itself, that
    /// the new price is no worse than the one the order was capped at, is the caller's: the
    /// gate holds no point value for a future option. One that narrows is never refused here,
    /// so no seat is trapped in an exposure it is trying to shrink.
    pub fn evaluate_replace(
        &self,
        intent: &OrderIntent,
        widens: bool,
        now: jiff::Timestamp,
    ) -> Result<(), RejectReason> {
        if !widens {
            return Ok(());
        }
        let sc = self.in_force(intent, now)?;
        rule_4(sc, intent, gate_bound_price(intent))
    }

    /// Evaluate every rule in order; first failure rejects: (0)
    /// pre-brokerage validation — where a `Human`, `Agent` or `Exit` order is
    /// admitted, with no source row — (1) source kill and expiry, (2) allow-list, (2a) the
    /// row's hours ([`SourceConfig::hours`]), (3)
    /// per-source rate limit, (4) notional cap + `ref_price_asof` staleness, (5)
    /// per-(account, instrument) position limit incl. open orders, (6)
    /// declared-position OWNERSHIP of the intent's claim key.
    ///
    /// Every order is IMMEDIATE. A walk is seat-paced: a ladder places ordinary
    /// immediate rungs, so every rung arrives here at its OWN real price with a real
    /// projection, which is strictly more evidence than a declared worst-price bound.
    /// Each rung spends its own rate token as it is placed, and rule 5 is never
    /// deferred.
    pub fn evaluate(
        &self,
        intent: &OrderIntent,
        now: jiff::Timestamp,
        proj: Option<&Projections>,
        rate: &mut RateState,
    ) -> Result<(), RejectReason> {
        // 0. pre-brokerage validation (loud-fail maps to a reject).
        intent
            .validate()
            .map_err(|e| RejectReason::Validation(e.to_string()))?;
        // A person's order is bounded by the venue; rules 1-6 bound seats.
        if matches!(
            intent.source,
            OrderSource::Human | OrderSource::Agent(_) | OrderSource::Exit(_)
        ) {
            return Ok(());
        }
        let skey = source_key(&intent.source);
        let sc = self.in_force(intent, now)?;
        let class = intent.kind.class();
        // 2a. the row's hours, before a rate token is spent. Judged at `now`, the actor's
        // clock at admission: the instant the order leaves for the wire, which is what an
        // envelope's hours bound (`admitted`: when an order can act). Not `ref_price_asof`,
        // which the caller stamps; `now` is the same instant rule 4 ages that stamp against
        // and the `IntentRejected` row is dated by, and the clock the seat's root reads.
        if let Some(hours) = sc.hours
            && !crate::hours::admitted(hours, &intent.kind, now)
        {
            return Err(RejectReason::Hours { hours });
        }
        // THE one pricing decision — see `gate_bound_price`, which is the ONLY site
        // in this file's production code that reads `ref_price`, pinned mechanically
        // by `stadium/tests/gate_pricing.rs::gate_prices_only_through_gate_bound_price`.
        let bound_price = gate_bound_price(intent);
        // 3. rate limit per source: a fixed 60 s window from the source's first intent in it, so
        // up to twice the cap can pass across a window boundary. One attempt, one token, spent
        // before rules 4-6, so a refused intent counts too. A seat-paced ladder spends one token
        // per rung as it places it, which is what makes `max_intents_per_minute` the real bound
        // on a ladder's width.
        let cost = 1u32;
        let now_ms = (now.as_nanosecond() / 1_000_000) as i64;
        let entry = rate.windows.entry(skey.clone()).or_insert((now_ms, 0));
        if now_ms - entry.0 >= 60_000 {
            *entry = (now_ms, 0);
        }
        if entry.1.saturating_add(cost) > sc.max_intents_per_minute {
            return Err(RejectReason::RateLimited {
                source: skey,
                max_per_minute: sc.max_intents_per_minute,
            });
        }
        entry.1 = entry.1.saturating_add(cost);
        // 4. notional cap (qty x bound_price) with ref_price_asof staleness.
        let age_ms =
            ((now.as_nanosecond() - intent.ref_price_asof.as_nanosecond()) / 1_000_000) as i64;
        //     The bound is THIS SOURCE's, never a venue-wide one: it is denominated in
        //     how this source's `ref_price_asof` is dated, and sources are dated
        //     differently (see `SourceConfig::max_ref_price_age_ms`).
        //     `sc` is already resolved above by the source lookup, so no lookup is added here.
        if age_ms < 0 || age_ms > sc.max_ref_price_age_ms {
            return Err(RejectReason::StaleRefPrice {
                age_ms,
                max_age_ms: sc.max_ref_price_age_ms,
            });
        }
        if let Some(hedge) = &intent.hedge_ref {
            let age_ms = ((now.as_nanosecond() - hedge.asof.as_nanosecond()) / 1_000_000) as i64;
            if age_ms < 0 || age_ms > sc.max_ref_price_age_ms {
                return Err(RejectReason::StaleRefPrice {
                    age_ms,
                    max_age_ms: sc.max_ref_price_age_ms,
                });
            }
        }
        // 4a. Defined-risk self-compute. For an OPEN-side
        //     option Spread ONLY, INDEPENDENTLY recompute the per-contract
        //     max-loss $ from the declared legs+net (NOT the seat scalar) and
        //     enforce BOTH bounds: (i) reject if the stamped `ref_price`
        //     UNDERSTATES it (exact Decimal, understatement-only, zero epsilon),
        //     (ii) reject if `M * qty` exceeds the source notional cap. This
        //     block runs BEFORE the scalar `combo_contracts * ref_price` check
        //     below -- the ordering is LOAD-BEARING: the cross-check guarantees
        //     `ref_price >= M`, so a scalar-first order would make the M-cap an
        //     unreachable dead branch. All-Close / mixed-effect closes are
        //     EXEMPT (rule 5 governs; NEVER block the risk-reducing side --
        //     blocking a stop / EmergencyFlatten close of an open 0DTE condor
        //     converts a bounded loss into a ride-to-expiry). Fail-closed: any
        //     unrecognized shape / unknown underlying is a typed reject,
        //     never a panic. No new SourceConfig field -- the check is
        //     unconditional for every option, structurally unreachable for
        //     Equity/Future/Crypto (no legs).
        //
        //     THE all-Close CARVE-OUT IS A DELIBERATE, KNOWN BYPASS
        //     SURFACE, NOT AN OVERSIGHT. State it plainly so nobody has to
        //     rediscover it: `!is_all_close(..)` below means an intent whose
        //     EVERY leg is stamped `effect == Close` NEVER reaches the
        //     defined-risk self-compute. Executed consequence, not a
        //     hypothetical: an all-Close-stamped MIXED-RIGHT leg pair (a
        //     synthetic, whose short leg is UNBOUNDED) is ADMITTED here when the
        //     source has NO configured `position_limits` entry for the
        //     underlying, because rule 5 below is then also inert -- the entire
        //     `if let Some(limit)` block, close side included, is skipped. What
        //     still binds in that state is only rule 4's scalar notional and
        //     rule 4b's `max_contracts`; NOTHING verifies the "close" closes
        //     anything.
        //
        //     WHY IT EARNS ITS KEEP : the alternative is worse in the
        //     direction that costs real money. Rule 4a would refuse a mixed-right
        //     or otherwise unrecognized CLOSE, and refusing a stop or an
        //     `EmergencyFlatten` close of an OPEN 0DTE condor converts a bounded
        //     loss into a ride-to-expiry. Never block the risk-reducing side.
        //
        //     WHEN IT STOPS BEING SAFE -- the condition to watch, because the
        //     carve-out keys on a STAMP the intent carries about itself, not on
        //     any verified fact: it is safe only while `effect == Close` on every
        //     leg is hard to stamp on something that is not actually reducing an
        //     existing position. Anything that WIDENS what can be stamped
        //     all-Close invalidates it. Concretely: a seat that stamps `Close`
        //     from a stale/optimistic view of its own position; a roll or repair
        //     path that stamps `Close` on legs that also OPEN new risk; a
        //     mixed-right or otherwise unbounded structure reaching the intent
        //     builder on the close path; or any relaxation of `is_all_close`
        //     itself (`projection::is_all_close`) from "EVERY leg" to "any leg" /
        //     "the net effect". The compensating control in ALL of those cases is
        //     rule 5's close side (`CloseExceedsPosition`), which DOES check the
        //     close against `close_capacity` -- and which only runs when the
        //     source configures a `position_limits` entry for the underlying.
        //
        //     THE COMPENSATING CONTROL IS A CONFIG INVARIANT, for exactly the
        //     sources that can reach this carve-out.
        //     `GateConfig::validate_live_caps` REFUSES a config whose source
        //     admits `InstrumentClass::Option` without a `position_limits` entry
        //     for the admitted account -- see `option_position_limit_violations`.
        //     No caller in this tree runs it yet: no seat source is wired, and
        //     only a seat reaches this rule.
        //
        //     WHAT THAT DOES AND DOES NOT CLOSE. Run, it closes the CONFIGURATION
        //     hole -- the carve-out can no longer be left with its compensating
        //     control switched off by omission. It does NOT close the STAMP
        //     hole: rule 5's close side sizes `own + working all-Close(U)`
        //     against `close_capacity(acct, U)`, so an all-Close-stamped
        //     mixed-right synthetic that FITS inside the existing position is
        //     still admitted without the defined-risk self-compute ever running.
        //     That residual is the price of that exemption and is accepted deliberately;
        //     the watch-list above is what governs it. Anything that widens what
        //     can be stamped all-Close must be evaluated against BOTH: the
        //     carve-out itself, and whether `close_capacity` still bounds it.
        //
        //     Equity- and Future-only sources may ship an empty map: for a kind
        //     with no legs this whole block is structurally unreachable.
        if matches!(intent.kind, OrderKind::Spread { .. })
            && class == InstrumentClass::Option
            && !crate::projection::is_all_close(&intent.kind)
        {
            let max_loss = defined_risk_max_loss(&intent.kind)?;
            // Belt-and-suspenders: `validate()` already rejects qty <= 0 for
            // an option Spread (taji-brokerage `OrderKind::validate`, gate rule 0), but
            // the M-cap below multiplies by qty on the money path -- guard it
            // here too rather than trust a single upstream check.
            let dr_qty = crate::projection::combo_contracts(&intent.kind);
            if dr_qty <= Decimal::ZERO {
                return Err(RejectReason::OptionShapeUnrecognized {
                    detail: format!("defined-risk exposure requires qty > 0, got {dr_qty}"),
                });
            }
            // (i) cross-check: understatement-only, exact, zero epsilon
            //     (overstatement is conservative and passes).
            //
            //     The comparand is `bound_price`, not the template's own
            //     `ref_price`. For an immediate intent the two ARE the same number
            //     (`gate_bound_price`'s `Immediate` arm returns `intent.ref_price`),
            //     so this is byte-identical for every order the venue places today.
            //     For a walk it is the substitution it needs: the
            //     understatement check must be made against the worst price the
            //     LADDER may offer, since that is the rung whose max loss is largest
            //     (a credit ladder's max loss GROWS as it concedes credit).
            let multiplier = multiplier_of(intent.kind.instrument())?;
            if gate_checked_mul(bound_price, multiplier, "rule-4a ref_price * multiplier")?
                < max_loss
            {
                return Err(RejectReason::RefPriceUnderstatesMaxLoss {
                    ref_price: bound_price,
                    max_loss,
                });
            }
            // (ii) independent M-cap (strict `>`; `M * qty == cap` admits).
            //      CHECKED: `rust_decimal`'s `*` panics on overflow, and this
            //      is the money path -- an exposure too large to represent is
            //      necessarily larger than any representable cap, so the checked
            //      failure is the same verdict the cap would have reached.
            //      The overflow types as `ArithmeticOverflow`, NOT as the
            //      `DefinedRiskCap` this line would otherwise raise and NOT as
            //      `OptionShapeUnrecognized` -- "the
            //      exposure was not computable" is not a bound firing, and
            //      `DefinedRiskCap`'s doc exists to say WHICH bound fired.
            let exposure = gate_checked_mul(max_loss, dr_qty, "defined-risk exposure M * qty")?;
            if exposure > sc.notional_cap {
                return Err(RejectReason::DefinedRiskCap {
                    max_loss_per_contract: max_loss,
                    exposure,
                    cap: sc.notional_cap,
                });
            }
        }
        rule_4(sc, intent, bound_price)?;
        let qty = crate::projection::combo_contracts(&intent.kind);
        let future_spread =
            class == InstrumentClass::Future && matches!(intent.kind, OrderKind::Spread { .. });
        // 5. per-(account, instrument) position limit incl. open orders --
        //    TWO-SIDED effect-aware. Fail-closed: any configured limit
        //    with no projection => reject (BOTH sides). A source with no
        //    configured limit gets NO new behavior (conservative scope), unless
        //    its row sets `capped_only`, which refuses the miss (BOTH sides).
        //    A future spread is checked on each leg, at its qty times the leg's ratio.
        let keyed: Vec<(String, Decimal)> = match &intent.kind {
            OrderKind::Spread { legs, qty, .. } if future_spread => legs
                .iter()
                .map(|leg| {
                    gate_checked_mul(*qty, Decimal::from(leg.ratio), "rule-5 spread qty * ratio")
                        .map(|q| (leg.instrument.id(), q))
                })
                .collect::<Result<_, _>>()?,
            _ => vec![(crate::projection::underlying_key(&intent.kind), qty)],
        };
        for (underlying, qty) in keyed {
            // The canonical formatter, not a bare `format!` that happens to agree with the config's
            // — see `position_limit_key`: a disagreement here does not reject, it UNCAPS.
            let limit_key = position_limit_key(&intent.account, &underlying);
            let found = position_limit(&sc.position_limits, &limit_key);
            // `capped_only`: a miss refuses, close side included, instead of uncapping.
            if found.is_none() && sc.capped_only {
                return Err(RejectReason::NoPositionLimit { key: limit_key });
            }
            if let Some(limit) = found {
                let Some(proj) = proj else {
                    return Err(RejectReason::ProjectionUnavailable);
                };
                if crate::projection::is_all_close(&intent.kind) {
                    // Close side (all-Close only): exempt from the open-side check;
                    // instead the close must FIT the position it is closing --
                    // `own + working all-Close(U) <= close_capacity(acct, U)`.
                    // Blocks close-when-flat and over-close stacking (the
                    // close-retry defect class) without relying on the
                    // venue's UNVERIFIED options position_effect check; admits the
                    // stop at held == limit. Working closes
                    // include cancel-pending ones (conservative). The
                    // held-drift admission corridors this inherits are documented
                    // and battery-pinned.
                    // The FALLIBLE door. `working_all_close_contracts`
                    // accumulates over the journal fold's open set, so an
                    // unrepresentable sum is a JOURNAL-side fact -- see the
                    // escalation decision recorded above rule 4's checked multiply.
                    let working_close = proj
                        .try_working_all_close_contracts(&intent.account, &underlying)
                        .map_err(projection_overflow_reject)?;
                    // A doubly-attributed leg SIGNALS a contradiction (never
                    // panics). Map it to a REJECT here; the actor latches the
                    // GLOBAL ProtocolContradiction halt off this reason.
                    let capacity =
                        proj.close_capacity(&intent.account, &underlying)
                            .map_err(|c| RejectReason::AttributionContradiction {
                                account: c.account,
                                leg: c.leg,
                                underlyings: c.underlyings,
                            })?;
                    // CHECKED, same class as rule 4's multiply -- `rust_decimal`'s
                    // `+` PANICS on overflow ("Addition overflowed"; pinned by
                    // `projection_addition_overflow_is_a_typed_reject_not_a_panic`).
                    // Direction-safe: a requested-plus-
                    // working sum too large to represent is necessarily larger than any
                    // representable capacity, so refusing is the verdict the comparison
                    // below would have reached.
                    let requested_total = gate_checked_add(
                        qty,
                        working_close,
                        "rule-5 close sizing qty + working_close",
                    )?;
                    if requested_total > capacity {
                        return Err(RejectReason::CloseExceedsPosition {
                            requested: qty,
                            working_close,
                            capacity,
                        });
                    }
                } else if let Some((capacity, working_close)) = single_close(proj, intent) {
                    // Close side, equity, future and crypto. None carries a
                    // `position_effect`, so `is_all_close` can never see one and
                    // on the open arm below such an intent would read
                    // `held + qty`, side-blind: a seat holding its whole
                    // `max_position` could not flatten, its exit projecting
                    // 2x the cap and coming back `PositionLimit` (a session-end SELL
                    // of a 1-share book under a limit of 1). Same shape as the all-Close arm above and
                    // the same bound: the close must FIT the position it closes, and
                    // a reducing order never consults the limit.
                    let requested_total = gate_checked_add(
                        qty,
                        working_close,
                        "rule-5 single close sizing qty + working_close",
                    )?;
                    if requested_total > capacity {
                        return Err(RejectReason::CloseExceedsPosition {
                            requested: qty,
                            working_close,
                            capacity,
                        });
                    }
                } else if let OrderKind::Order {
                    instrument, side, ..
                } = &intent.kind
                    && crate::projection::is_netted(&intent.kind)
                {
                    // Open side, equity, future and crypto: the position the account could
                    // reach -- the filled net (venue-adopted) plus every working order on
                    // this side plus this one. `held` is a gross count and grew on every
                    // fill, sells included, so after one round trip a seat at its cap
                    // could never trade again.
                    let working = proj.working_reducing_qty(&intent.account, instrument, *side);
                    let adding = gate_checked_add(working, qty, "rule-5 working same-side + qty")?;
                    let signed = if *side == Side::Buy { adding } else { -adding };
                    let projected = gate_checked_add(
                        proj.expected_qty(&intent.account, instrument),
                        signed,
                        "rule-5 net + reach",
                    )?
                    .abs();
                    if projected > *limit {
                        return Err(RejectReason::PositionLimit {
                            projected,
                            limit: *limit,
                        });
                    }
                } else {
                    // Open side for options, spreads and the other non-netted kinds
                    // (all-Open, MIXED rolls, empty-legs, future options, forex, index):
                    // filled-held + ALL
                    // open-working contracts (incl. working closes) + own qty.
                    // Over-count stays the safe direction for opens; walk rungs
                    // (all-Open) stay additive (the layer-3 backstop).
                    // CHECKED, same class and same direction-safety as the close
                    // side above -- a projected position too large to represent is
                    // necessarily larger than any representable limit.
                    // The FALLIBLE door, for the same reason as the close
                    // side above -- `position_contracts` sums `held` (fold) plus the
                    // open-working set (fold), so its `Err` is unambiguously
                    // JOURNAL-side, while `gate_checked_add`'s own overflow below can
                    // still be intent-side (`qty`). Keeping the two ORIGINS separate
                    // is the whole substance of the escalation decision.
                    let projected = gate_checked_add(
                        proj.try_position_contracts(&intent.account, &underlying)
                            .map_err(projection_overflow_reject)?,
                        qty,
                        "rule-5 projected position held + qty",
                    )?;
                    if projected > *limit {
                        return Err(RejectReason::PositionLimit {
                            projected,
                            limit: *limit,
                        });
                    }
                }
            }
        }
        // 6. OWNERSHIP. A seat may act only on a claim key it owns, or
        //    on one that is unowned AND flat -- the ordinary path by which it comes
        //    to own it, since the `IntentReceived` this evaluation is about to
        //    authorise is what claims it (`projection.rs`'s `IntentReceived` fold
        //    arm). Rule 5 keys CAPS on `underlying_key(kind)`; this rule keys OWNERSHIP on
        //    `claim_keys(kind)` -- one key per option CONTRACT, so two seats may hold
        //    different SPXW contracts on one account while neither may touch the other's. Every
        //    key is checked and the FIRST refusal is returned.
        //
        //    LAST, after every bound above. The rules ahead of it are cheaper and
        //    refuse for reasons that hold whoever owns the key; putting ownership
        //    first would make a rate-limited or over-cap order report a conflict as
        //    its reason.
        //
        //    # Atomicity: why "unowned and flat -> proceed" cannot race
        //
        //    The account ACTOR is what calls this, and it runs the gate and appends
        //    `IntentReceived` on one serial task per account (`actor.rs`: the gate
        //    at the admission site, the append immediately after). So no second
        //    intent on the same account can interleave between this check and the
        //    claim it authorises. A conflict is therefore always a decision made
        //    against a DURABLE claim, never a lost update. That covers THIS account;
        //    across accounts the journal's claim transaction does (`journal/claim.rs`).
        //
        //    # Consistency with `reduce_only_close`'s clause O, stated in
        //    full because a silent divergence here is a defect
        //
        //    Both ask an ownership question about `(account, claim_key)`, from the
        //    same two accessors (`owner_of` + the shared
        //    `any_nonzero_on_claim_key`), and they agree on every state in which
        //    either could authorise touching a key someone else has:
        //
        //    | state of the claim key | rule 6 (here) | clause O (`projection.rs`) |
        //    |---|---|---|
        //    | owned by THIS source | proceed | permitted (then Z/D/M size it) |
        //    | owned by ANOTHER source | refuse `OwnershipConflict{Some}` | refused |
        //    | unowned, non-zero position | refuse `OwnershipConflict{None}` | refused |
        //    | unowned and FLAT | proceed | refused |
        //
        //    The last row is the only difference and it is not drift, because the
        //    two are answering different questions. Clause O lets a close past an
        //    open break (`actor.rs`'s `blocked_key`, which runs ABOVE this gate):
        //    only an order that REDUCES a position this source already holds may
        //    pass, and an unowned flat key holds nothing to reduce -- permitting it
        //    there would authorise an OPEN on a doubted book. Rule 6 is asked about
        //    every intent, and claiming a free key is the whole point. Where both
        //    run, clause O has already demanded ownership, so they cannot
        //    disagree. Neither ever lets a
        //    source act on a key another source owns, which is the property that
        //    matters.
        match &intent.source {
            OrderSource::Seat(_) => {
                // FAIL-CLOSED, unconditionally -- unlike rule 5, whose fail-closed
                // arm is reached only when a limit is configured. Ownership has no
                // per-source opt-in to be absent: "I cannot read the journal" and
                // "nobody owns this key" are indistinguishable from a `None`
                // projection, and the second is an AUTHORISATION. Production always
                // passes `Some` (`actor.rs` folds the account's stream first).
                let Some(proj) = proj else {
                    return Err(RejectReason::ProjectionUnavailable);
                };
                for claim_key in crate::projection::claim_keys(&intent.kind) {
                    match proj.owner_of(&intent.account, &claim_key) {
                        // The owner acting on its own key: the ordinary case, and the
                        // one a human adjustment does not disturb (the owner
                        // keeps managing the aggregate).
                        Some(owner) if owner == skey => {}
                        Some(other) => {
                            return Err(RejectReason::OwnershipConflict {
                                claim_key,
                                owner: Some(other.to_string()),
                            });
                        }
                        // Unowned. Flat -> proceed and claim it. Occupied -> refuse:
                        // a non-zero position nobody opened is the boot-guardrail shape
                        // and a seat trading on top of it would be
                        // managing a book it cannot account for. The venue has already
                        // paged for it at admission (`unowned_positions`).
                        None => {
                            if proj.any_nonzero_on_claim_key(&intent.account, &claim_key) {
                                return Err(RejectReason::OwnershipConflict {
                                    claim_key,
                                    owner: None,
                                });
                            }
                        }
                    }
                }
            }
            // Every non-seat source BYPASSES here, named exhaustively so
            // a new `OrderSource` variant fails to compile here rather than
            // inheriting a wildcard's answer:
            //
            // - `Reconciler` corrects the book to broker truth; it never trades a
            //   view of its own, and refusing it would leave the journal knowingly
            //   wrong.
            // - `Human` / `Agent` / `Exit` returned at the source lookup and never get here.
            // - `EodFlatten` / `EmergencyFlatten` are risk-REDUCING and must never be
            //   blocked by a bookkeeping rule -- the same direction rule 4a's
            //   all-Close carve-out protects, for the same reason: refusing a
            //   flatten converts a bounded position into an unattended one.
            OrderSource::Reconciler
            | OrderSource::Human
            | OrderSource::Agent(_)
            | OrderSource::EodFlatten
            | OrderSource::EmergencyFlatten
            | OrderSource::Exit(_) => {}
        }
        Ok(())
    }
}

/// Rule 4 on `intent` at `bound_price` under its row `sc`: the notional cap, the
/// contract caps, and a future option's stated price in dollars per contract.
fn rule_4(
    sc: &SourceConfig,
    intent: &OrderIntent,
    bound_price: Decimal,
) -> Result<(), RejectReason> {
    let qty = crate::projection::combo_contracts(&intent.kind);
    // CHECKED. `rust_decimal`'s `*` PANICS on overflow rather than
    // saturating, and this multiply is the ONE arithmetic Equity / Crypto
    // and the all-Close options rule 4a exempts all reach. A gate whose contract is fail-closed must return a VERDICT
    // rather than unwind. Direction-safe: the overflow happens while COMPUTING `notional`, strictly
    // before the comparison below that could admit, so this can only ever
    // refuse -- and a notional too large to represent is necessarily larger
    // than any representable cap, i.e. the same verdict the comparison would
    // have reached. Typed as `ArithmeticOverflow`, never
    // `OptionShapeUnrecognized`, which would be a lie for an equity order.
    //
    // A panic here would not be a silent zombie process: `AccountActor::spawn`'s
    // supervisor awaits the actor task and on `JoinError` latches
    // `HaltScope::Global` / `HaltTaxonomy::ActorTaskDied` and pages. The typed
    // reject moves the PROCESS consequence from a latched global halt plus a page
    // to one journaled reject with trading continuing. That is deliberate:
    // halting the whole process on a single absurd intent is a blanket
    // auto-action, and refusing the order is the gate's job.
    //
    // THE RULE-5 ESCALATION. Rule 5's `held + qty` takes its LEFT operand
    // from the journal fold rather than from the intent, and this file routes
    // projection-corruption doubt to a GLOBAL halt, not a per-intent reject.
    // `position_contracts` saturates, and its fallible door returns a typed
    // `projection::ProjectionOverflow`, so the journal-side path is reachable
    // AS A VALUE.
    //
    // DECISION: **escalate, CONDITIONALLY, keyed on the OPERAND'S PROVENANCE
    // -- not on the fact of an overflow.** Reasoning, in the order it binds:
    //
    //  1. The journal-side case is `AttributionContradiction`'s class, not
    //     rule 4's. Rule 4's `qty * ref_price` takes BOTH operands from the
    //     intent: an absurd intent is a caller bug bounded to one order, and
    //     refusing it is the gate doing its job. For
    //     `position_contracts` to saturate, the fold must hold acked-not-
    //     terminated combo quantities summing past 7.9e28 -- quantities THIS
    //     SAME GATE never admitted, since every one had to clear
    //     `max_contracts` and the per-source rate limit first. That is not "a
    //     bound was exceeded"; it is "the state I am reading is not
    //     credible", which is exactly what `AttributionContradiction` latches
    //     a GLOBAL `ProtocolContradiction` on. One reject line is not enough there.
    //
    //  2. An UNCONDITIONAL escalation is nonetheless wrong. Rule 5's checked
    //     add has TWO operands and either can be the absurd one:
    //     `gate_checked_add(held = 5, qty = Decimal::MAX)` overflows from the
    //     INTENT side with a perfectly healthy journal. Halting the process there
    //     is a blanket auto-action.
    //
    //  3. So the condition must be STRUCTURAL, not inferred from the sum.
    //     Post-hoc operand inspection cannot separate the two cases at all:
    //     `MAX/2 + MAX/2` overflows with neither operand absurd. The split is
    //     structural instead -- journal-side unrepresentability is
    //     detected and typed WHERE IT HAPPENS, inside
    //     `try_position_contracts` / `try_working_all_close_contracts`, while
    //     an intent-side overflow surfaces from `gate_checked_add` on
    //     operands the gate already holds. Two call sites, two origins, no
    //     inference.
    //
    // WHAT IS IN PLACE, AND WHAT IS NOT. In place: the provenance split, the
    // typed `ProjectionOverflow`, and rule 5 routing BOTH sides through the
    // fallible doors, so the journal-side reject's `detail` already names the
    // projection accumulator and its account/underlying. Not built: the
    // escalation itself -- a `RejectReason::ProjectionOverflow` variant plus
    // the actor latching `HaltScope::Global` / `HaltTaxonomy::ProtocolContradiction`
    // off it, mirroring `actor.rs`'s `AttributionContradiction` arm. A
    // `RejectReason` variant WITHOUT its latch is a durable journal-shape
    // change that buys nothing, so variant and latch land together.
    //
    // A future is bounded by contract count, not by the dollar cap; a
    // future option by both, its ref_price dollars per contract, and a future spread by
    // both, its ref_price dollars per spread.
    let class = intent.kind.class();
    let per_future = matches!(
        class,
        InstrumentClass::Future | InstrumentClass::FutureOption
    );
    if per_future && qty > sc.max_future_contracts {
        return Err(RejectReason::MaxContracts {
            requested: qty,
            max: sc.max_future_contracts,
        });
    }
    let stated = match &intent.kind {
        OrderKind::Order {
            instrument: Instrument::FutureOption { .. },
            entry: Some(exec),
            ..
        } => stated_price(exec),
        OrderKind::Order {
            instrument: Instrument::FutureOption { .. },
            entry: None,
            exits,
            ..
        } => exits
            .iter()
            .flat_map(|t| [t.take, Some(t.stop.price), t.stop.limit])
            .flatten()
            .max(),
        OrderKind::Spread {
            net: NetPrice::Credit(px) | NetPrice::Debit(px),
            ..
        } if class == InstrumentClass::Future => Some(*px),
        _ => None,
    };
    if let Some(limit) = stated.filter(|px| bound_price < *px) {
        return Err(RejectReason::RefPriceNotDollarsPerContract {
            ref_price: bound_price,
            limit,
        });
    }
    let future_spread =
        class == InstrumentClass::Future && matches!(intent.kind, OrderKind::Spread { .. });
    if class != InstrumentClass::Future || future_spread {
        let notional = match &intent.kind {
            // A dollar order states its own dollars; `qty` is 0 beside it.
            OrderKind::Order {
                notional: Some(dollars),
                ..
            } => *dollars,
            // A spread's ref_price is dollars per spread; `qty` above
            // counts its largest leg.
            OrderKind::Spread { qty: spreads, .. } if future_spread => gate_checked_mul(
                *spreads,
                bound_price,
                "rule-4 notional spreads * bound_price",
            )?,
            // An option's ref_price, one contract or a combo, is per
            // share, so its notional carries the multiplier.
            OrderKind::Spread { .. }
                if matches!(intent.kind.instrument(), Instrument::Option { .. }) =>
            {
                let combo = gate_checked_mul(
                    bound_price,
                    multiplier_of(intent.kind.instrument())?,
                    "rule-4 combo price * multiplier",
                )?;
                gate_checked_mul(qty, combo, "rule-4 notional qty * combo")?
            }
            OrderKind::Order {
                instrument: instrument @ Instrument::Option { .. },
                ..
            } => {
                let multiplier = multiplier_of(instrument)?;
                let contract =
                    gate_checked_mul(bound_price, multiplier, "rule-4 premium * multiplier")?;
                let premium = gate_checked_mul(qty, contract, "rule-4 notional qty * contract")?;
                // A hedge is bounded at delta 1: the whole position's shares
                // of the underlying, at the price the intent carries.
                match &intent.hedge_ref {
                    Some(hedge) => {
                        let shares =
                            gate_checked_mul(qty, multiplier, "rule-4 hedge qty * multiplier")?;
                        let bound =
                            gate_checked_mul(shares, hedge.price, "rule-4 hedge shares * price")?;
                        gate_checked_add(premium, bound, "rule-4 premium + hedge")?
                    }
                    None => premium,
                }
            }
            _ => gate_checked_mul(qty, bound_price, "rule-4 notional qty * bound_price")?,
        };
        if notional > sc.notional_cap {
            return Err(RejectReason::NotionalCap {
                notional,
                cap: sc.notional_cap,
            });
        }
        if !per_future && qty > sc.max_contracts {
            return Err(RejectReason::MaxContracts {
                requested: qty,
                max: sc.max_contracts,
            });
        }
    }
    Ok(())
}

/// **THE one source of the per-unit price rules 4 and 4a multiply by.**
///
/// A one-line function, and deliberately so: what makes it a mechanism rather than a
/// decoration is not its body but the pin around it. Its acceptance test is not "does it
/// exist" but *"is there any path from [`RiskGate::evaluate`] to a notional comparison that
/// does not go through it?"* — answered mechanically by
/// `stadium/tests/gate_pricing.rs::gate_prices_only_through_gate_bound_price`, which asserts that
/// `ref_price` is read at NO other site in this file's production code. That is why rule 4a's
/// cross-check and its reject payload read `bound_price` rather than the intent field: leaving
/// even one other reader would leave the door this pin exists to close.
///
/// The gate never prices from a feed, and for every order the intent's own
/// stamped reference IS the price (`taji-brokerage`'s `ref_price` doc).
pub fn gate_bound_price(intent: &OrderIntent) -> Decimal {
    intent.ref_price
}

/// The price an execution states, if any: its limit, stop, touch or auction price (a stop
/// limit's and a limit-if-touched's limit); none for market, trailing and volatility kinds.
pub fn stated_price(exec: &Exec) -> Option<Decimal> {
    match exec {
        Exec::Limit(px)
        | Exec::Stop(px)
        | Exec::StopLimit { limit: px, .. }
        | Exec::Mit(px)
        | Exec::Loo(px)
        | Exec::Loc(px)
        | Exec::Lit { limit: px, .. }
        | Exec::Auction(px) => Some(*px),
        Exec::Market
        | Exec::Moc
        | Exec::Moo
        | Exec::Mtl
        | Exec::TrailingStop(_)
        | Exec::TrailingStopLimit { .. }
        | Exec::Vol { .. } => None,
    }
}

/// Defined-risk self-compute. INDEPENDENTLY recomputes the
/// per-contract max-loss (in DOLLARS, multiplier included) of a recognized
/// defined-risk OPEN structure from its declared legs + net, WITHOUT trusting
/// the seat-stamped `ref_price` scalar.
///
/// TWO shapes are recognized, dispatched on LEG COUNT, and each arm enforces its
/// OWN COMPLETE checklist. That duplication is deliberate: a single checklist
/// "handling both" is exactly how a predicate gets silently dropped for one
/// shape, and the two shapes do not share a safety envelope (see the mixed-right
/// hazard on [`vertical_max_loss_points`]).
///
/// - **4 legs** -> [`condor_max_loss_points`]: the non-inverted iron condor,
///   `max(call_width, put_width) - credit`.
/// - **2 legs** -> [`vertical_max_loss_points`]: the same-right vertical,
///   `width - credit` for a credit one (a wing a seat RE-SELLS
///   after a stop), the debit paid for a debit one.
///
/// Anything else -- another leg count, a non-Open effect, a non-unit ratio,
/// mismatched expiries, a MIXED-RIGHT 2-leg pair (a synthetic, whose short leg
/// is UNBOUNDED), an inverted or fly condor body, a long leg that does not cap
/// its short, a net whose sign contradicts the orientation, a "guaranteed-profit"
/// (M <= 0) construction, or an underlying that is not a standard OCC root --
/// returns a typed
/// `RejectReason` (fail-closed: the gate refuses to admit an option whose risk it
/// cannot bound from the legs).
///
/// Pure: no gate instance, no I/O, only intent fields. Legs are identified by
/// `(right, side)`, NEVER by vector position; widths by strike comparison. No
/// panic/unwrap/expect/assert on any path -- every failure is a
/// `RejectReason`, INCLUDING an arithmetic overflow: every `-` and `*` on this
/// path goes through [`gate_checked_sub`] / [`gate_checked_mul`], because
/// `rust_decimal`'s operators PANIC rather than saturate (see those helpers).
/// An overflow types as [`RejectReason::ArithmeticOverflow`], NOT as
/// `OptionShapeUnrecognized`: the legs may be a perfectly recognized shape whose
/// magnitudes are simply not representable.
///
/// The no-panic claim is TRUE OF `RiskGate::evaluate`'s OWN BODY, not just of this
/// function. The remaining bare `Decimal` operators on the gate's money path --
/// rule 4's scalar `qty * ref_price` and rule 5's two projection ADDITIONS --
/// are checked too. Each site is pinned by a test that asserts the reject DETAIL
/// naming that site:
/// `scalar_notional_overflow_is_a_typed_reject_not_a_panic_on_an_equity_order`,
/// `scalar_notional_overflow_is_a_typed_reject_on_an_exempt_all_close_option`,
/// and `projection_addition_overflow_is_a_typed_reject_not_a_panic`.
///
/// SCOPE OF THAT CLAIM -- WIDER THAN `evaluate`'s BODY. It covers the
/// `projection.rs` accumulators `evaluate` reaches, each summing
/// `combo_contracts(..)` over the open-working set, which with a bare `+`
/// panic on two half-`Decimal::MAX` working intents:
///
///   - `projection::position_contracts`
///   - `projection::working_all_close_contracts` -- reached from RULE 5's close
///     branch, and only when `sc.position_limits` holds an entry for that
///     underlying; with no configured limit the accumulator is never reached.
///     NOT rule 4a: 4a's all-Close carve-out (documented ABOVE) only EXEMPTS
///     closes from 4a, it does not call this.
///
/// Fixing one instance does not fix the class, so `projection.rs` is covered
/// whole. **Count the OPERATORS, not the labels:
/// 12 arithmetic operators under 11 numbered site labels** -- site 9 carries
/// two, the `qty * ratio` MULTIPLY (9b) and the accumulation it feeds (9a).
/// Of those 12:
///
///   - **11 would panic on real operands and are guarded.** Ten are
///     `+`/`-` routed through `projection::proj_saturating_add` /
///     `proj_saturating_sub`; the twelfth, site 9b, is a `*` and routes through
///     `Decimal::checked_mul` into the SAME `projection::saturate` arm (it
///     cannot use the add/sub helpers -- different operator).
///   - **1 keeps a bare operator**: site 3, the floored all-Close `held`
///     decrement, because it is PROVABLY bounded (`held >= 0`, `mag = .abs()`,
///     and `Decimal::MIN == -Decimal::MAX`). That symmetry is pinned by its own
///     test rather than asserted.
///
/// See the convention doc on `projection::proj_saturating_add` for the
/// per-consumer direction-safety table and for the one residual it does not
/// remove, and `projection::saturate` for why its `a`-keyed sign rule is sound
/// at the multiply (a `u32` ratio, so the rhs is never negative).
///
/// So `evaluate` holds no reachable panic in its own body AND in every
/// `projection.rs` callee it reaches. Rule 5 additionally takes the FALLIBLE
/// `try_*` doors, so a saturated projection value can never silently become a
/// gate verdict: it arrives as a typed `projection::ProjectionOverflow` and
/// refuses through [`projection_overflow_reject`], carrying its journal-side
/// provenance into the journaled reject.
/// `pub` and the reason is one-source-of-truth rather than
/// convenience: a caller that stamps a ladder rung's `ref_price` with the
/// per-contract max loss THAT RUNG implies -- a credit ladder's max loss
/// GROWS as it concedes credit -- is re-checked by rule 4a against this same
/// function. A re-derivation elsewhere would be a second implementation of the
/// number the gate compares against: two answers that agree until one of them
/// changes, and the disagreement is a rung the gate refuses MID-LADDER.
pub fn defined_risk_max_loss(kind: &OrderKind) -> Result<Decimal, RejectReason> {
    let unrecognized = || RejectReason::OptionShapeUnrecognized {
        detail: "defined-risk self-compute invoked on a non-option kind".to_string(),
    };
    // Structurally unreachable: the caller triggers only on an option spread.
    // Fail closed (never panic) should that ever change.
    let OrderKind::Spread { legs, net, .. } = kind else {
        return Err(unrecognized());
    };
    let multiplier = multiplier_of(&legs.first().ok_or_else(unrecognized)?.instrument)?;
    let legs = legs
        .iter()
        .map(Contract::of)
        .collect::<Option<Vec<_>>>()
        .ok_or_else(unrecognized)?;
    // Shape dispatch on leg count (the condor arm). Each arm returns
    // per-contract max loss in POINTS and the multiplier is applied ONCE, here,
    // to whichever arm ran -- so a newly-taught shape cannot forget to apply it.
    let m_points = match legs.len() {
        4 => condor_max_loss_points(&legs, net)?,
        2 => vertical_max_loss_points(&legs, net)?,
        other => {
            return Err(RejectReason::OptionShapeUnrecognized {
                detail: format!(
                    "defined-risk self-compute recognizes a 4-leg iron condor or a 2-leg \
                     same-right vertical, got {other} legs"
                ),
            });
        }
    };
    gate_checked_mul(m_points, multiplier, "max-loss points -> dollars")
}

/// One option leg of a spread, its contract read off its instrument; a leg with
/// no effect opens, as [`OrderKind::option_effect`] reads it.
struct Contract {
    expiry: jiff::civil::Date,
    strike: Decimal,
    right: OptionRight,
    side: Side,
    effect: PositionIntentEffect,
    ratio: u32,
}

impl Contract {
    fn of(leg: &Leg) -> Option<Self> {
        let Instrument::Option {
            expiry,
            strike,
            right,
            ..
        } = &leg.instrument
        else {
            return None;
        };
        Some(Self {
            expiry: *expiry,
            strike: *strike,
            right: *right,
            side: leg.side,
            effect: leg.effect.unwrap_or(PositionIntentEffect::Open),
            ratio: leg.ratio,
        })
    }
}

/// An option's multiplier is [`Facts::table`]'s, 100 on a standard OCC
/// root. The OCC marks a non-standard deliverable by appending a digit to the
/// root (`GM1` after a corporate action, `AAPL7` for a 10-share mini): a root
/// the table prices nothing on is refused (fail closed) rather than priced at 100.
pub fn multiplier_of(instrument: &Instrument) -> Result<Decimal, RejectReason> {
    Facts::table(instrument)
        .multiplier
        .ok_or_else(|| RejectReason::OptionShapeUnrecognized {
            detail: format!(
                "underlying {:?} is not a standard OCC root (a digit marks an adjusted or \
                 mini contract; lowercase or empty is unspellable)",
                match instrument {
                    Instrument::Option { root, .. } => root.clone(),
                    other => other.id(),
                }
            ),
        })
}

/// Rule 5's single-instrument close side: `Some((capacity, working_close))` when `intent`
/// REDUCES the account's filled net on its equity, future or crypto key, `None` when it opens
/// or adds.
///
/// Only a plain order qualifies. A bracket/OTO/OCO carries
/// protective children that open exposure of their own, so it stays on the open
/// arm -- but a WORKING one on the same side consumes close capacity here,
/// which is `working_reducing_qty`'s own over-counting direction.
fn single_close(proj: &Projections, intent: &OrderIntent) -> Option<(Decimal, Decimal)> {
    let OrderKind::Order {
        instrument:
            key @ (Instrument::Equity { .. } | Instrument::Future { .. } | Instrument::Crypto { .. }),
        side,
        entry: Some(_),
        exits,
        ..
    } = &intent.kind
    else {
        return None;
    };
    if !exits.is_empty() {
        return None;
    }
    // The FILLED net, signed -- the same store the seat's own book is folded
    // from. `held` (the open arm's) is gross and cannot say which side reduces.
    let net = proj.expected_qty(&intent.account, key);
    if net.is_zero()
        || *side
            != if net.is_sign_negative() {
                Side::Buy
            } else {
                Side::Sell
            }
    {
        return None;
    }
    Some((
        net.abs(),
        proj.working_reducing_qty(&intent.account, key, *side),
    ))
}

/// Map a JOURNAL-side [`crate::projection::ProjectionOverflow`] onto the
/// gate's refusal taxonomy. Types as [`RejectReason::ArithmeticOverflow`] --
/// the same variant the four intent-side sites use, because it IS the same
/// failure ("the gate could not COMPLETE a money-path computation") and because
/// the escalation this site is destined for needs its own variant AND the
/// actor's halt latch in one commit, not a variant now and a latch later (see
/// the escalation decision recorded in `evaluate`).
///
/// The `detail` deliberately names the projection accumulator, the account and
/// the key, so the journaled reject already carries the
/// PROVENANCE the escalation will key on -- a journal-side refusal is
/// distinguishable from an intent-side one in the forensic record today, before
/// the halt exists.
fn projection_overflow_reject(e: crate::projection::ProjectionOverflow) -> RejectReason {
    RejectReason::ArithmeticOverflow {
        detail: format!(
            "JOURNAL-SIDE: {} -- the projection fold produced a value the gate \
             cannot represent, so it will not size a risk check from it",
            e.detail
        ),
    }
}

/// Checked `Decimal` subtraction for EVERY money-path computation in this file.
///
/// WHY this exists: `rust_decimal`'s `Sub`/`Mul` operators **panic** on overflow
/// (they do not saturate and do not wrap): with a `Decimal::MAX` strike BOTH the
/// condor arm and the vertical arm would unwind with "Multiplication overflowed".
/// A panic inside `RiskGate::evaluate` unwinds the account actor, i.e. the
/// "silent zombie process" failure the `AttributionContradiction` note in this file
/// exists to prevent, so the gate must reject rather than unwind.
///
/// NAMED `gate_` NOT `dr_`: the same helpers also carry rule 4's scalar
/// `qty * ref_price`, which has no legs, no option, and no defined risk -- so a
/// `dr_`/"defined-risk" name would be false at that call site.
///
/// Direction-safe by construction: an unrepresentable intermediate can only ever
/// REFUSE an order, never admit one. The value is what BOUNDS the risk, and a
/// risk the gate cannot represent is a risk it must not admit. For every
/// representable input the result is exactly the `-` operator's, so no realistic
/// order changes disposition in either direction (pinned by
/// `condor_max_loss_canonical_is_2713` and the rest of the gate battery).
///
/// Types as [`RejectReason::ArithmeticOverflow`] -- see that variant for why "the
/// computation could not complete" is deliberately NOT folded into
/// `OptionShapeUnrecognized` (its former home) or `DefinedRiskCap`.
fn gate_checked_sub(a: Decimal, b: Decimal, what: &str) -> Result<Decimal, RejectReason> {
    a.checked_sub(b)
        .ok_or_else(|| RejectReason::ArithmeticOverflow {
            detail: format!(
                "gate arithmetic overflowed computing {what} ({a} - {b}); \
                 a value the gate cannot represent is one it will not admit"
            ),
        })
}

/// Checked `Decimal` addition for every money-path computation in this file.
/// Same rationale and same direction-safety as [`gate_checked_sub`]: rule 5's
/// `held + qty` and `qty + working_close` are the projected quantities the
/// limit/capacity comparisons bound, so a projection too large to represent is
/// necessarily larger than any representable limit -- refusing is the same
/// verdict the comparison would have reached.
fn gate_checked_add(a: Decimal, b: Decimal, what: &str) -> Result<Decimal, RejectReason> {
    a.checked_add(b)
        .ok_or_else(|| RejectReason::ArithmeticOverflow {
            detail: format!(
                "gate arithmetic overflowed computing {what} ({a} + {b}); \
                 a value the gate cannot represent is one it will not admit"
            ),
        })
}

/// Checked `Decimal` multiplication for every money-path computation in this
/// file. Same rationale and same direction-safety as [`gate_checked_sub`].
fn gate_checked_mul(a: Decimal, b: Decimal, what: &str) -> Result<Decimal, RejectReason> {
    a.checked_mul(b)
        .ok_or_else(|| RejectReason::ArithmeticOverflow {
            detail: format!(
                "gate arithmetic overflowed computing {what} ({a} * {b}); \
                 a value the gate cannot represent is one it will not admit"
            ),
        })
}

/// The 4-leg iron-condor arm of [`defined_risk_max_loss`]. Returns per-contract
/// max loss in POINTS (`max(call_width, put_width) - credit`); the caller applies
/// the multiplier. `legs.len() == 4` is guaranteed by the caller's dispatch.
///
/// Behaviourally identical to the pre-vertical `condor_max_loss` checklist, in
/// the same order; only the leg-count check and the multiplication
/// moved to the dispatcher.
fn condor_max_loss_points(legs: &[Contract], net: &NetPrice) -> Result<Decimal, RejectReason> {
    // All Open (open-side self-compute; a mixed/close effect is not a
    // recognized open condor).
    if legs.iter().any(|l| l.effect != PositionIntentEffect::Open) {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: "iron condor open requires every leg effect == Open".to_string(),
        });
    }
    // Every ratio == 1 (no ratio/back spreads).
    if legs.iter().any(|l| l.ratio != 1) {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: "iron condor requires every leg ratio == 1".to_string(),
        });
    }
    // One shared expiry (no calendar/diagonal).
    let first_expiry = match legs.first() {
        Some(l) => l.expiry,
        // Unreachable after the len==4 check; never panic.
        None => {
            return Err(RejectReason::OptionShapeUnrecognized {
                detail: "iron condor has no legs".to_string(),
            });
        }
    };
    if legs.iter().any(|l| l.expiry != first_expiry) {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: "iron condor legs must all share one expiry".to_string(),
        });
    }
    // Partition by right; exactly 2 calls + 2 puts (identify by right,
    // NEVER by vector position).
    let calls: Vec<&Contract> = legs
        .iter()
        .filter(|l| l.right == OptionRight::Call)
        .collect();
    let puts: Vec<&Contract> = legs
        .iter()
        .filter(|l| l.right == OptionRight::Put)
        .collect();
    if calls.len() != 2 || puts.len() != 2 {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: format!(
                "iron condor requires exactly 2 calls + 2 puts, got {} call / {} put",
                calls.len(),
                puts.len()
            ),
        });
    }
    // Call wing = one Sell (short) + one Buy (long); long strike ABOVE
    // short strike. Width by strike compare.
    let (short_call, long_call) = partition_wing(&calls, "call")?;
    if long_call.strike <= short_call.strike {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: format!(
                "call wing not long-above-short: long {} <= short {}",
                long_call.strike, short_call.strike
            ),
        });
    }
    let call_width = gate_checked_sub(long_call.strike, short_call.strike, "condor call width")?;
    // Put wing = one Sell (short) + one Buy (long); long strike BELOW
    // short strike.
    let (short_put, long_put) = partition_wing(&puts, "put")?;
    if long_put.strike >= short_put.strike {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: format!(
                "put wing not long-below-short: long {} >= short {}",
                long_put.strike, short_put.strike
            ),
        });
    }
    let put_width = gate_checked_sub(short_put.strike, long_put.strike, "condor put width")?;
    // Non-inverted body, STRICT. `short_put.strike >= short_call.strike`
    // (fly-equality OR strictly inverted) makes the max-loss formula understate
    // the true loss -- reject (cost-free per measurement: min body gap 15.0 across all
    // 2134 fixture days, so 0 legitimate entries lost).
    if short_put.strike >= short_call.strike {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: format!(
                "inverted/fly body: short_put {} >= short_call {} (max-loss formula would understate)",
                short_put.strike, short_call.strike
            ),
        });
    }
    // Net must be a strictly-positive Credit.
    let credit = match net {
        NetPrice::Credit(c) if *c > Decimal::ZERO => *c,
        NetPrice::Credit(c) => {
            return Err(RejectReason::OptionShapeUnrecognized {
                detail: format!("iron condor credit must be > 0, got {c}"),
            });
        }
        NetPrice::Debit(_) | NetPrice::Even => {
            return Err(RejectReason::OptionShapeUnrecognized {
                detail: format!("iron condor open must be a Credit, got {net:?}"),
            });
        }
    };
    // Per-contract max-loss points = max(call_width, put_width) -
    // credit; must be > 0. `credit >= max width` is an impossible
    // "guaranteed-profit" condor (M <= 0) = corrupt construction, reject.
    let max_width = call_width.max(put_width);
    let m_points = gate_checked_sub(max_width, credit, "condor max-loss points")?;
    if m_points <= Decimal::ZERO {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: format!(
                "non-positive max-loss: credit {credit} >= max wing width {max_width} (impossible guaranteed-profit condor)"
            ),
        });
    }
    // Per-contract max-loss in POINTS. The caller multiplies by the multiplier
    // to reach DOLLARS, matching a seat's `ref_price` semantics
    // (`(max_width - credit) * 100`, dollars, per contract).
    Ok(m_points)
}

/// The 2-leg SAME-RIGHT VERTICAL arm of [`defined_risk_max_loss`]: the credit
/// wing a seat re-sells once after a stop bought it back, or a
/// debit vertical. Returns per-contract max loss in POINTS (`width - credit`, or
/// the debit paid); the caller applies the multiplier. `legs.len() == 2` is guaranteed by the caller's dispatch.
///
/// # The mixed-right hazard this arm exists to refuse
/// A 2-leg option order is defined-risk ONLY IF BOTH LEGS SHARE ONE `right`. A
/// short call + long put (or short put + long call) is a synthetic/strangle
/// shape whose short leg is UNBOUNDED -- there is no long of the SAME right to
/// cap it. Partitioning such a pair by `side` and subtracting its strikes yields
/// a MEANINGLESS "width", which would admit an unbounded position through the
/// very rule that exists to prevent one. The condor arm is immune to this only
/// because it separately demands exactly 2 calls AND exactly 2 puts; this arm has
/// no such structural backstop, so it imposes the shared-right check ITSELF,
/// BEFORE any side partition or strike arithmetic. Pinned both ways by
/// `v_mixed_right_short_call_long_put_rejects` and
/// `v_mixed_right_short_put_long_call_rejects`.
///
/// # There is NO body / non-inversion check here -- deliberate, not an oversight
/// The condor's non-inverted-body check has NO analogue for a vertical:
/// a single vertical HAS no body. There is no second wing to invert against and
/// no cross-wing term -- its max loss is EXACTLY `width - credit` (or the
/// debit). Do not "fix" the absence of that check here; there is nothing for it to
/// compare.
fn vertical_max_loss_points(legs: &[Contract], net: &NetPrice) -> Result<Decimal, RejectReason> {
    // All Open. An all-Close vertical never reaches here
    // (rule 4a exempts it, and the kernel prices an unpriced close off its net),
    // so a Close leg here is a mixed-effect roll or a malformed open.
    if legs.iter().any(|l| l.effect != PositionIntentEffect::Open) {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: "vertical open requires every leg effect == Open".to_string(),
        });
    }
    // Every ratio == 1 (no ratio/back spreads -- a ratio
    // leg breaks the width-is-the-cap identity).
    if legs.iter().any(|l| l.ratio != 1) {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: "vertical requires every leg ratio == 1".to_string(),
        });
    }
    // One shared expiry (no calendar/diagonal -- legs of
    // different expiries do not cap each other at expiration).
    let first = match legs.first() {
        Some(l) => l,
        // Unreachable after the caller's len==2 dispatch; never panic.
        None => {
            return Err(RejectReason::OptionShapeUnrecognized {
                detail: "vertical has no legs".to_string(),
            });
        }
    };
    if legs.iter().any(|l| l.expiry != first.expiry) {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: "vertical legs must all share one expiry".to_string(),
        });
    }
    // THE HAZARD GUARD -- see the note above. Both legs MUST share ONE
    // right, checked BEFORE the side partition and BEFORE any strike
    // subtraction, so a synthetic can never reach the width arithmetic.
    let right = first.right;
    if legs.iter().any(|l| l.right != right) {
        return Err(RejectReason::OptionShapeUnrecognized {
            detail: "2-leg defined-risk requires both legs share one right; a mixed call/put \
                     pair is a synthetic whose short leg is unbounded, not a vertical"
                .to_string(),
        });
    }
    // Exactly one Sell (short) + one Buy (long), via
    // the SAME helper the condor wings use -- identified by `side`, NEVER by
    // vector position. Two shorts (an unbounded naked pair) reject here.
    let wing: Vec<&Contract> = legs.iter().collect();
    let (short, long) = partition_wing(&wing, "vertical")?;
    // Orientation decides the kind. A long FURTHER OTM than the short
    // (call above, put below) caps the short: a CREDIT vertical. A long NEARER
    // the money (call below, put above) is a DEBIT vertical. Equal strikes is
    // neither. `credit_width` is `None` for a debit vertical; the width is
    // derived from the ordering just validated.
    let credit_width = match right {
        OptionRight::Call if long.strike > short.strike => Some(gate_checked_sub(
            long.strike,
            short.strike,
            "call vertical width",
        )?),
        OptionRight::Put if long.strike < short.strike => Some(gate_checked_sub(
            short.strike,
            long.strike,
            "put vertical width",
        )?),
        _ if long.strike != short.strike => None,
        _ => {
            return Err(RejectReason::OptionShapeUnrecognized {
                detail: format!(
                    "vertical has zero width: long {} == short {}",
                    long.strike, short.strike
                ),
            });
        }
    };
    // The net's sign must match the orientation, strictly
    // positive. A debit vertical's max loss is the debit paid.
    let m_points = match (credit_width, net) {
        (None, NetPrice::Debit(d)) if *d > Decimal::ZERO => *d,
        (Some(width), NetPrice::Credit(c)) if *c > Decimal::ZERO => {
            // Width - credit must be > 0. `credit >= width`
            // is an impossible "guaranteed-profit" vertical = corrupt construction.
            let m = gate_checked_sub(width, *c, "vertical max-loss points")?;
            if m <= Decimal::ZERO {
                return Err(RejectReason::OptionShapeUnrecognized {
                    detail: format!(
                        "non-positive max-loss: credit {c} >= width {width} (impossible \
                         guaranteed-profit vertical)"
                    ),
                });
            }
            m
        }
        _ => {
            let kind = if credit_width.is_some() {
                "credit"
            } else {
                "debit"
            };
            return Err(RejectReason::OptionShapeUnrecognized {
                detail: format!(
                    "{kind} vertical (long {} / short {}) needs a strictly positive {kind} \
                     net, got {net:?}",
                    long.strike, short.strike
                ),
            });
        }
    };
    Ok(m_points)
}

/// Partition a same-right wing into `(short = the one Sell, long = the one Buy)`.
/// Rejects a wing that is not exactly one Sell + one Buy (e.g. two shorts) --
/// legs identified by `side`, NEVER by position. Pure; no panic.
fn partition_wing<'a>(
    wing: &[&'a Contract],
    label: &str,
) -> Result<(&'a Contract, &'a Contract), RejectReason> {
    let mut short: Option<&'a Contract> = None;
    let mut long: Option<&'a Contract> = None;
    for &leg in wing {
        match leg.side {
            Side::Sell if short.is_none() => short = Some(leg),
            Side::Buy if long.is_none() => long = Some(leg),
            // a second same-side leg (two Sells / two Buys) is not a wing.
            _ => {
                return Err(RejectReason::OptionShapeUnrecognized {
                    detail: format!(
                        "{label} wing must be exactly one Sell (short) + one Buy (long)"
                    ),
                });
            }
        }
    }
    match (short, long) {
        (Some(s), Some(l)) => Ok((s, l)),
        _ => Err(RejectReason::OptionShapeUnrecognized {
            detail: format!("{label} wing missing its short or long leg"),
        }),
    }
}

/// The OPTION-ADMISSION leg of the live caps invariant: a position-limit
/// requirement is mandatory for live trading for the sources that can reach rule 4a's
/// all-Close carve-out.
///
/// **The specific failure mode, and nothing wider.** Rule 4a EXEMPTS
/// all-Close intents from the defined-risk self-compute -- deliberately:
/// never block the risk-reducing side. The compensating control for that
/// carve-out is rule 5's close side (`CloseExceedsPosition`), which sizes the
/// close against `close_capacity`. But rule 5 runs **only when the source
/// configures a `position_limits` entry for the underlying**; with no entry the
/// whole `if let Some(limit)` block is skipped and NOTHING verifies that a
/// "close" closes anything. So a source that admits `InstrumentClass::Option` with an
/// EMPTY `position_limits` has the carve-out with its compensating control
/// switched off. That -- and only that -- is what this guard refuses.
///
/// **Why it is a guard and not a comment.** A per-source test pinning one
/// source's limit map protects only that source: a second Option-admitting source
/// inherits nothing from it. Equity- and Future-only sources may ship `{}`, where
/// rule 4a (and therefore this hazard) is structurally unreachable. So the
/// invariant lives in the gate.
///
/// **Scope, stated exactly.** It fires ONLY on a source whose allow-list admits
/// `Option`; every other source is untouched, so this is not a blanket boot
/// assertion. It requires a limit keyed to the SAME ACCOUNT the allow-list
/// admits -- a strict refinement of the "require non-empty `position_limits`"
/// shape, because a map that is non-empty but covers a DIFFERENT account leaves
/// the admitted account exactly as unprotected as an empty one. It does NOT
/// require a specific UNDERLYING: the traded key set is unknowable at parse time
/// (an equity roster rotates nightly, a futures contract key rolls
/// quarterly), so a per-underlying requirement would be a coverage guarantee the
/// config cannot honestly make.
///
/// The class token is derived from `InstrumentClass::Option`'s own `Debug` rendering,
/// the SAME construction `RiskGate::evaluate` uses to build its `want` string --
/// so a rename of the variant can never desync this guard from the matcher it
/// guards.
fn option_position_limit_violations(name: &str, sc: &SourceConfig) -> Vec<String> {
    let option_token = format!("{:?}", InstrumentClass::Option);
    let mut out = Vec::new();
    for entry in &sc.allow {
        // Allow entries are `"<account>/<InstrumentClass>"`; split from the RIGHT so
        // an account id containing a slash cannot be mistaken for the class.
        let Some((account, class)) = entry.rsplit_once('/') else {
            continue;
        };
        if class != option_token {
            continue;
        }
        let prefix = format!("{account}/");
        if !sc.position_limits.keys().any(|k| k.starts_with(&prefix)) {
            out.push(format!(
                "source {name:?}: allow-list admits {entry:?} but position_limits has no \
                 entry for account {account:?} -- an Option-admitting source MUST configure \
                 a per-(account, underlying) cumulative cap. Rule 4a EXEMPTS all-Close \
                 intents from the defined-risk self-compute (never block the risk-reducing \
                 side), and rule 5's close side is the compensating control -- but rule 5 runs \
                 only where a position limit is configured, so without one an all-Close-stamped \
                 intent is admitted with NOTHING verifying it closes anything"
            ));
        }
    }
    out
}

impl GateConfig {
    /// Live explicit-caps invariant (positivity leg). Cap PRESENCE
    /// is enforced by the type (no serde defaults: omitting `notional_cap`,
    /// `max_contracts`, or `position_limits` is a loud parse failure). This
    /// method checks the remaining safety properties for a real-money clock:
    ///
    /// 1. **positivity** -- the per-order caps and `max_ref_price_age_ms` are
    ///    POSITIVE. A zero/negative cap is a dead source (rule 4 / 4b reject
    ///    everything) -- an operator misconfiguration that should surface at boot,
    ///    not at the first intent hours later. A non-positive freshness bound
    ///    refuses EVERY intent from the source and presents as a seat that is
    ///    quietly not trading.
    /// 2. **Option admission** -- a source whose allow-list admits
    ///    `InstrumentClass::Option` MUST configure a `position_limits` entry for the
    ///    admitted account, because rule 5 is the compensating control for rule
    ///    4a's all-Close carve-out and rule 5 runs only where a limit exists.
    ///    See [`option_position_limit_violations`] for the full argument and for
    ///    why it is deliberately narrower than a blanket boot assertion.
    /// 3. **Hours a pair lacks** -- a source with `rth` or `extended` [`SourceConfig::hours`]
    ///    must not admit `Crypto` or `Forex`: neither has such a session, so
    ///    [`crate::hours::admitted`] would refuse every market order on the pair.
    ///
    /// Pure and mode-agnostic. A caller that builds a `GateConfig` holding a seat row for a
    /// live account must call it before `RiskGate::new`, as `taji_trading`'s `SeatGate::bounds`
    /// does for every row on a live account. All violations are reported in one error so the
    /// operator fixes them in a single pass.
    pub fn validate_live_caps(&self) -> Result<(), StadiumError> {
        let mut violations: Vec<String> = Vec::new();
        for (name, sc) in &self.sources {
            if sc.notional_cap <= Decimal::ZERO {
                violations.push(format!(
                    "source {name:?}: notional_cap must be > 0 for live trading (got {})",
                    sc.notional_cap
                ));
            }
            if sc.max_contracts <= Decimal::ZERO {
                violations.push(format!(
                    "source {name:?}: max_contracts must be > 0 for live trading (got {})",
                    sc.max_contracts
                ));
            }
            if sc.max_future_contracts <= Decimal::ZERO {
                violations.push(format!(
                    "source {name:?}: max_future_contracts must be > 0 for live trading (got {})",
                    sc.max_future_contracts
                ));
            }
            if sc.max_ref_price_age_ms <= 0 {
                violations.push(format!(
                    "source {name:?}: max_ref_price_age_ms must be > 0 for live trading (got {}) \
                     -- rule 4 would refuse every intent from this source",
                    sc.max_ref_price_age_ms
                ));
            }
            violations.extend(option_position_limit_violations(name, sc));
            if let Some(hours @ (Hours::Rth | Hours::Extended)) = sc.hours {
                for class in [InstrumentClass::Crypto, InstrumentClass::Forex] {
                    let token = format!("/{class:?}");
                    for entry in sc.allow.iter().filter(|a| a.ends_with(&token)) {
                        violations.push(format!(
                            "source {name:?}: {hours} hours admit {entry:?}, but a {class:?} \
                             pair has no {hours} session"
                        ));
                    }
                }
            }
        }
        if violations.is_empty() {
            Ok(())
        } else {
            Err(StadiumError::Config(format!(
                "live-caps invariant: {}",
                violations.join("; ")
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{AdjustmentBody, Event, EventId, EventKind, TerminalSource, TerminalState};
    use rust_decimal::Decimal;
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::*;

    fn ev(id: i64, stream: &str, kind: EventKind) -> Event {
        Event {
            id: EventId(id),
            stream_id: stream.into(),
            ts: "2026-07-06T14:30:00Z".parse().unwrap(),
            committed_at: "2026-07-06T14:30:00Z".parse().unwrap(),
            kind,
        }
    }

    // Rule 4a rejects every non-recognized OPEN option, so the open-side
    // battery uses the recognized `spx_condor` above. The all-Close XSP helper
    // below is EXEMPT from rule 4a.

    /// 1-leg XSP all-Close (flatten) combo intent. Every leg `effect == Close`,
    /// so `is_all_close` is true and the rule-4a defined-risk block
    /// EXEMPTS it.
    fn xsp_condor_close(
        iid: uuid::Uuid,
        account: &str,
        source: OrderSource,
        qty: Decimal,
    ) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: account.into(),
            source,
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
                    effect: Some(PositionIntentEffect::Close),
                }],
                qty,
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    fn cfg() -> GateConfig {
        toml::from_str(
            r#"
            [sources."seat:demo"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 10
            notional_cap = "250000"
            allow = ["5RH00000/Option"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:demo".position_limits]
        "#,
        )
        .unwrap()
    }
    // Rule 4a is unconditional for every OPEN option Spread, so to exercise
    // rule 4's scalar and rule 5's open side the open-side fixtures are a
    // RECOGNIZED SPX 4-leg condor (`spx_condor*` below) that passes rule 4a; the
    // all-Close battery is EXEMPT and stays on XSP.

    /// The four legs of the canonical SPX iron condor, at `effect`. Strikes
    /// are deliberately NON-ROUND / asymmetric (put wing 22.5 wide, call wing
    /// 28.5 wide) so a strike-position or divisibility bug can't pass by
    /// coincidence. Recognized per-contract max-loss =
    /// `(max(22.5, 28.5) - credit) * 100`.
    fn spx_condor_legs(effect: PositionIntentEffect) -> Vec<Leg> {
        let l = |strike: Decimal, right: OptionRight, side: Side| Leg {
            instrument: Instrument::Option {
                root: "SPX".into(),
                expiry: jiff::civil::date(2026, 7, 6),
                strike,
                right,
            },
            side,
            ratio: 1,
            effect: Some(effect),
        };
        vec![
            l(Decimal::new(4975, 0), OptionRight::Put, Side::Sell), // short put
            l(Decimal::new(49525, 1), OptionRight::Put, Side::Buy), // long put 4952.5
            l(Decimal::new(5005, 0), OptionRight::Call, Side::Sell), // short call
            l(Decimal::new(50335, 1), OptionRight::Call, Side::Buy), // long call 5033.5
        ]
    }

    /// A RECOGNIZED SPX 4-leg iron condor OPEN intent at `qty`. Credit 1.37 (odd
    /// cents), so M = (28.5 - 1.37) * 100 = 2713.00 per contract; `ref_price` is
    /// stamped HONESTLY at M per share (27.13) so the rule-4a cross-check passes and the tests
    /// reach their original downstream rule.
    fn spx_condor(
        iid: uuid::Uuid,
        account: &str,
        source: OrderSource,
        qty: Decimal,
    ) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: account.into(),
            source,
            ref_price: Decimal::new(2713, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: spx_condor_legs(PositionIntentEffect::Open),
                qty,
                net: NetPrice::Credit(Decimal::new(137, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    /// The all-Close (buy-back) sibling of `spx_condor`: every leg `effect ==
    /// Close`, so `is_all_close` is true and rule 4a EXEMPTS it. Net Debit
    /// is realistic for a buy-back and irrelevant to the exemption.
    fn spx_condor_close(
        iid: uuid::Uuid,
        account: &str,
        source: OrderSource,
        qty: Decimal,
    ) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: account.into(),
            source,
            ref_price: Decimal::new(2713, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: spx_condor_legs(PositionIntentEffect::Close),
                qty,
                net: NetPrice::Debit(Decimal::new(50, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    /// `cfg()` with the limit-4 pin rekeyed to the RECOGNIZED underlying:
    /// limit 4 on `5RH00000/SPX` (the open-side battery's SPX twin of
    /// `cfg_limit4`, which stays XSP for the exempt all-Close battery).
    fn cfg_spx_limit4() -> GateConfig {
        let mut c = cfg();
        c.sources
            .get_mut("seat:demo")
            .unwrap()
            .position_limits
            .insert("5RH00000/SPX".into(), Decimal::new(4, 0));
        c
    }

    fn intent() -> OrderIntent {
        spx_condor(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::ONE,
        )
    }

    #[test]
    fn a_rowless_human_or_exit_order_of_any_size_passes_and_a_seat_does_not() {
        let g = RiskGate::new(GateConfig {
            sources: BTreeMap::new(),
        });
        let now = "2026-07-06T15:00:00Z".parse().unwrap();
        for source in [
            OrderSource::Human,
            OrderSource::Exit(Box::new(OrderSource::Human)),
            OrderSource::Exit(Box::new(OrderSource::Seat("demo".into()))),
            OrderSource::Seat("demo".into()),
        ] {
            let mut i = eq_intent_xsp(dec("10000"));
            i.ref_price = dec("1000000");
            i.source = source.clone();
            let r = g.evaluate(&i, now, None, &mut RateState::default());
            if matches!(source, OrderSource::Seat(_)) {
                assert!(
                    matches!(r, Err(RejectReason::NotAllowlisted { .. })),
                    "{r:?}"
                );
            } else {
                assert_eq!(r, Ok(()), "{source:?}");
            }
        }
    }

    #[test]
    fn not_allowlisted_rejects() {
        let mut c = cfg();
        c.sources.get_mut("seat:demo").unwrap().allow = vec![]; // deny-by-default
        let g = RiskGate::new(c);
        let r = g.evaluate(
            &intent(),
            "2026-07-06T14:29:56Z".parse().unwrap(),
            None,
            &mut RateState::default(),
        );
        assert!(matches!(r, Err(RejectReason::NotAllowlisted { .. })));
    }

    #[test]
    fn stale_ref_price_rejects() {
        let g = RiskGate::new(cfg()); // max_ref_price_age_ms = 5000
        // ref_price_asof = 14:29:55; now = 14:30:05 => 10_000 ms > 5_000.
        let r = g.evaluate(
            &intent(),
            "2026-07-06T14:30:05Z".parse().unwrap(),
            Some(&Projections::default()),
            &mut RateState::default(),
        );
        assert_eq!(
            r,
            Err(RejectReason::StaleRefPrice {
                age_ms: 10_000,
                max_age_ms: 5_000
            })
        );
    }

    /// THE criterion: rule 4's freshness bound is per SOURCE, and two sources holding
    /// different bounds are each measured against their OWN.
    ///
    /// The two arms are chosen so that neither passes for the wrong reason. Both intents are the
    /// same age (30_000 ms) against the same `now`, and the ONLY thing that differs is which
    /// source they name. `tight` (20_000) must refuse; `loose` (90_000) must admit. If the gate
    /// ever reverted to a single venue-wide bound, one of the two would flip whichever value that
    /// slot held — a shared bound cannot produce this pair of verdicts.
    ///
    /// The reject's `max_age_ms` is asserted too, and that is not decoration: it is the only field
    /// on `RejectReason::StaleRefPrice` that says WHICH bound refused (the variant carries no
    /// `source`), so a gate reading the wrong source's config could still refuse and would be
    /// caught here rather than read as correct.
    #[test]
    fn two_sources_with_different_bounds_are_each_measured_against_their_own() {
        let cfg: GateConfig = toml::from_str(
            r#"
            [sources."seat:tight"]
            kill = false
            max_ref_price_age_ms = 20000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["5RH00000/Equity"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:tight".position_limits]
            [sources."seat:loose"]
            kill = false
            max_ref_price_age_ms = 90000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["5RH00000/Equity"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:loose".position_limits]
        "#,
        )
        .expect("the fixture parses");
        let g = RiskGate::new(cfg);
        let now: jiff::Timestamp = "2026-07-06T14:30:25Z".parse().expect("valid instant");
        // Both stamped 14:29:55, so both are exactly 30_000 ms old at `now`.
        let from = |seat: &str| {
            let mut i = eq_intent_xsp(Decimal::ONE);
            i.source = OrderSource::Seat(seat.into());
            i
        };

        assert_eq!(
            g.evaluate(
                &from("tight"),
                now,
                Some(&Projections::default()),
                &mut RateState::default()
            ),
            Err(RejectReason::StaleRefPrice {
                age_ms: 30_000,
                max_age_ms: 20_000
            }),
            "the tight source must be refused against ITS OWN 20s bound, and the reject must \
             report that bound rather than the other source's"
        );
        g.evaluate(
            &from("loose"),
            now,
            Some(&Projections::default()),
            &mut RateState::default(),
        )
        .expect(
            "the loose source's 90s bound admits the SAME 30s age the tight one refuses. A \
                 rejection here means the bound is not per-source: one venue-wide slot cannot \
                 produce both verdicts",
        );
    }

    /// The other half of the move: `[gate] max_ref_price_age_ms` at the VENUE level is not
    /// tolerated, ignored, or defaulted — it does not parse. `GateConfig` is
    /// `deny_unknown_fields`, so a config written with a venue-level bound loud-fails at load rather
    /// than reaching the gate with a bound nobody set.
    ///
    /// The positive control is deliberate: the same text WITHOUT the stray key must parse, so this
    /// cannot pass on some unrelated syntax error and prove nothing.
    #[test]
    fn a_venue_level_freshness_bound_is_a_parse_failure_with_no_fallback() {
        let good = r#"
            [sources."seat:demo"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 10
            notional_cap = "250000"
            allow = ["5RH00000/Option"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:demo".position_limits]
        "#;
        toml::from_str::<GateConfig>(good).expect("the positive control must parse");

        let old_shape = good.replacen(
            "[sources.\"seat:demo\"]\n",
            "max_ref_price_age_ms = 60000\n[sources.\"seat:demo\"]\n",
            1,
        );
        let err = toml::from_str::<GateConfig>(&old_shape)
            .expect_err("a venue-level max_ref_price_age_ms must REFUSE, never be ignored");
        assert!(
            err.to_string().contains("max_ref_price_age_ms"),
            "the refusal must name the offending key so an operator can move it: {err}"
        );

        // And the source-level key is REQUIRED: omitting it is the defaulted-cap shape (a money-path
        // bound that appears by default is one nobody chose), so it must refuse too.
        let missing = good.replace("            max_ref_price_age_ms = 5000\n", "");
        assert_ne!(
            missing, good,
            "fixture drifted: the source-level key was not found"
        );
        toml::from_str::<GateConfig>(&missing)
            .expect_err("an omitted per-source max_ref_price_age_ms must REFUSE, never default");

        // `capped_only` is required for the same reason: which way rule 5 reads a miss is chosen.
        let uncapped = good.replace("            capped_only = false\n", "");
        assert_ne!(uncapped, good, "fixture drifted: capped_only was not found");
        let err = toml::from_str::<GateConfig>(&uncapped)
            .expect_err("an omitted capped_only must REFUSE, never default");
        assert!(err.to_string().contains("capped_only"), "{err}");
    }

    /// The live-caps boot guard covers the freshness bound, per source. A non-positive value
    /// refuses EVERY intent from that source (the seat presents as merely quiet).
    #[test]
    fn validate_live_caps_refuses_a_non_positive_freshness_bound_per_source() {
        let mut c = cfg();
        c.sources
            .get_mut("seat:demo")
            .expect("the fixture source")
            .max_ref_price_age_ms = 0;
        let msg = c
            .validate_live_caps()
            .expect_err("a zero freshness bound must not pass live validation")
            .to_string();
        assert!(msg.contains("seat:demo"), "names the source: {msg}");
        assert!(
            msg.contains("max_ref_price_age_ms"),
            "names the bound: {msg}"
        );
        // ANTI-VACUITY. `cfg()` also trips the Option-position-limit leg, so "it errored"
        // proves nothing on its own: the SAME fixture with the bound left positive must produce a
        // message that does NOT mention this bound. Without this, a `validate_live_caps` that had
        // never learned about `max_ref_price_age_ms` would still fail the assertions above via a
        // substring of the Option-admission text, which is the class of guard that fails green.
        let other = cfg()
            .validate_live_caps()
            .expect_err("the fixture trips Option admission either way -- that is what makes this control real")
            .to_string();
        assert!(
            !other.contains("max_ref_price_age_ms"),
            "with a POSITIVE bound the freshness leg must be silent; if it is not, the assertions \
             above were satisfied by unrelated text: {other}"
        );
    }

    #[test]
    fn notional_cap_rejects_when_over() {
        // The scalar NotionalCap (rule 4, after 4a) still binds -- for an
        // OVER-CONSERVATIVE seat that OVERSTATES `ref_price` above the true
        // max-loss (a harmless residual). M = 2713; ref_price overstated to
        // 50.00 a share. cap = 4000 => M-cap (2713 <= 4000) and the 4a cross-check
        // (5000 >= 2713) both PASS, but the scalar 1 x 5000 = 5000 > 4000 fires
        // NotionalCap. (A non-overstated option would fire DefinedRiskCap at 4a
        // first -- see `over_wide_condor_rejects_defined_risk_cap`.)
        let mut c = cfg();
        c.sources.get_mut("seat:demo").unwrap().notional_cap = Decimal::new(4000, 0);
        let g = RiskGate::new(c);
        let mut over = spx_condor(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::ONE,
        );
        over.ref_price = Decimal::new(5000, 2); // overstated above M = 27.13 a share
        let r = g.evaluate(
            &over,
            "2026-07-06T14:29:56Z".parse().unwrap(),
            Some(&Projections::default()),
            &mut RateState::default(),
        );
        assert!(matches!(r, Err(RejectReason::NotionalCap { .. })));
    }

    #[test]
    fn projection_unavailable_fails_closed() {
        // A position-limit-bearing source with proj=None must reject, never bypass.
        let mut c = cfg();
        c.sources
            .get_mut("seat:demo")
            .unwrap()
            .position_limits
            .insert("5RH00000/SPX".into(), Decimal::new(4, 0));
        let g = RiskGate::new(c);
        let r = g.evaluate(
            &intent(),
            "2026-07-06T14:29:56Z".parse().unwrap(),
            None,
            &mut RateState::default(),
        );
        assert_eq!(r, Err(RejectReason::ProjectionUnavailable));
    }

    #[test]
    fn rate_limit_rejects_after_budget() {
        let g = RiskGate::new(cfg()); // max 10/min
        let mut rate = RateState::default();
        let now: jiff::Timestamp = "2026-07-06T14:29:56Z".parse().unwrap();
        for _ in 0..10 {
            g.evaluate(&intent(), now, Some(&Projections::default()), &mut rate)
                .unwrap();
        }
        let r = g.evaluate(&intent(), now, Some(&Projections::default()), &mut rate);
        assert!(matches!(
            r,
            Err(RejectReason::RateLimited {
                max_per_minute: 10,
                ..
            })
        ));
    }

    /// REGRESSION (filled positions vanish): fold a 4-contract XSP
    /// condor through ack -> Filled terminal, then evaluate a NEW 1-contract
    /// XSP condor against a limit of 4. Must reject at projected=5. On current
    /// (unfixed) code, `source_exposure` nets ack(+4)/terminate(-4) to 0, so
    /// this wrongly returns Ok — proving the bug.
    #[test]
    fn position_limit_counts_filled_positions() {
        let iid = taji_brokerage::ids::mint("intent");
        let account = "5RH00000";
        let source = OrderSource::Seat("demo".into());
        let evs = vec![
            ev(
                1,
                account,
                EventKind::IntentReceived {
                    intent: spx_condor(iid, account, source.clone(), Decimal::new(4, 0)),
                },
            ),
            ev(
                2,
                account,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            ),
            ev(
                3,
                account,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "o1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
        ];
        let proj = Projections::from_events(&evs);

        let mut c = cfg();
        c.sources
            .get_mut("seat:demo")
            .unwrap()
            .position_limits
            .insert("5RH00000/SPX".into(), Decimal::new(4, 0));
        let g = RiskGate::new(c);

        let new_intent = spx_condor(
            taji_brokerage::ids::mint("intent"),
            account,
            source,
            Decimal::ONE,
        );
        let r = g.evaluate(
            &new_intent,
            "2026-07-06T14:29:56Z".parse().unwrap(),
            Some(&proj),
            &mut RateState::default(),
        );
        let err = r.unwrap_err();
        assert!(matches!(
            err,
            RejectReason::PositionLimit { projected, limit }
                if projected == Decimal::from(5) && limit == Decimal::from(4)
        ));
    }

    /// Regression: a 4-contract open + 4-contract all-Close flatten must
    /// NOT leave phantom exposure at the gate. On the old monotonic `held`
    /// fold, the flatten never decremented, so a subsequent 4-contract open
    /// would wrongly reject at projected=8 against a limit of 4. Fixed code
    /// nets `held` back to 0 across the flatten, so the new open is admitted
    /// at projected=4 (== limit, not over it).
    #[test]
    fn position_limit_admits_reentry_after_all_close_flatten() {
        let iid_open = taji_brokerage::ids::mint("intent");
        let iid_flat = taji_brokerage::ids::mint("intent");
        let account = "5RH00000";
        let source = OrderSource::Seat("demo".into());
        let evs = vec![
            ev(
                1,
                account,
                EventKind::IntentReceived {
                    intent: spx_condor(iid_open, account, source.clone(), Decimal::new(4, 0)),
                },
            ),
            ev(
                2,
                account,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid_open,
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            ),
            ev(
                3,
                account,
                EventKind::OrderTerminated {
                    intent_id: iid_open,
                    order_id: "o1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
            ev(
                4,
                account,
                EventKind::IntentReceived {
                    intent: spx_condor_close(iid_flat, account, source.clone(), Decimal::new(4, 0)),
                },
            ),
            ev(
                5,
                account,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid_flat,
                    broker: "third".into(),
                    order_id: "o2".into(),
                },
            ),
            ev(
                6,
                account,
                EventKind::OrderTerminated {
                    intent_id: iid_flat,
                    order_id: "o2".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
        ];
        let proj = Projections::from_events(&evs);

        let mut c = cfg();
        c.sources
            .get_mut("seat:demo")
            .unwrap()
            .position_limits
            .insert("5RH00000/SPX".into(), Decimal::new(4, 0));
        let g = RiskGate::new(c);

        let new_intent = spx_condor(
            taji_brokerage::ids::mint("intent"),
            account,
            source,
            Decimal::new(4, 0),
        );
        let r = g.evaluate(
            &new_intent,
            "2026-07-06T14:29:56Z".parse().unwrap(),
            Some(&proj),
            &mut RateState::default(),
        );
        assert_eq!(
            r,
            Ok(()),
            "held nets to 0 after the all-Close flatten; new 4-ct open projects 4, not a phantom 8"
        );
    }

    /// REGRESSION (wrong key scope): an unrelated OPEN 50-contract
    /// position on a DIFFERENT underlying (XSP) on the same account+source must
    /// not count toward the SPX limit. On the buggy code, `source_exposure`
    /// aggregates across ALL underlyings for the source, so this wrongly rejects.
    /// (The EVALUATED intent is a recognized SPX condor so it passes
    /// rule 4a; the cross-underlying held position stays XSP to preserve the
    /// scoping contrast -- held positions never pass through rule 4a.)
    #[test]
    fn position_limit_scoped_to_underlying() {
        let iid = taji_brokerage::ids::mint("intent");
        let account = "5RH00000";
        let source = OrderSource::Seat("demo".into());
        let other_underlying_intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: account.into(),
            source: source.clone(),
            ref_price: Decimal::new(4000, 0),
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
                qty: Decimal::new(50, 0),
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        let evs = vec![
            ev(
                1,
                account,
                EventKind::IntentReceived {
                    intent: other_underlying_intent,
                },
            ),
            ev(
                2,
                account,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            ),
        ];
        let proj = Projections::from_events(&evs);

        let mut c = cfg();
        c.sources
            .get_mut("seat:demo")
            .unwrap()
            .position_limits
            .insert("5RH00000/SPX".into(), Decimal::new(4, 0));
        let g = RiskGate::new(c);

        let new_intent = spx_condor(
            taji_brokerage::ids::mint("intent"),
            account,
            source,
            Decimal::ONE,
        );
        let r = g.evaluate(
            &new_intent,
            "2026-07-06T14:29:56Z".parse().unwrap(),
            Some(&proj),
            &mut RateState::default(),
        );
        assert_eq!(
            r,
            Ok(()),
            "XSP exposure on the same source must not count toward the SPX limit"
        );
    }

    /// A held position on one account must not count toward another
    /// account's position limit, even under the same source.
    #[test]
    fn position_limit_scoped_to_account() {
        let iid = taji_brokerage::ids::mint("intent");
        let source = OrderSource::Seat("demo".into());
        let evs = vec![
            ev(
                1,
                "5RH00000",
                EventKind::IntentReceived {
                    intent: spx_condor(iid, "5RH00000", source.clone(), Decimal::new(4, 0)),
                },
            ),
            ev(
                2,
                "5RH00000",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            ),
            ev(
                3,
                "5RH00000",
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "o1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
        ];
        let proj = Projections::from_events(&evs);

        let mut c = cfg();
        {
            let sc = c.sources.get_mut("seat:demo").unwrap();
            sc.allow.push("9OTHER0000/Option".into());
            sc.position_limits
                .insert("9OTHER0000/SPX".into(), Decimal::new(4, 0));
        }
        let g = RiskGate::new(c);

        let new_intent = spx_condor(
            taji_brokerage::ids::mint("intent"),
            "9OTHER0000",
            source,
            Decimal::ONE,
        );
        let r = g.evaluate(
            &new_intent,
            "2026-07-06T14:29:56Z".parse().unwrap(),
            Some(&proj),
            &mut RateState::default(),
        );
        assert_eq!(
            r,
            Ok(()),
            "held position on a different account must not count toward this account's limit"
        );
    }

    /// Drives the `MaxContracts` reject branch with nonzero data.
    #[test]
    fn max_contracts_rejects_oversized_combo() {
        let mut c = cfg();
        c.sources.get_mut("seat:demo").unwrap().max_contracts = Decimal::new(5, 0);
        let g = RiskGate::new(c);
        let big_intent = spx_condor(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(10, 0),
        );
        let r = g.evaluate(
            &big_intent,
            "2026-07-06T14:29:56Z".parse().unwrap(),
            Some(&Projections::default()),
            &mut RateState::default(),
        );
        let err = r.unwrap_err();
        assert!(matches!(
            err,
            RejectReason::MaxContracts { requested, max }
                if requested == Decimal::from(10) && max == Decimal::from(5)
        ));
    }

    /// A single-leg futures market intent for the given source/account.
    fn future_intent(account: &str, source: OrderSource, qty: Decimal) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: account.into(),
            source,
            ref_price: Decimal::new(21000, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 12,
                },
                side: Side::Buy,
                qty,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Ioc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    /// Rule 4 bounds a future by contract count alone: 1 MNQ at $61,128 passes a $50,000 dollar
    /// cap, 3 MNQ is refused against `max_future_contracts`, and an equity over the dollar cap is
    /// still `NotionalCap`.
    #[test]
    fn rule_4_caps_a_future_by_contracts_not_dollars() {
        let cfg: GateConfig = toml::from_str(
            r#"
            [sources."seat:beta"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 240
            notional_cap = "50000"
            max_contracts = "1000"
            max_future_contracts = "2"
            allow = ["acct-01/Future", "acct-1/Equity"]
            [sources."seat:beta".position_limits]
            "#,
        )
        .expect("fixture parses");
        let gate = RiskGate::new(cfg);
        let now: jiff::Timestamp = "2026-07-06T14:29:56Z".parse().expect("valid instant");
        let mnq = |qty: i64| {
            let mut i = future_intent(
                "acct-01",
                OrderSource::Seat("beta".into()),
                Decimal::from(qty),
            );
            i.ref_price = Decimal::from(30_564);
            if let OrderKind::Order { instrument, .. } = &mut i.kind {
                *instrument = Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 12,
                };
            }
            i
        };

        assert_eq!(
            gate.evaluate(
                &mnq(1),
                now,
                Some(&Projections::default()),
                &mut RateState::default()
            ),
            Ok(()),
            "1 MNQ is $61,128 and no dollar cap applies to a future"
        );
        assert_eq!(
            gate.evaluate(
                &mnq(3),
                now,
                Some(&Projections::default()),
                &mut RateState::default()
            ),
            Err(RejectReason::MaxContracts {
                requested: Decimal::from(3),
                max: Decimal::from(2),
            })
        );

        let mut equity = eq_buy("QQQ", OrderSource::Seat("beta".into()), 1);
        equity.ref_price = Decimal::from(60_000);
        assert_eq!(
            gate.evaluate(
                &equity,
                now,
                Some(&Projections::default()),
                &mut RateState::default()
            ),
            Err(RejectReason::NotionalCap {
                notional: Decimal::from(60_000),
                cap: Decimal::from(50_000),
            })
        );
    }

    /// Rule 4 caps a future spread by `max_future_contracts` on its spreads AND the dollar cap,
    /// its `ref_price` dollars per spread.
    #[test]
    fn rule_4_caps_a_future_spread_by_contracts_and_dollars() {
        let cfg: GateConfig = toml::from_str(
            r#"
            [sources."seat:beta"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 240
            notional_cap = "5000"
            max_contracts = "1"
            max_future_contracts = "3"
            allow = ["acct-01/Future"]
            [sources."seat:beta".position_limits]
            "acct-01/MNQH27" = "1"
            "#,
        )
        .expect("fixture parses");
        let gate = RiskGate::new(cfg);
        let now: jiff::Timestamp = "2026-07-06T14:29:56Z".parse().expect("valid instant");
        let spread = |qty: i64, dollars: i64| {
            let mut i = future_intent(
                "acct-01",
                OrderSource::Seat("beta".into()),
                Decimal::from(qty),
            );
            i.ref_price = Decimal::from(dollars);
            let leg = |contract: &str, side| Leg {
                instrument: Instrument::of_symbol(contract).unwrap(),
                side,
                ratio: 1,
                effect: None,
            };
            i.kind = OrderKind::Spread {
                legs: vec![leg("MNQZ26", Side::Buy), leg("MNQH27", Side::Sell)],
                qty: Decimal::from(qty),
                net: NetPrice::Even,
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            };
            i
        };
        let eval = |intent: &OrderIntent| {
            gate.evaluate(
                intent,
                now,
                Some(&Projections::default()),
                &mut RateState::default(),
            )
        };
        assert_eq!(eval(&spread(1, 2_000)), Ok(()));
        // Rule 5 sizes each leg: the second's limit of 1 refuses 2 spreads.
        assert_eq!(
            eval(&spread(2, 2_000)),
            Err(RejectReason::PositionLimit {
                projected: Decimal::from(2),
                limit: Decimal::from(1),
            })
        );
        // A net in points passed as `ref_price` sits under it.
        let mut points = spread(1, 100);
        if let OrderKind::Spread { net, .. } = &mut points.kind {
            *net = NetPrice::Debit(Decimal::from(250));
        }
        assert_eq!(
            eval(&points),
            Err(RejectReason::RefPriceNotDollarsPerContract {
                ref_price: Decimal::from(100),
                limit: Decimal::from(250),
            })
        );
        // The contract cap bounds the largest leg: 3 spreads at 1:3 are 9.
        let mut ratioed = spread(3, 100);
        if let OrderKind::Spread { legs, .. } = &mut ratioed.kind {
            legs[0].instrument = Instrument::Future {
                root: "MNQ".into(),
                year: 2027,
                month: 6,
            };
            legs[1].instrument = Instrument::Future {
                root: "MNQ".into(),
                year: 2027,
                month: 9,
            };
            legs[1].ratio = 3;
        }
        assert_eq!(
            eval(&ratioed),
            Err(RejectReason::MaxContracts {
                requested: Decimal::from(9),
                max: Decimal::from(3),
            })
        );
        assert_eq!(
            eval(&spread(4, 100)),
            Err(RejectReason::MaxContracts {
                requested: Decimal::from(4),
                max: Decimal::from(3),
            })
        );
        assert_eq!(
            eval(&spread(3, 2_000)),
            Err(RejectReason::NotionalCap {
                notional: Decimal::from(6_000),
                cap: Decimal::from(5_000),
            })
        );
    }

    /// Rule 4 caps a future option by `max_future_contracts` AND the dollar cap, its
    /// `ref_price` already dollars per contract (premium x point value).
    #[test]
    fn rule_4_caps_a_future_option_by_contracts_and_dollars() {
        let cfg: GateConfig = toml::from_str(
            r#"
            [sources."seat:beta"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 240
            notional_cap = "5000"
            max_contracts = "1"
            max_future_contracts = "3"
            allow = ["acct-01/FutureOption"]
            [sources."seat:beta".position_limits]
            "#,
        )
        .expect("fixture parses");
        let gate = RiskGate::new(cfg);
        let now: jiff::Timestamp = "2026-07-06T14:29:56Z".parse().expect("valid instant");
        let fop = |qty: i64, dollars: i64| {
            let mut i = future_intent(
                "acct-01",
                OrderSource::Seat("beta".into()),
                Decimal::from(qty),
            );
            i.ref_price = Decimal::from(dollars);
            i.kind = OrderKind::Order {
                instrument: Instrument::FutureOption {
                    contract: "NQZ26 C30750".into(),
                },
                side: Side::Buy,
                qty: Decimal::from(qty),
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            };
            i
        };
        let eval = |intent: &OrderIntent| {
            gate.evaluate(
                intent,
                now,
                Some(&Projections::default()),
                &mut RateState::default(),
            )
        };
        assert_eq!(
            eval(&fop(2, 2_000)),
            Ok(()),
            "over max_contracts, under max_future_contracts"
        );
        assert_eq!(
            eval(&fop(4, 1_000)),
            Err(RejectReason::MaxContracts {
                requested: Decimal::from(4),
                max: Decimal::from(3),
            })
        );
        assert_eq!(
            eval(&fop(3, 2_000)),
            Err(RejectReason::NotionalCap {
                notional: Decimal::from(6_000),
                cap: Decimal::from(5_000),
            })
        );
        // A premium per point passed as `ref_price` sits under the limit it
        // prices: dollars per contract are the premium times the point value.
        let limited = |exec: Exec, dollars: i64| {
            let mut i = fop(1, dollars);
            if let OrderKind::Order { entry, .. } = &mut i.kind {
                *entry = Some(exec);
            }
            i
        };
        assert_eq!(
            eval(&limited(Exec::Limit(Decimal::from(125)), 124)),
            Err(RejectReason::RefPriceNotDollarsPerContract {
                ref_price: Decimal::from(124),
                limit: Decimal::from(125),
            })
        );
        assert_eq!(
            eval(&limited(
                Exec::StopLimit {
                    stop: Decimal::from(120),
                    limit: Decimal::from(125),
                },
                124,
            )),
            Err(RejectReason::RefPriceNotDollarsPerContract {
                ref_price: Decimal::from(124),
                limit: Decimal::from(125),
            })
        );
        assert_eq!(
            eval(&limited(Exec::Limit(Decimal::from(125)), 2_500)),
            Ok(())
        );
        // A group's floor is its entry's stated price, an OCO's highest.
        let exit = Tranche {
            qty: Decimal::ONE,
            take: Some(Decimal::from(300)),
            stop: Stop {
                price: Decimal::from(15),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        let fop_order = |side, entry, exit| OrderKind::Order {
            instrument: Instrument::FutureOption {
                contract: "NQZ26 C30750".into(),
            },
            side,
            qty: Decimal::ONE,
            entry,
            exits: vec![exit],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let mut bracket = fop(1, 124);
        bracket.kind = fop_order(
            Side::Buy,
            Some(Exec::Limit(Decimal::from(125))),
            exit.clone(),
        );
        assert_eq!(
            eval(&bracket),
            Err(RejectReason::RefPriceNotDollarsPerContract {
                ref_price: Decimal::from(124),
                limit: Decimal::from(125),
            })
        );
        let mut oco = fop(1, 299);
        oco.kind = fop_order(Side::Sell, None, exit);
        assert_eq!(
            eval(&oco),
            Err(RejectReason::RefPriceNotDollarsPerContract {
                ref_price: Decimal::from(299),
                limit: Decimal::from(300),
            })
        );
    }

    /// Rule 4 prices one option contract at its full notional, premium x 100 x
    /// qty (a group's on its one contract alike), and a combo alike at its net
    /// per share, a close's.
    #[test]
    fn rule_4_prices_an_option_at_its_full_notional_and_a_combo_at_its_net() {
        let cfg: GateConfig = toml::from_str(
            r#"
            [sources."seat:opt"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 240
            notional_cap = "1000"
            max_contracts = "1000"
            max_future_contracts = "1"
            allow = ["acct-1/Option"]
            [sources."seat:opt".position_limits]
            "#,
        )
        .expect("fixture parses");
        let gate = RiskGate::new(cfg);
        let now: jiff::Timestamp = "2026-07-06T14:29:56Z".parse().expect("valid instant");
        let leg = |side, effect| Leg {
            instrument: Instrument::Option {
                root: "AAPL".into(),
                expiry: jiff::civil::date(2026, 12, 18),
                strike: dec("200"),
                right: OptionRight::Call,
            },
            side,
            ratio: 1,
            effect: Some(effect),
        };
        let with = |kind, ref_price: &str| OrderIntent {
            kind,
            ref_price: dec(ref_price),
            ..eq_buy("AAPL", OrderSource::Seat("opt".into()), 1)
        };
        let single = |qty: i64| {
            with(
                OrderKind::Order {
                    instrument: leg(Side::Buy, PositionIntentEffect::Open).instrument,
                    side: Side::Buy,
                    qty: Decimal::from(qty),
                    entry: Some(Exec::Limit(dec("3.50"))),
                    exits: vec![],
                    tif: Tif::Day,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: Some(PositionIntentEffect::Open),
                    constraints: None,
                    chase: None,
                },
                "3.50",
            )
        };
        let eval = |i: &OrderIntent| {
            gate.evaluate(
                i,
                now,
                Some(&Projections::default()),
                &mut RateState::default(),
            )
        };
        assert_eq!(eval(&single(2)), Ok(()), "2 x 3.50 x 100 is $700");
        assert_eq!(
            eval(&single(3)),
            Err(RejectReason::NotionalCap {
                notional: dec("1050.00"),
                cap: dec("1000"),
            })
        );
        let bracket = with(
            OrderKind::Order {
                instrument: leg(Side::Buy, PositionIntentEffect::Open).instrument,
                side: Side::Buy,
                qty: Decimal::from(3),
                entry: Some(Exec::Limit(dec("3.50"))),
                exits: vec![Tranche {
                    qty: Decimal::from(3),
                    take: Some(dec("5")),
                    stop: Stop {
                        price: dec("2"),
                        limit: None,
                        adjust: None,
                    },
                    oca: OcaMode::default(),
                }],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: Some(PositionIntentEffect::Open),
                constraints: None,
                chase: None,
            },
            "3.50",
        );
        assert!(matches!(
            eval(&bracket),
            Err(RejectReason::NotionalCap { .. })
        ));
        let close = |qty: i64| {
            with(
                OrderKind::Spread {
                    legs: vec![leg(Side::Buy, PositionIntentEffect::Close), {
                        let mut wide = leg(Side::Sell, PositionIntentEffect::Close);
                        if let Instrument::Option { strike, .. } = &mut wide.instrument {
                            *strike = dec("210");
                        }
                        wide
                    }],
                    qty: Decimal::from(qty),
                    net: NetPrice::Credit(dec("1.20")),
                    tif: Tif::Day,
                    session: EquitySession::Regular,
                    constraints: None,
                    chase: None,
                    exits: vec![],
                },
                "1.20",
            )
        };
        assert_eq!(eval(&close(8)), Ok(()), "8 combos at a 1.20 net is $960");
        assert_eq!(
            eval(&close(9)),
            Err(RejectReason::NotionalCap {
                notional: dec("1080"),
                cap: dec("1000"),
            })
        );
    }

    /// A hedged option is gated for its hedge too, at delta 1: 50 calls at
    /// $3.50 are $17.5k of premium, and their hedge up to 5,000 shares at
    /// $250, $1.25M. The hedge also needs the stock allowed, and its price
    /// fresh.
    #[test]
    fn rule_4_bounds_a_hedge_at_delta_one() {
        let toml = |allow: &str| {
            format!(
                r#"
                [sources."seat:opt"]
                kill = false
                max_ref_price_age_ms = 5000
                capped_only = false
                max_intents_per_minute = 240
                notional_cap = "20000"
                max_contracts = "1000"
                max_future_contracts = "1"
                allow = [{allow}]
                [sources."seat:opt".position_limits]
                "#
            )
        };
        let gate =
            |allow: &str| RiskGate::new(toml::from_str(&toml(allow)).expect("fixture parses"));
        let both = gate(r#""acct-1/Option", "acct-1/Equity""#);
        let now: jiff::Timestamp = "2026-07-06T14:29:56Z".parse().expect("valid instant");
        let calls = |delta_hedge: bool, hedge: Option<&str>| OrderIntent {
            kind: OrderKind::Order {
                instrument: Instrument::Option {
                    root: "AAPL".into(),
                    expiry: jiff::civil::date(2026, 12, 18),
                    strike: dec("250"),
                    right: OptionRight::Call,
                },
                side: Side::Buy,
                qty: Decimal::from(50),
                entry: Some(Exec::Limit(dec("3.50"))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: Some(PositionIntentEffect::Open),
                constraints: delta_hedge.then(|| Constraints {
                    delta_hedge: true,
                    ..Constraints::default()
                }),
                chase: None,
            },
            ref_price: dec("3.50"),
            hedge_ref: hedge.map(|price| HedgeRef {
                price: dec(price),
                asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            }),
            ..eq_buy("AAPL", OrderSource::Seat("opt".into()), 1)
        };
        let eval = |gate: &RiskGate, i: &OrderIntent| {
            gate.evaluate(
                i,
                now,
                Some(&Projections::default()),
                &mut RateState::default(),
            )
        };
        assert_eq!(
            eval(&both, &calls(false, None)),
            Ok(()),
            "$17.5k of premium"
        );
        assert_eq!(
            eval(&both, &calls(true, Some("250"))),
            Err(RejectReason::NotionalCap {
                notional: dec("1267500.00"),
                cap: dec("20000"),
            })
        );
        assert!(matches!(
            eval(&both, &calls(true, None)),
            Err(RejectReason::Validation(_))
        ));
        assert_eq!(
            eval(&gate(r#""acct-1/Option""#), &calls(true, Some("250"))),
            Err(RejectReason::NotAllowlisted {
                source: "seat:opt".into(),
                account: "acct-1".into(),
                class: InstrumentClass::Equity,
            })
        );
        let mut stale = calls(true, Some("250"));
        stale.hedge_ref.as_mut().unwrap().asof = "2026-07-06T14:29:00Z".parse().unwrap();
        assert!(matches!(
            eval(&both, &stale),
            Err(RejectReason::StaleRefPrice { .. })
        ));
    }

    /// `RiskGate` requires NO change to admit futures — a kind's `class()`
    /// already maps a future `Order` to `InstrumentClass::Future`, `combo_contracts`
    /// and `underlying_key` already handle the `Future` arm, and the allow-list
    /// keys on `"<account>/Future"`. An allow-listed future passes every rule.
    #[test]
    fn evaluate_admits_allowlisted_future() {
        let cfg: GateConfig = toml::from_str(
            r#"
            [sources."seat:beta"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 10
            notional_cap = "250000"
            allow = ["5RH00000/Future"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:beta".position_limits]
        "#,
        )
        .unwrap();
        let g = RiskGate::new(cfg);
        let intent = future_intent(
            "5RH00000",
            OrderSource::Seat("beta".into()),
            Decimal::new(2, 0),
        );
        assert_eq!(
            g.evaluate(
                &intent,
                "2026-07-06T14:29:56Z".parse().unwrap(),
                Some(&Projections::default()),
                &mut RateState::default(),
            ),
            Ok(())
        );
    }

    /// A future to an account/class NOT on the allow-list rejects with the
    /// `Future` class in the taxonomy (deny-by-default holds for futures too).
    #[test]
    fn not_allowlisted_future_rejects_with_future_class() {
        let cfg: GateConfig = toml::from_str(
            r#"
            [sources."seat:beta"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 10
            notional_cap = "250000"
            allow = ["5RH00000/Option"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:beta".position_limits]
        "#,
        )
        .unwrap();
        let g = RiskGate::new(cfg);
        let intent = future_intent("5RH00000", OrderSource::Seat("beta".into()), Decimal::ONE);
        let err = g
            .evaluate(
                &intent,
                "2026-07-06T14:29:56Z".parse().unwrap(),
                Some(&Projections::default()),
                &mut RateState::default(),
            )
            .unwrap_err();
        assert!(matches!(
            err,
            RejectReason::NotAllowlisted {
                class: InstrumentClass::Future,
                ..
            }
        ));
    }

    /// A future-dated `ref_price_asof` must reject as stale, not
    /// silently pass via a negative `age_ms`.
    #[test]
    fn future_dated_ref_price_is_stale() {
        let mut future_intent = intent();
        future_intent.ref_price_asof = "2026-07-06T14:30:56Z".parse().unwrap(); // now + 1 min
        let g = RiskGate::new(cfg());
        let r = g.evaluate(
            &future_intent,
            "2026-07-06T14:29:56Z".parse().unwrap(),
            Some(&Projections::default()),
            &mut RateState::default(),
        );
        let err = r.unwrap_err();
        assert!(matches!(
            err,
            RejectReason::StaleRefPrice { age_ms, .. } if age_ms < 0
        ));
    }

    // ---- Two-sided rule 5 battery ---------------------

    /// One leg of a [`combo_events`] fixture.
    struct LegSpec {
        instrument_id: &'static str,
        side: Side,
        strike: i64,
        right: OptionRight,
        effect: PositionIntentEffect,
    }

    /// Build the event stream for one multi-leg combo on `underlying`:
    /// IntentReceived + OrderAcked, then (if `fill_qty` is `Some`) one
    /// `LegFilled` per leg at that quantity, then (if `terminal`) a Filled
    /// `OrderTerminated`. Event/execution ids are offset from `id0` so streams
    /// compose.
    #[allow(clippy::too_many_arguments)]
    fn combo_events(
        id0: i64,
        account: &str,
        underlying: &str,
        order_id: &str,
        qty: i64,
        fill_qty: Option<i64>,
        legs: &[LegSpec],
        terminal: bool,
    ) -> Vec<Event> {
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: account.into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: legs
                    .iter()
                    .map(|l| Leg {
                        instrument: Instrument::Option {
                            root: underlying.into(),
                            expiry: jiff::civil::date(2026, 7, 6),
                            strike: Decimal::new(l.strike, 0),
                            right: l.right,
                        },
                        side: l.side,
                        ratio: 1,
                        effect: Some(l.effect),
                    })
                    .collect(),
                qty: Decimal::new(qty, 0),
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        let mut evs = vec![
            ev(id0, account, EventKind::IntentReceived { intent }),
            ev(
                id0 + 1,
                account,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: order_id.into(),
                },
            ),
        ];
        if let Some(fq) = fill_qty {
            for (k, l) in legs.iter().enumerate() {
                evs.push(ev(
                    id0 + 2 + k as i64,
                    account,
                    EventKind::LegFilled {
                        intent_id: iid,
                        broker: "third".into(),
                        order_id: order_id.into(),
                        instrument_id: l.instrument_id.into(),
                        side: l.side,
                        price: Decimal::new(20, 2),
                        quantity: Decimal::new(fq, 0),
                        fee: None,
                        fee_in_kind: None,
                        execution_id: format!("e{}-{}", id0, l.instrument_id),
                        fill_source: taji_brokerage::FillSource::BrokerWire,
                        role: None,
                        tranche: None,
                    },
                ));
            }
        }
        if terminal {
            evs.push(ev(
                id0 + 20,
                account,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: order_id.into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ));
        }
        evs
    }

    const OPEN_SELL_PUT: LegSpec = LegSpec {
        instrument_id: "XSP260706P09004000",
        side: Side::Sell,
        strike: 480,
        right: OptionRight::Put,
        effect: PositionIntentEffect::Open,
    };
    const OPEN_SELL_CALL: LegSpec = LegSpec {
        instrument_id: "XSP260706C09007000",
        side: Side::Sell,
        strike: 520,
        right: OptionRight::Call,
        effect: PositionIntentEffect::Open,
    };
    const CLOSE_BUY_PUT: LegSpec = LegSpec {
        instrument_id: "XSP260706P09004000",
        side: Side::Buy,
        strike: 480,
        right: OptionRight::Put,
        effect: PositionIntentEffect::Close,
    };

    /// Gate config with the limit-4 pin: limit 4 on 5RH00000/XSP. Used by the
    /// EXEMPT all-Close battery (whose combo_events + `xsp_condor_close` are
    /// XSP); the open-side battery uses `cfg_spx_limit4` (SPX-keyed).
    fn cfg_limit4() -> GateConfig {
        let mut c = cfg();
        c.sources
            .get_mut("seat:demo")
            .unwrap()
            .position_limits
            .insert("5RH00000/XSP".into(), Decimal::new(4, 0));
        c
    }

    fn eval(
        c: GateConfig,
        proj: Option<&Projections>,
        intent: &OrderIntent,
    ) -> Result<(), RejectReason> {
        RiskGate::new(c).evaluate(
            intent,
            "2026-07-06T14:29:56Z".parse().unwrap(),
            proj,
            &mut RateState::default(),
        )
    }

    /// THE golden: the seat's own all-Close stop is
    /// ADMITTED at held == limit. Entry 4-lot filled (held 4, net -4); the
    /// qty-4 all-Close stop passes the close side (4 + 0 <= max(4, 4)) where
    /// the old one-sided rule projected 8 > 4 and rejected it.
    #[test]
    fn stop_close_admitted_at_held_equals_limit() {
        let evs = combo_events(
            1,
            "5RH00000",
            "XSP",
            "o1",
            4,
            Some(4),
            &[OPEN_SELL_PUT],
            true,
        );
        let proj = Projections::from_events(&evs);
        let stop = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(4, 0),
        );
        assert_eq!(eval(cfg_limit4(), Some(&proj), &stop), Ok(()));
    }

    /// The close side never PANICS on a corrupt
    /// attribution store -- a leg id folded under TWO underlyings makes the gate
    /// REJECT with `AttributionContradiction` (which the actor latches a GLOBAL
    /// `ProtocolContradiction` halt off). Pins the close_capacity `Err` -> reject
    /// mapping.
    #[test]
    fn close_side_rejects_on_attribution_contradiction() {
        // The SAME instrument_id filled under an XSP intent AND an SPX intent ->
        // leg_underlying["XSP260706P09019000"] = {SPX, XSP} (projection corruption).
        const COLLIDE: LegSpec = LegSpec {
            instrument_id: "XSP260706P09019000",
            side: Side::Sell,
            strike: 480,
            right: OptionRight::Put,
            effect: PositionIntentEffect::Open,
        };
        let mut evs = combo_events(1, "5RH00000", "XSP", "o1", 4, Some(4), &[COLLIDE], true);
        evs.extend(combo_events(
            100,
            "5RH00000",
            "SPX",
            "o2",
            4,
            Some(4),
            &[COLLIDE],
            true,
        ));
        let proj = Projections::from_events(&evs);
        // An all-Close XSP intent reaches the close side (limit configured); the
        // contradiction fires there, before the capacity comparison.
        let close = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(1, 0),
        );
        match eval(cfg_limit4(), Some(&proj), &close) {
            Err(RejectReason::AttributionContradiction {
                account,
                leg,
                underlyings,
            }) => {
                assert_eq!(account, "5RH00000");
                assert_eq!(leg, "XSP260706P09019000");
                assert_eq!(underlyings, vec!["SPX".to_string(), "XSP".to_string()]);
            }
            other => panic!("expected AttributionContradiction reject, got {other:?}"),
        }
    }

    /// A same-size all-OPEN at held == limit stays REJECTED
    /// (open-side safety not weakened by the close exemption).
    #[test]
    fn same_size_open_at_held_equals_limit_rejected() {
        let evs = combo_events(
            1,
            "5RH00000",
            "SPX",
            "o1",
            4,
            Some(4),
            &[OPEN_SELL_PUT],
            true,
        );
        let proj = Projections::from_events(&evs);
        let open = spx_condor(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(4, 0),
        );
        let err = eval(cfg_spx_limit4(), Some(&proj), &open).unwrap_err();
        assert!(matches!(
            err,
            RejectReason::PositionLimit { projected, limit }
                if projected == Decimal::from(8) && limit == Decimal::from(4)
        ));
    }

    /// A MIXED roll (one Open leg + one Close leg) is `!is_all_close`, so the
    /// rule-4a defined-risk block intercepts it BEFORE rule 5 and rejects it as
    /// `OptionShapeUnrecognized` (a mixed-effect combo is not a recognized 4-leg
    /// all-Open condor). A seat submits its open as its own recognized condor.
    #[test]
    fn mixed_roll_rejected_as_unrecognized_shape() {
        let evs = combo_events(
            1,
            "5RH00000",
            "SPX",
            "o1",
            4,
            Some(4),
            &[OPEN_SELL_PUT],
            true,
        );
        let proj = Projections::from_events(&evs);
        let mixed = OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(2713, 2),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![
                    Leg {
                        instrument: Instrument::Option {
                            root: "SPX".into(),
                            expiry: jiff::civil::date(2026, 7, 6),
                            strike: Decimal::new(4800, 0),
                            right: OptionRight::Put,
                        },
                        side: Side::Buy,
                        ratio: 1,
                        effect: Some(PositionIntentEffect::Close),
                    },
                    Leg {
                        instrument: Instrument::Option {
                            root: "SPX".into(),
                            expiry: jiff::civil::date(2026, 7, 6),
                            strike: Decimal::new(4700, 0),
                            right: OptionRight::Put,
                        },
                        side: Side::Sell,
                        ratio: 1,
                        effect: Some(PositionIntentEffect::Open),
                    },
                ],
                qty: Decimal::new(4, 0),
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        let err = eval(cfg_spx_limit4(), Some(&proj), &mixed).unwrap_err();
        assert!(matches!(err, RejectReason::OptionShapeUnrecognized { .. }));
    }

    /// Close-when-flat, DRIFT-FREE case (held 0, nets 0 after a
    /// clean round trip) -> REJECTED with the new taxonomy. No reliance on the
    /// venue's unverified options position_effect validation.
    #[test]
    fn close_when_flat_rejected() {
        let mut evs = combo_events(
            1,
            "5RH00000",
            "XSP",
            "o1",
            4,
            Some(4),
            &[OPEN_SELL_PUT],
            true,
        );
        evs.extend(combo_events(
            30,
            "5RH00000",
            "XSP",
            "o2",
            4,
            Some(4),
            &[CLOSE_BUY_PUT],
            true,
        )); // held 0, net 0
        let proj = Projections::from_events(&evs);
        let close = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(4, 0),
        );
        let err = eval(cfg_limit4(), Some(&proj), &close).unwrap_err();
        assert!(matches!(
            err,
            RejectReason::CloseExceedsPosition { requested, working_close, capacity }
                if requested == Decimal::from(4)
                && working_close == Decimal::ZERO
                && capacity == Decimal::ZERO
        ));
    }

    /// A SECOND concurrent close while one is working (incl.
    /// cancel-pending -- it stays in the open set) -> REJECTED: over-close
    /// stacking blocked (the close-retry defect class).
    #[test]
    fn second_concurrent_close_rejected_even_cancel_pending() {
        let mut evs = combo_events(
            1,
            "5RH00000",
            "XSP",
            "o1",
            4,
            Some(4),
            &[OPEN_SELL_PUT],
            true,
        );
        // A working all-Close qty 4 (acked, unterminated)...
        evs.extend(combo_events(
            30,
            "5RH00000",
            "XSP",
            "o2",
            4,
            None,
            &[CLOSE_BUY_PUT],
            false,
        ));
        // ...that is additionally CANCEL-PENDING (stays in the open set;
        // still counts toward the close cap -- the conservative direction).
        let cancel_iid = match &evs[evs.len() - 1].kind {
            EventKind::OrderAcked { intent_id, .. } => *intent_id,
            _ => unreachable!("last event of a fill-less combo is the ack"),
        };
        evs.push(ev(
            50,
            "5RH00000",
            EventKind::CancelRequested {
                intent_id: cancel_iid,
                order_id: "o2".into(),
                broker: "third".into(),
                reason: "stop replace".into(),
            },
        ));
        let proj = Projections::from_events(&evs);
        let close = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(4, 0),
        );
        let err = eval(cfg_limit4(), Some(&proj), &close).unwrap_err();
        assert!(matches!(
            err,
            RejectReason::CloseExceedsPosition { requested, working_close, capacity }
                if requested == Decimal::from(4)
                && working_close == Decimal::from(4)
                && capacity == Decimal::from(4)
        ));
    }

    /// The second-SIDE close after a subset-close. The 2-leg stop
    /// decremented `held` by its full combo qty (4 -> 0, the under-count)
    /// while the call wing's net is still -4; `max(held, |net|)` keeps the
    /// second-side close ADMISSIBLE (4 + 0 <= max(0, 4)) -- the gate must never
    /// be the thing that disables it.
    #[test]
    fn second_side_close_after_subset_close_admitted() {
        // Entry: 2-leg (put+call) qty 4, filled -> held 4, nets -4/-4.
        let mut evs = combo_events(
            1,
            "5RH00000",
            "XSP",
            "o1",
            4,
            Some(4),
            &[OPEN_SELL_PUT, OPEN_SELL_CALL],
            true,
        );
        // Put-side stop: all-Close qty 4 on the put leg only, filled -> held
        // floors to 0 (full-magnitude decrement), put net 0, call net -4.
        evs.extend(combo_events(
            30,
            "5RH00000",
            "XSP",
            "o2",
            4,
            Some(4),
            &[CLOSE_BUY_PUT],
            true,
        ));
        let proj = Projections::from_events(&evs);
        assert_eq!(
            proj.position_contracts("5RH00000", "XSP"),
            Decimal::ZERO,
            "precondition: held under-counted to 0 by the subset-close"
        );
        // Second-side (call) close qty 4:
        let second_side = OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![Leg {
                    instrument: Instrument::Option {
                        root: "XSP".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(520, 0),
                        right: OptionRight::Call,
                    },
                    side: Side::Buy,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Close),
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
        assert_eq!(eval(cfg_limit4(), Some(&proj), &second_side), Ok(()));
    }

    /// The stop at ADOPTED-PARTIAL size q < Q (held Q from the
    /// intent-qty terminal fold, nets +/-q from the real fills): q + 0 <=
    /// max(Q, q) -> ADMITTED (composes with adopt-and-manage).
    #[test]
    fn stop_at_adopted_partial_size_admitted() {
        let evs = combo_events(
            1,
            "5RH00000",
            "XSP",
            "o1",
            4,
            Some(2),
            &[OPEN_SELL_PUT],
            true,
        ); // held 4, net -2
        let proj = Projections::from_events(&evs);
        let stop = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(2, 0),
        );
        assert_eq!(eval(cfg_limit4(), Some(&proj), &stop), Ok(()));
    }

    /// Walk rung N+1 while rung N is open (both all-Open, qty 4,
    /// limit 4): open side 0 + 4 + 4 = 8 > 4 -> REJECTED (layer 3 intact).
    #[test]
    fn walk_rung_additive_projection_intact() {
        let evs = combo_events(1, "5RH00000", "SPX", "o1", 4, None, &[OPEN_SELL_PUT], false); // rung N: acked, working
        let proj = Projections::from_events(&evs);
        let rung_n1 = spx_condor(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(4, 0),
        );
        let err = eval(cfg_spx_limit4(), Some(&proj), &rung_n1).unwrap_err();
        assert!(matches!(
            err,
            RejectReason::PositionLimit { projected, limit }
                if projected == Decimal::from(8) && limit == Decimal::from(4)
        ));
    }

    /// Effect data absent (non-option kind) -> fail-closed to the
    /// OPEN side (additive; never the close exemption).
    #[test]
    fn non_option_takes_open_side() {
        let cfg: GateConfig = toml::from_str(
            r#"
            [sources."seat:beta"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 10
            notional_cap = "250000"
            allow = ["5RH00000/Future"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:beta".position_limits]
            "5RH00000/MNQZ26" = "1"
        "#,
        )
        .unwrap();
        let intent = future_intent(
            "5RH00000",
            OrderSource::Seat("beta".into()),
            Decimal::new(2, 0),
        );
        let err = eval(cfg, Some(&Projections::default()), &intent).unwrap_err();
        assert!(
            matches!(err, RejectReason::PositionLimit { .. }),
            "a non-option intent takes the open-side additive check: {err:?}"
        );
    }

    /// A limit binds whichever year form its key and the order spell: `MNQZ6` caps an `MNQZ26`
    /// order and `MNQZ26` caps one named `MNQZ6`. A miss would read as no limit and uncap it.
    #[test]
    fn a_future_limit_binds_across_year_spellings() {
        use chrono::Datelike;
        // A one-digit year is this decade's year ending in it, read off the clock.
        let year =
            chrono::DateTime::<chrono::Utc>::from(taji_brokerage::clock::system_now()).year();
        let (short, long) = (format!("MNQZ{}", year % 10), format!("MNQZ{}", year % 100));
        for (key, symbol) in [(&short, &long), (&long, &short)] {
            let cfg: GateConfig = toml::from_str(&format!(
                r#"
                [sources."seat:beta"]
                kill = false
                max_ref_price_age_ms = 5000
                capped_only = false
                max_intents_per_minute = 10
                notional_cap = "250000"
                allow = ["5RH00000/Future"]
                max_contracts = "1000000"
                max_future_contracts = "1000000"
                [sources."seat:beta".position_limits]
                "5RH00000/{key}" = "1"
            "#
            ))
            .unwrap();
            let mut intent = future_intent(
                "5RH00000",
                OrderSource::Seat("beta".into()),
                Decimal::new(2, 0),
            );
            if let OrderKind::Order { instrument, .. } = &mut intent.kind {
                *instrument = Instrument::of_symbol(symbol).unwrap();
            }
            let err = eval(cfg, Some(&Projections::default()), &intent).unwrap_err();
            assert!(
                matches!(err, RejectReason::PositionLimit { .. }),
                "limit {key} on order {symbol}: {err:?}"
            );
        }
    }

    // ── rule 5, the EQUITY close side ───────────────────────────────────
    //
    // An equity carries no `position_effect`, so the fold's own signed net is
    // what says whether an order closes. Before this, every equity intent took
    // the open arm and a seat holding its `max_position` could not flatten.

    /// A filled equity position on `5RH00000/XSP`: `side` gives the sign.
    fn eq_filled(side: Side, qty: i64) -> Vec<Event> {
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: dec("1"),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "XSP".into(),
                },
                side,
                qty: Decimal::new(qty, 0),
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        vec![
            ev(1, "5RH00000", EventKind::IntentReceived { intent }),
            ev(
                2,
                "5RH00000",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "eq-1".into(),
                },
            ),
            ev(
                3,
                "5RH00000",
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "eq-1".into(),
                    instrument_id: "XSP".into(),
                    side,
                    price: dec("1"),
                    quantity: Decimal::new(qty, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "eq-e1".into(),
                    fill_source: taji_brokerage::FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            ev(
                4,
                "5RH00000",
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "eq-1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ),
        ]
    }

    /// Equity limit 1 on `5RH00000/XSP`, with the equity class armed.
    fn cfg_eq_limit1() -> GateConfig {
        let mut c = cfg();
        let sc = c.sources.get_mut("seat:demo").unwrap();
        sc.allow.push("5RH00000/Equity".into());
        sc.position_limits
            .insert("5RH00000/XSP".into(), Decimal::ONE);
        c
    }

    fn eq_sell_xsp(qty: i64) -> OrderIntent {
        let mut intent = eq_intent_xsp(Decimal::new(qty, 0));
        if let OrderKind::Order { side, .. } = &mut intent.kind {
            *side = Side::Sell;
        }
        intent
    }

    /// The golden in the equity axis: at held == limit, the flatten is
    /// ADMITTED where the open arm projected 1 + 1 = 2 > 1 and refused it.
    #[test]
    fn equity_close_admitted_at_held_equals_limit() {
        let proj = Projections::from_events(&eq_filled(Side::Buy, 1));
        assert_eq!(eval(cfg_eq_limit1(), Some(&proj), &eq_sell_xsp(1)), Ok(()));
    }

    /// A close may not cross zero: the sizing check is the CLOSE arm's, so the
    /// reason names the capacity rather than a position limit.
    #[test]
    fn equity_close_beyond_the_position_is_refused() {
        let proj = Projections::from_events(&eq_filled(Side::Buy, 1));
        let err = eval(cfg_eq_limit1(), Some(&proj), &eq_sell_xsp(2)).unwrap_err();
        assert_eq!(
            err,
            RejectReason::CloseExceedsPosition {
                requested: Decimal::new(2, 0),
                working_close: Decimal::ZERO,
                capacity: Decimal::ONE,
            }
        );
    }

    /// The open side is UNCHANGED: adding at the cap still trips rule 5.
    #[test]
    fn equity_open_at_the_cap_still_trips_the_position_limit() {
        let proj = Projections::from_events(&eq_filled(Side::Buy, 1));
        let err = eval(cfg_eq_limit1(), Some(&proj), &eq_intent_xsp(Decimal::ONE)).unwrap_err();
        assert!(
            matches!(err, RejectReason::PositionLimit { projected, limit }
                if projected == Decimal::new(2, 0) && limit == Decimal::ONE),
            "{err:?}"
        );
    }

    /// `cfg_eq_limit1` with `capped_only` set to `on`.
    fn cfg_eq_capped(on: bool) -> GateConfig {
        let mut c = cfg_eq_limit1();
        c.sources.get_mut("seat:demo").unwrap().capped_only = on;
        c
    }

    /// `eq_intent_xsp` on `symbol`, a buy or sell of one share.
    fn eq_on(symbol: &str, side: Side) -> OrderIntent {
        let mut intent = eq_intent_xsp(Decimal::ONE);
        if let OrderKind::Order {
            instrument,
            side: s,
            ..
        } = &mut intent.kind
        {
            *instrument = Instrument::Equity {
                symbol: symbol.into(),
            };
            *s = side;
        }
        intent
    }

    /// `capped_only`: an underlying the row names no limit for is refused, naming the key, on
    /// the open side and the close side alike; the listed one is still admitted.
    #[test]
    fn capped_only_refuses_an_underlying_with_no_position_limit() {
        let proj = Projections::from_events(&eq_filled(Side::Buy, 1));
        let refused = RejectReason::NoPositionLimit {
            key: "5RH00000/SPY".into(),
        };
        for side in [Side::Buy, Side::Sell] {
            assert_eq!(
                eval(cfg_eq_capped(true), Some(&proj), &eq_on("SPY", side)),
                Err(refused.clone()),
                "{side:?}"
            );
        }
        assert_eq!(
            eval(cfg_eq_capped(true), Some(&proj), &eq_sell_xsp(1)),
            Ok(())
        );
        let flat = Projections::from_events(&[]);
        assert_eq!(
            eval(cfg_eq_capped(true), Some(&flat), &eq_on("XSP", Side::Buy)),
            Ok(())
        );
        assert_eq!(refused.to_string(), "5RH00000/SPY has no position limit");
    }

    /// Without `capped_only` a miss is uncapped (the rotating-key-set shape).
    #[test]
    fn without_capped_only_an_unlisted_underlying_is_uncapped() {
        let proj = Projections::from_events(&eq_filled(Side::Buy, 1));
        for side in [Side::Buy, Side::Sell] {
            assert_eq!(
                eval(cfg_eq_capped(false), Some(&proj), &eq_on("SPY", side)),
                Ok(()),
                "{side:?}"
            );
        }
    }

    /// `cfg_eq_limit1` with `hours` set to `hours`.
    fn cfg_eq_hours(hours: Option<Hours>) -> GateConfig {
        let mut c = cfg_eq_limit1();
        c.sources.get_mut("seat:demo").unwrap().hours = hours;
        c
    }

    /// `eq_intent_xsp` of one share as `entry`, priced a second before `now`, evaluated at
    /// `now` over a flat book; the rate state after it.
    fn eval_hours_at(
        c: GateConfig,
        entry: Exec,
        now: &str,
    ) -> (Result<(), RejectReason>, RateState) {
        eval_session_at(c, entry, EquitySession::Regular, now)
    }

    /// [`eval_hours_at`] in `session`.
    fn eval_session_at(
        c: GateConfig,
        entry: Exec,
        session: EquitySession,
        now: &str,
    ) -> (Result<(), RejectReason>, RateState) {
        let now: jiff::Timestamp = now.parse().unwrap();
        let mut intent = eq_intent_xsp(Decimal::ONE);
        intent.ref_price_asof = now - jiff::SignedDuration::from_secs(1);
        if let OrderKind::Order {
            entry: e,
            session: s,
            ..
        } = &mut intent.kind
        {
            *e = Some(entry);
            *s = session;
        }
        let mut rate = RateState::default();
        let flat = Projections::from_events(&[]);
        let r = RiskGate::new(c).evaluate(&intent, now, Some(&flat), &mut rate);
        (r, rate)
    }

    /// 2026-07-06 (a Monday session) 17:30 ET, after the close and inside extended hours.
    const AFTER_CLOSE: &str = "2026-07-06T21:30:00Z";
    /// The same day, 10:30 ET.
    const IN_RTH: &str = "2026-07-06T14:30:00Z";
    /// The same day, 21:00 ET, past the extended close.
    const PAST_EXTENDED: &str = "2026-07-07T01:00:00Z";

    /// A row's `hours` refuse a market order outside them at the door, naming the hours,
    /// before a rate token is spent; inside them, or as a limit that rests (the seat's
    /// `admitted`, one check), the order is admitted.
    #[test]
    fn a_rows_hours_refuse_a_market_order_outside_them() {
        let (r, rate) = eval_hours_at(cfg_eq_hours(Some(Hours::Rth)), Exec::Market, AFTER_CLOSE);
        assert_eq!(r, Err(RejectReason::Hours { hours: Hours::Rth }));
        assert!(rate.windows.is_empty(), "the refusal spends no rate token");
        assert_eq!(
            RejectReason::Hours { hours: Hours::Rth }.to_string(),
            "outside the seat's rth hours"
        );
        let (r, _) = eval_hours_at(cfg_eq_hours(Some(Hours::Rth)), Exec::Market, IN_RTH);
        assert_eq!(r, Ok(()));
        let (r, _) = eval_hours_at(
            cfg_eq_hours(Some(Hours::Rth)),
            Exec::Limit(Decimal::ONE),
            AFTER_CLOSE,
        );
        assert_eq!(r, Ok(()), "a resting limit acts inside the hours");
        let (r, _) = eval_hours_at(
            cfg_eq_hours(Some(Hours::Extended)),
            Exec::Market,
            AFTER_CLOSE,
        );
        assert_eq!(r, Ok(()), "17:30 ET is inside extended hours");
        let (r, _) = eval_hours_at(
            cfg_eq_hours(Some(Hours::Extended)),
            Exec::Market,
            PAST_EXTENDED,
        );
        assert_eq!(
            r,
            Err(RejectReason::Hours {
                hours: Hours::Extended
            })
        );
    }

    /// A row's RTH hours refuse a pre- or post-market limit at the door: it acts outside them
    /// whenever it rests, inside RTH or not.
    #[test]
    fn a_rows_rth_hours_refuse_a_pre_or_post_market_limit() {
        for session in [EquitySession::Pre, EquitySession::Post] {
            for now in [IN_RTH, AFTER_CLOSE] {
                let (r, _) = eval_session_at(
                    cfg_eq_hours(Some(Hours::Rth)),
                    Exec::Limit(Decimal::ONE),
                    session,
                    now,
                );
                assert_eq!(
                    r,
                    Err(RejectReason::Hours { hours: Hours::Rth }),
                    "{session:?} at {now}"
                );
            }
            let (r, _) = eval_session_at(
                cfg_eq_hours(Some(Hours::Extended)),
                Exec::Limit(Decimal::ONE),
                session,
                AFTER_CLOSE,
            );
            assert_eq!(r, Ok(()), "{session:?} under extended hours");
        }
    }

    /// RTH and extended hours name sessions a crypto or forex pair does not have, so the
    /// live-caps guard refuses a row admitting one under them; `all` hours pass.
    #[test]
    fn validate_live_caps_refuses_rth_or_extended_hours_on_a_pair() {
        let with = |hours: Hours, class: InstrumentClass| {
            let mut c = cfg_eq_hours(Some(hours));
            c.sources
                .get_mut("seat:demo")
                .unwrap()
                .allow
                .push(allow_entry("5RH00000", class));
            c.validate_live_caps()
        };
        for (hours, class) in [
            (Hours::Rth, InstrumentClass::Crypto),
            (Hours::Extended, InstrumentClass::Forex),
        ] {
            let msg = with(hours, class).expect_err("refused").to_string();
            assert!(msg.contains("seat:demo"), "{msg}");
            assert!(msg.contains(&format!("{hours} hours")), "{msg}");
            assert!(msg.contains(&allow_entry("5RH00000", class)), "{msg}");
        }
        assert!(with(Hours::All, InstrumentClass::Crypto).is_ok());
        assert!(cfg_eq_hours(Some(Hours::Rth)).validate_live_caps().is_ok());
    }

    /// A row with no `hours` is the row as it was: the same market order after the close is
    /// admitted, and an omitted `hours` parses as none.
    #[test]
    fn without_hours_a_row_admits_any_time() {
        let (r, _) = eval_hours_at(cfg_eq_hours(None), Exec::Market, AFTER_CLOSE);
        assert_eq!(r, Ok(()));
        let row = serde_json::json!({
            "kill": false,
            "max_ref_price_age_ms": 5000,
            "capped_only": false,
            "max_intents_per_minute": 10,
            "notional_cap": "250000",
            "allow": [],
            "max_contracts": "3",
            "max_future_contracts": "3",
            "position_limits": {},
        });
        let parsed: SourceConfig = serde_json::from_value(row.clone()).expect("parses");
        assert_eq!(parsed.hours, None);
        let mut with = row;
        with["hours"] = serde_json::json!("rth");
        let parsed: SourceConfig = serde_json::from_value(with).expect("parses");
        assert_eq!(parsed.hours, Some(Hours::Rth));
    }

    /// `cfg_eq_limit1` with its row expiring at `at`, written and read back through serde.
    fn cfg_eq_expiring(at: jiff::Timestamp) -> GateConfig {
        let mut c = cfg_eq_limit1();
        let mut row = serde_json::to_value(&c.sources["seat:demo"]).unwrap();
        row["expires"] = serde_json::json!(at);
        c.sources
            .insert("seat:demo".into(), serde_json::from_value(row).unwrap());
        c
    }

    /// From its row's expiry, rule 1 refuses every order of the source at the `now` it is
    /// given, before a rate token is spent: only the virtual clock moves, no timer is armed.
    #[test]
    fn an_order_after_expiry_is_refused_with_no_timer_fired() {
        let at: jiff::Timestamp = IN_RTH.parse().unwrap();
        let clock = crate::clock::VirtualClock::new(at - jiff::SignedDuration::from_secs(1));
        let c = cfg_eq_expiring(at);
        let refused = RejectReason::Expired {
            source: "seat:demo".into(),
            at,
        };
        let (r, _) = eval_hours_at(c.clone(), Exec::Market, &clock.now().to_string());
        assert_eq!(r, Ok(()), "a second before its expiry the row admits");
        clock.advance(1);
        let (r, rate) = eval_hours_at(c.clone(), Exec::Market, &clock.now().to_string());
        assert_eq!(r, Err(refused.clone()), "at its expiry");
        assert!(rate.windows.is_empty(), "the refusal spends no rate token");
        clock.advance(3600);
        let (r, _) = eval_hours_at(c, Exec::Limit(Decimal::ONE), &clock.now().to_string());
        assert_eq!(r, Err(refused.clone()), "an hour past it");
        assert_eq!(
            refused.to_string(),
            "seat:demo's row expired at 2026-07-06T14:30:00Z"
        );
    }

    fn as_btc(kind: &mut OrderKind, to: Decimal) {
        if let OrderKind::Order {
            instrument, qty, ..
        } = kind
        {
            *instrument = Instrument::Crypto {
                pair: "BTC/USD".into(),
            };
            *qty = to;
        }
    }

    fn btc_filled(side: Side, to: Decimal) -> Vec<Event> {
        let mut evs = eq_filled(side, 1);
        for e in &mut evs {
            match &mut e.kind {
                EventKind::IntentReceived { intent } => as_btc(&mut intent.kind, to),
                EventKind::LegFilled {
                    instrument_id,
                    quantity,
                    ..
                } => {
                    *instrument_id = "BTC/USD".into();
                    *quantity = to;
                }
                _ => {}
            }
        }
        evs
    }

    fn btc_sell(to: Decimal) -> OrderIntent {
        let mut intent = eq_sell_xsp(1);
        as_btc(&mut intent.kind, to);
        intent
    }

    /// A crypto seat long 0.001 under a 0.001 limit, the exit
    /// must not project 0.002 and come back `PositionLimit`, or the seat could never flatten.
    #[test]
    fn crypto_close_admitted_at_held_equals_limit() {
        let mut c = cfg();
        let sc = c.sources.get_mut("seat:demo").unwrap();
        sc.allow.push("5RH00000/Crypto".into());
        sc.position_limits
            .insert("5RH00000/BTC/USD".into(), dec("0.001"));
        let proj = Projections::from_events(&btc_filled(Side::Buy, dec("0.001")));
        assert_eq!(
            eval(c.clone(), Some(&proj), &btc_sell(dec("0.001"))),
            Ok(())
        );
        assert_eq!(
            eval(c, Some(&proj), &btc_sell(dec("0.002"))).unwrap_err(),
            RejectReason::CloseExceedsPosition {
                requested: dec("0.002"),
                working_close: Decimal::ZERO,
                capacity: dec("0.001"),
            }
        );
    }

    /// `crypto_close_admitted_at_held_equals_limit`'s config at `limit` on `5RH00000/BTC/USD`.
    fn btc_cfg_limit(limit: Decimal) -> GateConfig {
        let mut c = cfg();
        let sc = c.sources.get_mut("seat:demo").unwrap();
        sc.allow.push("5RH00000/Crypto".into());
        sc.position_limits.insert("5RH00000/BTC/USD".into(), limit);
        c
    }

    /// `btc_filled` renumbered from `first_id` under order `tag`, so fills can stack.
    fn btc_filled_at(side: Side, to: Decimal, first_id: i64, tag: &str) -> Vec<Event> {
        let mut evs = btc_filled(side, to);
        for (i, e) in evs.iter_mut().enumerate() {
            e.id = EventId(first_id + i as i64);
            match &mut e.kind {
                EventKind::OrderAcked { order_id, .. }
                | EventKind::OrderTerminated { order_id, .. } => *order_id = tag.into(),
                EventKind::LegFilled {
                    order_id,
                    execution_id,
                    ..
                } => {
                    *order_id = tag.into();
                    *execution_id = format!("{tag}-e1");
                }
                _ => {}
            }
        }
        evs
    }

    /// A working (acked, unfilled, unterminated) BTC order.
    fn btc_working(side: Side, to: Decimal, order_id: &str) -> Vec<Event> {
        btc_filled_at(side, to, 1, order_id)
            .into_iter()
            .take(2)
            .collect()
    }

    /// An operator's `VenueAdopted` of `delta` on BTC/USD.
    fn btc_adopted(id: i64, delta: Decimal) -> Event {
        ev(
            id,
            "5RH00000",
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "operator: venue fee".into(),
                adjustment_id: format!("operator:btc-{id}"),
                body: AdjustmentBody::VenueAdopted {
                    instrument_id: "BTC/USD".into(),
                    instrument: Instrument::Crypto {
                        pair: "BTC/USD".into(),
                    },
                    quantity_delta: delta,
                    venue_avg: Some(dec("1")),
                },
            },
        )
    }

    fn btc_buy(to: Decimal) -> OrderIntent {
        let mut intent = eq_intent_xsp(Decimal::ONE);
        as_btc(&mut intent.kind, to);
        intent
    }

    /// Buy 0.001, the venue's fee adopted, sell 0.0009975, flat. A gross `held` grown to
    /// 0.0019975 would project the re-entry at 0.0029975 and come back `PositionLimit`; the
    /// seat could never trade again.
    #[test]
    fn crypto_round_trip_then_reentry_admitted() {
        let mut evs = btc_filled_at(Side::Buy, dec("0.001"), 1, "btc-1");
        evs.push(btc_adopted(5, dec("-0.0000025")));
        evs.extend(btc_filled_at(Side::Sell, dec("0.0009975"), 6, "btc-2"));
        let proj = Projections::from_events(&evs);
        let btc = Instrument::Crypto {
            pair: "BTC/USD".into(),
        };
        assert_eq!(proj.expected_qty("5RH00000", &btc), Decimal::ZERO);
        assert_eq!(proj.held_contracts("5RH00000", "BTC/USD"), Decimal::ZERO);
        assert_eq!(
            eval(
                btc_cfg_limit(dec("0.001")),
                Some(&proj),
                &btc_buy(dec("0.001"))
            ),
            Ok(())
        );
    }

    #[test]
    fn crypto_entry_over_the_cap_refused() {
        let proj = Projections::from_events(&[]);
        assert_eq!(
            eval(
                btc_cfg_limit(dec("0.001")),
                Some(&proj),
                &btc_buy(dec("0.002"))
            )
            .unwrap_err(),
            RejectReason::PositionLimit {
                projected: dec("0.002"),
                limit: dec("0.001"),
            }
        );
    }

    /// A working same-side order counts toward the reach; an opposite-side one may never
    /// fill, so ignoring it is the refusing direction.
    #[test]
    fn crypto_working_same_side_counts() {
        let proj = Projections::from_events(&btc_working(Side::Buy, dec("0.001"), "w-1"));
        assert_eq!(
            eval(
                btc_cfg_limit(dec("0.001")),
                Some(&proj),
                &btc_buy(dec("0.001"))
            )
            .unwrap_err(),
            RejectReason::PositionLimit {
                projected: dec("0.002"),
                limit: dec("0.001"),
            }
        );
        let proj = Projections::from_events(&btc_working(Side::Sell, dec("0.001"), "w-1"));
        assert_eq!(
            eval(
                btc_cfg_limit(dec("0.001")),
                Some(&proj),
                &btc_buy(dec("0.001"))
            ),
            Ok(())
        );
    }

    #[test]
    fn crypto_adopted_fee_moves_the_bound() {
        let mut evs = btc_filled_at(Side::Buy, dec("0.001"), 1, "btc-1");
        evs.push(btc_adopted(5, dec("-0.0000025")));
        let proj = Projections::from_events(&evs);
        assert_eq!(
            eval(
                btc_cfg_limit(dec("0.001")),
                Some(&proj),
                &btc_buy(dec("0.0000025"))
            ),
            Ok(())
        );
        assert_eq!(
            eval(
                btc_cfg_limit(dec("0.001")),
                Some(&proj),
                &btc_buy(dec("0.000003"))
            )
            .unwrap_err(),
            RejectReason::PositionLimit {
                projected: dec("0.0010005"),
                limit: dec("0.001"),
            }
        );
    }

    #[test]
    fn netted_kinds_never_write_held() {
        let proj = Projections::from_events(&eq_filled(Side::Buy, 1));
        assert_eq!(proj.held_contracts("5RH00000", "XSP"), Decimal::ZERO);
        assert_eq!(
            proj.expected_qty(
                "5RH00000",
                &Instrument::Equity {
                    symbol: "XSP".into()
                }
            ),
            Decimal::ONE
        );
    }

    /// Both directions: a BUY that covers a short is a close too.
    #[test]
    fn equity_close_of_a_short_is_admitted() {
        let proj = Projections::from_events(&eq_filled(Side::Sell, 1));
        assert_eq!(
            eval(cfg_eq_limit1(), Some(&proj), &eq_intent_xsp(Decimal::ONE)),
            Ok(())
        );
    }

    /// No projection -> `ProjectionUnavailable` for the CLOSE side
    /// too (both sides fail closed; the open-side twin is
    /// `projection_unavailable_fails_closed`).
    #[test]
    fn projection_unavailable_fails_closed_for_closes() {
        let close = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(4, 0),
        );
        assert_eq!(
            eval(cfg_limit4(), None, &close),
            Err(RejectReason::ProjectionUnavailable)
        );
    }

    /// Row (i): a close on an underlying with NO position and NO
    /// attribution anywhere (nothing ever traded) -> capacity 0 -> reject.
    /// Distinct from `close_when_flat_rejected` (a previously-traded underlying
    /// whose nets round-tripped to zero).
    #[test]
    fn close_on_never_traded_underlying_rejected() {
        let close = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::ONE,
        );
        let err = eval(cfg_limit4(), Some(&Projections::default()), &close).unwrap_err();
        assert!(matches!(
            err,
            RejectReason::CloseExceedsPosition { capacity, .. } if capacity == Decimal::ZERO
        ));
    }

    /// Row (ii): cross-underlying scoping -- a WORKING all-Close
    /// on SPX must NOT count toward XSP's close cap (the rule-5
    /// `position_limit_scoped_to_underlying` sibling).
    #[test]
    fn working_close_scoped_to_underlying() {
        // XSP: held 4, net -4 (close cap 4).
        let mut evs = combo_events(
            1,
            "5RH00000",
            "XSP",
            "o1",
            4,
            Some(4),
            &[OPEN_SELL_PUT],
            true,
        );
        // SPX: a working all-Close qty 4 (acked, unterminated) on a DIFFERENT
        // underlying + leg id.
        evs.extend(combo_events(
            30,
            "5RH00000",
            "SPX",
            "o2",
            4,
            None,
            &[LegSpec {
                instrument_id: "XSP260706P09027000",
                side: Side::Buy,
                strike: 4800,
                right: OptionRight::Put,
                effect: PositionIntentEffect::Close,
            }],
            false,
        ));
        let proj = Projections::from_events(&evs);
        let close = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(4, 0),
        );
        assert_eq!(
            eval(cfg_limit4(), Some(&proj), &close),
            Ok(()),
            "the SPX working close must not consume XSP's close capacity"
        );
    }

    /// Row (iii), PINNING admitted behavior:
    /// over-close under adopted-partial drift. held Q=4 (intent-qty fold),
    /// nets +/-q=2 (real fills) -- a WRONG close at qty 4 passes
    /// `4 + 0 <= max(4, 2)`: over-close by 2 ADMITTED. This is a STATED
    /// PROPERTY (the price of `max`; `min` would disable the second-side stop);
    /// contained by re-derive-from-journal + `max_contracts` + venue
    /// validation. A future change that closes or widens this corridor
    /// must show up as a diff of THIS test.
    #[test]
    fn over_close_under_adopted_partial_drift_admitted() {
        let evs = combo_events(
            1,
            "5RH00000",
            "XSP",
            "o1",
            4,
            Some(2),
            &[OPEN_SELL_PUT],
            true,
        ); // held 4, net -2
        let proj = Projections::from_events(&evs);
        let over_close = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(4, 0),
        );
        assert_eq!(
            eval(cfg_limit4(), Some(&proj), &over_close),
            Ok(()),
            "corridor 1: over-close at 4 under held=4/nets=2 is ADMITTED (pinned)"
        );
    }

    /// Row (iv), PINNING admitted behavior:
    /// flat-close on phantom held. Entry Q=4 filled q=2 -> held 4; stop at 2
    /// (filled) -> held 2, nets 0 -- a close-when-flat at qty 2 passes
    /// `2 <= max(2, 0)`: ADMITTED. Same containment story as row (iii); the
    /// corridors are bounded to one session by settlement release-to-zero.
    #[test]
    fn flat_close_on_phantom_held_admitted() {
        let mut evs = combo_events(
            1,
            "5RH00000",
            "XSP",
            "o1",
            4,
            Some(2),
            &[OPEN_SELL_PUT],
            true,
        ); // held 4, net -2
        evs.extend(combo_events(
            30,
            "5RH00000",
            "XSP",
            "o2",
            2,
            Some(2),
            &[CLOSE_BUY_PUT],
            true,
        )); // held 2, nets 0
        let proj = Projections::from_events(&evs);
        assert_eq!(
            proj.position_contracts("5RH00000", "XSP"),
            Decimal::new(2, 0),
            "precondition: phantom held 2 with nets 0"
        );
        let flat_close = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(2, 0),
        );
        assert_eq!(
            eval(cfg_limit4(), Some(&proj), &flat_close),
            Ok(()),
            "corridor 2: flat-close at 2 under held=2/nets=0 is ADMITTED (pinned)"
        );
    }

    /// The new reject variant serializes inside a journaled
    /// `IntentRejected` payload like every reject (self-contained JSONB).
    #[test]
    fn close_exceeds_position_serializes_in_intent_rejected() {
        let ev = EventKind::IntentRejected {
            intent_id: taji_brokerage::ids::mint("intent"),
            reason: RejectReason::CloseExceedsPosition {
                requested: Decimal::new(4, 0),
                working_close: Decimal::new(4, 0),
                capacity: Decimal::new(4, 0),
            },
        };
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(v["reason"]["CloseExceedsPosition"]["requested"], "4");
        let back: EventKind = serde_json::from_value(v).unwrap();
        assert_eq!(back, ev);
    }

    // ---- live explicit-caps invariant ------------------------
    // Presence is type-enforced (parse fails on omission); positivity is
    // enforced by `validate_live_caps`.

    /// Omitting `max_contracts` is a loud parse failure -- the former
    /// `#[serde(default)]` silently defaulted it to `None` == unlimited (the
    /// size-firewall bypass this task closes).
    #[test]
    fn omitting_max_contracts_fails_parse() {
        let r = toml::from_str::<GateConfig>(
            r#"
            [sources."seat:demo"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 10
            notional_cap = "250000"
            allow = ["5RH00000/Option"]
            [sources."seat:demo".position_limits]
        "#,
        );
        assert!(
            r.is_err(),
            "a source omitting max_contracts must fail to parse, never default to unlimited"
        );
    }

    /// Omitting `position_limits` is a loud parse failure too (required,
    /// no serde default).
    #[test]
    fn omitting_position_limits_fails_parse() {
        let r = toml::from_str::<GateConfig>(
            r#"
            [sources."seat:demo"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 10
            notional_cap = "250000"
            allow = ["5RH00000/Option"]
            max_contracts = "5"
            max_future_contracts = "5"
        "#,
        );
        assert!(
            r.is_err(),
            "a source omitting position_limits must fail to parse, never default to empty"
        );
    }

    /// The shared `cfg()` admits `InstrumentClass::Option` with an EMPTY
    /// `position_limits` -- precisely the combination the Option-admission boot
    /// guard refuses. `cfg()` is deliberately NOT changed (about ninety rule tests
    /// depend on rule 5 staying inert there); the live-caps battery uses this
    /// variant instead, the shape a live Option source ships: a limit
    /// keyed to the account the allow-list admits.
    fn cfg_live() -> GateConfig {
        let mut c = cfg();
        c.sources
            .get_mut("seat:demo")
            .unwrap()
            .position_limits
            .insert("5RH00000/SPX".into(), Decimal::from(3));
        c
    }

    /// The base fixture (positive notional_cap + max_contracts, and an Option
    /// allow-list carrying its position limit) passes.
    #[test]
    fn validate_live_caps_ok_on_positive_caps() {
        assert!(cfg_live().validate_live_caps().is_ok());
    }

    /// A zero `max_contracts` is refused for live trading; the error names the
    /// source and the offending cap.
    #[test]
    fn validate_live_caps_rejects_zero_max_contracts() {
        let mut c = cfg_live();
        c.sources.get_mut("seat:demo").unwrap().max_contracts = Decimal::ZERO;
        let msg = c.validate_live_caps().unwrap_err().to_string();
        assert!(msg.contains("seat:demo"), "names the source: {msg}");
        assert!(msg.contains("max_contracts"), "names the cap: {msg}");
    }

    /// A zero `notional_cap` is refused for live trading too.
    #[test]
    fn validate_live_caps_rejects_zero_notional_cap() {
        let mut c = cfg_live();
        c.sources.get_mut("seat:demo").unwrap().notional_cap = Decimal::ZERO;
        assert!(
            c.validate_live_caps()
                .unwrap_err()
                .to_string()
                .contains("notional_cap")
        );
    }

    /// A zero `max_future_contracts` is refused too: rule 4b would refuse every future.
    #[test]
    fn validate_live_caps_rejects_zero_max_future_contracts() {
        let mut c = cfg_live();
        c.sources.get_mut("seat:demo").unwrap().max_future_contracts = Decimal::ZERO;
        let msg = c.validate_live_caps().unwrap_err().to_string();
        assert!(msg.contains("max_future_contracts"), "names the cap: {msg}");
    }

    /// A negative cap is refused (Decimal admits negatives; the check is `<= 0`).
    #[test]
    fn validate_live_caps_rejects_negative_max_contracts() {
        let mut c = cfg_live();
        c.sources.get_mut("seat:demo").unwrap().max_contracts = Decimal::new(-1, 0);
        assert!(c.validate_live_caps().is_err());
    }

    /// Both caps zero => BOTH violations reported in one error, so the operator
    /// fixes everything in a single pass.
    #[test]
    fn validate_live_caps_reports_all_violations() {
        let mut c = cfg_live();
        {
            let sc = c.sources.get_mut("seat:demo").unwrap();
            sc.max_contracts = Decimal::ZERO;
            sc.notional_cap = Decimal::ZERO;
        }
        let msg = c.validate_live_caps().unwrap_err().to_string();
        assert!(
            msg.contains("max_contracts") && msg.contains("notional_cap"),
            "reports both: {msg}"
        );
    }

    // ---- Option admission requires a position limit at boot ----------

    /// A `GateConfig` for `source` with the given allow-list and position
    /// limits, everything else at the shipped-shape defaults. Built through
    /// serde (like every production config) so the guard is exercised
    /// against a config that really parsed, not a hand-poked struct.
    fn caps_cfg(source: &str, allow: &[&str], limits: &[(&str, &str)]) -> GateConfig {
        let mut sources = serde_json::Map::new();
        let mut pl = serde_json::Map::new();
        for (k, v) in limits {
            pl.insert(
                (*k).to_string(),
                serde_json::Value::String((*v).to_string()),
            );
        }
        sources.insert(
            source.to_string(),
            serde_json::json!({
                "kill": false,
                "max_ref_price_age_ms": 5000,
                "capped_only": false,
                "max_intents_per_minute": 10,
                "notional_cap": "250000",
                "allow": allow,
                "max_contracts": "3",
                "max_future_contracts": "3",
                "position_limits": serde_json::Value::Object(pl),
            }),
        );
        serde_json::from_value(serde_json::json!({
            "sources": serde_json::Value::Object(sources),
        }))
        .expect("fixture parses")
    }

    /// THE NEGATIVE CASE -- a SECOND Option-admitting source with no
    /// `position_limits` is REFUSED at boot: a test pinning another
    /// source's limit protects nothing here.
    #[test]
    fn second_option_admitting_source_without_a_position_limit_is_refused_at_boot() {
        let c = caps_cfg("seat:newcondor", &["9RH11111/Option"], &[]);
        let msg = c
            .validate_live_caps()
            .expect_err("an Option-admitting source with no position limit must NOT boot live")
            .to_string();
        assert!(msg.contains("seat:newcondor"), "names the source: {msg}");
        assert!(msg.contains("9RH11111"), "names the account: {msg}");
        assert!(
            msg.contains("position_limits"),
            "names the missing config: {msg}"
        );
        assert!(
            msg.contains("an Option-admitting source MUST configure"),
            "states the invariant: {msg}"
        );
    }

    /// Option admission refuses a NON-EMPTY map that covers the WRONG account -- the strict
    /// refinement over "require non-empty `position_limits`". A limit on some
    /// other account leaves the ADMITTED account exactly as unprotected as an
    /// empty map does, and rule 5 keys on `"{account}/{underlying}"`.
    #[test]
    fn option_admission_requires_a_limit_for_the_admitted_account_not_just_any_limit() {
        let c = caps_cfg(
            "seat:newcondor",
            &["9RH11111/Option"],
            &[("OTHER0000/SPX", "3")],
        );
        let msg = c
            .validate_live_caps()
            .expect_err("a limit on a different account must not satisfy the guard")
            .to_string();
        assert!(
            msg.contains("9RH11111"),
            "names the UNPROTECTED account: {msg}"
        );
    }

    /// Option admission ADMITS the armed shape: Option allowed, limit keyed to
    /// the same account. The guard must not turn a live Option source red.
    #[test]
    fn option_admission_with_a_limit_for_that_account_passes() {
        let c = caps_cfg("seat:demo", &["5RH00000/Option"], &[("5RH00000/SPX", "3")]);
        assert!(c.validate_live_caps().is_ok());
    }

    /// Option admission is SCOPED: Equity / Future admission with an
    /// explicitly-empty `position_limits` (the rotating-key-set shape) is untouched. Rule 4a's all-Close carve-out is structurally
    /// unreachable for a kind with no legs, so the hazard this guard addresses
    /// does not exist there and the guard must not fire.
    #[test]
    fn non_option_sources_with_empty_position_limits_still_boot() {
        assert!(
            caps_cfg("seat:alpha", &["5RH00000/Equity"], &[])
                .validate_live_caps()
                .is_ok(),
            "alpha ships allow=[Equity], position_limits={{}}"
        );
        assert!(
            caps_cfg("seat:beta", &["5RH00000/Future"], &[])
                .validate_live_caps()
                .is_ok(),
            "beta ships allow=[Future], position_limits={{}}"
        );
    }

    /// Option admission fires per ADMITTED ACCOUNT, not per source: a source admitting Option
    /// on TWO accounts with a limit for only one is refused, and the error names
    /// the uncovered account.
    #[test]
    fn option_admission_is_checked_for_every_admitted_account() {
        let c = caps_cfg(
            "seat:newcondor",
            &["9RH11111/Option", "8RH22222/Option"],
            &[("9RH11111/SPX", "3")],
        );
        let msg = c.validate_live_caps().unwrap_err().to_string();
        assert!(
            msg.contains("8RH22222"),
            "names the uncovered account: {msg}"
        );
        assert!(
            !msg.contains("9RH11111"),
            "must not flag the account that IS covered: {msg}"
        );
    }

    /// The class token is matched against `InstrumentClass::Option`'s own `Debug`
    /// rendering -- the same construction `evaluate` uses for its allow-list
    /// `want` string -- so the guard and the matcher cannot desync. An allow
    /// entry for a DIFFERENT class must not trip it, and a mixed source must be
    /// judged on its Option entry alone.
    #[test]
    fn option_admission_matches_the_same_class_token_the_allow_list_matcher_builds() {
        assert_eq!(format!("{:?}", InstrumentClass::Option), "Option");
        // Equity-only: no violation even though position_limits is empty.
        assert!(
            caps_cfg("s", &["5RH00000/Equity", "5RH00000/Future"], &[])
                .validate_live_caps()
                .is_ok()
        );
        // Mixed: the Option entry alone forces the requirement.
        assert!(
            caps_cfg("s", &["5RH00000/Equity", "5RH00000/Option"], &[])
                .validate_live_caps()
                .is_err()
        );
    }

    /// Rule 4b is a strict `>`: qty == max_contracts is ADMITTED (boundary).
    #[test]
    fn max_contracts_admits_at_boundary() {
        let mut c = cfg();
        c.sources.get_mut("seat:demo").unwrap().max_contracts = Decimal::new(5, 0);
        let g = RiskGate::new(c);
        let at_cap = spx_condor(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::new(5, 0),
        );
        assert_eq!(
            g.evaluate(
                &at_cap,
                "2026-07-06T14:29:56Z".parse().unwrap(),
                Some(&Projections::default()),
                &mut RateState::default(),
            ),
            Ok(()),
            "qty == max_contracts must admit (rule 4b is strict >)"
        );
    }

    // ====================================================================
    // Defined-risk self-compute battery.
    //
    // Fixtures use NON-ROUND Decimals (odd-cent credit 1.37, non-divisible
    // wing widths 22.5 / 28.5) so a strike-position or divisibility bug can't
    // pass by coincidence. The canonical recognized condor is
    // `spx_condor` (M = (max(22.5, 28.5) - 1.37) * 100 = 2713.00 per contract).
    // ====================================================================

    /// Parse a non-round Decimal from a string literal (no FromStr import
    /// needed -- `str::parse` uses it generically).
    fn dec(s: &str) -> Decimal {
        s.parse().expect("valid decimal literal")
    }

    /// An EQUITY intent keyed (via `projection::underlying_key`) to "XSP", used
    /// only by the rule-5 arithmetic tests: a kind with no legs is the one that
    /// reaches rule 5 with an arbitrary `qty`, because rule 4a is structurally
    /// unreachable for it.
    fn eq_intent_xsp(qty: Decimal) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: dec("1"),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "XSP".into(),
                },
                side: Side::Buy,
                qty,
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

    const FOP: &str = "NQZ26 C30750";

    /// `eq_intent_xsp` on the future option [`FOP`]: a legless kind that is not netted, so
    /// it reaches rule 5's gross arm with an arbitrary `qty`.
    fn fop_intent(qty: Decimal) -> OrderIntent {
        let mut intent = eq_intent_xsp(qty);
        if let OrderKind::Order { instrument, .. } = &mut intent.kind {
            *instrument = Instrument::FutureOption {
                contract: FOP.into(),
            };
        }
        intent
    }

    /// An acked [`fop_intent`] at `qty`, `Filled` (into `held`) when `filled`, else working.
    fn fop_events(id0: i64, order_id: &str, qty: Decimal, filled: bool) -> Vec<Event> {
        let intent = fop_intent(qty);
        let iid = intent.intent_id;
        let mut evs = vec![
            ev(id0, "5RH00000", EventKind::IntentReceived { intent }),
            ev(
                id0 + 1,
                "5RH00000",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: order_id.into(),
                },
            ),
        ];
        if filled {
            evs.push(ev(
                id0 + 2,
                "5RH00000",
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: order_id.into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ));
        }
        evs
    }

    fn dr_leg(
        strike: Decimal,
        right: OptionRight,
        side: Side,
        effect: PositionIntentEffect,
    ) -> Leg {
        Leg {
            instrument: Instrument::Option {
                root: "SPX".into(),
                expiry: jiff::civil::date(2026, 7, 6),
                strike,
                right,
            },
            side,
            ratio: 1,
            effect: Some(effect),
        }
    }

    /// The canonical recognized condor's 4 Open legs, as a mutable Vec the
    /// shape tests tweak. `[short_put 4975, long_put 4952.5, short_call 5005,
    /// long_call 5033.5]`; put wing 22.5 wide, call wing 28.5 wide.
    fn canon_legs() -> Vec<Leg> {
        spx_condor_legs(PositionIntentEffect::Open)
    }

    fn strike_of(leg: &mut Leg) -> &mut Decimal {
        match &mut leg.instrument {
            Instrument::Option { strike, .. } => strike,
            other => panic!("not an option leg: {other:?}"),
        }
    }

    fn expiry_of(leg: &mut Leg) -> &mut jiff::civil::Date {
        match &mut leg.instrument {
            Instrument::Option { expiry, .. } => expiry,
            other => panic!("not an option leg: {other:?}"),
        }
    }

    /// `legs` on `underlying`'s chain.
    fn on(underlying: &str, mut legs: Vec<Leg>) -> Vec<Leg> {
        for leg in &mut legs {
            if let Instrument::Option { root: u, .. } = &mut leg.instrument {
                *u = underlying.into();
            }
        }
        legs
    }

    fn dr_kind(underlying: &str, legs: Vec<Leg>, net: NetPrice) -> OrderKind {
        OrderKind::Spread {
            legs: on(underlying, legs),
            qty: Decimal::ONE,
            net,
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        }
    }

    fn dr_intent(
        underlying: &str,
        legs: Vec<Leg>,
        net: NetPrice,
        qty: Decimal,
        ref_price: Decimal,
    ) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price,
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: on(underlying, legs),
                qty,
                net,
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    /// `cfg()` with the given per-order `notional_cap`.
    fn cfg_cap(cap: Decimal) -> GateConfig {
        let mut c = cfg();
        c.sources.get_mut("seat:demo").unwrap().notional_cap = cap;
        c
    }

    // ---- pure-function pin: the max-loss math (identify-by-(right,side),
    //      width-by-strike-compare, dollars) ------------------------------

    /// The canonical condor's recomputed max-loss is exactly (28.5 - 1.37) *
    /// 100 = 2713.00 -- max() picks the wider (call) wing.
    #[test]
    fn condor_max_loss_canonical_is_2713() {
        let k = dr_kind("SPX", canon_legs(), NetPrice::Credit(dec("1.37")));
        assert_eq!(defined_risk_max_loss(&k), Ok(dec("2713.00")));
    }

    /// max() picks the wider PUT wing when it dominates (put 35 wide, call 20
    /// wide): M = (35 - 1.37) * 100 = 3363.00. Legs are shuffled out of
    /// canonical order to prove identification is by (right, side), NOT position.
    #[test]
    fn condor_max_loss_picks_wider_put_wing() {
        let legs = vec![
            dr_leg(
                dec("5040"),
                OptionRight::Call,
                Side::Buy,
                PositionIntentEffect::Open,
            ), // long call (width 20)
            dr_leg(
                dec("5000"),
                OptionRight::Put,
                Side::Sell,
                PositionIntentEffect::Open,
            ), // short put
            dr_leg(
                dec("5020"),
                OptionRight::Call,
                Side::Sell,
                PositionIntentEffect::Open,
            ), // short call
            dr_leg(
                dec("4965"),
                OptionRight::Put,
                Side::Buy,
                PositionIntentEffect::Open,
            ), // long put (width 35)
        ];
        let k = dr_kind("SPX", legs, NetPrice::Credit(dec("1.37")));
        assert_eq!(defined_risk_max_loss(&k), Ok(dec("3363.00")));
    }

    /// The multiplier is pinned by the hand case -- widths 25 / 30, credit
    /// 1.10 => M = (30 - 1.10) * 100 = 2,890.00; qty 8 => 23,120 passes, qty 9
    /// => 26,010 rejects `DefinedRiskCap` against cap 25,000.
    #[test]
    fn multiplier_hand_case_2890() {
        // put wing 25 wide (5000/4975), call wing 30 wide (5030/5060).
        let legs = vec![
            dr_leg(
                dec("5000"),
                OptionRight::Put,
                Side::Sell,
                PositionIntentEffect::Open,
            ),
            dr_leg(
                dec("4975"),
                OptionRight::Put,
                Side::Buy,
                PositionIntentEffect::Open,
            ),
            dr_leg(
                dec("5030"),
                OptionRight::Call,
                Side::Sell,
                PositionIntentEffect::Open,
            ),
            dr_leg(
                dec("5060"),
                OptionRight::Call,
                Side::Buy,
                PositionIntentEffect::Open,
            ),
        ];
        let m = defined_risk_max_loss(&dr_kind("SPX", legs.clone(), NetPrice::Credit(dec("1.10"))))
            .unwrap();
        assert_eq!(
            m,
            dec("2890.00"),
            "widths 25/30, credit 1.10 => M = 2890.00"
        );

        let c = cfg_cap(dec("25000"));
        // qty 8 => 23,120 <= 25,000 admits.
        let ok = dr_intent(
            "SPX",
            legs.clone(),
            NetPrice::Credit(dec("1.10")),
            dec("8"),
            dec("28.90"),
        );
        assert_eq!(eval(c.clone(), Some(&Projections::default()), &ok), Ok(()));
        // qty 9 => 26,010 > 25,000 rejects DefinedRiskCap (not NotionalCap).
        let over = dr_intent(
            "SPX",
            legs,
            NetPrice::Credit(dec("1.10")),
            dec("9"),
            dec("28.90"),
        );
        match eval(c, Some(&Projections::default()), &over) {
            Err(RejectReason::DefinedRiskCap {
                max_loss_per_contract,
                exposure,
                cap,
            }) => {
                assert_eq!(max_loss_per_contract, dec("2890.00"));
                assert_eq!(exposure, dec("26010.00"));
                assert_eq!(cap, dec("25000"));
            }
            other => panic!("expected DefinedRiskCap, got {other:?}"),
        }
    }

    // ---- gate-integration bounds ----------------

    /// The exact recognized condor, honest `ref_price x 100 == M`, within cap,
    /// passes cleanly through the gate.
    #[test]
    fn happy_path_recognized_condor_passes() {
        let intent = dr_intent(
            "SPX",
            canon_legs(),
            NetPrice::Credit(dec("1.37")),
            Decimal::ONE,
            dec("27.13"), // honest: x 100 == M
        );
        assert_eq!(
            eval(cfg(), Some(&Projections::default()), &intent),
            Ok(()),
            "recognized condor, honest ref_price x 100 == M, within cap"
        );
    }

    /// An over-wide condor (honest `ref_price x 100 == M`, `M * qty > 25_000`)
    /// rejects `DefinedRiskCap`, NOT `NotionalCap` -- proving the defined-risk
    /// block runs BEFORE the scalar notional check (ordering is load-bearing).
    #[test]
    fn over_wide_rejects_defined_risk_cap_before_scalar() {
        let intent = dr_intent(
            "SPX",
            canon_legs(),
            NetPrice::Credit(dec("1.37")),
            dec("10"), // M * 10 = 27,130 > 25,000
            dec("27.13"),
        );
        match eval(
            cfg_cap(dec("25000")),
            Some(&Projections::default()),
            &intent,
        ) {
            Err(RejectReason::DefinedRiskCap { exposure, cap, .. }) => {
                assert_eq!(exposure, dec("27130.00"));
                assert_eq!(cap, dec("25000"));
            }
            other => panic!("expected DefinedRiskCap (block precedes scalar), got {other:?}"),
        }
    }

    /// An understated `ref_price` a cent a share under M WITHIN the cap rejects
    /// `RefPriceUnderstatesMaxLoss` -- a bug-detector, not a sizing rule. The
    /// within-cap detail is essential: it must fire on understatement even when
    /// the exposure is otherwise admissible.
    #[test]
    fn understated_ref_price_rejects_within_cap() {
        let intent = dr_intent(
            "SPX",
            canon_legs(),
            NetPrice::Credit(dec("1.37")),
            Decimal::ONE,
            dec("27.12"), // a cent a share under M, exposure 2712 well within 250k cap
        );
        match eval(cfg(), Some(&Projections::default()), &intent) {
            Err(RejectReason::RefPriceUnderstatesMaxLoss {
                ref_price,
                max_loss,
            }) => {
                assert_eq!(ref_price, dec("27.12"));
                assert_eq!(max_loss, dec("2713.00"));
            }
            other => panic!("expected RefPriceUnderstatesMaxLoss, got {other:?}"),
        }
    }

    /// An OVERSTATED `ref_price > M` (within cap) PASSES -- the cross-check
    /// is understatement-only (direction asymmetry). Overstatement is
    /// conservative; only the harmless scalar notional cap could bind it.
    #[test]
    fn overstated_ref_price_passes() {
        let intent = dr_intent(
            "SPX",
            canon_legs(),
            NetPrice::Credit(dec("1.37")),
            Decimal::ONE,
            dec("32.13"), // M + $500, within the 250k cap
        );
        assert_eq!(eval(cfg(), Some(&Projections::default()), &intent), Ok(()));
    }

    /// Boundaries. `M * qty == cap` PASSES (the M-cap is a strict `>`);
    /// `ref_price x 100 == M` PASSES (cross-check is a strict `<`). Non-round M.
    #[test]
    fn boundaries_admit_at_equality() {
        // M = 2713, qty 2 => exposure 5426; cap exactly 5426 admits.
        let intent = dr_intent(
            "SPX",
            canon_legs(),
            NetPrice::Credit(dec("1.37")),
            dec("2"),
            dec("27.13"), // ref_price x 100 == M admits
        );
        assert_eq!(
            eval(cfg_cap(dec("5426")), Some(&Projections::default()), &intent),
            Ok(()),
            "M * qty == cap admits (strict >); ref_price x 100 == M admits (strict <)"
        );
    }

    /// Rule 4 prices an option combo's per-share `ref_price` x 100 x qty. The
    /// refusal is shown on the all-Close twin: on the open, rule 4a's M-cap
    /// fires first at the same bound.
    #[test]
    fn option_spread_notional_carries_the_multiplier() {
        let open = dr_intent(
            "SPX",
            canon_legs(),
            NetPrice::Credit(dec("1.37")),
            dec("2"),
            dec("27.13"),
        );
        assert_eq!(
            eval(cfg_cap(dec("5426")), Some(&Projections::default()), &open),
            Ok(()),
            "2 x 27.13 x 100 is $5426"
        );
        let close = dr_intent(
            "SPX",
            spx_condor_legs(PositionIntentEffect::Close),
            NetPrice::Debit(dec("27.13")),
            dec("2"),
            dec("27.13"),
        );
        assert_eq!(
            eval(cfg_cap(dec("5426")), Some(&Projections::default()), &close),
            Ok(())
        );
        assert_eq!(
            eval(cfg_cap(dec("5425")), Some(&Projections::default()), &close),
            Err(RejectReason::NotionalCap {
                notional: dec("5426"),
                cap: dec("5425"),
            })
        );
    }

    // ---- every reject condition -> OptionShapeUnrecognized ------
    // Driven through the pure function (no gate instance / config needed);
    // each mutates the canonical condor in exactly one dimension.

    fn assert_unrecognized(kind: &OrderKind) {
        assert!(
            matches!(
                defined_risk_max_loss(kind),
                Err(RejectReason::OptionShapeUnrecognized { .. })
            ),
            "expected OptionShapeUnrecognized, got {:?}",
            defined_risk_max_loss(kind)
        );
    }

    #[test]
    fn three_legs_rejects() {
        let mut legs = canon_legs();
        legs.pop(); // 3 legs
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn one_leg_rejects() {
        // A single naked leg is unbounded and has no recognized arm: the
        // leg-count dispatch rejects it. (Replaces the former
        // `r4_two_leg_vertical_rejects`, whose shape is now RECOGNIZED -- see the
        // `v_*` battery below -- so a non-dispatching count is pinned instead.)
        let legs = vec![dr_leg(
            dec("5005"),
            OptionRight::Call,
            Side::Sell,
            PositionIntentEffect::Open,
        )];
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn ratio_two_rejects() {
        let mut legs = canon_legs();
        legs[0].ratio = 2;
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn mixed_expiry_rejects() {
        let mut legs = canon_legs();
        *expiry_of(&mut legs[0]) = jiff::civil::date(2026, 7, 13); // calendar leg
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn inverted_call_wing_rejects() {
        let mut legs = canon_legs();
        *strike_of(&mut legs[3]) = dec("5004"); // long call 5004 <= short call 5005
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn inverted_put_wing_rejects() {
        let mut legs = canon_legs();
        *strike_of(&mut legs[1]) = dec("4980"); // long put 4980 >= short put 4975
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn fly_equality_body_rejects() {
        let mut legs = canon_legs();
        *strike_of(&mut legs[2]) = dec("4975"); // short call == short put 4975 (fly)
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn strictly_inverted_body_rejects() {
        let mut legs = canon_legs();
        *strike_of(&mut legs[2]) = dec("4970"); // short call 4970 < short put 4975 (inverted)
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn debit_open_rejects() {
        assert_unrecognized(&dr_kind("SPX", canon_legs(), NetPrice::Debit(dec("1.37"))));
    }

    #[test]
    fn even_open_rejects() {
        assert_unrecognized(&dr_kind("SPX", canon_legs(), NetPrice::Even));
    }

    #[test]
    fn credit_ge_max_width_rejects() {
        // credit 28.50 == max wing width => M = 0 (impossible guaranteed-profit).
        assert_unrecognized(&dr_kind(
            "SPX",
            canon_legs(),
            NetPrice::Credit(dec("28.50")),
        ));
    }

    #[test]
    fn mixed_open_close_rejects() {
        let mut legs = canon_legs();
        legs[0].effect = Some(PositionIntentEffect::Close); // one Close leg, rest Open
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn two_same_side_calls_rejects() {
        let mut legs = canon_legs();
        legs[3].side = Side::Sell; // both calls Sell -> call wing has no long
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn unknown_underlying_rejects() {
        // A structurally-valid condor on an adjusted root still rejects (fail
        // closed).
        assert_unrecognized(&dr_kind(
            "SPY1",
            canon_legs(),
            NetPrice::Credit(dec("1.37")),
        ));
    }

    // ---- the 2-leg SAME-RIGHT credit vertical arm ---------------
    // A seat may re-sell a stopped wing as a 2-leg all-Open credit
    // vertical. Each test mutates the canonical vertical in EXACTLY ONE
    // dimension, mirroring the condor battery's discipline.

    /// The canonical recognized CALL vertical: short call 5005 / long call
    /// 5033.5, width 28.5. Deliberately the canonical condor's CALL WING, so the
    /// two arms are directly comparable at the same credit.
    fn v_call_legs() -> Vec<Leg> {
        vec![
            dr_leg(
                dec("5005"),
                OptionRight::Call,
                Side::Sell,
                PositionIntentEffect::Open,
            ),
            dr_leg(
                dec("5033.5"),
                OptionRight::Call,
                Side::Buy,
                PositionIntentEffect::Open,
            ),
        ]
    }

    /// The canonical recognized PUT vertical: short put 4975 / long put 4952.5,
    /// width 22.5 (the canonical condor's PUT WING).
    fn v_put_legs() -> Vec<Leg> {
        vec![
            dr_leg(
                dec("4975"),
                OptionRight::Put,
                Side::Sell,
                PositionIntentEffect::Open,
            ),
            dr_leg(
                dec("4952.5"),
                OptionRight::Put,
                Side::Buy,
                PositionIntentEffect::Open,
            ),
        ]
    }

    /// Call vertical: M = (width 28.5 - credit 1.37) * 100 = 2713.00.
    /// There is no second wing and no body, so no `max()` and no cross-wing term.
    #[test]
    fn v_call_vertical_max_loss_is_width_minus_credit() {
        let k = dr_kind("SPX", v_call_legs(), NetPrice::Credit(dec("1.37")));
        assert_eq!(defined_risk_max_loss(&k), Ok(dec("2713.00")));
    }

    /// Put vertical: M = (width 22.5 - credit 1.37) * 100 = 2113.00 --
    /// THIS wing's own width, never `max(call, put)`. Legs are passed
    /// long-then-short to prove identification is by `(right, side)`, NOT by
    /// vector position.
    #[test]
    fn v_put_vertical_max_loss_is_width_minus_credit() {
        let legs = vec![
            dr_leg(
                dec("4952.5"),
                OptionRight::Put,
                Side::Buy,
                PositionIntentEffect::Open,
            ),
            dr_leg(
                dec("4975"),
                OptionRight::Put,
                Side::Sell,
                PositionIntentEffect::Open,
            ),
        ];
        let k = dr_kind("SPX", legs, NetPrice::Credit(dec("1.37")));
        assert_eq!(defined_risk_max_loss(&k), Ok(dec("2113.00")));
    }

    // ---- THE MONEY TESTS: a mixed-RIGHT 2-leg pair is NOT a vertical ----
    // Its short leg has no same-right long to cap it, so it is UNBOUNDED. If
    // this arm partitioned by `side` without first demanding one shared right,
    // these would compute a meaningless "width" and PASS -- admitting exactly
    // the class rule 4a exists to prevent.
    //
    // BOTH VECTOR ORDERINGS of each synthetic are pinned, and that is not
    // cosmetic. The orientation rule keys its direction off the FIRST leg's `right` (the arm's
    // `let right = first.right;`), so for ONE of the two orderings it reads a
    // debit orientation and the credit-sign rule happens to reject the Credit net as well -- a battery that pinned only that ordering would
    // stay green if the shared-right check were deleted, which is the opposite of what a money test
    // is for. The leg vector order is CALLER-chosen; the shared-right check is the only guard that
    // holds at vector-order freedom. Which ordering isolates it is spelled out in
    // `a_mixed_right_synthetic_is_refused_by_the_right_check_alone_in_the_isolating_leg_order`.

    /// Short call 5005 (UNBOUNDED ABOVE) + long put 4952.5, all-Open, credit
    /// 1.37. A side-only partition would "width" this as 52.5 and admit it at
    /// M = 5113.00. Rejected in EITHER leg order.
    #[test]
    fn v_mixed_right_short_call_long_put_rejects() {
        let short_call = dr_leg(
            dec("5005"),
            OptionRight::Call,
            Side::Sell,
            PositionIntentEffect::Open,
        );
        let long_put = dr_leg(
            dec("4952.5"),
            OptionRight::Put,
            Side::Buy,
            PositionIntentEffect::Open,
        );
        for legs in [
            vec![short_call.clone(), long_put.clone()], // call-first
            vec![long_put, short_call], // put-first: the right check alone refuses this one
        ] {
            assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
        }
    }

    /// Short put 4975 (UNBOUNDED to zero) + long call 5033.5. A side-only
    /// partition would "width" this as 58.5 and admit it at M = 5713.00.
    /// Rejected in EITHER leg order.
    #[test]
    fn v_mixed_right_short_put_long_call_rejects() {
        let short_put = dr_leg(
            dec("4975"),
            OptionRight::Put,
            Side::Sell,
            PositionIntentEffect::Open,
        );
        let long_call = dr_leg(
            dec("5033.5"),
            OptionRight::Call,
            Side::Buy,
            PositionIntentEffect::Open,
        );
        for legs in [
            vec![short_put.clone(), long_call.clone()], // put-first
            vec![long_call, short_put], // call-first: the right check alone refuses this one
        ] {
            assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
        }
    }

    /// The money test at the GATE boundary, not just the pure function: a
    /// synthetic stamped with a ref_price that would satisfy BOTH 4a bounds if
    /// the shape were recognized is still refused, because the shape check runs
    /// FIRST. Proves an unbounded 2-leg cannot buy its way past rule 4a with a
    /// generous scalar. Run in BOTH leg orders, including the one where the right check is
    /// the sole refusing predicate.
    #[test]
    fn v_gate_refuses_a_mixed_right_synthetic_however_it_is_priced() {
        let short_call = dr_leg(
            dec("5005"),
            OptionRight::Call,
            Side::Sell,
            PositionIntentEffect::Open,
        );
        let long_put = dr_leg(
            dec("4952.5"),
            OptionRight::Put,
            Side::Buy,
            PositionIntentEffect::Open,
        );
        for legs in [
            vec![short_call.clone(), long_put.clone()],
            vec![long_put, short_call], // put-first: only the right check stands in the way
        ] {
            let intent = dr_intent(
                "SPX",
                legs,
                NetPrice::Credit(dec("1.37")),
                Decimal::ONE,
                dec("5250"), // generous: exceeds any width*100 these strikes could form
            );
            match eval(cfg(), Some(&Projections::default()), &intent) {
                Err(RejectReason::OptionShapeUnrecognized { detail }) => {
                    assert!(
                        detail.contains("share one right"),
                        "rejected for the mixed-right reason, got {detail}"
                    );
                }
                other => panic!("expected OptionShapeUnrecognized for a synthetic, got {other:?}"),
            }
        }
    }

    /// The shared-right check is LOAD-BEARING, demonstrated rather than asserted, AT VECTOR-ORDER
    /// FREEDOM: for each of the two mixed-right hazards there is a leg ordering
    /// in which every other predicate in the arm clears and the shared-right
    /// check is the ONLY thing standing between the synthetic and admission.
    ///
    /// WHICH ORDERING MATTERS, and it is not the obvious one. The orientation rule takes its
    /// direction from the FIRST leg's right (`let right = first.right;`), so:
    ///
    /// | vector | short call + long put | short put + long call |
    /// |---|---|---|
    /// | call-first | the credit-sign rule also rejects (debit orientation, Credit net) | **right check alone** |
    /// | put-first  | **right check alone**                           | the credit-sign rule also rejects (debit orientation, Credit net) |
    ///
    /// So the isolating vectors are PUT-first for the short-call synthetic and
    /// CALL-first for the short-put synthetic -- those are the two pinned here.
    /// Because the leg vector order is CALLER-chosen, the right check is the only guard that
    /// holds however the caller lays the legs out; the credit-sign rule's incidental catch on the
    /// other ordering is a coincidence of `legs[0]`, not a structural backstop.
    ///
    /// The counterfactual was executed OUTSIDE this repo, on a programmatically
    /// extracted copy of these arms with ONLY the right check removed: both
    /// constructions below were ADMITTED, at M = 5113.00 and M = 5713.00 --
    /// plausible-looking numbers for positions unbounded above and below
    /// respectively. The checked-in gate was never mutated to produce that
    /// evidence, and this test is its durable form: drop the right check and the two
    /// `v_mixed_right_*_rejects` money tests above go red (they now carry the
    /// isolating orderings too) while this test explains why.
    #[test]
    fn a_mixed_right_synthetic_is_refused_by_the_right_check_alone_in_the_isolating_leg_order() {
        /// Replays the SHIPPED wing partition and orientation rule on a leg vector: direction keyed off
        /// `legs[0].right` exactly as the arm's `let right = first.right;` does,
        /// long-caps-short in THAT direction, width taken from the ordering just
        /// validated. Deliberately NOT an `.abs()` -- modelling a hypothetical
        /// side-only implementation is what made the previous version of this
        /// test claim more than its construction proved.
        fn shipped_wing_width(legs: &[Leg]) -> Option<Decimal> {
            let contracts: Vec<Contract> = legs.iter().filter_map(Contract::of).collect();
            let right = contracts.first()?.right;
            let wing: Vec<&Contract> = contracts.iter().collect();
            let (short, long) = partition_wing(&wing, "vertical").ok()?;
            match right {
                OptionRight::Call => {
                    (long.strike > short.strike).then(|| long.strike - short.strike)
                }
                OptionRight::Put => {
                    (long.strike < short.strike).then(|| short.strike - long.strike)
                }
            }
        }

        let credit = dec("1.37");
        let cases: [(&str, Vec<Leg>, Decimal, Decimal); 2] = [
            (
                "short call 5005 (unbounded ABOVE) + long put 4952.5, PUT-FIRST",
                vec![
                    dr_leg(
                        dec("4952.5"),
                        OptionRight::Put,
                        Side::Buy,
                        PositionIntentEffect::Open,
                    ),
                    dr_leg(
                        dec("5005"),
                        OptionRight::Call,
                        Side::Sell,
                        PositionIntentEffect::Open,
                    ),
                ],
                dec("52.5"),
                dec("5113.00"),
            ),
            (
                "short put 4975 (unbounded BELOW) + long call 5033.5, CALL-FIRST",
                vec![
                    dr_leg(
                        dec("5033.5"),
                        OptionRight::Call,
                        Side::Buy,
                        PositionIntentEffect::Open,
                    ),
                    dr_leg(
                        dec("4975"),
                        OptionRight::Put,
                        Side::Sell,
                        PositionIntentEffect::Open,
                    ),
                ],
                dec("58.5"),
                dec("5713.00"),
            ),
        ];

        for (label, legs, want_width, want_m) in cases {
            // All-Open, ratio == 1 and one shared expiry: satisfied.
            assert!(
                legs.iter()
                    .all(|l| l.effect == Some(PositionIntentEffect::Open)),
                "all-Open {label}"
            );
            assert!(legs.iter().all(|l| l.ratio == 1), "ratio == 1 {label}");
            assert!(
                legs.iter().all(|l| Contract::of(l).map(|c| c.expiry)
                    == Contract::of(&legs[0]).map(|c| c.expiry)),
                "shared expiry {label}"
            );
            // The wing partition and orientation rule as the arm actually implements them: `partition_wing`
            // ACCEPTS the pair (it only ever looks at `side`, which is precisely
            // why the right check cannot be delegated to it), and the shipped
            // long-caps-short direction test PASSES in this leg order, yielding a
            // positive width from a pair that has no defined risk at all.
            let width = match shipped_wing_width(&legs) {
                Some(w) => w,
                None => panic!(
                    "the wing partition and orientation rule were expected to CLEAR for {label}"
                ),
            };
            assert_eq!(width, want_width, "shipped orientation width for {label}");
            // The strictly-positive credit and M > 0 rules clear too, so without the right check
            // the arm would price and admit this unbounded position.
            assert!(width - credit > Decimal::ZERO, "positive max loss {label}");
            assert_eq!(
                (width - credit) * Decimal::from(100),
                want_m,
                "M for {label}"
            );
            // Yet the real arm refuses it -- on the right check, and in this order only on it.
            match defined_risk_max_loss(&dr_kind("SPX", legs, NetPrice::Credit(credit))) {
                Err(RejectReason::OptionShapeUnrecognized { detail }) => assert!(
                    detail.contains("share one right"),
                    "the right check is the rejecting predicate for {label}, got {detail}"
                ),
                other => panic!("expected the mixed-right reject for {label}, got {other:?}"),
            }
        }
    }

    // ---- every condor predicate that HAS a vertical analogue ----

    #[test]
    fn v_mixed_open_close_rejects() {
        let mut legs = v_call_legs();
        legs[0].effect = Some(PositionIntentEffect::Close);
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn v_ratio_two_rejects() {
        let mut legs = v_call_legs();
        legs[0].ratio = 2;
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn v_mixed_expiry_rejects() {
        let mut legs = v_call_legs();
        *expiry_of(&mut legs[1]) = jiff::civil::date(2026, 7, 13); // diagonal
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn v_two_shorts_rejects() {
        // Two Sells = a naked same-right pair with NO long to cap either.
        let mut legs = v_call_legs();
        legs[1].side = Side::Sell;
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn v_two_longs_rejects() {
        let mut legs = v_call_legs();
        legs[0].side = Side::Buy;
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn v_call_long_at_or_below_short_rejects() {
        // Under a Credit net the long must sit ABOVE the short to cap a short
        // call. Equality first (zero width), then strictly inverted (a debit
        // orientation).
        let mut legs = v_call_legs();
        *strike_of(&mut legs[1]) = dec("5005");
        assert_unrecognized(&dr_kind("SPX", legs.clone(), NetPrice::Credit(dec("1.37"))));
        *strike_of(&mut legs[1]) = dec("4990");
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn v_put_long_at_or_above_short_rejects() {
        // Under a Credit net the long must sit BELOW the short to cap a short put.
        let mut legs = v_put_legs();
        *strike_of(&mut legs[1]) = dec("4975");
        assert_unrecognized(&dr_kind("SPX", legs.clone(), NetPrice::Credit(dec("1.37"))));
        *strike_of(&mut legs[1]) = dec("4990");
        assert_unrecognized(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37"))));
    }

    #[test]
    fn v_debit_rejects() {
        assert_unrecognized(&dr_kind("SPX", v_call_legs(), NetPrice::Debit(dec("1.37"))));
    }

    #[test]
    fn v_even_rejects() {
        assert_unrecognized(&dr_kind("SPX", v_call_legs(), NetPrice::Even));
    }

    #[test]
    fn v_zero_credit_rejects() {
        assert_unrecognized(&dr_kind(
            "SPX",
            v_call_legs(),
            NetPrice::Credit(Decimal::ZERO),
        ));
    }

    #[test]
    fn v_credit_ge_width_rejects() {
        // credit 28.50 == width 28.5 => M = 0 (impossible guaranteed-profit).
        assert_unrecognized(&dr_kind(
            "SPX",
            v_call_legs(),
            NetPrice::Credit(dec("28.50")),
        ));
    }

    #[test]
    fn v_unknown_underlying_rejects() {
        // A structurally-valid vertical on an adjusted root still rejects (fail
        // closed) -- the multiplier resolves in the dispatcher, BEFORE either
        // arm runs.
        assert_unrecognized(&dr_kind(
            "SPY1",
            v_call_legs(),
            NetPrice::Credit(dec("1.37")),
        ));
    }

    // ---- the DEBIT vertical: long nearer the money, max loss = the debit ----

    fn v_leg(strike: &str, right: OptionRight, side: Side) -> Leg {
        dr_leg(dec(strike), right, side, PositionIntentEffect::Open)
    }

    #[test]
    fn an_options_multiplier_is_100_for_a_standard_root_and_refuses_the_rest() {
        let option = |root: &str| Instrument::Option {
            root: root.into(),
            expiry: jiff::civil::date(2026, 11, 20),
            strike: Decimal::from(100),
            right: OptionRight::Call,
        };
        for u in ["GM", "SPX", "SPXW", "XSP"] {
            assert_eq!(multiplier_of(&option(u)), Ok(Decimal::from(100)), "{u}");
        }
        for u in ["GM1", "AAPL7", "gm", "", "TOOLONGX"] {
            assert!(
                matches!(
                    multiplier_of(&option(u)),
                    Err(RejectReason::OptionShapeUnrecognized { ref detail })
                        if detail.contains(&format!("{u:?} is not a standard OCC root"))
                ),
                "{u:?} must refuse"
            );
        }
    }

    /// The walk's GM 90/95 call debit vertical at 1.00: max loss 100 per contract,
    /// admitted by the gate with the honest ref_price.
    #[test]
    fn v_gm_debit_call_vertical_admits() {
        let legs = vec![
            v_leg("90", OptionRight::Call, Side::Buy),
            v_leg("95", OptionRight::Call, Side::Sell),
        ];
        let k = dr_kind("GM", legs.clone(), NetPrice::Debit(dec("1.00")));
        assert_eq!(defined_risk_max_loss(&k), Ok(dec("100.00")));
        let intent = dr_intent(
            "GM",
            legs,
            NetPrice::Debit(dec("1.00")),
            Decimal::ONE,
            dec("1.00"),
        );
        assert_eq!(
            eval(cfg_cap(dec("100")), Some(&Projections::default()), &intent),
            Ok(())
        );
    }

    #[test]
    fn v_debit_put_vertical_admits() {
        let legs = vec![
            v_leg("95", OptionRight::Put, Side::Buy),
            v_leg("90", OptionRight::Put, Side::Sell),
        ];
        let k = dr_kind("GM", legs, NetPrice::Debit(dec("1.20")));
        assert_eq!(defined_risk_max_loss(&k), Ok(dec("120.00")));
    }

    #[test]
    fn v_debit_orientation_with_credit_net_refuses() {
        let legs = vec![
            v_leg("90", OptionRight::Call, Side::Buy),
            v_leg("95", OptionRight::Call, Side::Sell),
        ];
        assert_unrecognized(&dr_kind("GM", legs.clone(), NetPrice::Credit(dec("1.00"))));
        assert_unrecognized(&dr_kind("GM", legs.clone(), NetPrice::Even));
        assert_unrecognized(&dr_kind("GM", legs, NetPrice::Debit(Decimal::ZERO)));
    }

    // ---- the vertical under BOTH rule-4a bounds (i) and (ii) ------------

    /// An honest vertical (`ref_price x 100 == M`) within cap passes cleanly, and an
    /// UNDERSTATED one is refused by bound (i) -- the same two-sided treatment
    /// the condor gets, now proven for the new arm.
    #[test]
    fn v_gate_admits_honest_vertical_and_refuses_an_understated_one() {
        let honest = dr_intent(
            "SPX",
            v_call_legs(),
            NetPrice::Credit(dec("1.37")),
            Decimal::ONE,
            dec("27.13"), // x 100 == M
        );
        assert_eq!(
            eval(cfg(), Some(&Projections::default()), &honest),
            Ok(()),
            "recognized vertical, honest ref_price x 100 == M, within cap"
        );
        // One cent a share under M is a reject (exact Decimal, zero epsilon).
        let under = dr_intent(
            "SPX",
            v_call_legs(),
            NetPrice::Credit(dec("1.37")),
            Decimal::ONE,
            dec("27.12"),
        );
        match eval(cfg(), Some(&Projections::default()), &under) {
            Err(RejectReason::RefPriceUnderstatesMaxLoss {
                ref_price,
                max_loss,
            }) => {
                assert_eq!(ref_price, dec("27.12"));
                assert_eq!(max_loss, dec("2713.00"));
            }
            other => panic!("expected RefPriceUnderstatesMaxLoss, got {other:?}"),
        }
    }

    /// Bound (ii): the vertical's own `M * qty` is capped independently of the
    /// scalar. M = 2713.00; qty 3 => 8,139 admits under cap 9,000, qty 4 =>
    /// 10,852 rejects `DefinedRiskCap` (NOT `NotionalCap` -- 4a runs first).
    #[test]
    fn v_gate_caps_vertical_exposure_by_defined_risk() {
        let c = cfg_cap(dec("9000"));
        let ok = dr_intent(
            "SPX",
            v_call_legs(),
            NetPrice::Credit(dec("1.37")),
            dec("3"),
            dec("27.13"),
        );
        assert_eq!(eval(c.clone(), Some(&Projections::default()), &ok), Ok(()));
        let over = dr_intent(
            "SPX",
            v_call_legs(),
            NetPrice::Credit(dec("1.37")),
            dec("4"),
            dec("27.13"),
        );
        match eval(c, Some(&Projections::default()), &over) {
            Err(RejectReason::DefinedRiskCap {
                max_loss_per_contract,
                exposure,
                cap,
            }) => {
                assert_eq!(max_loss_per_contract, dec("2713.00"));
                assert_eq!(exposure, dec("10852.00"));
                assert_eq!(cap, dec("9000"));
            }
            other => panic!("expected DefinedRiskCap, got {other:?}"),
        }
    }

    // ---- absurd magnitudes are a typed REJECT, never a panic -------
    // `rust_decimal`'s `-`, `*` and `+` PANIC on overflow. Without
    // `gate_checked_sub`/`gate_checked_mul`/`gate_checked_add`, a `Decimal::MAX`
    // strike would unwind `RiskGate::evaluate` with "Multiplication overflowed" in BOTH
    // shape arms -- direction-safe (nothing could be admitted) but a live account
    // actor unwinding is the "silent zombie process" failure the
    // `AttributionContradiction` note in this file exists to prevent.
    //
    // Every one of these types as `ArithmeticOverflow`, NOT as
    // `OptionShapeUnrecognized`. Each test below asserts the reject DETAIL, not
    // just the variant: a variant-only `matches!` passes for ANY guard producing
    // that variant, which is how a test's name becomes a lie (delete the guard to test the test).
    // The detail names the exact computation, so each test can only be satisfied
    // by the site it claims to cover.

    #[test]
    fn dr_absurd_strike_is_a_typed_reject_not_a_panic_in_the_vertical_arm() {
        let mut legs = v_call_legs();
        *strike_of(&mut legs[1]) = Decimal::MAX; // long call at the representable ceiling
        match defined_risk_max_loss(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37")))) {
            Err(RejectReason::ArithmeticOverflow { detail }) => assert_eq!(
                detail,
                "gate arithmetic overflowed computing max-loss points -> dollars \
                 (79228162514264337593543945329 * 100); a value the gate cannot \
                 represent is one it will not admit"
            ),
            other => panic!("expected a typed overflow reject, got {other:?}"),
        }
    }

    #[test]
    fn dr_absurd_strike_is_a_typed_reject_not_a_panic_in_the_condor_arm() {
        let mut legs = canon_legs();
        let long_call = legs
            .iter_mut()
            .find(|l| {
                matches!(
                    l.instrument,
                    Instrument::Option {
                        right: OptionRight::Call,
                        ..
                    }
                ) && l.side == Side::Buy
            })
            .expect("the canonical condor has a long call");
        *strike_of(long_call) = Decimal::MAX;
        match defined_risk_max_loss(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37")))) {
            Err(RejectReason::ArithmeticOverflow { detail }) => assert_eq!(
                detail,
                "gate arithmetic overflowed computing max-loss points -> dollars \
                 (79228162514264337593543945329 * 100); a value the gate cannot \
                 represent is one it will not admit"
            ),
            other => panic!("expected a typed overflow reject, got {other:?}"),
        }
    }

    /// The WIDTH subtraction itself, isolated: `MAX - MIN` is unrepresentable, so
    /// the reject comes from `gate_checked_sub` in the vertical arm rather than
    /// from the later points-to-dollars multiply.
    #[test]
    fn dr_absurd_width_is_a_typed_reject_from_the_checked_subtraction() {
        let mut legs = v_call_legs();
        *strike_of(&mut legs[0]) = Decimal::MIN;
        *strike_of(&mut legs[1]) = Decimal::MAX;
        match defined_risk_max_loss(&dr_kind("SPX", legs, NetPrice::Credit(dec("1.37")))) {
            Err(RejectReason::ArithmeticOverflow { detail }) => assert_eq!(
                detail,
                "gate arithmetic overflowed computing call vertical width \
                 (79228162514264337593543950335 - -79228162514264337593543950335); \
                 a value the gate cannot represent is one it will not admit"
            ),
            other => panic!("expected a typed overflow reject, got {other:?}"),
        }
    }

    /// The same at the GATE boundary: `RiskGate::evaluate` returns a typed reject,
    /// it does not unwind. A strike or `qty` no request may state is refused by
    /// `validate` before any of the gate's arithmetic.
    #[test]
    fn dr_gate_returns_a_typed_reject_rather_than_unwinding_on_absurd_magnitudes() {
        let mut legs = v_call_legs();
        *strike_of(&mut legs[1]) = Decimal::MAX;
        let intent = dr_intent(
            "SPX",
            legs,
            NetPrice::Credit(dec("1.37")),
            Decimal::ONE,
            dec("5250"),
        );
        // A strike past what an item spells is refused by `validate` before any
        // arithmetic; `defined_risk_max_loss` is held to the overflow above.
        match eval(cfg(), Some(&Projections::default()), &intent) {
            Err(RejectReason::Validation(words)) => assert!(
                words.contains("reads back as option:SPX"),
                "the reject names the strike's item, got {words}"
            ),
            other => panic!("expected Validation, got {other:?}"),
        }
        // A qty past `MAX_SIZE` never reaches bound (ii)'s `M * qty`.
        let huge_qty = dr_intent(
            "SPX",
            v_call_legs(),
            NetPrice::Credit(dec("1.37")),
            Decimal::MAX,
            dec("27.13"),
        );
        match eval(cfg(), Some(&Projections::default()), &huge_qty) {
            Err(RejectReason::Validation(words)) => assert_eq!(
                words,
                "qty must be at most 1000000000000, got 79228162514264337593543950335"
            ),
            other => panic!("expected Validation of the qty, got {other:?}"),
        }
    }

    /// Rule 4's scalar `qty * bound_price`, the multiply every asset class reaches,
    /// on an EQUITY order: a `qty` past `MAX_SIZE` is a typed reject from `validate`,
    /// so the product a request states is always representable.
    #[test]
    fn scalar_notional_overflow_is_a_typed_reject_not_a_panic_on_an_equity_order() {
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: dec("100"),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "SPY".into(),
                },
                side: Side::Buy,
                qty: Decimal::MAX,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let mut c = cfg();
        c.sources
            .get_mut("seat:demo")
            .unwrap()
            .allow
            .push("5RH00000/Equity".into());
        match eval(c, Some(&Projections::default()), &intent) {
            Err(RejectReason::Validation(words)) => assert_eq!(
                words,
                "qty must be at most 1000000000000, got 79228162514264337593543950335"
            ),
            other => panic!("expected Validation of the qty, got {other:?}"),
        }
    }

    /// The same through an ALL-CLOSE option, i.e. via the carve-out that exempts
    /// closes from rule 4a: exempting a close from the defined-risk block does NOT
    /// hand it a panic path instead.
    #[test]
    fn scalar_notional_overflow_is_a_typed_reject_on_an_exempt_all_close_option() {
        let close = dr_intent(
            "SPX",
            spx_condor_legs(PositionIntentEffect::Close),
            NetPrice::Debit(dec("0.50")),
            Decimal::MAX,
            dec("1.00"),
        );
        match eval(cfg(), Some(&Projections::default()), &close) {
            Err(RejectReason::Validation(words)) => assert_eq!(
                words,
                "qty must be at most 1000000000000, got 79228162514264337593543950335"
            ),
            other => panic!("expected Validation of the qty, got {other:?}"),
        }
    }

    /// A SHAPE failure and a COMPUTABILITY failure are DISTINGUISHABLE
    /// in the journal and wherever the reason is rendered, which is the whole point of not
    /// folding overflow into `OptionShapeUnrecognized`. Same gate, same underlying,
    /// same qty -- only the failure class differs.
    #[test]
    fn a_shape_reject_and_an_overflow_reject_are_distinguishable() {
        // A mixed-right synthetic: a SHAPE the gate refuses to price.
        let shape = dr_intent(
            "SPX",
            vec![
                dr_leg(
                    dec("4952.5"),
                    OptionRight::Put,
                    Side::Buy,
                    PositionIntentEffect::Open,
                ),
                dr_leg(
                    dec("5005"),
                    OptionRight::Call,
                    Side::Sell,
                    PositionIntentEffect::Open,
                ),
            ],
            NetPrice::Credit(dec("1.37")),
            Decimal::ONE,
            dec("9999"),
        );
        match eval(cfg(), Some(&Projections::default()), &shape) {
            Err(RejectReason::OptionShapeUnrecognized { detail }) => assert!(
                detail.contains("right"),
                "the shape reject names the shared-right check, got {detail}"
            ),
            other => panic!("expected OptionShapeUnrecognized, got {other:?}"),
        }
        // A recognized shape whose magnitudes are not representable.
        let mut legs = v_call_legs();
        *strike_of(&mut legs[1]) = Decimal::MAX;
        let ovf = dr_intent(
            "SPX",
            legs,
            NetPrice::Credit(dec("1.37")),
            Decimal::ONE,
            dec("5250"),
        );
        assert!(
            matches!(
                eval(cfg(), Some(&Projections::default()), &ovf),
                Err(RejectReason::Validation(_))
            ),
            "a strike no item spells is refused by validate, never as an unrecognized shape"
        );
    }

    /// Rule 5's two `Decimal` ADDITIONS (`held + qty` on the open side, `qty +
    /// working_close` on the close side), with every cap configured at
    /// `Decimal::MAX` as `SourceConfig` permits: an absurd `qty` is a typed reject
    /// from `validate` on both sides, never a panic in either sum.
    #[test]
    fn projection_addition_overflow_is_a_typed_reject_not_a_panic() {
        // Rules 4/4b must not fire first: a tiny ref_price keeps `qty * ref_price`
        // representable, and every cap is set to the ceiling.
        let mut c = cfg();
        {
            let sc = c.sources.get_mut("seat:demo").unwrap();
            sc.notional_cap = Decimal::MAX;
            sc.max_contracts = Decimal::MAX;
            sc.max_future_contracts = Decimal::MAX;
            sc.position_limits.insert("5RH00000/XSP".into(), dec("4"));
            sc.position_limits
                .insert(format!("5RH00000/{FOP}"), dec("4"));
        }
        c.sources
            .get_mut("seat:demo")
            .unwrap()
            .allow
            .push("5RH00000/FutureOption".into());
        // OPEN side: a future option order is legless and not netted, so rule 4a is
        // structurally unreachable; its qty(MAX) is refused by `validate` before rule 5.
        let proj = Projections::from_events(&fop_events(1, "f1", dec("4"), true));
        let mut open = fop_intent(Decimal::MAX);
        open.ref_price = dec("0.0000000000000000000000000001");
        match eval(c.clone(), Some(&proj), &open) {
            Err(RejectReason::Validation(words)) => assert_eq!(
                words,
                "qty must be at most 1000000000000, got 79228162514264337593543950335"
            ),
            other => panic!("expected Validation of the open side's qty, got {other:?}"),
        }
        // CLOSE side: the all-Close stamp would route it to the close branch; its
        // qty(MAX) is refused by `validate` first.
        let mut close = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::MAX,
        );
        close.ref_price = dec("0.0000000000000000000000000001");
        // A held position of 4 combos on XSP, so the close has capacity to size against.
        let evs = combo_events(
            1,
            "5RH00000",
            "XSP",
            "o1",
            4,
            Some(4),
            &[OPEN_SELL_PUT],
            true,
        );
        let evs2 = combo_events(
            20,
            "5RH00000",
            "XSP",
            "o2",
            4,
            None,
            &[CLOSE_BUY_PUT],
            false,
        );
        let proj2 = Projections::from_events(&[evs, evs2].concat());
        match eval(c, Some(&proj2), &close) {
            Err(RejectReason::Validation(words)) => assert_eq!(
                words,
                "qty must be at most 1000000000000, got 79228162514264337593543950335"
            ),
            other => panic!("expected Validation of the close side's qty, got {other:?}"),
        }
    }

    /// The JOURNAL-SIDE overflow: unchecked, `projection::position_contracts`
    /// would panic inside the accumulator and unwind the account actor. Two acked-not-terminated `Decimal::MAX`
    /// orders (or combos, on the close side) on the same `(account, underlying)` make the fold's gross
    /// accumulation unrepresentable, so rule 5 now receives a typed
    /// `ProjectionOverflow` from the fallible door and refuses.
    ///
    /// The intent here is DELIBERATELY tiny (`qty = 1`): the unrepresentable
    /// value comes ENTIRELY from the journal. That is the whole point of the
    /// provenance split, and it is why the detail must carry the `JOURNAL-SIDE`
    /// marker while `projection_addition_overflow_is_a_typed_reject_not_a_panic`
    /// (whose `qty` IS the absurd operand) must not.
    #[test]
    fn journal_side_projection_overflow_rejects_and_is_marked_journal_side() {
        let mut c = cfg();
        {
            let sc = c.sources.get_mut("seat:demo").unwrap();
            sc.notional_cap = Decimal::MAX;
            sc.max_contracts = Decimal::MAX;
            sc.position_limits.insert("5RH00000/XSP".into(), dec("4"));
            sc.position_limits
                .insert(format!("5RH00000/{FOP}"), dec("4"));
        }
        c.sources
            .get_mut("seat:demo")
            .unwrap()
            .allow
            .push("5RH00000/FutureOption".into());

        // TWO working (acked, not terminated) MAX-qty future option orders -> the fold's
        // gross accumulation over the open-working set overflows.
        let mut evs = fop_events(1, "o1", Decimal::MAX, false);
        evs.extend(fop_events(10, "o2", Decimal::MAX, false));
        let proj = Projections::from_events(&evs);

        // Sanity: the JOURNAL alone is what is unrepresentable here.
        assert!(
            proj.try_position_contracts("5RH00000", FOP).is_err(),
            "the fold's gross accumulation must be the unrepresentable operand"
        );

        // A one-contract future option order reaches rule 5's gross OPEN arm (legless,
        // so rule 4a is structurally unreachable; not netted).
        let open = fop_intent(Decimal::ONE);
        match eval(c.clone(), Some(&proj), &open) {
            Err(RejectReason::ArithmeticOverflow { detail }) => {
                assert!(
                    detail.starts_with("JOURNAL-SIDE:"),
                    "the reject must carry its journal-side provenance: {detail}"
                );
                assert!(
                    detail.contains("position_contracts") || detail.contains("held + open-working"),
                    "the reject must name the projection accumulator: {detail}"
                );
                assert!(
                    detail.contains("5RH00000") && detail.contains(FOP),
                    "the reject must name the account and underlying: {detail}"
                );
            }
            other => panic!("expected a journal-side ArithmeticOverflow, got {other:?}"),
        }

        // The CLOSE side has the same property through
        // `try_working_all_close_contracts`.
        let close_combo = |id0: i64, order_id: &str| -> Vec<Event> {
            let iid = taji_brokerage::ids::mint("intent");
            let intent = xsp_condor_close(
                iid,
                "5RH00000",
                OrderSource::Seat("demo".into()),
                Decimal::MAX,
            );
            vec![
                ev(id0, "5RH00000", EventKind::IntentReceived { intent }),
                ev(
                    id0 + 1,
                    "5RH00000",
                    EventKind::OrderAcked {
                        native_id: None,
                        intent_id: iid,
                        broker: "third".into(),
                        order_id: order_id.into(),
                    },
                ),
            ]
        };
        let mut cevs = close_combo(30, "o3");
        cevs.extend(close_combo(40, "o4"));
        let cproj = Projections::from_events(&cevs);
        let close = xsp_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::ONE,
        );
        match eval(c, Some(&cproj), &close) {
            Err(RejectReason::ArithmeticOverflow { detail }) => {
                assert!(
                    detail.starts_with("JOURNAL-SIDE:"),
                    "close-side journal overflow must be marked too: {detail}"
                );
                assert!(
                    detail.contains("working_all_close_contracts")
                        || detail.contains("open all-Close"),
                    "the reject must name the close-side accumulator: {detail}"
                );
            }
            other => panic!("expected a journal-side ArithmeticOverflow on close, got {other:?}"),
        }
    }

    /// Direction-safety of the checked arithmetic, stated as a test rather than
    /// as a comment: for a REPRESENTABLE input the checked helpers return exactly
    /// what the `-` / `*` / `+` operators returned, so no realistic order changes
    /// disposition. (The canonical values are pinned separately by
    /// `condor_max_loss_canonical_is_2713` and
    /// `v_call_vertical_max_loss_is_width_minus_credit`.) The overflow cases
    /// assert the full detail, so a helper that silently stopped naming its
    /// computation would turn this red.
    #[test]
    fn gate_checked_helpers_are_transparent_for_representable_inputs() {
        assert_eq!(
            gate_checked_sub(dec("5033.5"), dec("5005"), "w"),
            Ok(dec("28.5"))
        );
        assert_eq!(
            gate_checked_sub(dec("28.5"), dec("1.37"), "m"),
            Ok(dec("27.13"))
        );
        assert_eq!(
            gate_checked_mul(dec("27.13"), Decimal::from(100), "$"),
            Ok(dec("2713.00"))
        );
        assert_eq!(gate_checked_add(dec("4"), dec("3"), "p"), Ok(dec("7")));
        assert_eq!(
            gate_checked_mul(Decimal::MAX, Decimal::from(100), "$"),
            Err(RejectReason::ArithmeticOverflow {
                detail: "gate arithmetic overflowed computing $ \
                         (79228162514264337593543950335 * 100); a value the gate \
                         cannot represent is one it will not admit"
                    .to_string()
            })
        );
        assert_eq!(
            gate_checked_sub(Decimal::MAX, Decimal::MIN, "w"),
            Err(RejectReason::ArithmeticOverflow {
                detail: "gate arithmetic overflowed computing w \
                         (79228162514264337593543950335 - -79228162514264337593543950335); \
                         a value the gate cannot represent is one it will not admit"
                    .to_string()
            })
        );
        assert_eq!(
            gate_checked_add(Decimal::MAX, Decimal::ONE, "p"),
            Err(RejectReason::ArithmeticOverflow {
                detail: "gate arithmetic overflowed computing p \
                         (79228162514264337593543950335 + 1); a value the gate \
                         cannot represent is one it will not admit"
                    .to_string()
            })
        );
    }

    // ---- the OPEN-side trigger EXEMPTS closes ------------

    /// An all-Close 4-leg buy-back with net DEBIT is EXEMPT -- it evaluates
    /// as pre-change (rule 5 governs). Its net-Debit shape would be rejected by
    /// the defined-risk block if that block ran, proving the exemption is
    /// load-bearing (never block the risk-reducing side).
    #[test]
    fn all_close_debit_buyback_exempt() {
        let close = spx_condor_close(
            taji_brokerage::ids::mint("intent"),
            "5RH00000",
            OrderSource::Seat("demo".into()),
            Decimal::ONE,
        );
        assert_eq!(eval(cfg(), Some(&Projections::default()), &close), Ok(()));
    }

    /// A 2-leg all-Close partial close (wing exit / EmergencyFlatten
    /// liveness) passes the exemption -- a 2-leg shape would be rejected by the
    /// defined-risk block (leg count != 4) if it ran.
    #[test]
    fn two_leg_all_close_partial_exempt() {
        let legs = vec![
            dr_leg(
                dec("4975"),
                OptionRight::Put,
                Side::Buy,
                PositionIntentEffect::Close,
            ),
            dr_leg(
                dec("4952.5"),
                OptionRight::Put,
                Side::Sell,
                PositionIntentEffect::Close,
            ),
        ];
        let close = dr_intent(
            "SPX",
            legs,
            NetPrice::Debit(dec("0.50")),
            Decimal::ONE,
            dec("27.13"),
        );
        assert_eq!(eval(cfg(), Some(&Projections::default()), &close), Ok(()));
    }

    // ---- non-option intents are structurally unaffected -----------

    /// An allow-listed equity intent passes UNCHANGED -- the defined-risk
    /// block is structurally unreachable for a non-option kind (no legs). (The
    /// Future twin is `evaluate_admits_allowlisted_future` above, unchanged.)
    #[test]
    fn equity_open_unaffected_by_defined_risk_block() {
        let cfg: GateConfig = toml::from_str(
            r#"
            [sources."seat:alpha"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 10
            notional_cap = "250000"
            allow = ["5RH00000/Equity"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:alpha".position_limits]
        "#,
        )
        .unwrap();
        let equity = OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "5RH00000".into(),
            source: OrderSource::Seat("alpha".into()),
            ref_price: dec("512.34"),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "SPY".into(),
                },
                side: Side::Buy,
                qty: dec("100"),
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        assert_eq!(
            RiskGate::new(cfg).evaluate(
                &equity,
                "2026-07-06T14:29:56Z".parse().unwrap(),
                Some(&Projections::default()),
                &mut RateState::default(),
            ),
            Ok(())
        );
    }

    // ---- no new SourceConfig field / no serde defaults ------------

    /// NO defined-risk config field was added -- a source carrying one
    /// loud-fails on parse (`deny_unknown_fields`), and the pre-existing config
    /// still parses unchanged.
    #[test]
    fn no_defined_risk_config_field() {
        assert!(
            cfg_live().validate_live_caps().is_ok(),
            "existing config parses unchanged"
        );
        let r = toml::from_str::<GateConfig>(
            r#"
            [sources."seat:demo"]
            kill = false
            max_ref_price_age_ms = 5000
            capped_only = false
            max_intents_per_minute = 10
            notional_cap = "250000"
            allow = ["5RH00000/Option"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            defined_risk_enabled = true
            [sources."seat:demo".position_limits]
        "#,
        );
        assert!(
            r.is_err(),
            "a defined-risk config field must not exist -- deny_unknown_fields rejects it"
        );
    }

    // ---- fail-closed, never panic, on a degenerate path -----------

    /// The pure function fails CLOSED (typed reject, never panic) even on
    /// the structurally-unreachable non-option branch.
    #[test]
    fn non_option_kind_returns_err_not_panic() {
        let equity = OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "SPY".into(),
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
        };
        assert!(matches!(
            defined_risk_max_loss(&equity),
            Err(RejectReason::OptionShapeUnrecognized { .. })
        ));
    }

    /// The three new variants serialize inside a journaled `IntentRejected`
    /// payload (self-contained JSONB), like every reject.
    #[test]
    fn defined_risk_rejects_serialize_in_intent_rejected() {
        for reason in [
            RejectReason::OptionShapeUnrecognized {
                detail: "3 legs".into(),
            },
            RejectReason::RefPriceUnderstatesMaxLoss {
                ref_price: dec("27.12"),
                max_loss: dec("2713.00"),
            },
            RejectReason::DefinedRiskCap {
                max_loss_per_contract: dec("2890.00"),
                exposure: dec("26010.00"),
                cap: dec("25000"),
            },
        ] {
            let ev = EventKind::IntentRejected {
                intent_id: taji_brokerage::ids::mint("intent"),
                reason: reason.clone(),
            };
            let v = serde_json::to_value(&ev).unwrap();
            let back: EventKind = serde_json::from_value(v).unwrap();
            assert_eq!(back, ev);
        }
    }

    // -----------------------------------------------------------------------------------
    // rule 6, declared-position OWNERSHIP.
    // -----------------------------------------------------------------------------------

    /// Two seats allow-listed for EQUITY on ONE account -- the co-tenancy
    /// shape rule 6 exists for. `cfg()` is option-only on one source, so this
    /// battery carries its own config rather than bending that one.
    fn cfg_two_equity_seats() -> GateConfig {
        toml::from_str(
            r#"
            [sources."seat:alpha"]
            kill = false
            max_ref_price_age_ms = 60000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["acct-1/Equity"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:alpha".position_limits]

            [sources."seat:beta"]
            kill = false
            max_ref_price_age_ms = 60000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["acct-1/Equity"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:beta".position_limits]

            [sources."reconciler"]
            kill = false
            max_ref_price_age_ms = 60000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["acct-1/Equity"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."reconciler".position_limits]

            [sources."human"]
            kill = false
            max_ref_price_age_ms = 60000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["acct-1/Equity"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."human".position_limits]
        "#,
        )
        .expect("the M-O2 fixture parses")
    }

    /// A plain equity BUY on `acct-1`, priced so no bound above rule 6 can fire.
    fn eq_buy(symbol: &str, source: OrderSource, qty: i64) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "acct-1".into(),
            source,
            ref_price: dec("10"),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.into(),
                },
                side: Side::Buy,
                qty: Decimal::from(qty),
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

    /// The one event that CLAIMS: an `IntentReceived` from a `Seat` source.
    fn claim_events(symbol: &str, seat: &str) -> Vec<Event> {
        vec![ev(
            1,
            "acct-1",
            EventKind::IntentReceived {
                intent: eq_buy(symbol, OrderSource::Seat(seat.into()), 1),
            },
        )]
    }

    /// A non-zero position on `symbol` that NOBODY claimed -- a human-reported
    /// offset on an account with no intent history.
    fn unowned_position_events(symbol: &str, qty: i64) -> Vec<Event> {
        vec![ev(
            1,
            "acct-1",
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "an outside fill nobody in stadium opened".into(),
                adjustment_id: format!("adopt:{symbol}:0"),
                body: AdjustmentBody::LegOffset {
                    instrument_id: symbol.into(),
                    instrument: taji_brokerage::intent::Instrument::Equity {
                        symbol: symbol.into(),
                    },
                    quantity_delta: Decimal::from(qty),
                },
            },
        )]
    }

    /// The `OwnershipConflict{Some}` arm: `beta` may not open on a key `alpha`
    /// claimed, and the rejection NAMES the key and the owner -- the two facts a
    /// substituting seat acts on.
    #[test]
    fn a_key_owned_by_another_seat_is_refused_with_the_owner_named() {
        let proj = Projections::from_events(&claim_events("QQQ", "alpha"));
        let intruder = eq_buy("QQQ", OrderSource::Seat("beta".into()), 1);
        assert_eq!(
            eval(cfg_two_equity_seats(), Some(&proj), &intruder),
            Err(RejectReason::OwnershipConflict {
                claim_key: "QQQ".into(),
                owner: Some("seat:alpha".into()),
            }),
            "the payload is a contract: the claim key to substitute away from, \
             and WHICH refusal this is"
        );
    }

    /// The `OwnershipConflict{None}` arm: an unowned key carrying a position
    /// nobody opened is refused, and the absent owner is what tells a seat this is
    /// the unattended-book shape rather than a co-tenancy one.
    #[test]
    fn an_unowned_key_carrying_a_position_is_refused_with_no_owner() {
        let proj = Projections::from_events(&unowned_position_events("SPY", 7));
        let opener = eq_buy("SPY", OrderSource::Seat("alpha".into()), 1);
        assert_eq!(
            eval(cfg_two_equity_seats(), Some(&proj), &opener),
            Err(RejectReason::OwnershipConflict {
                claim_key: "SPY".into(),
                owner: None
            })
        );
    }

    /// The two PROCEED arms, which are what keep the rule from being a blanket
    /// refusal: the owner acts on its own key, and any seat may open on a key
    /// that is unowned AND flat -- the ordinary path by which a claim is made.
    #[test]
    fn the_owner_proceeds_and_an_unowned_flat_key_is_claimable() {
        let proj = Projections::from_events(&claim_events("QQQ", "alpha"));
        assert_eq!(
            eval(
                cfg_two_equity_seats(),
                Some(&proj),
                &eq_buy("QQQ", OrderSource::Seat("alpha".into()), 1)
            ),
            Ok(()),
            "the owner adding to its own claim key must pass"
        );
        assert_eq!(
            eval(
                cfg_two_equity_seats(),
                Some(&proj),
                &eq_buy("IWM", OrderSource::Seat("beta".into()), 1)
            ),
            Ok(()),
            "an untouched key is unowned and flat: the `IntentReceived` this gate is about \
             to authorise is what claims it"
        );
    }

    // ----------------------------------------------------------------------
    // Rule 6 keys on the CONTRACT, so two SPXW seats share an account.
    // ----------------------------------------------------------------------

    /// The SPXW put vertical both seats send, on `acct-1`.
    fn spxw_vertical(
        seat: &str,
        short: i64,
        long: i64,
        effect: PositionIntentEffect,
    ) -> OrderIntent {
        let leg = |strike: i64, side: Side| Leg {
            instrument: Instrument::Option {
                root: "SPX".into(),
                expiry: jiff::civil::date(2026, 9, 13),
                strike: Decimal::from(strike),
                right: OptionRight::Put,
            },
            side,
            ratio: 1,
            effect: Some(effect),
        };
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_brokerage::ids::mint("intent"),
            account: "acct-1".into(),
            source: OrderSource::Seat(seat.into()),
            // Rule 4a's bound for a 20-wide vertical taking a 1.00 credit.
            ref_price: dec("1900.00"),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![leg(short, Side::Sell), leg(long, Side::Buy)],
                qty: Decimal::ONE,
                net: NetPrice::Credit(dec("1.00")),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    fn cfg_two_option_seats() -> GateConfig {
        toml::from_str(
            r#"
            [sources."seat:demo"]
            kill = false
            max_ref_price_age_ms = 60000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["acct-1/Option"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:demo".position_limits]

            [sources."seat:demo2"]
            kill = false
            max_ref_price_age_ms = 60000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["acct-1/Option"]
            max_contracts = "1000000"
            max_future_contracts = "1000000"
            [sources."seat:demo2".position_limits]
        "#,
        )
        .unwrap()
    }

    /// The whole point of the change: one account, two SPXW seats, different
    /// contracts, neither refused.
    #[test]
    fn two_seats_may_open_different_spxw_contracts_on_one_account() {
        let demo = spxw_vertical("demo", 5800, 5780, PositionIntentEffect::Open);
        let proj = Projections::from_events(&[ev(
            1,
            "acct-1",
            EventKind::IntentReceived {
                intent: demo.clone(),
            },
        )]);
        assert_eq!(eval(cfg_two_option_seats(), Some(&proj), &demo), Ok(()));
        assert_eq!(
            eval(
                cfg_two_option_seats(),
                Some(&proj),
                &spxw_vertical("demo2", 5700, 5680, PositionIntentEffect::Open)
            ),
            Ok(()),
            "a disjoint pair of contracts on the same underlying is not a conflict"
        );
    }

    #[test]
    fn the_same_contract_is_refused_and_names_the_first_owner() {
        let demo = spxw_vertical("demo", 5800, 5780, PositionIntentEffect::Open);
        let proj = Projections::from_events(&[ev(
            1,
            "acct-1",
            EventKind::IntentReceived { intent: demo },
        )]);
        // demo2's long leg is demo's short contract.
        let clash = spxw_vertical("demo2", 5820, 5800, PositionIntentEffect::Open);
        assert_eq!(
            eval(cfg_two_option_seats(), Some(&proj), &clash),
            Err(RejectReason::OwnershipConflict {
                claim_key: "SPX:2026-09-13:P:5800".into(),
                owner: Some("seat:demo".into()),
            }),
            "one shared contract refuses the whole intent, and names it"
        );
    }

    #[test]
    fn the_owner_may_close_its_own_contract() {
        let demo = spxw_vertical("demo", 5800, 5780, PositionIntentEffect::Open);
        let proj = Projections::from_events(&[ev(
            1,
            "acct-1",
            EventKind::IntentReceived { intent: demo },
        )]);
        let close = spxw_vertical("demo", 5800, 5780, PositionIntentEffect::Close);
        assert_eq!(
            eval(cfg_two_option_seats(), Some(&proj), &close),
            Ok(()),
            "the owner closing its own contracts must pass"
        );
    }

    /// An option leg nobody opened resolves to NO claim key, so rule 6 has nothing
    /// to refuse on. The guard for that shape is the venue's admission page
    /// (`unowned_positions`), not this rule -- pinned, not strengthened.
    #[test]
    fn an_unattributed_option_leg_is_not_a_rule_6_refusal() {
        let stray = vec![ev(
            1,
            "acct-1",
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "an outside option fill nobody in stadium opened".into(),
                adjustment_id: "adopt:SPXW260913P05800000:0".into(),
                body: AdjustmentBody::LegOffset {
                    instrument_id: "SPXW260913P05800000".into(),
                    instrument: Instrument::of_symbol("SPXW260913P05800000").unwrap(),
                    quantity_delta: Decimal::NEGATIVE_ONE,
                },
            },
        )];
        let proj = Projections::from_events(&stray);
        assert_eq!(
            eval(
                cfg_two_option_seats(),
                Some(&proj),
                &spxw_vertical("demo2", 5800, 5780, PositionIntentEffect::Open)
            ),
            Ok(()),
            "an unattributed leg maps to no claim key, so rule 6 sees an unowned flat key"
        );
    }

    /// A released claim is claimable again by ANOTHER seat: `alpha` claims
    /// QQQ, fills, is flattened to zero and its order terminates -- release fires,
    /// and `beta`'s open is no longer a conflict. This is the rule's liveness
    /// property; without it the first claimer would own a key forever.
    #[test]
    fn a_released_key_is_claimable_by_another_seat() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ev(
                1,
                "acct-1",
                EventKind::IntentReceived {
                    intent: OrderIntent {
                        intent_id: iid,
                        ..eq_buy("QQQ", OrderSource::Seat("alpha".into()), 5)
                    },
                },
            ),
            ev(
                2,
                "acct-1",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "first".into(),
                    order_id: "o1".into(),
                },
            ),
            ev(
                3,
                "acct-1",
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "first".into(),
                    order_id: "o1".into(),
                    instrument_id: "QQQ".into(),
                    side: Side::Buy,
                    price: dec("10"),
                    quantity: dec("5"),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "x1".into(),
                    fill_source: taji_brokerage::FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            ev(
                4,
                "acct-1",
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "o1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "first".into(),
                    why: None,
                },
            ),
        ];
        let held = Projections::from_events(&evs);
        assert_eq!(
            eval(
                cfg_two_equity_seats(),
                Some(&held),
                &eq_buy("QQQ", OrderSource::Seat("beta".into()), 1)
            ),
            Err(RejectReason::OwnershipConflict {
                claim_key: "QQQ".into(),
                owner: Some("seat:alpha".into()),
            }),
            "precondition: while alpha holds it, the key is alpha's"
        );

        let mut flat = evs;
        flat.push(ev(
            5,
            "acct-1",
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "flattened outside stadium".into(),
                adjustment_id: "adopt:QQQ:0".into(),
                body: AdjustmentBody::LegOffset {
                    instrument_id: "QQQ".into(),
                    instrument: taji_brokerage::intent::Instrument::Equity {
                        symbol: "QQQ".into(),
                    },
                    quantity_delta: dec("-5"),
                },
            },
        ));
        let released = Projections::from_events(&flat);
        assert_eq!(
            eval(
                cfg_two_equity_seats(),
                Some(&released),
                &eq_buy("QQQ", OrderSource::Seat("beta".into()), 1)
            ),
            Ok(()),
            "flat and terminated releases the claim, so the key is open to whoever asks next"
        );
    }

    /// Every non-seat source BYPASSES, on a key another seat owns AND on
    /// an unowned occupied key. `Reconciler` is the load-bearing one -- it
    /// corrects the book to broker truth and refusing it would leave the journal
    /// knowingly wrong.
    #[test]
    fn non_seat_sources_bypass_the_ownership_rule() {
        let owned = Projections::from_events(&claim_events("QQQ", "alpha"));
        let unowned = Projections::from_events(&unowned_position_events("QQQ", 7));
        for source in [OrderSource::Reconciler, OrderSource::Human] {
            for proj in [&owned, &unowned] {
                assert_eq!(
                    eval(
                        cfg_two_equity_seats(),
                        Some(proj),
                        &eq_buy("QQQ", source.clone(), 1)
                    ),
                    Ok(()),
                    "{source:?} must pass rule 6 whatever the journal says about ownership"
                );
            }
        }
    }

    /// Rule 6 fails CLOSED with no projection, and unconditionally -- unlike rule
    /// 5, whose fail-closed arm needs a configured limit. "I cannot read the
    /// journal" and "nobody owns this key" are the same `None`, and the second is
    /// an authorisation.
    #[test]
    fn the_ownership_rule_fails_closed_without_a_projection() {
        assert_eq!(
            eval(
                cfg_two_equity_seats(),
                None,
                &eq_buy("QQQ", OrderSource::Seat("alpha".into()), 1)
            ),
            Err(RejectReason::ProjectionUnavailable),
            "no source has a position limit configured here, so ONLY rule 6 can produce this"
        );
    }

    /// Rule 6 is LAST: an intent that also breaks a cheaper bound reports THAT
    /// bound, not a conflict. A conflict reported for an order that was never
    /// admissible would send a substituting seat a name over a rate limit.
    #[test]
    fn a_cheaper_bound_outranks_the_ownership_refusal() {
        let proj = Projections::from_events(&claim_events("QQQ", "alpha"));
        let mut c = cfg_two_equity_seats();
        c.sources
            .get_mut("seat:beta")
            .expect("the fixture source")
            .notional_cap = dec("5");
        assert_eq!(
            eval(
                c,
                Some(&proj),
                &eq_buy("QQQ", OrderSource::Seat("beta".into()), 1)
            ),
            Err(RejectReason::NotionalCap {
                notional: dec("10"),
                cap: dec("5")
            })
        );
    }

    /// The new variant survives the journal round trip, in BOTH shapes. It is
    /// serialized whole into an `IntentRejected` row's JSONB, so its wire shape is
    /// durable the moment it ships.
    #[test]
    fn ownership_conflict_serializes_in_intent_rejected() {
        for reason in [
            RejectReason::OwnershipConflict {
                claim_key: "QQQ".into(),
                owner: Some("seat:alpha".into()),
            },
            RejectReason::OwnershipConflict {
                claim_key: "SPY".into(),
                owner: None,
            },
        ] {
            let ev = EventKind::IntentRejected {
                intent_id: taji_brokerage::ids::mint("intent"),
                reason: reason.clone(),
            };
            let v = serde_json::to_value(&ev).expect("serializes");
            let back: EventKind = serde_json::from_value(v).expect("round-trips");
            assert_eq!(back, ev);
        }
    }
}
