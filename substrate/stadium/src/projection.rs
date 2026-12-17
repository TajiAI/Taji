//! Pure projection folds over `&[Event]`, keyed (account, instrument). Rebuilt
//! on boot; checked against broker truth by the reconciler. `position` includes
//! open (acked, not-yet-terminal) working orders per the risk-gate contract.

use crate::event::{AdjustmentBody, DeclaredPosition, Event, EventKind, Owner, TerminalState};
use crate::reconcile::OutOfScopePosition;
use rust_decimal::Decimal;
use std::collections::{BTreeMap, BTreeSet};
use taji_brokerage::intent::{Instrument, OptionRight, OrderKind, OrderSource, Side};
use taji_brokerage::{Fill, InstrumentClass, LegRef, Position};
use uuid::Uuid;

/// Which [`Instrument`] a `LegFilled` folds under: the owning spread's leg the id spells
/// ([`canonical_id`] against each leg's [`Instrument::id`]), else the OWNING intent's class
/// (`kind.class()`), else the spelling's, with the venue's id as the rest. `None` for an option id neither OCC nor
/// a venue's plain spelling, or a future's that is no dated contract, which `reconcile` refuses to journal (`DiscrepancyKind::UnspelledLeg`).
///
/// A free function because [`fill_of`] keys a fill through it too: one impl, so a seat's book and
/// the journal's fold cannot key the same fill differently.
pub fn leg_instrument(owning_kind: Option<&OrderKind>, instrument_id: &str) -> Option<Instrument> {
    let id = instrument_id.to_string();
    let canonical = canonical_id(instrument_id);
    if let Some(leg) = owning_kind
        .into_iter()
        .flat_map(OrderKind::legs)
        .find(|leg| leg.instrument.id() == canonical)
    {
        return Some(leg.instrument.clone());
    }
    Some(match owning_kind.map(OrderKind::class) {
        None => Instrument::of_symbol(instrument_id)?,
        Some(InstrumentClass::Equity) => Instrument::Equity { symbol: id },
        Some(InstrumentClass::Future) => {
            Instrument::of_symbol(instrument_id).filter(|i| i.class() == InstrumentClass::Future)?
        }
        Some(InstrumentClass::FutureOption) => Instrument::FutureOption { contract: id },
        Some(InstrumentClass::Crypto) => Instrument::Crypto { pair: id },
        Some(InstrumentClass::Forex) => Instrument::Forex { pair: id },
        Some(InstrumentClass::Index) => Instrument::Index { symbol: id },
        Some(InstrumentClass::Option) => {
            Instrument::of_symbol(instrument_id).filter(|i| i.class() == InstrumentClass::Option)?
        }
    })
}

/// The [`Fill`] a `LegFilled` is, its instrument keyed by [`leg_instrument`] under the owning
/// intent's kind; `None` for any other event or an id no instrument spells. `realized` is the
/// read model's to fill.
pub fn fill_of(owning_kind: Option<&OrderKind>, event: &Event) -> Option<Fill> {
    let EventKind::LegFilled {
        intent_id,
        order_id,
        instrument_id,
        side,
        price,
        quantity,
        fee,
        fee_in_kind,
        execution_id,
        fill_source,
        role,
        tranche,
        ..
    } = &event.kind
    else {
        return None;
    };
    Some(Fill {
        id: *intent_id,
        instrument: leg_instrument(owning_kind, instrument_id)?,
        leg: role.map(|role| LegRef {
            role,
            tranche: *tranche,
        }),
        side: *side,
        qty: *quantity,
        price: *price,
        at: event.ts.as_second(),
        order_id: Some(order_id.clone()),
        execution_id: Some(execution_id.clone()),
        fee: *fee,
        fee_in_kind: *fee_in_kind,
        realized: None,
        source: *fill_source,
    })
}

/// A fold's net as a [`Position`]: the fold knows neither basis nor mark.
fn position((key, net): (&Instrument, &Decimal)) -> Position {
    Position {
        instrument: key.clone(),
        qty: *net,
        basis: None,
        mark: None,
    }
}

/// A venue's instrument id in [`Instrument::id`]'s spelling, the one string every join compares
/// (a venue's plain `SPXW 260803C7605` reads as OCC's); an id no instrument spells stays as sent.
pub fn canonical_id(venue_id: &str) -> String {
    Instrument::of_symbol(venue_id).map_or_else(|| venue_id.to_string(), |i| i.id())
}

/// What the fold retains of an `IntentReceived`, for every consumer that
/// resolves an `intent_id` back to the order that made it.
///
/// A named struct rather than the `(String, OrderSource, OrderKind)` tuple it
/// replaced, and the reason is the fourth and fifth fields: `ref_price` and
/// `ref_price_asof` are the two the tuple did not carry and a resting-order
/// record needs. Three positional fields were already at
/// the limit of what a `let (acct, _source, kind) = ..` destructuring reads
/// honestly; five would not be, and every one of the fourteen call sites that
/// ignored a field would have to grow another `_`.
///
/// Reproduced verbatim from the intent, never derived. Fold-derived as ever:
/// rebuilt on replay, never persisted, no serde surface.
#[derive(Debug, Clone)]
pub struct IntentRecord {
    pub account: String,
    pub source: OrderSource,
    pub kind: OrderKind,
    pub ref_price: Decimal,
    pub ref_price_asof: jiff::Timestamp,
}

#[derive(Debug, Clone, Default)]
pub struct Projections {
    filled: BTreeMap<(String, Instrument), Decimal>,
    open: BTreeMap<String, BTreeSet<Uuid>>,
    intents: BTreeMap<Uuid, IntentRecord>,
    /// Filled-and-held combo contracts per (account, underlying), for non-netted kinds
    /// only (options, spreads, future options, forex, index; see [`is_netted`]).
    /// Accumulated on a `Filled` terminal of an opening order; rule 5's gross arm reads
    /// this + open-working orders. Gross magnitude (abs).
    held: BTreeMap<(String, String), Decimal>,
    /// Leg-to-underlying attribution, recorded at fold time --
    /// `LegFilled.intent_id -> intents[..] -> underlying_key(kind)` for fills
    /// whose intent is on file (intent-less fills stay UNATTRIBUTED, the
    /// fail-closed direction: they can never raise `close_capacity`), plus the
    /// event's own `underlying` for `ComboSettlement` legs (already attributed
    /// at synthesis). A `BTreeSet` per key so a conflicting double-attribution
    /// (one leg id observed under TWO underlyings) is REPRESENTED, and
    /// [`close_capacity`](Self::close_capacity) fails LOUD on it instead of
    /// silently picking.
    leg_underlying: BTreeMap<(String, Instrument), BTreeSet<String>>,
    /// Fill-time attribution of a broker leg key to the CONTRACT claim key of its owning intent:
    /// `OrderAcked` carries no per-leg ids, so the contract a fill belongs to is recovered from
    /// the intent's own legs by side, narrowed by the (right, strike) the broker id spells when
    /// the side alone matches two legs ([`occ_right_strike`] reads both venue spellings,
    /// `SPXW260913P05800000` from an 8-digit-strike venue and `SPXW 260913P5800` from a plain one). A `BTreeSet`
    /// so a leg observed under two contracts across events is REPRESENTED and
    /// [`claim_key_of`](Self::claim_key_of) answers `None` for it, exactly as it does for a leg
    /// observed under two underlyings.
    leg_claim: BTreeMap<(String, Instrument), BTreeSet<String>>,
    /// Per-source filled net, keyed `(account, source_key, instrument)`.
    /// Maintained in [`apply`](Self::apply) ALONGSIDE `filled` (which is
    /// byte-unchanged); each `LegFilled` is attributed to
    /// `intents[intent_id].source` via [`source_key`]. An intent-less `LegFilled`
    /// (the option-leg fallback) writes NOTHING here -- the byte-mirror of
    /// `leg_underlying`'s fail-closed "intent-less fills stay UNATTRIBUTED"
    /// treatment; production's intent-before-wire guarantee
    /// makes that synthetic-test-only, and it creates only benign
    /// aggregate/by-source divergence, never a wrong halt. Fold-derived only
    /// (rebuilt on replay, never persisted, no serde surface).
    filled_by_source: BTreeMap<(String, String, Instrument), Decimal>,
    /// THE OWNERSHIP RECORD -- `(account, claim_key) -> owning source_key`.
    ///
    /// The claim keys of an intent are [`claim_keys`]: ONE PER OPTION CONTRACT for a multi-leg
    /// option (so a condor claims four keys, one per leg's contract, and two seats may hold
    /// different contracts on one account), a contract for a future, a symbol for equity, a pair
    /// for crypto. Claimed at the first `IntentReceived` a `Seat` source puts on
    /// an unclaimed key, released per key when that key is flat with nothing working on it
    /// (see [`release_if_flat`](Self::release_if_flat)). Fold-derived only
    /// (rebuilt on replay, never persisted, no serde surface), which is why
    /// a venue restart with claims outstanding needs no new schema: replaying
    /// `IntentReceived`/`LegFilled`/`OrderTerminated`/`PositionAdjusted`
    /// reconstructs it exactly.
    ///
    /// Attribution of a SOURCE-LESS delta is a LOOKUP of the claim, so no branch
    /// of the fold can produce a contradiction: a human reducing a seat's
    /// position leaves the by-source dimension of the WHOLE account intact, and
    /// a human OPENING a position nobody claimed is simply unowned.
    ///
    /// The journal's `OwnershipDeclared` row is a RECORD of THIS store's answer, never an
    /// input to it. Nothing reads a declaration back into ownership -- doing so would make the
    /// journal a second, staler source of truth about who owns what, and create a runtime winner
    /// between the two.
    ///
    /// Per account only; the cross-account record is the journal's `claims` table (`journal::claim`).
    owners: BTreeMap<(String, String), String>,
    /// Intent ids RECEIVED and not yet terminal, per account -- the second
    /// half of the release condition ("no un-terminated intent on the account
    /// names the claim key").
    ///
    /// # Why this is not the `open` set
    ///
    /// `open` is ACKED-not-terminated, so it cannot see the committed-but-unacked
    /// window that intent-before-wire opens by construction (`actor.rs` journals
    /// `IntentReceived` BEFORE the POST). Releasing a claim inside that window
    /// would hand the position that the in-flight order is about to open back to
    /// nobody: the fill would land on an UNOWNED key, and the owning seat's next
    /// intent -- its own close -- would meet the ownership gate as a
    /// conflict. Received-not-terminated closes that window; it is a superset of
    /// `open`, so it also covers every acked order.
    ///
    /// "Terminal" here is `OrderTerminated` OR `IntentRejected`: all three
    /// `IntentRejected` sites in `actor.rs` (admission halt, gate, pre-dispatch
    /// halt re-check) return ABOVE `ops.place_order`, so a rejected intent proves
    /// no order exists and can never fill. Counting only `OrderTerminated` would
    /// leak a permanent claim on a flat key every time a halt latched inside the
    /// commit window.
    live_intents: BTreeMap<String, BTreeSet<Uuid>>,
    /// Venue order ids an `OrderReplaced` retired, per stream. A terminal on one
    /// of them must NOT close the intent: the intent is continuously working
    /// across a reprice, and the retired order's own retirement was the
    /// `OrderReplaced` row.
    superseded_orders: BTreeMap<String, BTreeSet<String>>,
    /// The LAST [`EventKind::OwnershipDeclared`] row folded, per account, beside what this
    /// fold recomputed at that row.
    ///
    /// A record of what the reconciler declared, kept so
    /// [`audit_declarations`](Self::audit_declarations) can compare it against the fold at the
    /// same prefix. Read by NOTHING on a decision path -- see the `owners` doc above. Fold-derived
    /// only (rebuilt on replay, never persisted, no serde surface).
    declared: BTreeMap<String, (Vec<DeclaredPosition>, Vec<DeclaredPosition>)>,
    /// Each folded fill by (stream, broker, execution id), so a
    /// `FillCorrected` replaces its quantity instead of adding one.
    fills: BTreeMap<(String, String, String), FoldedFill>,
}

/// What one `LegFilled` put into `filled` (and `filled_by_source`).
#[derive(Debug, Clone)]
struct FoldedFill {
    key: Instrument,
    source: Option<String>,
    side: Side,
    quantity: Decimal,
}

/// One instrument on which a recorded declaration and the fold at its row disagree.
///
/// `None` on either side means that side does not carry the instrument at all: a declared
/// position the book no longer holds, or a held position the declaration never named. Both are
/// divergences and both are reported -- the audit's job is to make the two visibly comparable,
/// not to decide which is right.
#[derive(Debug, Clone, PartialEq)]
pub struct DeclarationDivergence {
    pub account: String,
    pub instrument_id: String,
    pub declared: Option<Owner>,
    pub recomputed: Option<Owner>,
}

/// The projection fold recorded a single leg id under MORE
/// THAN ONE underlying -- an internally-inconsistent (corrupt) attribution
/// store. [`Projections::close_capacity`] returns this instead of panicking:
/// a bare `assert!` would be a live-path panic on the actor mailbox that,
/// with the `JoinHandle` discarded (actor.rs) and the default UNWIND profile,
/// unwinds to a SILENT ZOMBIE NODE -- no halt, no page. Signalling it lets the
/// gate REJECT the intent and the actor latch a GLOBAL `ProtocolContradiction`
/// halt (wholesale distrust of the account's journal coherence): fail-closed,
/// a halted node beats a silently wrong one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributionContradiction {
    pub account: String,
    /// The leg's [`Instrument::id`].
    pub leg: String,
    /// The (sorted) set of underlyings the one leg id was attributed to.
    pub underlyings: Vec<String>,
}

/// Verdict of the fold-proven reduce-only close predicate, returned by [`Projections::reduce_only_close`].
///
/// `Refused.why` is DIAGNOSTIC ONLY. The actor logs it and pages it; it never becomes a reject
/// vocabulary of its own, because a refused exemption is not a new outcome -- the intent was
/// already being rejected under the existing `RejectReason::Halted { scope, taxonomy }`, and the
/// exemption's only power is to stop that from happening. A caller that turned this string into a
/// reject reason would be telling a seat its close was refused FOR a reason the halt already gave.
#[derive(Debug, Clone, PartialEq)]
pub enum ReduceOnlyVerdict {
    /// The fold PROVES this intent strictly reduces the source's own net. The payload is what the
    /// proof rested on, so the operator page can carry it.
    Qualifies {
        key: Instrument,
        /// Signed AGGREGATE filled net on the owned claim key at the instant of the proof
        /// (positive long, negative short) -- the account's real position, not the
        /// source's own fill history, because crossing zero is a property of the account.
        held_net: Decimal,
        /// Qty of already-working reducing orders on the same `(account, key)`, across ALL
        /// sources, that clause M charged against the close.
        working_reducing: Decimal,
    },
    Refused {
        why: String,
    },
}

impl Projections {
    pub fn from_events(events: &[Event]) -> Self {
        let mut p = Projections::default();
        for e in events {
            p.apply(e);
        }
        p
    }

    /// Fold ONE event in. [`from_events`](Self::from_events) is a loop over this.
    ///
    /// # Why this is public, and the one caller that needs it
    ///
    /// Most readers want the whole stream and take `from_events`. A host's fill relay wants
    /// something `from_events` cannot express: the answer that was true AS OF a particular event.
    /// Ownership is TIME-VARYING -- [`release_if_flat`](Self::release_if_flat) releases a claim
    /// when its key goes flat -- so "does this source own this key" asked of an end-of-stream
    /// projection answers at the wrong instant, and the event that pays for it is exactly the one
    /// that moves ownership: a fill that CLOSES a position releases the claim the relay is about
    /// to look for; an end-of-stream read halts `SeatBookDesync` on every such trigger.
    ///
    /// So the relay walks its ONE already-read slice forward with this, asking each question of
    /// the prefix ending at and INCLUDING the event that raised it.
    ///
    /// **This is not a cached projection.** A projection held ACROSS polls and advanced by an incremental
    /// `events_since(cursor)` read, which is unsound over a BIGSERIAL whose ids are taken before
    /// commit. A prefix walk over one whole-stream read is the same events in the same order,
    /// rebuilt from `default()` every poll -- no cache, no cursor, no dependence on commit-id
    /// monotonicity.
    pub fn apply(&mut self, e: &Event) {
        match &e.kind {
            EventKind::IntentReceived { intent } => {
                self.intents.insert(
                    intent.intent_id,
                    IntentRecord {
                        account: intent.account.clone(),
                        source: intent.source.clone(),
                        kind: intent.kind.clone(),
                        ref_price: intent.ref_price,
                        ref_price_asof: intent.ref_price_asof,
                    },
                );
                // The intent is RECEIVED and not yet terminal. Keyed on the
                // INTENT's account (byte-equal to `e.stream_id` under the
                // single-writer topology, the same equality the `held` fold's
                // `held` keying note rests on), so every store that reads it back
                // through `intents` agrees with it.
                self.live_intents
                    .entry(intent.account.clone())
                    .or_default()
                    .insert(intent.intent_id);
                // CLAIM: the first `Seat`-sourced intent on an unclaimed
                // key OWNS it. The venue gate has already refused the
                // non-claimable cases above this append -- the fold does
                // not adjudicate, it RECORDS -- and the account actor serializes
                // gate-check -> journal-append, so no interleaved second claim on
                // the same account is possible. Non-`Seat` sources
                // (`Human`, `Reconciler`, the two flatten sources) never claim:
                // they correct or intervene on a book somebody else owns.
                if matches!(intent.source, OrderSource::Seat(_)) {
                    for k in claim_keys(&intent.kind) {
                        self.owners
                            .entry((intent.account.clone(), k))
                            .or_insert_with(|| source_key(&intent.source));
                    }
                }
            }
            // `IntentRejected` is TERMINAL for the intent's liveness. All
            // three producers in `actor.rs` (admission halt, risk gate,
            // pre-dispatch halt re-check) return ABOVE `ops.place_order`, so a
            // rejected intent proves NO order exists and can never fill; leaving
            // it "live" would pin a claim on a flat key forever. It moves no net,
            // so `filled`/`held`/`open` stay byte-unchanged. Explicit (not the `_`
            // arm) so the fold contract is stated at source.
            EventKind::IntentRejected { intent_id, .. } => {
                if let Some(IntentRecord { account, kind, .. }) = self.intents.get(intent_id) {
                    let (account, keys) = (account.clone(), claim_keys(kind));
                    if let Some(live) = self.live_intents.get_mut(&account) {
                        live.remove(intent_id);
                    }
                    for k in keys {
                        self.release_if_flat(&account, &k);
                    }
                }
            }
            EventKind::OrderAcked { intent_id, .. } => {
                self.open
                    .entry(e.stream_id.clone())
                    .or_default()
                    .insert(*intent_id);
            }
            EventKind::LegFilled {
                intent_id,
                broker,
                instrument_id,
                side,
                quantity,
                fee_in_kind,
                execution_id,
                ..
            } => {
                let signed = match side {
                    Side::Buy => *quantity - fee_in_kind.unwrap_or_default(),
                    Side::Sell => -*quantity,
                };
                let Some(key) = leg_instrument(self.intent_kind(intent_id), instrument_id) else {
                    // Unreachable: `reconcile` journals no fill it cannot spell.
                    tracing::error!(
                        account = %e.stream_id,
                        instrument = %instrument_id,
                        "LegFilled names no instrument; not folded"
                    );
                    return;
                };
                // Attribution: a fill with a known owning intent attributes
                // its leg key to that intent's underlying. Intent-less fills stay
                // unattributed (fail-closed: they can never raise close_capacity).
                if let Some(IntentRecord { kind, .. }) = self.intents.get(intent_id) {
                    self.leg_underlying
                        .entry((e.stream_id.clone(), key.clone()))
                        .or_default()
                        .insert(underlying_key(kind));
                    // The CONTRACT this fill belongs to, recovered from the owning intent's
                    // legs: side first, and when the side alone matches more than one leg (a
                    // condor's two Sells, its two Buys) the (right, strike) the broker id spells
                    // (`occ_right_strike`) narrows it. The key is written only when exactly ONE
                    // leg survives; an ambiguity or an unreadable id writes nothing and folds
                    // unattributed, which `claim_key_of` already treats as unowned (fail-closed).
                    if kind.class() == InstrumentClass::Option {
                        let same_side: Vec<&taji_brokerage::intent::Leg> =
                            kind.legs().iter().filter(|leg| leg.side == *side).collect();
                        let narrowed: Vec<&taji_brokerage::intent::Leg> = if same_side.len() > 1 {
                            match occ_right_strike(instrument_id) {
                                Some(spelled) => same_side
                                    .into_iter()
                                    .filter(|leg| {
                                        let Instrument::Option { right, strike, .. } =
                                            leg.instrument
                                        else {
                                            return false;
                                        };
                                        (right, strike) == spelled
                                    })
                                    .collect(),
                                None => Vec::new(),
                            }
                        } else {
                            same_side
                        };
                        if let [leg] = narrowed[..] {
                            self.leg_claim
                                .entry((e.stream_id.clone(), key.clone()))
                                .or_default()
                                .insert(option_claim_key(&leg.instrument));
                        }
                    }
                }
                // Parallel by-source attribution store, maintained
                // ALONGSIDE `filled`. A fill with a known owning intent attributes
                // its net to that intent's `source_key`; an intent-less fill writes
                // NOTHING here (fail-closed, byte-mirror of `leg_underlying` above).
                // The aggregate `filled` fold below is BYTE-UNCHANGED.
                if let Some(IntentRecord { source, .. }) = self.intents.get(intent_id) {
                    let sk = source_key(source);
                    let slot = self
                        .filled_by_source
                        .entry((e.stream_id.clone(), sk, key.clone()))
                        .or_default();
                    // Arithmetic site 1 of 11.
                    *slot = proj_saturating_add(*slot, signed, "filled_by_source", instrument_id);
                }
                // Arithmetic site 2 of 11.
                let slot = self
                    .filled
                    .entry((e.stream_id.clone(), key.clone()))
                    .or_default();
                *slot = proj_saturating_add(*slot, signed, "filled", instrument_id);
                self.fills.insert(
                    (e.stream_id.clone(), broker.clone(), execution_id.clone()),
                    FoldedFill {
                        key: key.clone(),
                        source: self.intents.get(intent_id).map(|r| source_key(&r.source)),
                        side: *side,
                        quantity: *quantity,
                    },
                );
                // A fill can take the claim key it lands on to flat (a close
                // that completes), so re-evaluate the claim. Nothing is claimed
                // here -- a claim is made at `IntentReceived` and only released
                // here.
                if let Some(claim_key) = self.claim_key_of(&e.stream_id, &key) {
                    self.release_if_flat(&e.stream_id, &claim_key);
                }
            }
            // Replaces the corrected fill's quantity in `filled` and
            // `filled_by_source`; a correction of no fill folded here (a slice
            // already passed through `event::corrected`) moves nothing.
            EventKind::FillCorrected {
                broker,
                replaces,
                quantity,
                ..
            } => {
                let Some(fill) =
                    self.fills
                        .get_mut(&(e.stream_id.clone(), broker.clone(), replaces.clone()))
                else {
                    return;
                };
                let delta = match fill.side {
                    Side::Buy => *quantity - fill.quantity,
                    Side::Sell => fill.quantity - *quantity,
                };
                fill.quantity = *quantity;
                let (key, source) = (fill.key.clone(), fill.source.clone());
                let id = key.id();
                if let Some(sk) = source {
                    let slot = self
                        .filled_by_source
                        .entry((e.stream_id.clone(), sk, key.clone()))
                        .or_default();
                    *slot = proj_saturating_add(*slot, delta, "filled_by_source", &id);
                }
                let slot = self
                    .filled
                    .entry((e.stream_id.clone(), key.clone()))
                    .or_default();
                *slot = proj_saturating_add(*slot, delta, "filled", &id);
                if let Some(claim_key) = self.claim_key_of(&e.stream_id, &key) {
                    self.release_if_flat(&e.stream_id, &claim_key);
                }
            }
            EventKind::OrderTerminated {
                intent_id,
                order_id,
                state,
                ..
            } => {
                // A terminal on a REPLACED id says nothing about the intent:
                // the order it names was retired by `OrderReplaced`, and the
                // replacement is still working. Closing the intent here would
                // open an exposure gap in the middle of a reprice -- the gate
                // would stop counting an order that is live at the venue.
                if self
                    .superseded_orders
                    .get(&e.stream_id)
                    .is_some_and(|s| s.contains(order_id))
                {
                    return;
                }
                if let Some(set) = self.open.get_mut(&e.stream_id) {
                    set.remove(intent_id);
                }
                // The intent is no longer un-terminated, whatever its
                // terminal state. Removed BEFORE the release evaluation at the
                // end of this arm, which reads the set back.
                if let Some(IntentRecord { account, .. }) = self.intents.get(intent_id) {
                    let account = account.clone();
                    if let Some(live) = self.live_intents.get_mut(&account) {
                        live.remove(intent_id);
                    }
                }
                // `PartiallyFilled` moves this store too, and only
                // ever in the SAFE direction. `held` is a GROSS open-combo count
                // for a risk cap, and the rule the whole store is built on is the
                // one stated below -- over-count is safe. A partially executed
                // OPEN left combos on the book the cap must see, so it increments
                // by the full intent magnitude (an over-count, deliberately). A
                // partially executed CLOSE did NOT retire the combos the
                // full-magnitude decrement would subtract, so it decrements
                // NOTHING: leaving `held` high is the same safe direction.
                // Neither reads a quantity off the terminal -- there is none to
                // read, the variant is fieldless -- both use the INTENT's
                // magnitude, exactly as the `Filled` arm always has.
                // A netted kind (plain equity, future, crypto order) never touches `held`:
                // its position is the signed `filled` net, which rule 5 reads instead.
                if matches!(
                    state,
                    TerminalState::Filled | TerminalState::PartiallyFilled
                ) && let Some(IntentRecord { account, kind, .. }) = self.intents.get(intent_id)
                    && !is_netted(kind)
                {
                    let key = (account.clone(), underlying_key(kind));
                    let mag = combo_contracts(kind).abs();
                    let partial = *state == TerminalState::PartiallyFilled;
                    // The gross count for options, spreads and the other non-netted kinds.
                    // All-Close (flatten) DECREMENTS, floored at 0. Mixed Open/Close (rolls) and
                    // all-Open both count as opening (over-count is the SAFE direction for a
                    // risk cap). The matcher is the SHARED `is_all_close` predicate, so
                    // this fold and the gate's rule-5 effect partition can never drift.
                    let slot = self.held.entry(key).or_default();
                    if is_all_close(kind) {
                        // Arithmetic site 3 of 11 is the ONE arithmetic in this file that
                        // is PROVABLY bounded, so it keeps the bare operator:
                        // `held` is non-negative by construction (every write is
                        // either this floored decrement or a `.abs()` increment)
                        // and `mag` is `.abs()`, so `slot - mag` lies in
                        // `[-mag, slot]` -- inside `[Decimal::MIN, Decimal::MAX]`
                        // because `Decimal::MIN == -Decimal::MAX` (executed;
                        // pinned by `decimal_range_is_symmetric_so_the_floored_
                        // held_decrement_cannot_overflow`).
                        // A partially executed flatten retired only SOME of the
                        // combos, so subtracting the full magnitude would
                        // UNDER-count `held` and let the cap open more than it
                        // should. Subtract nothing and leave the count high.
                        if !partial {
                            *slot = (*slot - mag).max(Decimal::ZERO);
                        }
                    } else {
                        // Arithmetic site 4 of 11.
                        *slot = proj_saturating_add(*slot, mag, "held", &underlying_key(kind));
                    }
                }
                // A terminal with NO fills (rejected,
                // cancelled, expired) releases the claim automatically, because
                // release is DERIVED (flat net + nothing un-terminated) rather
                // than a dedicated event somebody could forget to emit.
                if let Some(IntentRecord { account, kind, .. }) = self.intents.get(intent_id) {
                    let (account, keys) = (account.clone(), claim_keys(kind));
                    for k in keys {
                        self.release_if_flat(&account, &k);
                    }
                }
            }
            // Per-provenance by BODY (the fold dispatches on shape, never
            // on trust in `source`).
            EventKind::PositionAdjusted { body, .. } => match body {
                // VERBATIM: HumanReported LegOffset applies the
                // signed delta to the FILLED net store keyed by the event's OWN
                // typed `instrument` (resolved at synthesis to the exact key the
                // fills folded under) -- NOT the gross `held` store, and NEVER via
                // the intent-less option-leg fallback above. This converges the
                // overnight-flatten truth (`positions()` reads this store) to venue
                // truth after an external flatten, and keeps reconcile's
                // string-keyed `expected` and this typed-key net in agreement.
                AdjustmentBody::LegOffset {
                    instrument,
                    quantity_delta,
                    ..
                }
                | AdjustmentBody::VenueAdopted {
                    instrument,
                    quantity_delta,
                    ..
                }
                | AdjustmentBody::Split {
                    instrument,
                    quantity_delta,
                    ..
                } => {
                    // Parallel by-source attribution of this
                    // SOURCE-LESS delta. Reads `filled_by_source` at the pre-event
                    // fold point; attributes to the SOLE nonzero source or records a
                    // contradiction. Never touches `filled` -- the aggregate write
                    // below is BYTE-UNCHANGED.
                    self.attribute_source_less_delta(&e.stream_id, instrument, *quantity_delta);
                    // Arithmetic site 5 of 11.
                    let slot = self
                        .filled
                        .entry((e.stream_id.clone(), instrument.clone()))
                        .or_default();
                    *slot = proj_saturating_add(
                        *slot,
                        *quantity_delta,
                        "filled (LegOffset)",
                        &instrument.id(),
                    );
                    // A human flatten takes the key to zero -- release, so
                    // the instrument is freely claimable again on the owner's next
                    // open (if the seat re-opens later it re-claims).
                    if let Some(claim_key) = self.claim_key_of(&e.stream_id, instrument) {
                        self.release_if_flat(&e.stream_id, &claim_key);
                    }
                }
                // Settlement ComboSettlement touches BOTH stores in ONE
                // event application: each expired
                // leg's filled net offset, then the gross-`held` combo release,
                // floored at 0 (the `held` all-Close decrement precedent above).
                // `held` is keyed by `e.stream_id` -- the account stream
                // the settlement synthesis constructed the event ON, byte-equal
                // by construction to the `(account, underlying)` key entry `Filled`
                // terminals folded `held` under (the single-writer topology makes
                // that equality an invariant, asserted in the fold test). The
                // `open` set is untouched (composes with the cancel no-op).
                AdjustmentBody::ComboSettlement {
                    underlying,
                    held_release,
                    legs,
                    ..
                } => {
                    for leg in legs {
                        // Parallel by-source attribution of this
                        // SOURCE-LESS settlement-leg delta (
                        // inert for equities, but the store is stadium-
                        // generic; an uncovered settlement on a multi-source options
                        // account would silently desync the by-source ledger). Never
                        // touches `filled`/`held`/`leg_underlying` -- all three
                        // aggregate writes below are BYTE-UNCHANGED.
                        self.attribute_source_less_delta(
                            &e.stream_id,
                            &leg.instrument,
                            leg.quantity_delta,
                        );
                        // A ComboSettlement leg is already attributed at
                        // synthesis -- the event carries its underlying.
                        self.leg_underlying
                            .entry((e.stream_id.clone(), leg.instrument.clone()))
                            .or_default()
                            .insert(underlying.clone());
                        // Arithmetic site 6 of 11.
                        let slot = self
                            .filled
                            .entry((e.stream_id.clone(), leg.instrument.clone()))
                            .or_default();
                        *slot = proj_saturating_add(
                            *slot,
                            leg.quantity_delta,
                            "filled (ComboSettlement leg)",
                            &leg.instrument.id(),
                        );
                    }
                    let slot = self
                        .held
                        .entry((e.stream_id.clone(), underlying.clone()))
                        .or_default();
                    // A release that exceeds the tracked held FLOORS to zero
                    // (release-to-zero is by design). The clamp is silent on
                    // the happy path; warn only when it actually bites, so an
                    // unexpected over-release (attribution drift, a double-settled
                    // day) leaves an operator-visible trace instead of vanishing.
                    if *slot < *held_release {
                        tracing::warn!(
                            account = %e.stream_id,
                            underlying = %underlying,
                            held = %*slot,
                            held_release = %*held_release,
                            "ComboSettlement held_release exceeds tracked held -- flooring to zero"
                        );
                    }
                    // Arithmetic site 7 of 11. UNLIKE the all-Close decrement above this
                    // one is NOT provably bounded: `held_release` is documented
                    // `>= 0` but is a bare `Decimal` on a JSONB body, so a
                    // journal row carrying a negative release makes
                    // `held - held_release` an ADDITION of magnitudes.
                    *slot = proj_saturating_sub(
                        *slot,
                        *held_release,
                        "held (ComboSettlement release)",
                        underlying,
                    )
                    .max(Decimal::ZERO);
                    // Settlement is how an options claim key most often goes flat, and
                    // each settled leg carries its OWN contract claim key, so the release is per
                    // leg. A leg that resolves to no key was never attributed and owns nothing.
                    for leg in legs {
                        if let Some(k) = self.claim_key_of(&e.stream_id, &leg.instrument) {
                            self.release_if_flat(&e.stream_id, &k);
                        }
                    }
                }
            },
            // `CancelRequested` is a NO-OP on EVERY store. The order
            // REMAINS open until its `OrderTerminated` — a cancel-pending order
            // is still potential exposure, so the gate keeps counting it (the
            // fail-closed direction, load-bearing for the backstop). It
            // touches neither `filled` nor `held`, so it composes with the
            // per-provenance `PositionAdjusted` contract by perturbing nothing.
            // Explicit (not the `_` arm) so the fold contract is stated at source.
            EventKind::CancelRequested { .. } => {}
            // `SeatDecision` is a NO-OP on EVERY store. It
            // states a seat's decision (typically a decision NOT to act), never
            // a venue fact — no position moved and no order opened or closed, so
            // `filled`, `held`, and the `open` set are all untouched. Explicit (not
            // the `_` arm) so the fold contract is stated at source.
            EventKind::SeatDecision { .. } => {}
            // The `CancelRequested` arm's twin: an ASK, never an outcome. A
            // replace-pending order is still working exposure, so every store is
            // untouched (fail-closed). Explicit, not the `_` arm, so the fold
            // contract is stated at source.
            EventKind::ReplaceRequested { .. } => {}
            // The atomic swap. `open` and `live_intents` are keyed by INTENT, and
            // a replace is the same intent re-ordered, so both are untouched --
            // which is exactly the continuity property: there is no fold step at
            // which the intent reads closed. `filled` and `held` are untouched
            // too, because the vocabulary carries no quantity. All this arm does
            // is record the retirement, so a later terminal on the retired id
            // cannot close the intent (the guard above).
            kind @ EventKind::OrderReplaced { .. } => {
                if let Some(old) = crate::event::retired(kind) {
                    self.superseded_orders
                        .entry(e.stream_id.clone())
                        .or_default()
                        .insert(old.to_string());
                }
            }
            // A NO-OP on `filled`, `held`, `open` and `owners`. It moves no position and
            // claims no key -- it only records what was declared, and what this fold says at the
            // row, so the audit compares the two at the same prefix. Last one wins: the writer
            // appends a row only when the book's ownership CHANGED, so the newest row is the
            // standing declaration.
            EventKind::OwnershipDeclared { account, positions } => {
                let at = self.current_declaration(account, &[]);
                self.declared
                    .insert(account.clone(), (positions.clone(), at));
            }
            _ => {}
        }
    }

    /// Attribute a SOURCE-LESS `filled` delta (a `LegOffset` or a
    /// `ComboSettlement` leg -- neither carries a source) into the parallel
    /// by-source store, using the OWNERSHIP RECORD. The aggregate `filled` store
    /// is written by the CALLER and stays BYTE-UNCHANGED in every branch -- only
    /// the by-source dimension is ever touched here.
    ///
    /// # The rule is a lookup
    ///
    /// Attribution never counts the nonzero sources on the `(account, key)`. Two
    /// ordinary, deliberate operator actions would defeat such a count: a human
    /// flatten of a seat's own position drives the source's net to zero (the
    /// ZERO-source case), and a human opening an unrelated instrument through a
    /// second source makes TWO sources (the TWO-source case). Neither is a
    /// contradiction, because the journal records WHO CLAIMED the key:
    ///
    /// | Owner of the claim key | What happens |
    /// |---|---|
    /// | present | the delta applies to the owner's `filled_by_source` slot -- "a human may adjust the quantity; ownership persists" |
    /// | absent (never claimed, already released, or a leg that resolves to no claim key) | NOTHING is applied to the by-source store |
    ///
    /// The "absent" arm is the SAME fail-closed direction the intent-less
    /// `LegFilled` already takes (it writes nothing by-source while the aggregate
    /// folds it): an unattributed delta can only make a by-source net SMALLER
    /// than the aggregate, never claim someone else's position.
    fn attribute_source_less_delta(
        &mut self,
        account: &str,
        key: &Instrument,
        quantity_delta: Decimal,
    ) {
        let Some(owner) = self.owner_of_instrument(account, key).map(str::to_string) else {
            return;
        };
        // Arithmetic site 8 of 11.
        let slot = self
            .filled_by_source
            .entry((account.to_string(), owner, key.clone()))
            .or_default();
        *slot = proj_saturating_add(
            *slot,
            quantity_delta,
            "filled_by_source (source-less delta)",
            &key.id(),
        );
    }

    /// The CLAIM KEY an [`Instrument`] belongs to -- its [`Instrument::id`] for
    /// every class but an option, and the fold-attributed CONTRACT key for an option
    /// ([`option_claim_key`], written at fill time by matching the owning
    /// intent's legs on side and, for a same-side pair such as a condor's two
    /// Sells, on the (right, strike) the broker id spells).
    ///
    /// `None` means the key resolves to NO claim key and therefore can never be
    /// owned: a leg whose fill carried no intent (unattributed, the fail-closed
    /// case `leg_underlying` already documents), or a leg id attributed to TWO
    /// contracts across events. Both answer `None` here rather
    /// than picking: a wrong pick would attribute a delta to a source that does
    /// not own the position. Pure and silent by design -- it runs on every folded
    /// event, so the LOUD notice belongs at the one site that acts on the answer
    /// ([`attribute_source_less_delta`](Self::attribute_source_less_delta)),
    /// never here, where a contradicted leg would log once per event replayed.
    fn claim_key_of(&self, account: &str, key: &Instrument) -> Option<String> {
        match key {
            Instrument::Option { .. } => {
                let unders = self.leg_claim.get(&(account.to_string(), key.clone()))?;
                let mut it = unders.iter();
                match (it.next(), it.next()) {
                    (Some(u), None) => Some(u.clone()),
                    _ => None,
                }
            }
            _ => Some(key.id()),
        }
    }

    /// Release the claim on `(account, claim_key)` if the release condition
    /// now holds. Called after every fold arm that can move a net or terminate an
    /// order; a no-op when the key is unclaimed.
    ///
    /// # The condition, and why each half is shaped the way it is
    ///
    /// 1. **Every instrument mapping to the claim key is FLAT** -- per instrument,
    ///    never a SUM over them. A summed test would call an open condor flat the
    ///    moment its long and short legs offset, releasing a claim on a live
    ///    four-leg position.
    /// 2. **No un-terminated intent on the account names the claim key** --
    ///    `live_intents` (received-not-terminated), not `open` (acked-not-
    ///    terminated), for the reason that field's doc gives: releasing inside the
    ///    committed-but-unacked window would hand the position an in-flight order
    ///    is about to open back to nobody.
    ///
    /// Release is DERIVED, so there is no release event to forget to emit and no
    /// double-release to guard against, and the answer is a pure function of the
    /// stores -- identical under replay.
    fn release_if_flat(&mut self, account: &str, claim_key: &str) {
        let entry = (account.to_string(), claim_key.to_string());
        if !self.owners.contains_key(&entry) {
            return;
        }
        if self.any_nonzero_on_claim_key(account, claim_key) {
            return;
        }
        let working = self.live_intents.get(account).is_some_and(|live| {
            live.iter().any(|iid| {
                self.intents.get(iid).is_some_and(|rec| {
                    rec.account == account && claim_keys(&rec.kind).iter().any(|k| k == claim_key)
                })
            })
        });
        if working {
            return;
        }
        self.owners.remove(&entry);
    }

    /// Does ANY instrument mapping to `(account, claim_key)` carry a non-zero
    /// filled net? Per instrument, NEVER a sum over them -- an open condor whose
    /// long and short legs offset holds a position on its underlying, and a
    /// summed test would call it flat.
    ///
    /// Ownership-blind on purpose: it answers "is there something there", and the
    /// two callers pair it with their own ownership question.
    ///
    /// - [`release_if_flat`](Self::release_if_flat) releases a claim only when
    ///   this is `false`.
    /// - The gate's ownership rule (`gate.rs` rule 6) refuses an UNOWNED
    ///   claim key when this is `true` -- a position nobody opened.
    ///
    /// ONE predicate for both is what makes those two answers coherent: the state
    /// the gate refuses on is exactly the state release would not have released
    /// from, so a key can never be simultaneously "released because flat" and
    /// "refused because occupied".
    pub fn any_nonzero_on_claim_key(&self, account: &str, claim_key: &str) -> bool {
        self.filled.iter().any(|((acct, key), net)| {
            acct == account
                && *net != Decimal::ZERO
                && self.claim_key_of(account, key).as_deref() == Some(claim_key)
        })
    }

    /// Which source OWNS `(account, claim_key)`, if any. The claim key is one of
    /// [`claim_keys`] of the claiming intent -- an option CONTRACT, a future contract, a symbol
    /// or a pair; never a broker leg id.
    pub fn owner_of(&self, account: &str, claim_key: &str) -> Option<&str> {
        self.owners
            .get(&(account.to_string(), claim_key.to_string()))
            .map(String::as_str)
    }

    /// Which source owns the position an INSTRUMENT sits in, if any --
    /// [`claim_key_of`](Self::claim_key_of) composed with
    /// [`owner_of`](Self::owner_of), in one place.
    ///
    /// # Why this is an accessor and not two calls at each site
    ///
    /// Two callers ask this question and they must agree or the venue tells a seat
    /// a different story than it books:
    ///
    /// | Caller | What it decides |
    /// |---|---|
    /// | [`owned_positions`](Self::owned_positions) | whether a non-zero net is in THIS source's book -- what a seat is SERVED |
    /// | [`unowned_positions`](Self::unowned_positions) | its complement: a non-zero net nobody owns |
    /// | [`attribute_source_less_delta`](Self::attribute_source_less_delta) | which source's by-source slot a source-less `filled` delta lands in |
    /// | a host's fill relay | whether a `LegFilled` is relayed to a seat at all |
    ///
    /// The last two rows are why this became an accessor. A seat's book is SEEDED
    /// from `owned_positions` and ADVANCED by the relay, and if the relay
    /// recomposed the pair itself the two would agree by coincidence -- two
    /// spellings of one rule, each free to drift, on the money path. Composed
    /// here, a seat is sent exactly the fills that move the book it was served, by
    /// construction.
    ///
    /// # It is the INSTRUMENT's owner, never the FILL's source
    ///
    /// Those differ, and the difference is ordinary rather than exotic: a human
    /// adding to a position a seat opened fills under `OrderSource::Human` on
    /// a key `seat:<id>` owns. From the other side, a by-source slice can name a
    /// position that is NOT THERE (the seat filled +3, a human sold 3 through
    /// stadium, the slice still reads +3) and can MISS one that is (a human's add
    /// on the seat's own key). Ownership persists across the adjustment, so
    /// the fill belongs in the owner's book and on the owner's wire.
    ///
    /// `None` means NOBODY owns it: the key resolves to no claim key (an
    /// unattributed option leg, or one attributed under two underlyings), or the
    /// claim key was never claimed or has already been released. Every caller
    /// treats `None` fail-closed -- nothing attributed, nothing relayed.
    pub fn owner_of_instrument(&self, account: &str, key: &Instrument) -> Option<&str> {
        let claim_key = self.claim_key_of(account, key)?;
        self.owner_of(account, &claim_key)
    }

    /// THIS source's book under the ownership model -- the AGGREGATE
    /// `filled` nets on every key whose claim key `source_key` owns.
    ///
    /// This, not the by-source slice, is what a seat is served: a human may
    /// adjust the quantity of a position a seat opened, and ownership -- and
    /// therefore the seat's responsibility for it -- persists across that
    /// adjustment. [`positions_by_source`](Self::positions_by_source) answers a
    /// different question ("what did THIS source's own fills do"), which is
    /// provenance, not the book.
    ///
    /// Deterministic `BTreeMap` key order.
    pub fn owned_positions(&self, account: &str, source_key: &str) -> Vec<Position> {
        self.filled
            .iter()
            .filter(|((acct, _), net)| acct == account && **net != Decimal::ZERO)
            .filter(|((_, key), _)| {
                self.owner_of_instrument(account, key)
                    .is_some_and(|owner| owner == source_key)
            })
            .map(|((_, key), net)| position((key, net)))
            .collect()
    }

    /// Non-zero aggregate positions on `account` whose claim key has NO
    /// owner -- a position nobody in stadium opened (the human-opens-SPY shape),
    /// or one whose claim was released while the position was still there.
    /// The venue pages on a non-empty answer at admission and a seat refuses to
    /// arm when an entry names an instrument it trades.
    ///
    /// A key that resolves to no claim key at all (an unattributed or contradicted
    /// leg -- [`claim_key_of`](Self::claim_key_of)) is reported HERE, which is the
    /// fail-closed direction: it is visible to the operator, and it is never
    /// reported to a seat as owned.
    pub fn unowned_positions(&self, account: &str) -> Vec<Position> {
        self.filled
            .iter()
            .filter(|((acct, _), net)| acct == account && **net != Decimal::ZERO)
            .filter(|((_, key), _)| self.owner_of_instrument(account, key).is_none())
            .map(|((_, key), net)| position((key, net)))
            .collect()
    }

    /// The last declaration folded for `account`, or `None` if none has been.
    ///
    /// `Some(&[])` and `None` are DIFFERENT: the first is "the reconciler looked and the account
    /// holds nothing", the second is "no pass has ever declared this account". The writer relies
    /// on the distinction to append the affirmative empty declaration exactly once.
    ///
    /// Not on any decision path, by construction and on purpose. Its two callers are the writer
    /// (to decide whether the book CHANGED) and [`audit_declarations`](Self::audit_declarations).
    pub fn declared(&self, account: &str) -> Option<&[DeclaredPosition]> {
        self.declared.get(account).map(|(d, _)| d.as_slice())
    }

    /// What a declaration for `account` WOULD say if written from this fold and the pass's
    /// out-of-scope set right now.
    ///
    /// Every nonzero fold position, with [`owner_of_instrument`](Self::owner_of_instrument)'s
    /// answer, PLUS every venue-held position the pass filed out of scope, sorted by
    /// `instrument_id` (the same book must serialize identically on every replay, or a
    /// re-derivation would diverge from the recorded row on ordering alone).
    /// `owner_of_instrument`'s `None` becomes [`Owner::Unknown`] -- affirmative, which is the
    /// operator's own requirement: a position stadium did not open reads UNKNOWN, never silence.
    ///
    /// The fold alone cannot see a position stadium never filled, so the set is an argument
    /// rather than something recomputed here: an out-of-scope entry is the RECONCILER's
    /// observation of the venue, and only a pass has one. The writer (boot) passes its pass's set;
    /// the fold at a declaration row, for [`audit_declarations`], has no pass and passes `&[]`.
    /// Collision rule, pinned rather than assumed: the fold entry wins. It cannot occur by
    /// construction, since an out-of-scope leg is outside the compare set and the compare set
    /// contains every nonzero fold net.
    pub fn current_declaration(
        &self,
        account: &str,
        out_of_scope: &[OutOfScopePosition],
    ) -> Vec<DeclaredPosition> {
        let mut out: Vec<DeclaredPosition> = self
            .positions(account)
            .into_iter()
            .map(
                |Position {
                     instrument: key,
                     qty: net,
                     ..
                 }| DeclaredPosition {
                    instrument_id: key.id(),
                    net,
                    owner: match self.owner_of_instrument(account, &key) {
                        Some(source_key) => Owner::Seat {
                            source_key: source_key.to_string(),
                        },
                        None => Owner::Unknown,
                    },
                },
            )
            .collect();
        for p in out_of_scope {
            if !out
                .iter()
                .any(|d| d.instrument_id == canonical_id(&p.instrument_id))
            {
                out.push(DeclaredPosition {
                    instrument_id: p.instrument_id.clone(),
                    net: p.broker_qty,
                    owner: Owner::Unknown,
                });
            }
        }
        out.sort_by(|a, b| a.instrument_id.cmp(&b.instrument_id));
        out
    }

    /// Every instrument on which a recorded declaration and the fold at its row disagree, over
    /// every account that HAS a declaration. Empty when clean, and empty for a journal that
    /// carries no declaration at all.
    ///
    /// Compared at the SAME prefix -- the declaration row's -- so a divergence is a real
    /// disagreement rather than the book moving since. Only boot writes a declaration, so every
    /// fill after the last boot would otherwise read as one. It is a REPORTING
    /// check: boot warns on each row and nothing halts, because a declaration disagreeing with
    /// the fold is a bad record, not an unsafe position. The fold is authoritative; the row is
    /// its record.
    ///
    /// The audit has no pass, so it recomputes from the fold ALONE (`&[]`) and skips exactly one
    /// pair: a declared [`Owner::Unknown`] the fold cannot recompute. The fold audits its own
    /// claims; an `Unknown` it never filled is the reconciler's observation of the venue, which
    /// the next pass's own diff corrects — not a disagreement this check can adjudicate. Every
    /// other pair stays, including a declared `Seat` owner the fold lacks.
    ///
    /// Deterministic order: accounts then instruments, both `BTree`-ordered.
    pub fn audit_declarations(&self) -> Vec<DeclarationDivergence> {
        let mut out = Vec::new();
        // Only accounts that HAVE a declaration on file. An account nobody has declared for --
        // every stream in every journal written before this variant existed -- has nothing to
        // compare against, and reporting its whole book as "declared: none" would turn the audit
        // into a permanent warning about journals that are entirely correct.
        for (account, (declared, at)) in &self.declared {
            let now_by_id: BTreeMap<&str, &Owner> = at
                .iter()
                .map(|p| (p.instrument_id.as_str(), &p.owner))
                .collect();
            let declared_by_id: BTreeMap<&str, &Owner> = declared
                .iter()
                .map(|p| (p.instrument_id.as_str(), &p.owner))
                .collect();
            let mut instruments: BTreeSet<&str> = now_by_id.keys().copied().collect();
            instruments.extend(declared_by_id.keys().copied());
            for instrument_id in instruments {
                let d = declared_by_id.get(instrument_id).copied();
                let r = now_by_id.get(instrument_id).copied();
                if d == Some(&Owner::Unknown) && r.is_none() {
                    continue;
                }
                if d != r {
                    out.push(DeclarationDivergence {
                        account: account.to_string(),
                        instrument_id: instrument_id.to_string(),
                        declared: d.cloned(),
                        recomputed: r.cloned(),
                    });
                }
            }
        }
        out
    }

    /// EVERY claim on `account`, as `(claim_key, owner)`.
    ///
    /// The venue pages off this at admission: a claim whose owner names a
    /// seat the registry does not have ENABLED is a position nobody is
    /// attending (a disabled or renamed seat). Refusing
    /// nothing is deliberate there; the position is owned, just unattended.
    ///
    /// Every owner is a `seat:<id>` key, because only an
    /// [`OrderSource::Seat`] intent claims -- see the `IntentReceived` fold
    /// arm. Deterministic `BTreeMap` key order.
    pub fn claims(&self, account: &str) -> Vec<(String, String)> {
        self.owners
            .iter()
            .filter(|((acct, _), _)| acct == account)
            .map(|((_, claim_key), owner)| (claim_key.clone(), owner.clone()))
            .collect()
    }

    /// Net position INCLUDING open working orders (working = acked intents whose
    /// legs are not yet all filled). Working contribution is the
    /// intent's target legs still open; here we sum filled + still-open-intent
    /// target legs. Filled-only callers use `expected_qty`.
    ///
    /// The `OrderKind` of the intent that owns `intent_id`, as recorded by its `IntentReceived`.
    ///
    /// `None` means no `IntentReceived` for that id is in the folded history — the intent-less
    /// case [`leg_instrument`] classes by the spelling, and which production's
    /// intent-before-wire guarantee makes synthetic-test-only.
    ///
    /// Exposed so a reader keys a fill by THIS fold's attribution ([`fill_of`]) rather than by
    /// the bare `instrument_id` or a second intent map of its own.
    pub fn intent_kind(&self, intent_id: &Uuid) -> Option<&OrderKind> {
        self.intents.get(intent_id).map(|rec| &rec.kind)
    }

    /// the INFALLIBLE saturating wrapper over the one implementation in
    /// [`try_position`](Self::try_position) -- see [`proj_saturating_add`] for
    /// why this shape exists and what its residual is. Kept infallible for
    /// callers outside this crate; the gate never uses this door.
    pub fn position(&self, account: &str, key: &Instrument) -> Decimal {
        self.try_position(account, key)
            .unwrap_or_else(|e| e.saturated)
    }

    /// the FALLIBLE implementation behind [`position`](Self::position).
    /// Sums `expected_qty` with every still-open intent's target contribution
    /// for `key`; returns [`ProjectionOverflow`] if that sum is not
    /// representable rather than panicking (`rust_decimal`'s `+` panics).
    pub fn try_position(
        &self,
        account: &str,
        key: &Instrument,
    ) -> Result<Decimal, ProjectionOverflow> {
        let mut overflowed = false;
        let q = self.position_inner(account, key, &mut overflowed);
        if overflowed {
            return Err(ProjectionOverflow {
                account: account.to_string(),
                key: key.id(),
                site: "position",
                detail: format!(
                    "projection accumulation overflowed summing `position` for \
                     ({account}, {}); saturated to {q}",
                    key.id()
                ),
                saturated: q,
            });
        }
        Ok(q)
    }

    fn position_inner(&self, account: &str, key: &Instrument, overflowed: &mut bool) -> Decimal {
        let mut q = self.expected_qty(account, key);
        // Add still-open intents' target contribution for this key.
        if let Some(open) = self.open.get(account) {
            for iid in open {
                if let Some(IntentRecord {
                    account: acct,
                    kind: kind @ OrderKind::Spread { legs, qty, .. },
                    ..
                }) = self.intents.get(iid)
                {
                    if acct != account || kind.class() != InstrumentClass::Option {
                        continue;
                    }
                    for leg in legs {
                        if &leg.instrument == key {
                            // Arithmetic site 9 -- TWO operators under one label: the
                            // `ratio` MULTIPLY here (9b) and the accumulation
                            // below (9a). `rust_decimal` panics on both.
                            //
                            // `saturate`'s sign rule is derived for `+`/`-`; it
                            // is correct for this MULTIPLY only because
                            // `leg.ratio` is a `u32` validated `>= 1`, so the rhs
                            // is never negative and `sign(a)*sign(b) == sign(a)`.
                            // The full argument, and what would break it, is on
                            // `saturate`'s doc -- read it before reusing that
                            // helper for another `*`.
                            let side_qty = match leg.side {
                                Side::Buy => *qty,
                                Side::Sell => -*qty,
                            };
                            let signed = match side_qty.checked_mul(Decimal::from(leg.ratio)) {
                                Some(v) => v,
                                None => {
                                    *overflowed = true;
                                    saturate(
                                        side_qty,
                                        Decimal::from(leg.ratio),
                                        "position (leg qty * ratio)",
                                        &key.id(),
                                        "*",
                                    )
                                }
                            };
                            q = proj_accumulate(q, signed, "position", &key.id(), overflowed);
                        }
                    }
                }
            }
        }
        q
    }

    /// Enumerate every `(key, net)` with a NONZERO net filled position for
    /// `account`. The enumerating sibling of [`position`](Self::position) (a
    /// per-key point lookup): a restarted seat has NO candidate key set, so
    /// an over-sell guard that must flatten EXACTLY what is held -- an
    /// overnight flatten -- needs the full set of held keys, not a lookup
    /// keyed on something it can no longer enumerate. Reads the filled net store
    /// (equivalent to [`expected_qty`](Self::expected_qty) per key); for equity
    /// and future keys `position(account, key)` equals this exactly (only a
    /// pre-ack multi-leg option leg adds an open-order contribution, and such a
    /// leg has no filled net to enumerate). Deterministic order (`BTreeMap` key
    /// order), so a replay fold is byte-stable.
    pub fn positions(&self, account: &str) -> Vec<Position> {
        self.filled
            .iter()
            .filter(|((acct, _), net)| acct == account && **net != Decimal::ZERO)
            .map(|((_, key), net)| position((key, net)))
            .collect()
    }

    /// Enumerate every `(key, net)` with a NONZERO filled net for
    /// `(account, source_key)` -- the SOURCE-SCOPED sibling of [`positions`](Self::positions).
    /// On a single-source (dedicated) account this is BYTE-IDENTICAL to
    /// `positions(account)`: for a fixed `(account, source)` prefix the by-source
    /// tuple BTreeMap iterates in `Instrument` order (identical to `filled`'s
    /// order for the account), both stores received the identical `+=` sequence on
    /// identical zero-initialized entries, and both reads apply the same nonzero
    /// filter.
    ///
    /// # This is PROVENANCE, not the book
    ///
    /// It answers "what did THIS source's own fills, plus the source-less deltas
    /// attributed to it, add up to". The book a seat is served is
    /// [`owned_positions`](Self::owned_positions), which reads the AGGREGATE net
    /// on the keys this source OWNS -- the difference being exactly the human
    /// adjustment that ownership is designed to survive.
    ///
    /// # Infallible
    ///
    /// Attribution is an ownership LOOKUP
    /// ([`attribute_source_less_delta`](Self::attribute_source_less_delta)), so no
    /// branch of the fold can produce a contradiction. An unattributable
    /// delta is an unmoved by-source net -- the same fail-closed
    /// direction the intent-less `LegFilled` always took.
    pub fn positions_by_source(&self, account: &str, source_key: &str) -> Vec<Position> {
        self.filled_by_source
            .iter()
            .filter(|((acct, src, _), net)| {
                acct == account && src == source_key && **net != Decimal::ZERO
            })
            .map(|((_, _, key), net)| position((key, net)))
            .collect()
    }

    /// Is there an OPEN (acked-not-terminated) SELL on
    /// `(account, symbol)` under ANY exec kind and ANY source? The AWAIT-OPEN-SELLS
    /// data source for the RTH late-flatten: it exists to keep the crux invariant
    /// "NEVER shorts", and a short is source-AGNOSTIC, so this guard is too --
    /// deliberately NOT source-scoped (a source-scoped guard reopens the short
    /// hole: a working `EmergencyFlatten`/`EodFlatten`-sourced SELL on the symbol
    /// would pass, the venue cap would pass while the venue still shows the shares,
    /// and both fills would take the account SHORT).
    ///
    /// Scans `open[account]`, resolves each intent via `intents`, and matches
    /// `underlying_key(kind) == symbol` AND sell-side: `Equity`/`Future`/`Crypto`
    /// with `side == Sell`; an option `Spread` with ANY `Sell` leg on the queried
    /// underlying (conservative -- over-WAIT is the safe direction, and a bounded wait covers
    /// every WAIT). Cancel-pending sells COUNT (they stay in `open` --
    /// potential exposure until `OrderTerminated`). Acked-only, inherited from
    /// `open`'s semantics (the pre-ack window is closed by actor serialization).
    /// Residual, stated honestly: a sell placed DIRECTLY at the venue (never
    /// stadium-routed) is invisible to any projection accessor -- the
    /// human-race residual, caught post-trade via `Irreconcilable`, not here.
    pub fn open_sells(&self, account: &str, symbol: &str) -> bool {
        let Some(open) = self.open.get(account) else {
            return false;
        };
        for iid in open {
            let Some(IntentRecord {
                account: acct,
                kind,
                ..
            }) = self.intents.get(iid)
            else {
                continue;
            };
            if acct != account || underlying_key(kind) != symbol {
                continue;
            }
            // An order's `side` is its entry's, an OCO's its EXIT side shared by both
            // legs: either way the side of the one POST.
            let is_sell = match kind {
                OrderKind::Order { side, .. } => *side == Side::Sell,
                OrderKind::Spread { legs, .. } => legs.iter().any(|l| l.side == Side::Sell),
            };
            if is_sell {
                return true;
            }
        }
        false
    }

    /// Does `kind` STRICTLY reduce the account's net on a claim key `source_key` OWNS, without
    /// crossing zero even when stacked on already-working same-direction orders?
    ///
    /// An open break on an equity or future lets this intent through only if this answers
    /// [`ReduceOnlyVerdict::Qualifies`] (`src/actor.rs`'s `blocked_key`). Every other caller is
    /// a test.
    ///
    /// # Fold-derived, never stamped
    ///
    /// The verdict is computed ENTIRELY from this fold -- the journal the venue itself wrote.
    /// Nothing the submitting seat asserts about its own intent is read: there is no effect stamp,
    /// no "this is a close" flag, no remembered basket. That is the whole difference between this
    /// and the known bypass surface `crate::gate`'s rule 4a all-Close carve-out documents, which
    /// "keys on a STAMP the intent carries about itself, not on any verified fact". A seat that
    /// lies about what it is doing changes no answer here.
    ///
    /// # The clauses, each fail-closed
    ///
    /// | Clause | Rule | Refusal |
    /// |---|---|---|
    /// | K | only `Equity` and `Future` qualify | the kinds whose reduce-only property is derivable from ONE signed net. An option `Spread`'s close-ness is per-leg and seat-stamped, `Crypto` has no routable path at all |
    /// | O | `source_key` must OWN the claim key | An unowned key proves nothing for anybody, and a key owned by another source is not this source's to close |
    /// | Z | the OWNED net must be NONZERO | on a flat instrument EVERY intent is an open, by definition -- including one that calls itself a flatten |
    /// | D | the side must OPPOSE the net's sign | `Sell` against a long, `Buy` against a short; a same-side add is an open |
    /// | M | `qty + working_reducing <= abs(net)` | exact `Decimal`, no epsilon. The stacking term closes the short hole [`open_sells`](Self::open_sells) names: two independently-reduce-only orders can cross zero together |
    ///
    /// # Why clause O refuses on ownership, and why the net is the AGGREGATE
    ///
    /// A clause that refused whenever source attribution was CONTRADICTED for the account
    /// would be the only thing standing between this predicate and a STALE
    /// `filled_by_source` slice. That store records a
    /// source's own fill history, and it can diverge from the account's real position without
    /// any contradiction at all -- seat A fills +3, a human sells 3 through stadium on the
    /// same key, and A's by-source slice reads +3 against a FLAT account. Proving Z/D/M on that
    /// slice PERMITS `Sell 3`, which opens a naked short through a latched halt. (The fill-only
    /// form of that shape is not an attribution contradiction, and neither is the form where a
    /// source-less `LegOffset` follows.
    /// Both are refused by clause O, and both are pinned by
    /// `an_unowned_key_proves_no_close_even_with_a_stale_by_source_slice`.)
    ///
    /// So the predicate reads the store the ownership model actually maintains:
    /// [`owned_positions`](Self::owned_positions) -- the AGGREGATE `filled` net on the keys this
    /// source owns. Two consequences, both intended:
    ///
    /// - **Fail-closed where it matters.** Unowned (never claimed, released at flat, or a leg
    ///   that resolves to no claim key) means no close can be proven, whatever any by-source
    ///   slice remembers.
    /// - **Permissive in exactly one direction, by design.** If another actor ADDS to a key
    ///   this source owns (a human buys 5 on top of the seat's 3), the owner may close
    ///   the whole 8. That is the ownership rule: a through-stadium
    ///   trade on an owned key moves the aggregate the owner already manages, and
    ///   [`owned_positions`](Self::owned_positions) is defined to include it. The account still
    ///   cannot cross zero -- clause M is an account-level bound compared against an
    ///   account-level net, which is what it is meant to be: `working_reducing_qty` is
    ///   deliberately source-AGNOSTIC, so pairing it with a per-source net would mismatch two
    ///   books and leave the stacking argument resting on an inequality between them.
    ///
    /// Plus a non-positive `qty`, which refuses rather than passing vacuously -- an "empty close"
    /// closes nothing and would otherwise satisfy M for free.
    ///
    /// # Direction of every inexactness
    ///
    /// The working-order term sums the FULL declared qty of each reducing open order, including
    /// one that is already partially filled and one that is cancel-pending (those stay in
    /// `open`). Both over-count, and over-counting only ever REFUSES more. There is no arm here
    /// that resolves an uncertainty by permitting.
    pub fn reduce_only_close(
        &self,
        account: &str,
        source_key: &str,
        kind: &OrderKind,
    ) -> ReduceOnlyVerdict {
        // Clause K. Explicit arms, no `_`: a new class must break this match at compile time,
        // because "which kinds may trade through a halt" is not a question a default
        // answer may ever settle. One POST, one parent exposure: an order with exits
        // contributes its ENTRY's side/qty and an OCO its EXIT side's, counted ONCE. The
        // venue-minted legs are not separate exposures -- only one of an OCO pair survives,
        // and a bracket's or OTO's legs do not activate until the entry fills.
        let (key, side, qty) = match kind {
            OrderKind::Spread { .. } => {
                return ReduceOnlyVerdict::Refused {
                    why: format!(
                        "clause K: a spread on {} can never qualify -- its close-ness is \
                         stamped per leg, and a leg-level reduce-only proof does not exist yet",
                        underlying_key(kind)
                    ),
                };
            }
            OrderKind::Order {
                instrument,
                side,
                qty,
                ..
            } => match instrument.class() {
                InstrumentClass::Equity
                | InstrumentClass::Future
                | InstrumentClass::FutureOption => (instrument.clone(), *side, *qty),
                InstrumentClass::Option => {
                    return ReduceOnlyVerdict::Refused {
                        why: format!(
                            "clause K: an option order on {} can never qualify -- its \
                             close-ness is the stamped effect, as a spread's is",
                            underlying_key(kind)
                        ),
                    };
                }
                InstrumentClass::Crypto | InstrumentClass::Forex | InstrumentClass::Index => {
                    return ReduceOnlyVerdict::Refused {
                        why: format!(
                            "clause K: {} on {} can never qualify (declared, never routable)",
                            instrument.class().wire(),
                            instrument.id()
                        ),
                    };
                }
            },
        };
        if qty <= Decimal::ZERO {
            return ReduceOnlyVerdict::Refused {
                why: format!(
                    "qty {qty} is not positive on {}: an empty close closes nothing and must not \
                     pass a halt vacuously",
                    key.id()
                ),
            };
        }
        // Clause O. For an `Equity`/`Future` kind the claim key IS the instrument id, so
        // this is the same string `underlying_key` would have produced for the claiming intent.
        let claim_key = key.id();
        match self.owner_of(account, &claim_key) {
            Some(owner) if owner == source_key => {}
            Some(other) => {
                return ReduceOnlyVerdict::Refused {
                    why: format!(
                        "clause O: {claim_key} on account {account} is owned by {other}, not by \
                         {source_key}; a position this source does not own is not its to close"
                    ),
                };
            }
            None => {
                return ReduceOnlyVerdict::Refused {
                    why: format!(
                        "clause O: {claim_key} on account {account} is UNOWNED (never claimed, \
                         released at flat, or an unresolvable leg); no close can be proven for \
                         {source_key} against a key it does not own"
                    ),
                };
            }
        }
        let nets = self.owned_positions(account, source_key);
        // Clause Z. `owned_positions` filters zero nets out, so ABSENT and ZERO are the same
        // fact here and get the same refusal.
        let Some(held_net) = nets
            .into_iter()
            .find(|p| p.instrument == key)
            .map(|p| p.qty)
        else {
            return ReduceOnlyVerdict::Refused {
                why: format!(
                    "clause Z: {} holds no net on account {account} (owned by {source_key} and \
                     flat); on a flat instrument every intent is an open",
                    key.id()
                ),
            };
        };
        // Clause D.
        let reducing_side = if held_net.is_sign_negative() {
            Side::Buy
        } else {
            Side::Sell
        };
        if side != reducing_side {
            return ReduceOnlyVerdict::Refused {
                why: format!(
                    "clause D: {side:?} does not oppose a net of {held_net} on {} ({reducing_side:?} \
                     would); a same-side order adds",
                    key.id()
                ),
            };
        }
        // Clause M, including the stacking term.
        let working_reducing = self.working_reducing_qty(account, &key, reducing_side);
        // Arithmetic site: the candidate and the working sum are both non-negative, but the convention
        // is file-wide and unconditional -- an overflow here must saturate loudly, and saturating
        // to Decimal::MAX refuses, which is the safe direction.
        let stacked = proj_saturating_add(
            qty,
            working_reducing,
            "reduce_only_close (stacked close)",
            &key.id(),
        );
        if stacked > held_net.abs() {
            return ReduceOnlyVerdict::Refused {
                why: format!(
                    "clause M: {} qty {qty} + working reducing {working_reducing} = {stacked} \
                     exceeds the held net {held_net}; the close would cross zero",
                    key.id()
                ),
            };
        }
        ReduceOnlyVerdict::Qualifies {
            key,
            held_net,
            working_reducing,
        }
    }

    /// Total declared qty of every OPEN (acked-not-terminated) `Equity`/`Future` intent on
    /// `(account, key)` whose side is `reducing_side` -- the stacking term of clause M.
    ///
    /// **Source-AGNOSTIC on purpose**, which is [`open_sells`](Self::open_sells)'s rationale
    /// applied to a quantity instead of a boolean: crossing zero is a property of the ACCOUNT's
    /// position, not of one source's slice of it, so a working `eod_flatten`-sourced sell must
    /// consume capacity from a `seat:alpha`-sourced one. Scoping this by source would
    /// reopen exactly the short hole.
    ///
    /// Cancel-pending orders COUNT (they stay in `open` until `OrderTerminated`), and a
    /// partially filled order contributes its FULL declared qty. Both over-count, and over-count
    /// only refuses more.
    ///
    /// Rule 5's netted open arm also calls it with the order's OWN side, as the working
    /// same-side term of the position the account could reach.
    pub(crate) fn working_reducing_qty(
        &self,
        account: &str,
        key: &Instrument,
        reducing_side: Side,
    ) -> Decimal {
        let Some(open) = self.open.get(account) else {
            return Decimal::ZERO;
        };
        let mut total = Decimal::ZERO;
        for iid in open {
            let Some(IntentRecord {
                account: acct,
                kind,
                ..
            }) = self.intents.get(iid)
            else {
                continue;
            };
            if acct != account {
                continue;
            }
            // Explicit arms, no `_`, for `reduce_only_close`'s reason: a new class must be
            // classified deliberately rather than silently contribute nothing to the bound.
            let (open_key, open_side, open_qty) = match kind {
                // A spread's leg on this key works its side at qty x ratio.
                OrderKind::Spread { legs, qty, .. } => {
                    if kind.class() != InstrumentClass::Future {
                        continue;
                    }
                    let Some(leg) = legs.iter().find(|leg| leg.instrument == *key) else {
                        continue;
                    };
                    // Saturated, as `combo_contracts`: over-count only refuses more.
                    let legged = qty
                        .checked_mul(Decimal::from(leg.ratio))
                        .unwrap_or(Decimal::MAX);
                    (key.clone(), leg.side, legged)
                }
                // Same one-POST-one-exposure rule as `reduce_only_close`'s arms.
                OrderKind::Order {
                    instrument,
                    side,
                    qty,
                    ..
                } => match instrument.class() {
                    InstrumentClass::Equity
                    | InstrumentClass::Future
                    | InstrumentClass::FutureOption
                    | InstrumentClass::Crypto => (instrument.clone(), *side, *qty),
                    // An option order cannot be working on an equity/future/crypto key at
                    // all -- `leg_instrument` never lands one on it -- so there is nothing
                    // for it to consume here.
                    InstrumentClass::Option | InstrumentClass::Forex | InstrumentClass::Index => {
                        continue;
                    }
                },
            };
            if open_key != *key || open_side != reducing_side {
                continue;
            }
            // Arithmetic site: same convention as every other accumulation in this file.
            total = proj_saturating_add(total, open_qty.abs(), "working_reducing_qty", &key.id());
        }
        total
    }

    /// Filled-only net qty (generalized from the reference position-qty computation).
    pub fn expected_qty(&self, account: &str, key: &Instrument) -> Decimal {
        self.filled
            .get(&(account.to_string(), key.clone()))
            .copied()
            .unwrap_or(Decimal::ZERO)
    }

    pub fn open_orders(&self, account: &str) -> Vec<Uuid> {
        self.open
            .get(account)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default()
    }

    /// What the fold retains of the `IntentReceived` that opened
    /// `intent_id`, verbatim.
    ///
    /// The FOREIGN-KEY resolve the journal itself makes a caller do:
    /// `OrderAcked`/`LegFilled`/`OrderTerminated` carry only an `intent_id`, and
    /// the full `OrderIntent` is on `IntentReceived`. A resting-order
    /// record is reproduced from this rather than
    /// deriving the same facts a second way, which is what makes a restarting
    /// seat's pairing a comparison of ONE record against its own mirror instead
    /// of two derivations.
    pub fn intent_record(&self, intent_id: &Uuid) -> Option<&IntentRecord> {
        self.intents.get(intent_id)
    }

    /// Gross combo contracts held or working for (account, underlying): filled-held
    /// plus every acked-not-terminated intent's combo qty on that underlying. `held`
    /// counts only non-netted kinds ([`is_netted`]), and rule 5 reads this only for
    /// those; a netted kind's position is [`expected_qty`](Self::expected_qty). Keyed on
    /// the INTENT's underlying (never a broker instrument_id), so it is unaffected by the
    /// pre-ack-vs-filled leg-keying gap. Magnitude (non-negative).
    ///
    /// the INFALLIBLE saturating wrapper over the one implementation in
    /// [`try_position_contracts`](Self::try_position_contracts) -- see
    /// [`proj_saturating_add`] for why this shape exists. Kept infallible for
    /// callers outside this crate. **The gate
    /// does NOT use this door** -- rule 5 takes the fallible one, so a saturated
    /// value can never silently become a gate verdict.
    pub fn position_contracts(&self, account: &str, underlying: &str) -> Decimal {
        self.try_position_contracts(account, underlying)
            .unwrap_or_else(|e| e.saturated)
    }

    /// the FALLIBLE implementation behind
    /// [`position_contracts`](Self::position_contracts), and the door
    /// `RiskGate::evaluate`'s rule-5 OPEN side takes. Returns
    /// [`ProjectionOverflow`] when the gross accumulation is not representable,
    /// rather than panicking (`rust_decimal`'s `+` panics).
    /// The gross count of non-netted kinds, as [`position_contracts`](Self::position_contracts);
    /// rule 5 reads it only for those.
    ///
    /// This `Err` is the JOURNAL-side unrepresentability, structurally
    /// distinguishable at the gate from an intent-side overflow, which is the
    /// distinction the escalation decision recorded in `gate.rs` keys on.
    pub fn try_position_contracts(
        &self,
        account: &str,
        underlying: &str,
    ) -> Result<Decimal, ProjectionOverflow> {
        let mut overflowed = false;
        let mut q = self
            .held
            .get(&(account.to_string(), underlying.to_string()))
            .copied()
            .unwrap_or(Decimal::ZERO);
        if let Some(open) = self.open.get(account) {
            for iid in open {
                if let Some(IntentRecord {
                    account: acct,
                    kind,
                    ..
                }) = self.intents.get(iid)
                    && acct == account
                    && underlying_key(kind) == underlying
                {
                    // Arithmetic site 10 of 11.
                    q = proj_accumulate(
                        q,
                        combo_contracts(kind).abs(),
                        "position_contracts",
                        underlying,
                        &mut overflowed,
                    );
                }
            }
        }
        if overflowed {
            return Err(ProjectionOverflow {
                account: account.to_string(),
                key: underlying.to_string(),
                site: "position_contracts",
                detail: format!(
                    "projection accumulation overflowed summing held + open-working combo \
                     contracts for ({account}, {underlying}); saturated to {q}"
                ),
                saturated: q,
            });
        }
        Ok(q)
    }

    /// The RAW gross `held` fold value for (account, underlying) -- WITHOUT the
    /// open-working contribution `position_contracts` adds. This is the exact
    /// quantity the release-to-zero serializes as `held_release` at
    /// settlement synthesis ("the held-fold value at synthesis"): reading it
    /// from the ONE fold keeps the settlement's release arithmetic and the
    /// gate's risk store from ever drifting (re-deriving the fold in
    /// settlement code is the drift class this closes).
    pub fn held_contracts(&self, account: &str, underlying: &str) -> Decimal {
        self.held
            .get(&(account.to_string(), underlying.to_string()))
            .copied()
            .unwrap_or(Decimal::ZERO)
    }

    /// Close-side capacity for (account, underlying):
    /// `max(held, max |filled leg net| over legs attributed to the underlying)`.
    ///
    /// `max` (not `min`) is deliberate: `held` under-counts after a subset-close
    /// (the full-magnitude decrement), and the leg nets
    /// under-count after an adopted qty-partial (held over-counts) --
    /// taking the max keeps the second-side stop and the reduced-size stop both
    /// admissible; the two admitted-drift corridors this opens are documented
    /// and battery-pinned. Ratio>1 slack (|net| = ratio x qty) is
    /// documented, not fixed -- closes only, bounded by `max_contracts`.
    ///
    /// Attribution is fold-time (`leg_underlying`); an unattributed (intent-less)
    /// fill contributes NOTHING (capacity stays low -- fail-closed). A leg id
    /// attributed under TWO underlyings, where either is the queried one, is a
    /// projection-corruption contradiction: this accessor SIGNALS it (`Err`,
    /// [`AttributionContradiction`]) rather than silently picking a side
    /// -- a wrong pick in either direction mis-sizes the close cap
    /// on a live book. It never `assert!`s (a live-path
    /// panic would unwind to a silent zombie node); the gate maps the `Err` to a
    /// reject and the actor latches a GLOBAL `ProtocolContradiction` halt, so a
    /// halted node beats a silently wrong one.
    pub fn close_capacity(
        &self,
        account: &str,
        underlying: &str,
    ) -> Result<Decimal, AttributionContradiction> {
        let mut max_net = Decimal::ZERO;
        for ((acct, key), unders) in &self.leg_underlying {
            if acct != account || !unders.contains(underlying) {
                continue;
            }
            if unders.len() != 1 {
                return Err(AttributionContradiction {
                    account: account.to_string(),
                    leg: key.id(),
                    underlyings: unders.iter().cloned().collect(),
                });
            }
            let net = self
                .filled
                .get(&(acct.clone(), key.clone()))
                .copied()
                .unwrap_or(Decimal::ZERO)
                .abs();
            max_net = max_net.max(net);
        }
        let held = self
            .held
            .get(&(account.to_string(), underlying.to_string()))
            .copied()
            .unwrap_or(Decimal::ZERO);
        Ok(held.max(max_net))
    }

    /// Summed combo qty of OPEN (acked-not-terminated) all-Close intents
    /// on (account, underlying). Cancel-pending closes are INCLUDED (they stay
    /// them in the open set -- counting them is the conservative direction).
    /// ACKED-only is correct as designed: the pre-ack window is closed by actor
    /// serialization, and counting RECEIVED-not-acked intents would couple the
    /// cap to Phase A's LOST timing for no safety gain.
    ///
    /// the INFALLIBLE saturating wrapper over the one implementation in
    /// [`try_working_all_close_contracts`](Self::try_working_all_close_contracts).
    /// This accessor has exactly ONE caller today (`RiskGate::evaluate`'s rule-5
    /// close side) and that caller takes the FALLIBLE door, so this wrapper
    /// exists only to keep the three read accumulators one shape -- see
    /// [`proj_saturating_add`].
    pub fn working_all_close_contracts(&self, account: &str, underlying: &str) -> Decimal {
        self.try_working_all_close_contracts(account, underlying)
            .unwrap_or_else(|e| e.saturated)
    }

    /// the FALLIBLE implementation behind
    /// [`working_all_close_contracts`](Self::working_all_close_contracts), and the
    /// door `RiskGate::evaluate`'s rule-5 CLOSE side takes. Same provenance
    /// property as [`try_position_contracts`](Self::try_position_contracts): an
    /// `Err` here is the JOURNAL side, never the intent.
    pub fn try_working_all_close_contracts(
        &self,
        account: &str,
        underlying: &str,
    ) -> Result<Decimal, ProjectionOverflow> {
        let mut overflowed = false;
        let mut q = Decimal::ZERO;
        if let Some(open) = self.open.get(account) {
            for iid in open {
                if let Some(IntentRecord {
                    account: acct,
                    kind,
                    ..
                }) = self.intents.get(iid)
                    && acct == account
                    && underlying_key(kind) == underlying
                    && is_all_close(kind)
                {
                    // Arithmetic site 11 of 11.
                    q = proj_accumulate(
                        q,
                        combo_contracts(kind).abs(),
                        "working_all_close_contracts",
                        underlying,
                        &mut overflowed,
                    );
                }
            }
        }
        if overflowed {
            return Err(ProjectionOverflow {
                account: account.to_string(),
                key: underlying.to_string(),
                site: "working_all_close_contracts",
                detail: format!(
                    "projection accumulation overflowed summing open all-Close combo \
                     contracts for ({account}, {underlying}); saturated to {q}"
                ),
                saturated: q,
            });
        }
        Ok(q)
    }
}

/// The instrument key a position limit aggregates on: option its chain's underlying
/// (`SPXW` → `SPX`), equity symbol, future contract, or crypto pair; a spread's first leg's.
pub fn underlying_key(kind: &OrderKind) -> String {
    instrument_underlying_key(kind.instrument())
}

/// [`underlying_key`] of one instrument: the key a position on it counts against.
pub fn instrument_underlying_key(instrument: &Instrument) -> String {
    match instrument {
        Instrument::Option { root, .. } => taji_brokerage::chain::underlying_of(root).to_string(),
        other => other.id(),
    }
}

/// The claim key of one option contract, spelled from the intent, never from a broker id:
/// `<underlying>:<expiry ISO>:<P|C>:<strike normalized>`, e.g. `SPX:2026-09-13:P:5800`; any
/// other instrument's is its id.
///
/// `side`, `effect` and `ratio` are deliberately absent -- this names the CONTRACT, not the leg's
/// role in one spread, so an opening sell and the closing buy that retires it agree. The strike is
/// normalized so `5800` and `5800.00` cannot claim two keys.
pub fn option_claim_key(instrument: &Instrument) -> String {
    let Instrument::Option {
        root: underlying,
        expiry,
        strike,
        right,
    } = instrument
    else {
        return instrument.id();
    };
    let right = match right {
        OptionRight::Put => "P",
        OptionRight::Call => "C",
    };
    format!("{underlying}:{expiry}:{right}:{}", strike.normalize())
}

/// The `(right, strike)` an OCC-derived broker leg id spells, or `None` when it cannot be read.
///
/// Pure, and never a venue name: both spellings this system sees are OCC-derived and put the
/// right and strike in the tail after a `yyMMdd` expiry — `SPXW260810C06425000`
/// (8-digit strike in thousandths) and `SPXW 260810C6425` (plain). The rule is the
/// LAST `C`/`P` preceded by six digits; everything after it is the strike, read as thousandths
/// when it is exactly eight digits and at face value otherwise.
///
/// Fail-closed by construction: a `None` leaves attribution to the side match, which is unique
/// for every side-distinct intent and ambiguous for nothing else.
pub fn occ_right_strike(instrument_id: &str) -> Option<(OptionRight, Decimal)> {
    let b = instrument_id.as_bytes();
    let at = (6..b.len().saturating_sub(1))
        .rfind(|&i| matches!(b[i], b'C' | b'P') && b[i - 6..i].iter().all(u8::is_ascii_digit))?;
    let right = if b[at] == b'C' {
        OptionRight::Call
    } else {
        OptionRight::Put
    };
    let tail = &instrument_id[at + 1..];
    let strike = if tail.len() == 8 && tail.bytes().all(|c| c.is_ascii_digit()) {
        Decimal::new(tail.parse::<i64>().ok()?, 3)
    } else {
        tail.parse::<Decimal>().ok()?
    };
    Some((right, strike.normalize()))
}

/// Every claim key an intent takes: ONE PER LEG for an option spread, sorted and deduped, and
/// `underlying_key(kind)` alone for every other kind.
///
/// Per contract rather than per underlying because the broker nets per OCC contract: two
/// seats on one account may hold different SPXW contracts at once, and neither may touch the
/// other's.
pub fn claim_keys(kind: &OrderKind) -> Vec<String> {
    match kind {
        OrderKind::Spread { legs, .. } if kind.class() == InstrumentClass::Option => {
            let mut keys: Vec<String> = legs
                .iter()
                .map(|leg| option_claim_key(&leg.instrument))
                .collect();
            keys.sort();
            keys.dedup();
            keys
        }
        _ => vec![underlying_key(kind)],
    }
}

/// Canonical per-source key: `seat:demo`, `agent:claude`, `human`, ...
pub fn source_key(s: &OrderSource) -> String {
    match s {
        OrderSource::Seat(id) => format!("seat:{id}"),
        OrderSource::Agent(id) => format!("agent:{id}"),
        OrderSource::Human => "human".into(),
        OrderSource::EodFlatten => "eod_flatten".into(),
        OrderSource::EmergencyFlatten => "emergency_flatten".into(),
        OrderSource::Reconciler => "reconciler".into(),
        // Attributed to the owner: its exit nets against the owner's position.
        OrderSource::Exit(owner) => source_key(owner),
    }
}

/// Shared effect predicate: `true` iff the kind is an option spread
/// with a NON-EMPTY leg set whose every leg's `effect == Close` -- the exact
/// matcher of the `held` fold's all-Close decrement, factored out so the fold
/// and the gate's two-sided rule 5 can never drift. Other kinds and
/// empty-legs are NOT all-close (fail-closed to the open side, matching the
/// fold's "treated as opening" posture).
pub fn is_all_close(kind: &OrderKind) -> bool {
    matches!(kind,
        OrderKind::Spread { legs, .. }
            if kind.class() == InstrumentClass::Option
            && !legs.is_empty()
            && legs.iter().all(|l| l.effect == Some(taji_brokerage::intent::PositionIntentEffect::Close)))
}

/// `true` for a plain equity, future or crypto order: its position is the signed `filled` net,
/// never the gross `held` count. The gate's rule 5 and the `held` fold share this predicate.
pub fn is_netted(kind: &OrderKind) -> bool {
    matches!(
        kind,
        OrderKind::Order {
            instrument: Instrument::Equity { .. }
                | Instrument::Future { .. }
                | Instrument::Crypto { .. },
            ..
        }
    )
}

/// Signed combo contracts of an intent (for exposure accounting).
pub fn combo_contracts(kind: &OrderKind) -> Decimal {
    match kind {
        // Its largest leg's contracts, so a contract cap bounds every leg;
        // saturated, the safe direction for a cap.
        OrderKind::Spread { legs, qty, .. } if kind.class() == InstrumentClass::Future => qty
            .checked_mul(Decimal::from(
                legs.iter().map(|leg| leg.ratio).max().unwrap_or(1),
            ))
            .unwrap_or(Decimal::MAX),
        OrderKind::Spread { qty, .. } | OrderKind::Order { qty, .. } => *qty,
    }
}

/// an accumulation in this file could not be represented. Returned by the
/// `try_*` read accessors ([`Projections::try_position_contracts`],
/// [`Projections::try_working_all_close_contracts`],
/// [`Projections::try_position`]) so the gate receives a TYPED value instead of
/// an unwinding panic, and so the value's PROVENANCE -- the journal fold, not
/// the intent -- is legible at the point of refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionOverflow {
    pub account: String,
    /// The `(account, underlying)` / `(account, leg)` the accumulation was for.
    pub key: String,
    /// The accumulator that could not complete, e.g. `"position_contracts"`.
    pub site: &'static str,
    /// Operator-readable detail naming the site and the key.
    pub detail: String,
    /// The SATURATED value the same accumulation produced (`Decimal::MAX` /
    /// `Decimal::MIN`). Carried so the infallible wrapper has exactly ONE
    /// implementation to delegate to -- it returns this instead of re-running
    /// the fold, which is how the two doors can never drift.
    pub saturated: Decimal,
}

impl std::fmt::Display for ProjectionOverflow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}

/// THE ONE ARITHMETIC CONVENTION FOR THIS FILE. Read this before adding
/// any `+`/`-` to a projection store or accumulator.
///
/// **Why it exists.** `rust_decimal`'s `+` and `-` **panic** on overflow: they
/// neither saturate nor wrap. Executed, not assumed --
/// `Decimal::MAX.checked_add(Decimal::ONE)` is `None` and the bare operator
/// unwinds with `"Addition overflowed"` (`rust_decimal-1.42.0
/// arithmetic_impls.rs:161`); `Decimal::MAX - Decimal::MIN` unwinds with
/// `"Subtraction overflowed"` (`:259`). Every accumulator in this file used a
/// bare operator, so every one was a live-path panic inside
/// `Projections::from_events` (boot replay + every applied event) or inside a
/// `RiskGate::evaluate` callee. A panic on either path unwinds the account
/// actor, which is the failure mode [`AttributionContradiction`] and the
/// gate's [`crate::gate::RejectReason::ArithmeticOverflow`] both exist to
/// prevent. The overflow battery drives every site on real operands.
///
/// **The rule.** Every accumulation in this file goes through
/// [`proj_saturating_add`] or [`proj_saturating_sub`]. On overflow the helper
///
/// 1. emits a `tracing::error!` naming the store, the key and both operands --
///    an operator-visible trace at the moment of corruption, the precedent
///    [`Projections::attribute_source_less_delta`] already sets in this file; and
/// 2. **saturates** to the representable extreme carrying the TRUE result's sign
///    (`Decimal::MAX` / `Decimal::MIN`; note `Decimal::MIN == -Decimal::MAX`, so
///    the two extremes are symmetric and `.abs()` never overflows).
///
/// Saturation is the value the accumulation actually means -- "at least this
/// much, and more than anything you can compare it against" -- and it is
/// **direction-safe for every consumer the gate reaches**, which is the property
/// gate.rs already commits to in prose for its own checked arithmetic ("a value
/// too large to represent is necessarily larger than any representable cap, i.e.
/// the same verdict the comparison would have reached"). Per consumer:
///
/// | Saturated store / read | Consumer | Effect of saturating UP |
/// |---|---|---|
/// | `held`, `position_contracts` | gate rule 5 OPEN side | `projected` larger -> can only REJECT |
/// | `working_all_close_contracts` | gate rule 5 CLOSE side | `requested_total` larger -> can only REJECT |
/// | `held` | [`Projections::close_capacity`] | capacity larger -> admits a bigger CLOSE, the risk-REDUCING side the gate's doctrine says never to block |
/// | `held` | settlement `held_release` | releases the (already unrepresentable) held to zero -- release-to-zero, and the fold floors at 0 |
/// | `filled` | `positions` / `expected_qty` | a signed net at +/-MAX; see the residual below |
///
/// **Why saturate rather than return `Result` everywhere.** The read accessors
/// [`Projections::position_contracts`] and [`Projections::position`] have
/// callers outside this crate, and the fold entry point
/// `Projections::from_events` has callers in more crates. Converting those
/// signatures is a cross-crate refactor. The convention that survives that
/// constraint WITHOUT splitting into two conventions is: **one fallible
/// implementation per accumulator, plus an infallible saturating wrapper where a
/// caller outside this crate forces the infallible name.** The gate -- the only
/// consumer on the money path -- always takes the fallible `try_*` door and gets
/// a typed [`ProjectionOverflow`]; every other caller keeps its signature and is
/// upgraded from a panic to a loud saturated extreme. The wrappers are a
/// scope-forced compromise, not a design preference: when those callers can be
/// migrated, delete the wrappers and keep the `try_*` impls.
///
/// **The residual, stated rather than hidden.** `filled` is a SIGNED net, and a
/// saturated signed net handed to a flatten SIZER (an over-sell guard
/// reads [`Projections::positions`]) is a wrong number rather than a
/// conservatively-large one. It is bounded downstream -- any intent built from
/// it must still clear the same gate's `max_contracts` and `notional_cap` -- and
/// it is strictly better than the panic it replaces (which unwound the actor),
/// but it is not free. Reaching it at all requires a journal carrying quantities
/// summing past 7.9e28, i.e. quantities this gate never admitted.
fn proj_saturating_add(a: Decimal, b: Decimal, site: &'static str, key: &str) -> Decimal {
    let mut ignored = false;
    proj_accumulate(a, b, site, key, &mut ignored)
}

/// [`proj_saturating_add`] with an out-parameter that latches `true` when the
/// site saturated. The ONE implementation both doors of the read accessors go
/// through: the `try_*` accessors read the flag and return a typed
/// [`ProjectionOverflow`], the infallible wrappers ignore it and keep the
/// saturated value. See [`proj_saturating_add`] for the whole convention.
fn proj_accumulate(
    a: Decimal,
    b: Decimal,
    site: &'static str,
    key: &str,
    overflowed: &mut bool,
) -> Decimal {
    match a.checked_add(b) {
        Some(v) => v,
        None => {
            *overflowed = true;
            saturate(a, b, site, key, "+")
        }
    }
}

/// Checked `Decimal` subtraction sibling of [`proj_saturating_add`]; same rule,
/// same trace, same saturation. See that function for the whole convention.
fn proj_saturating_sub(a: Decimal, b: Decimal, site: &str, key: &str) -> Decimal {
    match a.checked_sub(b) {
        Some(v) => v,
        None => saturate(a, b, site, key, "-"),
    }
}

/// The shared overflow arm of [`proj_saturating_add`] / [`proj_saturating_sub`]:
/// trace loudly, then return the representable extreme with the TRUE result's
/// sign. That sign is always `a`'s: an ADD overflows only when both operands
/// share a sign (magnitudes add), and a SUB overflows only when they differ, so
/// in both cases the unrepresentable result lies beyond `a` in `a`'s own
/// direction. `a == 0` cannot overflow either way (`0 + b == b`, and
/// `0 - b == -b` is representable because `Decimal::MIN == -Decimal::MAX`).
///
/// # The `*` caller rests on a DIFFERENT argument -- read this before adding one
///
/// The paragraph above justifies `sign(result) == sign(a)` for `+` and `-` ONLY.
/// There is a third caller: the `qty * ratio` multiply in
/// [`Projections::position_inner`] (site 9b). For a MULTIPLY the true sign is
/// `sign(a) * sign(b)`, **not** `sign(a)` -- so this function is correct there
/// only because that call site's rhs cannot be negative:
/// [`taji_brokerage::intent::Leg::ratio`] is a `u32`
/// (`taji-brokerage/src/intent.rs`, `pub ratio: u32`), and `OrderIntent::validate`
/// rejects `ratio < 1` with `IntentError::ZeroRatio`, so `b >= 1 > 0` and
/// `sign(a) * sign(b)` collapses to `sign(a)`.
///
/// That is a TYPE argument, and it is the whole of the justification. A future
/// `*` caller whose rhs can be negative would get the WRONG extreme from this
/// function: `Decimal::MIN * -2` is unrepresentable in the POSITIVE direction,
/// yet `a.is_sign_negative()` holds, so this returns `Decimal::MIN` -- a
/// saturation with the sign inverted, which for the gate's OPEN side flips
/// "necessarily rejects" into "necessarily admits". Such a caller must take the
/// sign from the product of both operands, not from `a`.
/// Pinned executably, both signs, by
/// `overflow_battery::s9b_leg_ratio_multiply_saturates_instead_of_panicking`.
fn saturate(a: Decimal, b: Decimal, site: &str, key: &str, op: &str) -> Decimal {
    let out = if a.is_sign_negative() {
        Decimal::MIN
    } else {
        Decimal::MAX
    };
    tracing::error!(
        site = %site,
        key = %key,
        lhs = %a,
        rhs = %b,
        op = %op,
        saturated_to = %out,
        "projection accumulation overflowed rust_decimal's range -- SATURATING \
         (a value the fold cannot represent is one the gate must not trade on); \
         the gate's `try_*` read accessors surface this as a typed ProjectionOverflow"
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::*;
    use taji_brokerage::FillSource;

    fn held(instrument: Instrument, qty: Decimal) -> Position {
        Position {
            instrument,
            qty,
            basis: None,
            mark: None,
        }
    }
    use jiff::civil::date;
    use rust_decimal::Decimal;
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::{
        Exec, Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
        PositionIntentEffect, Side, Tif,
    };
    use uuid::Uuid;

    fn ev(id: i64, stream: &str, kind: EventKind) -> Event {
        Event {
            id: EventId(id),
            stream_id: stream.into(),
            ts: "2026-07-06T14:30:00Z".parse().unwrap(),
            committed_at: "2026-07-06T14:30:00Z".parse().unwrap(),
            kind,
        }
    }

    #[test]
    fn a_leg_is_spelled_by_its_intents_class() {
        let crypto = OrderKind::Order {
            instrument: Instrument::Crypto {
                pair: "BTC/USD".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        assert_eq!(
            leg_instrument(Some(&crypto), "BTC/USD"),
            Some(Instrument::Crypto {
                pair: "BTC/USD".into()
            })
        );
        let condor = OrderKind::Spread {
            legs: vec![Leg {
                instrument: Instrument::of_symbol("AAPL261218P00140000").unwrap(),
                side: Side::Buy,
                ratio: 1,
                effect: None,
            }],
            qty: Decimal::ONE,
            net: NetPrice::Debit(Decimal::ONE),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        assert_eq!(
            leg_instrument(Some(&condor), "AAPL261218C00150000"),
            Some(Instrument::Option {
                root: "AAPL".into(),
                expiry: date(2026, 12, 18),
                strike: Decimal::new(150, 0),
                right: OptionRight::Call,
            })
        );
        assert_eq!(leg_instrument(Some(&condor), "opt-uuid-1"), None);
    }

    /// A crypto buy books the units it received, net of the fee withheld in
    /// kind; selling those units nets to flat.
    #[test]
    fn a_fee_in_kind_folds_the_net() {
        let fill = |id: i64, side: &str, qty: &str, fee_in_kind: Option<&str>| {
            let mut kind = serde_json::json!({
                "kind": "LegFilled",
                "intent_id": Uuid::from_u128(id as u128),
                "broker": "first",
                "order_id": format!("o-{id}"),
                "instrument_id": "BTC/USD",
                "side": side,
                "price": "120000",
                "quantity": qty,
                "fee": null,
                "execution_id": format!("x-{id}"),
                "fill_source": "BrokerWire",
            });
            if let Some(f) = fee_in_kind {
                kind["fee_in_kind"] = serde_json::json!(f);
            }
            ev(id, "PA1", serde_json::from_value(kind).unwrap())
        };
        let btc = Instrument::Crypto {
            pair: "BTC/USD".into(),
        };
        let mut p = Projections::from_events(&[fill(1, "Buy", "0.001", Some("0.000002"))]);
        assert_eq!(p.position("PA1", &btc), Decimal::new(998000, 9));
        p.apply(&fill(2, "Sell", "0.000998", None));
        assert_eq!(p.position("PA1", &btc), Decimal::ZERO);
    }

    /// A composite member's fill names its leg; a plain order's names none.
    #[test]
    fn a_fill_of_a_leg_filled_names_its_leg() {
        let filled = |role, tranche| {
            ev(
                1,
                "5RH00000",
                EventKind::LegFilled {
                    intent_id: Uuid::from_u128(7),
                    broker: "sim".into(),
                    order_id: "o-tp".into(),
                    instrument_id: "AAPL".into(),
                    side: Side::Sell,
                    price: Decimal::new(10125, 2),
                    quantity: Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "x-1".into(),
                    fill_source: FillSource::BrokerWire,
                    role,
                    tranche,
                },
            )
        };
        use taji_brokerage::LegRole;
        let take = fill_of(None, &filled(Some(LegRole::Take), Some(1))).unwrap();
        assert_eq!(
            take.leg,
            Some(LegRef {
                role: LegRole::Take,
                tranche: Some(1)
            })
        );
        assert_eq!(
            (take.id, take.instrument.id(), take.at),
            (Uuid::from_u128(7), "AAPL".to_string(), 1_783_348_200)
        );
        assert_eq!(
            (take.order_id.as_deref(), take.execution_id.as_deref()),
            (Some("o-tp"), Some("x-1"))
        );
        assert_eq!(fill_of(None, &filled(None, None)).unwrap().leg, None);
        let cancel = EventKind::CancelRequested {
            intent_id: Uuid::from_u128(7),
            order_id: "o-tp".into(),
            broker: "sim".into(),
            reason: "test".into(),
        };
        assert_eq!(fill_of(None, &ev(2, "5RH00000", cancel)), None);
    }

    #[test]
    fn filled_short_leg_is_negative_one() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ev(
                1,
                "5RH00000",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            ),
            ev(
                2,
                "5RH00000",
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                    instrument_id: "XSP260706P09023000".into(),
                    side: Side::Sell,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e1".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        ];
        let p = Projections::from_events(&evs);
        let key = Instrument::of_symbol("XSP260706P09023000").unwrap();
        assert_eq!(
            p.expected_qty("5RH00000", &key),
            Decimal::new(-1, 0),
            "short leg = -1"
        );
        assert_eq!(
            p.open_orders("5RH00000"),
            vec![iid],
            "acked, no terminal = open"
        );
    }

    #[test]
    fn terminal_closes_the_open_order() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ev(
                1,
                "5RH00000",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            ),
            ev(
                2,
                "5RH00000",
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "o1".into(),
                    state: TerminalState::Canceled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
        ];
        let p = Projections::from_events(&evs);
        assert!(p.open_orders("5RH00000").is_empty());
    }

    /// Exercises the `position()` open-order-inclusion branch (leg-loop at
    /// the top of this file) for a 2-leg option intent: a fill on another
    /// contract, both declared legs untouched.
    /// The order is acked but never terminated, so it stays "open" and both
    /// legs' full target contribution (side * ratio * qty) is included on
    /// top of whatever's recorded in `filled` under the SAME key.
    #[test]
    fn position_includes_open_multi_leg_legs_with_correct_signed_qty() {
        let iid = taji_brokerage::ids::mint("intent");
        let expiry = date(2026, 7, 6);
        let short_put = Leg {
            instrument: Instrument::Option {
                root: "XSP".into(),
                expiry,
                strike: Decimal::new(480, 0),
                right: OptionRight::Put,
            },
            side: Side::Sell,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        let long_put = Leg {
            instrument: Instrument::Option {
                root: "XSP".into(),
                expiry,
                strike: Decimal::new(470, 0),
                right: OptionRight::Put,
            },
            side: Side::Buy,
            ratio: 2,
            effect: Some(PositionIntentEffect::Open),
        };
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "5RH00000".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![short_put.clone(), long_put.clone()],
                qty: Decimal::new(3, 0),
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        let evs = vec![
            ev(1, "5RH00000", EventKind::IntentReceived { intent }),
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
            // Partial fill (1 of 3 contracts) on a contract neither leg declares.
            ev(
                3,
                "5RH00000",
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                    instrument_id: "XSP260706P09004000".into(),
                    side: Side::Sell,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e1".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        ];
        let p = Projections::from_events(&evs);

        let short_key = short_put.instrument.clone();
        let long_key = long_put.instrument.clone();

        // The declared contracts: expected_qty sees nothing (the fill was on another
        // contract), position() adds the full open-leg target.
        assert_eq!(p.expected_qty("5RH00000", &short_key), Decimal::ZERO);
        assert_eq!(p.expected_qty("5RH00000", &long_key), Decimal::ZERO);
        assert_eq!(
            p.position("5RH00000", &short_key),
            Decimal::new(-3, 0),
            "short put: Sell, ratio=1, qty=3 -> -3 open target (partial fill was recorded under a different key)"
        );
        assert_eq!(
            p.position("5RH00000", &long_key),
            Decimal::new(6, 0),
            "long put: Buy, ratio=2, qty=3 -> +6 open target (fully unfilled leg)"
        );

        // The filled contract: expected_qty sees exactly the partial fill;
        // position() adds nothing, since no open leg declares that contract.
        let filled_key = Instrument::of_symbol("XSP260706P09004000").unwrap();
        assert_eq!(
            p.expected_qty("5RH00000", &filled_key),
            Decimal::new(-1, 0),
            "Sell, quantity=1 -> -1"
        );
        assert_eq!(
            p.position("5RH00000", &filled_key),
            Decimal::new(-1, 0),
            "no open-leg contribution under the real instrument_id key"
        );
    }

    /// Exercises `position_contracts()`: a Filled 4-contract XSP condor (held)
    /// plus a separate open (acked, not terminated) 2-contract XSP condor on
    /// the same account sum to 6; a different underlying and a different
    /// account both see 0.
    #[test]
    fn position_contracts_filled_plus_open() {
        let iid_filled = taji_brokerage::ids::mint("intent");
        let iid_open = taji_brokerage::ids::mint("intent");

        fn xsp_condor(iid: Uuid, qty: Decimal) -> OrderIntent {
            OrderIntent {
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
                            expiry: date(2026, 7, 6),
                            strike: Decimal::new(480, 0),
                            right: OptionRight::Put,
                        },
                        side: Side::Sell,
                        ratio: 1,
                        effect: Some(PositionIntentEffect::Open),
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

        let evs = vec![
            // Filled 4-contract condor -> held.
            ev(
                1,
                "5RH00000",
                EventKind::IntentReceived {
                    intent: xsp_condor(iid_filled, Decimal::new(4, 0)),
                },
            ),
            ev(
                2,
                "5RH00000",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid_filled,
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            ),
            ev(
                3,
                "5RH00000",
                EventKind::OrderTerminated {
                    intent_id: iid_filled,
                    order_id: "o1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
            // Acked, not terminated 2-contract condor -> open working.
            ev(
                4,
                "5RH00000",
                EventKind::IntentReceived {
                    intent: xsp_condor(iid_open, Decimal::new(2, 0)),
                },
            ),
            ev(
                5,
                "5RH00000",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid_open,
                    broker: "third".into(),
                    order_id: "o2".into(),
                },
            ),
        ];

        let p = Projections::from_events(&evs);

        assert_eq!(
            p.position_contracts("5RH00000", "XSP"),
            Decimal::new(6, 0),
            "4 filled-held + 2 open-working = 6"
        );
        assert_eq!(
            p.position_contracts("5RH00000", "SPX"),
            Decimal::ZERO,
            "different underlying not counted"
        );
        assert_eq!(
            p.position_contracts("OTHER_ACCT", "XSP"),
            Decimal::ZERO,
            "different account not counted"
        );
    }

    /// Regression: open (all Open) -> flatten (all Close) -> open, under ONE
    /// journal, keeps position_contracts honest. A flatten must
    /// subtract: adding gives a phantom 10 instead of 2.
    #[test]
    fn held_decrements_on_all_close_flatten() {
        let iid_open = taji_brokerage::ids::mint("intent");
        let iid_flat = taji_brokerage::ids::mint("intent");
        let iid_open2 = taji_brokerage::ids::mint("intent");

        fn xsp_condor_effect(iid: Uuid, qty: Decimal, effect: PositionIntentEffect) -> OrderIntent {
            OrderIntent {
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
                            expiry: date(2026, 7, 6),
                            strike: Decimal::new(480, 0),
                            right: OptionRight::Put,
                        },
                        side: Side::Sell,
                        ratio: 1,
                        effect: Some(effect),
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

        let evs = vec![
            // 4-contract all-Open condor, Filled -> held 4.
            ev(
                1,
                "5RH00000",
                EventKind::IntentReceived {
                    intent: xsp_condor_effect(
                        iid_open,
                        Decimal::new(4, 0),
                        PositionIntentEffect::Open,
                    ),
                },
            ),
            ev(
                2,
                "5RH00000",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid_open,
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            ),
            ev(
                3,
                "5RH00000",
                EventKind::OrderTerminated {
                    intent_id: iid_open,
                    order_id: "o1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
            // 4-contract all-Close flatten, Filled -> held back down to 0 (not 8).
            ev(
                4,
                "5RH00000",
                EventKind::IntentReceived {
                    intent: xsp_condor_effect(
                        iid_flat,
                        Decimal::new(4, 0),
                        PositionIntentEffect::Close,
                    ),
                },
            ),
            ev(
                5,
                "5RH00000",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid_flat,
                    broker: "third".into(),
                    order_id: "o2".into(),
                },
            ),
            ev(
                6,
                "5RH00000",
                EventKind::OrderTerminated {
                    intent_id: iid_flat,
                    order_id: "o2".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
            // 2-contract all-Open re-entry, Filled -> held 2.
            ev(
                7,
                "5RH00000",
                EventKind::IntentReceived {
                    intent: xsp_condor_effect(
                        iid_open2,
                        Decimal::new(2, 0),
                        PositionIntentEffect::Open,
                    ),
                },
            ),
            ev(
                8,
                "5RH00000",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid_open2,
                    broker: "third".into(),
                    order_id: "o3".into(),
                },
            ),
            ev(
                9,
                "5RH00000",
                EventKind::OrderTerminated {
                    intent_id: iid_open2,
                    order_id: "o3".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
        ];

        let p = Projections::from_events(&evs);
        assert_eq!(
            p.position_contracts("5RH00000", "XSP"),
            Decimal::new(2, 0),
            "open(4) -> flatten(4, all-Close) -> open(2) = 2, not a phantom 10 (old monotonic bug)"
        );
    }

    /// A `Future` intent's `LegFilled` folds to `Instrument::Future`
    /// (keyed on the contract) — the fold dispatches by the owning intent's
    /// `OrderKind`. A Sell of 2 MNQZ26 nets -2.
    #[test]
    fn future_fill_folds_to_future_key_with_signed_qty() {
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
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
                side: Side::Sell,
                qty: Decimal::new(2, 0),
                entry: Some(taji_brokerage::intent::Exec::Market),
                exits: vec![],
                tif: Tif::Ioc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let evs = vec![
            ev(1, "5RH00000", EventKind::IntentReceived { intent }),
            ev(
                2,
                "5RH00000",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "sim-ord-1".into(),
                },
            ),
            ev(
                3,
                "5RH00000",
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "sim-ord-1".into(),
                    instrument_id: "MNQZ26".into(),
                    side: Side::Sell,
                    price: Decimal::new(2100000, 2),
                    quantity: Decimal::new(2, 0),
                    fee: Some(Decimal::new(104, 2)),
                    fee_in_kind: None,
                    execution_id: "e-fut".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        ];
        let p = Projections::from_events(&evs);
        let fut_key = Instrument::Future {
            root: "MNQ".into(),
            year: 2026,
            month: 12,
        };
        assert_eq!(
            p.expected_qty("5RH00000", &fut_key),
            Decimal::new(-2, 0),
            "Sell 2 futures contracts nets -2 on the Future key"
        );
        assert_eq!(
            p.position("5RH00000", &fut_key),
            Decimal::new(-2, 0),
            "no open-leg multi-leg contribution for a single-leg future"
        );
        // The fill must NOT have leaked onto an Equity key.
        let equity_key = Instrument::Equity {
            symbol: "MNQZ26".into(),
        };
        assert_eq!(p.expected_qty("5RH00000", &equity_key), Decimal::ZERO);
    }

    /// `positions(account)` enumerates EXACTLY the nonzero net filled
    /// keys, scoped to the account. A key whose fills net to zero (buy then
    /// sell) is EXCLUDED; a nonzero key on another account is not seen. This is
    /// the over-sell truth a restarted seat flattens against.
    #[test]
    fn positions_enumerates_only_nonzero_nets_scoped_to_account() {
        // Helper: an equity IntentReceived + Acked + LegFilled for `symbol` on
        // `stream`, so the fill folds under `Instrument::Equity { symbol }`.
        fn equity_leg(id: i64, stream: &str, symbol: &str, side: Side, qty: Decimal) -> Vec<Event> {
            let iid = taji_brokerage::ids::mint("intent");
            let intent = OrderIntent {
                hedge_ref: None,
                intent_id: iid,
                account: stream.into(),
                source: OrderSource::Seat("alpha".into()),
                ref_price: Decimal::new(500, 0),
                ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
                kind: OrderKind::Order {
                    instrument: Instrument::Equity {
                        symbol: symbol.into(),
                    },
                    side,
                    qty,
                    entry: Some(Exec::Moc),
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
                ev(id, stream, EventKind::IntentReceived { intent }),
                ev(
                    id + 1,
                    stream,
                    EventKind::OrderAcked {
                        native_id: None,
                        intent_id: iid,
                        broker: "sim".into(),
                        order_id: format!("o{id}"),
                    },
                ),
                ev(
                    id + 2,
                    stream,
                    EventKind::LegFilled {
                        intent_id: iid,
                        broker: "sim".into(),
                        order_id: format!("o{id}"),
                        instrument_id: symbol.into(),
                        side,
                        price: Decimal::new(50000, 2),
                        quantity: qty,
                        fee: None,
                        fee_in_kind: None,
                        execution_id: format!("e{id}"),
                        fill_source: FillSource::BrokerWire,
                        role: None,
                        tranche: None,
                    },
                ),
            ]
        }

        let mut evs = Vec::new();
        // Account A: QQQ net +10 (held); SPY buy 5 then sell 5 -> net 0 (excluded).
        evs.extend(equity_leg(1, "A", "QQQ", Side::Buy, Decimal::new(10, 0)));
        evs.extend(equity_leg(10, "A", "SPY", Side::Buy, Decimal::new(5, 0)));
        evs.extend(equity_leg(20, "A", "SPY", Side::Sell, Decimal::new(5, 0)));
        // Account B: IWM net +3 (different account, not seen from A).
        evs.extend(equity_leg(30, "B", "IWM", Side::Buy, Decimal::new(3, 0)));

        let p = Projections::from_events(&evs);

        assert_eq!(
            p.positions("A"),
            vec![held(
                Instrument::Equity {
                    symbol: "QQQ".into()
                },
                Decimal::new(10, 0),
            )],
            "only QQQ (+10) is nonzero on A; SPY netted flat and is excluded"
        );
        assert_eq!(
            p.positions("B"),
            vec![held(
                Instrument::Equity {
                    symbol: "IWM".into()
                },
                Decimal::new(3, 0),
            )],
            "B holds only IWM (+3)"
        );
        assert!(
            p.positions("NOBODY").is_empty(),
            "an account with no filled positions enumerates empty"
        );
    }

    /// Build a 4-lot XSP condor entry (single short-put leg, filled at
    /// `opt-480P`) through IntentReceived -> Ack -> LegFilled -> Filled terminal
    /// on `stream`: held = 4, filled net = -4.
    fn xsp_entry_filled(stream: &str) -> Vec<Event> {
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: stream.into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![Leg {
                    instrument: Instrument::Option {
                        root: "XSP".into(),
                        expiry: date(2026, 7, 6),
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
            ev(1, stream, EventKind::IntentReceived { intent }),
            ev(
                2,
                stream,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            ),
            ev(
                3,
                stream,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                    instrument_id: "XSP260706P09004000".into(),
                    side: Side::Sell,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::new(4, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e1".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            ev(
                4,
                stream,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "o1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
        ]
    }

    fn combo_settlement(stream: &str, held_release: Decimal, leg_delta: Decimal) -> Event {
        ev(
            5,
            stream,
            EventKind::PositionAdjusted {
                source: TerminalSource::Settlement,
                reason: "XSP 2026-07-06 settled".into(),
                adjustment_id: "expiry:XSP:2026-07-06:0".into(),
                body: AdjustmentBody::ComboSettlement {
                    underlying: "XSP".into(),
                    settlement_date: date(2026, 7, 6),
                    held_release,
                    legs: vec![SettledLeg {
                        instrument_id: "XSP260706P09004000".into(),
                        instrument: Instrument::of_symbol("XSP260706P09004000").unwrap(),
                        quantity_delta: leg_delta,
                    }],
                },
            },
        )
    }

    /// A Settlement `ComboSettlement` touches the `filled` net store AND
    /// the gross `held` store in ONE event application. `held` folds by the event's `stream_id`, byte-equal by
    /// construction to the entry's account key.
    #[test]
    fn combo_settlement_folds_filled_and_held_in_one_application() {
        let acct = "5RH00000";
        // Pre-settlement projection: held 4, filled net -4 (nonzero position).
        let pre = Projections::from_events(&xsp_entry_filled(acct));
        assert_eq!(pre.position_contracts(acct, "XSP"), Decimal::new(4, 0));
        let leg = Instrument::of_symbol("XSP260706P09004000").unwrap();
        assert_eq!(pre.expected_qty(acct, &leg), Decimal::new(-4, 0));

        // Apply EXACTLY ONE more event (the ComboSettlement): held_release 4
        // (release-to-zero) and a +4 leg delta offsetting the -4 net.
        let mut both = xsp_entry_filled(acct);
        both.push(combo_settlement(
            acct,
            Decimal::new(4, 0),
            Decimal::new(4, 0),
        ));
        let post = Projections::from_events(&both);
        // BOTH stores moved in that single application:
        assert_eq!(
            post.position_contracts(acct, "XSP"),
            Decimal::ZERO,
            "held released to zero"
        );
        assert_eq!(
            post.expected_qty(acct, &leg),
            Decimal::ZERO,
            "leg filled net offset to zero"
        );
        assert!(
            post.positions(acct).is_empty(),
            "no nonzero positions remain after settlement"
        );

        // Keying is by `stream_id`: a ComboSettlement on the WRONG
        // stream leaves the entry account's `held` untouched (proving the fold
        // never leaks the release onto a foreign account, and that the correct
        // convergence above depended on stream_id == the intent's account).
        let mut wrong = xsp_entry_filled(acct);
        wrong.push(combo_settlement(
            "9OTHER0000",
            Decimal::new(4, 0),
            Decimal::new(4, 0),
        ));
        let post_wrong = Projections::from_events(&wrong);
        assert_eq!(
            post_wrong.position_contracts(acct, "XSP"),
            Decimal::new(4, 0),
            "a wrong-stream settlement does NOT release the entry account's held"
        );
    }

    /// Floor: `held_release` larger than the standing `held` floors at 0,
    /// never negative (the all-Close decrement precedent).
    #[test]
    fn combo_settlement_held_release_floors_at_zero() {
        let acct = "5RH00000";
        let mut evs = xsp_entry_filled(acct); // held 4
        evs.push(combo_settlement(
            acct,
            Decimal::new(9, 0),
            Decimal::new(4, 0),
        ));
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.position_contracts(acct, "XSP"),
            Decimal::ZERO,
            "held floors at 0, not -5"
        );
    }

    /// A HumanReported `LegOffset` touches the `filled` store ONLY
    /// -- never `held` (per-provenance contract).
    #[test]
    fn leg_offset_folds_filled_only_never_held() {
        let acct = "5RH00000";
        let mut evs = xsp_entry_filled(acct); // held 4, filled -4
        evs.push(ev(
            5,
            acct,
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "external flatten".into(),
                adjustment_id: "adopt:opt-480P:0".into(),
                body: AdjustmentBody::LegOffset {
                    instrument_id: "XSP260706P09004000".into(),
                    instrument: Instrument::of_symbol("XSP260706P09004000").unwrap(),
                    quantity_delta: Decimal::new(4, 0),
                },
            },
        ));
        let p = Projections::from_events(&evs);
        // filled converged to zero...
        assert_eq!(
            p.expected_qty(acct, &Instrument::of_symbol("XSP260706P09004000").unwrap()),
            Decimal::ZERO,
            "LegOffset converges the filled net"
        );
        // ...but `held` is UNTOUCHED by a LegOffset (still 4).
        assert_eq!(
            p.position_contracts(acct, "XSP"),
            Decimal::new(4, 0),
            "LegOffset NEVER touches held (per-provenance contract)"
        );
    }

    /// A leg id attributed under TWO underlyings
    /// makes `close_capacity` SIGNAL a contradiction (`Err`), never silently pick
    /// a side and never panic (the former bare `assert!` unwound the actor mailbox
    /// to a silent zombie node). Two intents on DIFFERENT underlyings whose fills
    /// land on the SAME instrument_id is projection-corruption; sizing a close cap
    /// from either pick would be silently wrong on a live book.
    #[test]
    fn close_capacity_double_attribution_signals_contradiction() {
        fn condor_on(underlying: &str, id0: i64, order_id: &str) -> Vec<Event> {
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
                            root: underlying.into(),
                            expiry: date(2026, 7, 6),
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
            };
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
                // The SAME instrument_id under both intents' fills.
                ev(
                    id0 + 2,
                    "5RH00000",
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
                        execution_id: format!("e-{id0}"),
                        fill_source: FillSource::BrokerWire,
                        role: None,
                        tranche: None,
                    },
                ),
            ]
        }
        let mut evs = condor_on("XSP", 1, "o1");
        evs.extend(condor_on("SPX", 10, "o2"));
        let p = Projections::from_events(&evs);
        // SIGNALS the contradiction (Err) rather than panicking or picking a side.
        let err = p
            .close_capacity("5RH00000", "XSP")
            .expect_err("a doubly-attributed leg must signal a contradiction, not return a cap");
        assert_eq!(
            err,
            AttributionContradiction {
                account: "5RH00000".into(),
                leg: "XSP260706P09019000".into(),
                // BTreeSet-sourced, so sorted regardless of fold order.
                underlyings: vec!["SPX".into(), "XSP".into()],
            }
        );
    }

    /// Generative equivalence of the shared `is_all_close` predicate
    /// against its definition -- for every effect combination over 0..=3 legs,
    /// `is_all_close` == (non-empty AND every leg Close); non-option kinds are
    /// never all-close. The `held` fold calls this SAME function, so the gate
    /// and the fold cannot drift.
    #[test]
    fn is_all_close_generative_equivalence() {
        fn combo_with_effects(effects: &[PositionIntentEffect]) -> OrderKind {
            OrderKind::Spread {
                legs: effects
                    .iter()
                    .enumerate()
                    .map(|(i, e)| Leg {
                        instrument: Instrument::Option {
                            root: "XSP".into(),
                            expiry: date(2026, 7, 6),
                            strike: Decimal::new(480 + i as i64, 0),
                            right: OptionRight::Put,
                        },
                        side: Side::Sell,
                        ratio: 1,
                        effect: Some(*e),
                    })
                    .collect(),
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            }
        }
        use PositionIntentEffect::{Close, Open};
        // All effect vectors of length 0..=3.
        for n in 0..=3usize {
            for bits in 0..(1u32 << n) {
                let effects: Vec<PositionIntentEffect> = (0..n)
                    .map(|i| if bits & (1 << i) != 0 { Close } else { Open })
                    .collect();
                let kind = combo_with_effects(&effects);
                let expect = !effects.is_empty() && effects.iter().all(|e| *e == Close);
                assert_eq!(
                    is_all_close(&kind),
                    expect,
                    "effects {effects:?}: predicate must equal (non-empty && all Close)"
                );
            }
        }
        // Non-option kinds: never all-close (no per-leg effect data).
        let fut = OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: Some(taji_brokerage::intent::Exec::Market),
            exits: vec![],
            tif: Tif::Ioc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        assert!(!is_all_close(&fut));
        let eq = OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "QQQ".into(),
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: Some(Exec::Moc),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        assert!(!is_all_close(&eq));
    }

    // ── source-scoped positions + open_sells ──────────────

    /// An equity `IntentReceived` + `OrderAcked` + `LegFilled` for `symbol` under
    /// `source` on `stream` (base id `id`), so the fill folds under
    /// `Instrument::Equity { symbol }` AND attributes to `source_key(source)`.
    fn equity_fill_src(
        id: i64,
        stream: &str,
        source: OrderSource,
        symbol: &str,
        side: Side,
        qty: Decimal,
    ) -> Vec<Event> {
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: stream.into(),
            source,
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.into(),
                },
                side,
                qty,
                entry: Some(Exec::Moc),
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
            ev(id, stream, EventKind::IntentReceived { intent }),
            ev(
                id + 1,
                stream,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: format!("o{id}"),
                },
            ),
            ev(
                id + 2,
                stream,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: format!("o{id}"),
                    instrument_id: symbol.into(),
                    side,
                    price: Decimal::new(50000, 2),
                    quantity: qty,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: format!("e{id}"),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        ]
    }

    /// A SOURCE-LESS `LegOffset` convergence patch on the equity `symbol` (the
    /// external-flatten shape the source-less rule governs).
    fn leg_offset_equity(
        id: i64,
        stream: &str,
        symbol: &str,
        delta: Decimal,
        adj_id: &str,
    ) -> Event {
        ev(
            id,
            stream,
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "external convergence patch".into(),
                adjustment_id: adj_id.into(),
                body: AdjustmentBody::LegOffset {
                    instrument_id: symbol.into(),
                    instrument: Instrument::Equity {
                        symbol: symbol.into(),
                    },
                    quantity_delta: delta,
                },
            },
        )
    }

    /// On a single-source (dedicated) account,
    /// `positions_by_source(acct, "seat:alpha") == positions(acct)`
    /// element-for-element -- the byte-identity regression.
    #[test]
    fn positions_by_source_byte_identical_to_positions_on_dedicated_account() {
        let mut evs = Vec::new();
        // Single-source account: QQQ +10 (held); SPY buy 5 then sell 5 -> net 0.
        let alpha = || OrderSource::Seat("alpha".into());
        evs.extend(equity_fill_src(
            1,
            "A",
            alpha(),
            "QQQ",
            Side::Buy,
            Decimal::new(10, 0),
        ));
        evs.extend(equity_fill_src(
            10,
            "A",
            alpha(),
            "SPY",
            Side::Buy,
            Decimal::new(5, 0),
        ));
        evs.extend(equity_fill_src(
            20,
            "A",
            alpha(),
            "SPY",
            Side::Sell,
            Decimal::new(5, 0),
        ));
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.positions_by_source("A", "seat:alpha"),
            p.positions("A"),
            "on a single-source account, positions_by_source == positions"
        );
        assert_eq!(
            p.positions_by_source("A", "seat:alpha"),
            vec![held(
                Instrument::Equity {
                    symbol: "QQQ".into()
                },
                Decimal::new(10, 0),
            )],
            "only QQQ (+10) is nonzero; the flat SPY key is excluded"
        );
        // A source that never traded on the account enumerates empty (no Err).
        assert!(p.positions_by_source("A", "eod_flatten").is_empty());
    }

    /// On a two-source account (distinct keys), each source sees ONLY
    /// its own nonzero longs; the aggregate sees both.
    #[test]
    fn positions_by_source_two_source_exclusion() {
        let mut evs = Vec::new();
        evs.extend(equity_fill_src(
            1,
            "A",
            OrderSource::Seat("alpha".into()),
            "QQQ",
            Side::Buy,
            Decimal::new(10, 0),
        ));
        evs.extend(equity_fill_src(
            10,
            "A",
            OrderSource::EodFlatten,
            "IWM",
            Side::Buy,
            Decimal::new(3, 0),
        ));
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.positions_by_source("A", "seat:alpha"),
            vec![held(
                Instrument::Equity {
                    symbol: "QQQ".into()
                },
                Decimal::new(10, 0),
            )],
            "seat:alpha sees only its QQQ long"
        );
        assert_eq!(
            p.positions_by_source("A", "eod_flatten"),
            vec![held(
                Instrument::Equity {
                    symbol: "IWM".into()
                },
                Decimal::new(3, 0),
            )],
            "eod_flatten sees only its IWM long"
        );
        assert_eq!(
            p.positions("A").len(),
            2,
            "aggregate sees both (byte-unchanged)"
        );
    }

    // The ownership record ------------------------------------------

    // What a seat is SERVED ------------------------------------------

    /// The raw material of a resting-order record: the intent behind a resting order, reproduced
    /// rather than re-derived. A restarting seat pairs on these fields, so a
    /// projection that dropped `ref_price`/`ref_price_asof` would leave it with an
    /// id and nothing to compare.
    #[test]
    fn an_intent_record_reproduces_the_intents_own_price_and_kind() {
        let evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 5),
            false,
            None,
        );
        let p = Projections::from_events(&evs);
        let id = p.open_orders("A")[0];
        let rec = p
            .intent_record(&id)
            .expect("the intent that opened it is on file");
        assert_eq!(rec.account, "A");
        assert_eq!(rec.source, OrderSource::Seat("alpha".into()));
        assert_eq!(rec.kind, equity_kind("QQQ", Side::Buy, 5));
        assert_eq!(
            rec.ref_price,
            Decimal::new(500, 0),
            "the intent's own, not a fill price"
        );
        assert!(
            p.intent_record(&taji_brokerage::ids::mint("intent"))
                .is_none(),
            "an id no `IntentReceived` names has no record, and is not invented"
        );
    }

    /// A `Seat`-sourced equity order with every stage under caller control:
    /// `IntentReceived` (the CLAIM) -> `OrderAcked` -> optional `LegFilled` ->
    /// optional `OrderTerminated`. `equity_fill_src` above never terminates, which
    /// is exactly the state these tests need to be able to leave AND to leave
    /// behind: an un-terminated intent holds a claim open.
    /// A `Seat`-sourced order with every stage under caller control:
    /// `IntentReceived` (the CLAIM) -> `OrderAcked` -> optional `LegFilled` ->
    /// optional `OrderTerminated`. `equity_fill_src` above never terminates, which
    /// is the state these tests must be able to leave behind AND to leave: an
    /// un-terminated intent holds a claim open.
    fn seat_order(
        id: i64,
        stream: &str,
        seat: &str,
        kind: OrderKind,
        fill: bool,
        terminal: Option<TerminalState>,
    ) -> Vec<Event> {
        let (side, qty) = match &kind {
            OrderKind::Order {
                side, qty, exits, ..
            } if exits.is_empty() => (*side, *qty),
            other => panic!("this fixture builds single-instrument orders, not {other:?}"),
        };
        let instrument_id = underlying_key(&kind);
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: stream.into(),
            source: OrderSource::Seat(seat.into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind,
        };
        let mut evs = vec![
            ev(id, stream, EventKind::IntentReceived { intent }),
            ev(
                id + 1,
                stream,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: format!("o{id}"),
                },
            ),
        ];
        if fill {
            evs.push(ev(
                id + 2,
                stream,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: format!("o{id}"),
                    instrument_id: instrument_id.clone(),
                    side,
                    price: Decimal::new(50000, 2),
                    quantity: qty,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: format!("e{id}"),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ));
        }
        if let Some(state) = terminal {
            evs.push(ev(
                id + 3,
                stream,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: format!("o{id}"),
                    state,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ));
        }
        evs
    }

    /// A single-contract futures `OrderKind` -- the one that
    /// folds under `Instrument::Future` rather than `Equity`.
    fn future_kind(contract: &str, side: Side, qty: i64) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::of_symbol(contract).unwrap(),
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
        }
    }

    /// An `IntentReceived` a `Seat` source puts on an unclaimed key CLAIMS it;
    /// no other source ever does; and the first claim wins.
    #[test]
    fn only_a_seat_claims_and_the_first_claim_wins() {
        // A human buy and an eod_flatten sell on two instruments: no claim either way.
        let mut evs = equity_fill_src(
            1,
            "A",
            OrderSource::Human,
            "SPY",
            Side::Buy,
            Decimal::new(9, 0),
        );
        evs.extend(equity_fill_src(
            10,
            "A",
            OrderSource::EodFlatten,
            "IWM",
            Side::Sell,
            Decimal::ONE,
        ));
        // alpha claims QQQ; a LATER beta intent on the same key does not steal it
        // (the ownership gate refuses that intent before this append; the fold records).
        evs.extend(seat_order(
            20,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 5),
            true,
            None,
        ));
        evs.extend(seat_order(
            30,
            "A",
            "beta",
            equity_kind("QQQ", Side::Buy, 1),
            true,
            None,
        ));
        let p = Projections::from_events(&evs);
        assert_eq!(p.owner_of("A", "QQQ"), Some("seat:alpha"));
        assert_eq!(p.owner_of("A", "SPY"), None, "a human open claims nothing");
        assert_eq!(p.owner_of("A", "IWM"), None, "eod_flatten claims nothing");
        assert_eq!(p.owner_of("B", "QQQ"), None, "claims are account-scoped");
    }

    /// A human REDUCES a seat's position from outside
    /// stadium. The source-less delta attributes to the OWNER (not to a counted
    /// sole nonzero source), ownership persists, and the seat's served book is the
    /// reduced AGGREGATE net.
    #[test]
    fn an_owned_reduce_attributes_to_the_owner_and_ownership_persists() {
        let mut evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 100),
            true,
            Some(TerminalState::Filled),
        );
        evs.push(leg_offset_equity(
            50,
            "A",
            "QQQ",
            Decimal::new(-40, 0),
            "adopt:QQQ:0",
        ));
        let p = Projections::from_events(&evs);
        let qqq = Instrument::Equity {
            symbol: "QQQ".into(),
        };
        assert_eq!(
            p.expected_qty("A", &qqq),
            Decimal::new(60, 0),
            "aggregate reduced"
        );
        assert_eq!(
            p.positions_by_source("A", "seat:alpha"),
            vec![held(qqq.clone(), Decimal::new(60, 0))],
            "the delta landed on the OWNER's by-source slot"
        );
        assert_eq!(p.owner_of("A", "QQQ"), Some("seat:alpha"), "still owned");
        assert_eq!(
            p.owned_positions("A", "seat:alpha"),
            vec![held(qqq, Decimal::new(60, 0))],
            "the served book is the aggregate net on the owned key"
        );
        assert!(p.unowned_positions("A").is_empty());
    }

    /// A human FLATTENS the owner's position -> the claim is
    /// released (net zero, nothing un-terminated), and the follow-on adjustment on
    /// the now-UNOWNED key is unattributed -- the aggregate still moves, the
    /// by-source dimension does not, and nothing is poisoned.
    #[test]
    fn an_owned_flatten_releases_and_a_post_release_adjustment_is_unattributed() {
        let mut evs = seat_order(
            1,
            "A",
            "beta",
            future_kind("MNQZ26", Side::Buy, 2),
            true,
            Some(TerminalState::Filled),
        );
        evs.push(ev(
            50,
            "A",
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "human flattened outside stadium".into(),
                adjustment_id: "adopt:MNQZ26:0".into(),
                body: AdjustmentBody::LegOffset {
                    instrument_id: "MNQZ26".into(),
                    instrument: Instrument::Future {
                        root: "MNQ".into(),
                        year: 2026,
                        month: 12,
                    },
                    quantity_delta: Decimal::new(-2, 0),
                },
            },
        ));
        let flat = Projections::from_events(&evs);
        assert_eq!(
            flat.owner_of("A", "MNQZ26"),
            None,
            "release at zero with nothing working"
        );
        assert!(flat.positions_by_source("A", "seat:beta").is_empty());
        assert!(flat.owned_positions("A", "seat:beta").is_empty());

        // The human then adjusts AGAIN on the released key. It is unowned, so
        // the by-source dimension does not move -- and beta can never claim it back
        // while it is non-zero (the ownership guardrail), which is the intended lockout.
        evs.push(ev(
            60,
            "A",
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "human re-opened outside stadium".into(),
                adjustment_id: "humanadjust:MNQZ26:1".into(),
                body: AdjustmentBody::LegOffset {
                    instrument_id: "MNQZ26".into(),
                    instrument: Instrument::Future {
                        root: "MNQ".into(),
                        year: 2026,
                        month: 12,
                    },
                    quantity_delta: Decimal::new(3, 0),
                },
            },
        ));
        let after = Projections::from_events(&evs);
        let mnq = Instrument::Future {
            root: "MNQ".into(),
            year: 2026,
            month: 12,
        };
        assert_eq!(
            after.expected_qty("A", &mnq),
            Decimal::new(3, 0),
            "aggregate moved"
        );
        assert!(
            after.positions_by_source("A", "seat:beta").is_empty(),
            "an unowned delta attributes to nobody (fail-closed, never poisoned)"
        );
        assert_eq!(after.owner_of("A", "MNQZ26"), None);
        assert_eq!(
            after.unowned_positions("A"),
            vec![held(mnq, Decimal::new(3, 0))],
            "E5/E6 material: a non-zero position nobody opened"
        );
    }

    /// A claim granted, then the order REJECTED or CANCELLED before any
    /// fill, releases automatically -- through `OrderTerminated` and through the
    /// `IntentRejected` that a halt latching inside the commit window produces.
    #[test]
    fn a_claim_released_on_a_terminal_with_no_fills() {
        for state in [TerminalState::Rejected, TerminalState::Canceled] {
            let evs = seat_order(
                1,
                "A",
                "alpha",
                equity_kind("QQQ", Side::Buy, 5),
                false,
                Some(state),
            );
            let p = Projections::from_events(&evs);
            assert_eq!(
                p.owner_of("A", "QQQ"),
                None,
                "{state:?} with no fills releases"
            );
        }
        // The post-commit `IntentRejected` path (pre-dispatch halt re-check): no order
        // exists, so the claim must not outlive it.
        let mut evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 5),
            false,
            None,
        );
        let EventKind::IntentReceived { intent } = &evs[0].kind else {
            unreachable!("fixture builds IntentReceived first")
        };
        let iid = intent.intent_id;
        assert_eq!(
            Projections::from_events(&evs).owner_of("A", "QQQ"),
            Some("seat:alpha"),
            "the claim stands while the intent is live"
        );
        evs.push(ev(
            9,
            "A",
            EventKind::IntentRejected {
                intent_id: iid,
                reason: crate::gate::RejectReason::Halted {
                    scope: crate::halt::HaltScope::Source("seat:alpha".into()),
                    taxonomy: crate::halt::HaltTaxonomy::HumanFlatten,
                },
            },
        ));
        assert_eq!(
            Projections::from_events(&evs).owner_of("A", "QQQ"),
            None,
            "an IntentRejected is terminal -- no order exists, so no claim may persist"
        );
    }

    /// The release condition's second half: a claim is NOT released while an
    /// un-terminated intent still names the key, even at a flat net. Committed-but-
    /// unacked counts -- releasing inside that window would hand the position the
    /// in-flight order is about to open back to nobody.
    #[test]
    fn a_flat_key_with_a_working_or_unacked_intent_keeps_its_claim() {
        // Acked, unfilled, un-terminated: flat, still claimed.
        let working = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 5),
            false,
            None,
        );
        let p = Projections::from_events(&working);
        assert!(p.positions("A").is_empty(), "nothing filled");
        assert_eq!(p.owner_of("A", "QQQ"), Some("seat:alpha"));

        // RECEIVED but never acked, with a net that moves to zero under it: the
        // `open` set cannot see this intent; `live_intents` can.
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "A".into(),
            source: OrderSource::Seat("alpha".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "QQQ".into(),
                },
                side: Side::Buy,
                qty: Decimal::new(5, 0),
                entry: Some(Exec::Moc),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let evs = vec![
            ev(1, "A", EventKind::IntentReceived { intent }),
            leg_offset_equity(2, "A", "QQQ", Decimal::new(3, 0), "adj:QQQ:up"),
            leg_offset_equity(3, "A", "QQQ", Decimal::new(-3, 0), "adj:QQQ:down"),
        ];
        let p = Projections::from_events(&evs);
        assert!(p.positions("A").is_empty(), "back to flat");
        assert_eq!(
            p.owner_of("A", "QQQ"),
            Some("seat:alpha"),
            "the committed-but-unacked intent holds the claim open"
        );
    }

    /// A source-less delta on a key NO seat claimed is
    /// unattributed and poisons nothing. Every by-source read on the account still answers.
    #[test]
    fn an_unclaimed_key_takes_a_source_less_delta_without_poisoning_the_account() {
        let mut evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 5),
            true,
            Some(TerminalState::Filled),
        );
        // ZZZ was never claimed by anybody -- the zero-source arm.
        evs.push(leg_offset_equity(
            90,
            "A",
            "ZZZ",
            Decimal::new(-1, 0),
            "adj-orphan",
        ));
        let p = Projections::from_events(&evs);
        let qqq = Instrument::Equity {
            symbol: "QQQ".into(),
        };
        let zzz = Instrument::Equity {
            symbol: "ZZZ".into(),
        };
        assert_eq!(
            p.expected_qty("A", &zzz),
            Decimal::new(-1, 0),
            "aggregate moved"
        );
        assert_eq!(
            p.positions_by_source("A", "seat:alpha"),
            vec![held(qqq.clone(), Decimal::new(5, 0))],
            "alpha's own book is untouched -- and readable, not an Err"
        );
        assert_eq!(
            p.owned_positions("A", "seat:alpha"),
            vec![held(qqq, Decimal::new(5, 0))]
        );
        assert_eq!(
            p.unowned_positions("A"),
            vec![held(zzz, Decimal::new(-1, 0))]
        );
    }

    /// TWO sources with a nonzero net on the same key --
    /// the account-wide poisoning arm. With an owner on file the delta
    /// simply attributes to the owner, and the other source's slice is untouched.
    #[test]
    fn a_second_source_on_the_owners_key_attributes_to_the_owner() {
        let mut evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 100),
            true,
            Some(TerminalState::Filled),
        );
        // An emergency flatten (not a Seat source: it claims nothing).
        evs.extend(equity_fill_src(
            20,
            "A",
            OrderSource::EodFlatten,
            "QQQ",
            Side::Sell,
            Decimal::new(60, 0),
        ));
        evs.push(leg_offset_equity(
            50,
            "A",
            "QQQ",
            Decimal::new(-40, 0),
            "adopt:QQQ:1",
        ));
        let p = Projections::from_events(&evs);
        let qqq = Instrument::Equity {
            symbol: "QQQ".into(),
        };
        assert_eq!(
            p.expected_qty("A", &qqq),
            Decimal::ZERO,
            "aggregate 100-60-40 = 0"
        );
        assert_eq!(
            p.positions_by_source("A", "seat:alpha"),
            vec![held(qqq.clone(), Decimal::new(60, 0))],
            "the source-less delta attributed to the OWNER"
        );
        assert_eq!(
            p.positions_by_source("A", "eod_flatten"),
            vec![held(qqq, Decimal::new(-60, 0))],
            "the flatten source keeps its own slice"
        );
        assert_eq!(
            p.owner_of("A", "QQQ"),
            Some("seat:alpha"),
            "the eod_flatten order is still un-terminated, so the claim stands"
        );
    }

    /// A `ComboSettlement` leg delta is a
    /// SOURCE-LESS write to `filled` and attributes through the OWNER of the settled leg's
    /// CONTRACT, which is the key its intent claimed.
    #[test]
    fn a_settlement_leg_attributes_through_the_contracts_owner() {
        fn opt_fill(id: i64, stream: &str, source: OrderSource, leg_id: &str) -> Vec<Event> {
            let iid = taji_brokerage::ids::mint("intent");
            let intent = OrderIntent {
                hedge_ref: None,
                intent_id: iid,
                account: stream.into(),
                source,
                ref_price: Decimal::new(500, 0),
                ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
                kind: OrderKind::Spread {
                    legs: vec![Leg {
                        instrument: Instrument::Option {
                            root: "XSP".into(),
                            expiry: date(2026, 7, 6),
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
            };
            vec![
                ev(id, stream, EventKind::IntentReceived { intent }),
                ev(
                    id + 1,
                    stream,
                    EventKind::OrderAcked {
                        native_id: None,
                        intent_id: iid,
                        broker: "third".into(),
                        order_id: format!("o{id}"),
                    },
                ),
                ev(
                    id + 2,
                    stream,
                    EventKind::LegFilled {
                        intent_id: iid,
                        broker: "third".into(),
                        order_id: format!("o{id}"),
                        instrument_id: leg_id.into(),
                        side: Side::Sell,
                        price: Decimal::new(20, 2),
                        quantity: Decimal::ONE,
                        fee: None,
                        fee_in_kind: None,
                        execution_id: format!("e{id}"),
                        fill_source: FillSource::BrokerWire,
                        role: None,
                        tranche: None,
                    },
                ),
            ]
        }
        fn settlement_leg(id: i64, stream: &str, leg_id: &str, delta: Decimal) -> Event {
            ev(
                id,
                stream,
                EventKind::PositionAdjusted {
                    source: TerminalSource::Settlement,
                    reason: "XSP settled".into(),
                    adjustment_id: "expiry:XSP:2026-07-06:0".into(),
                    body: AdjustmentBody::ComboSettlement {
                        underlying: "XSP".into(),
                        settlement_date: date(2026, 7, 6),
                        held_release: Decimal::ZERO,
                        legs: vec![SettledLeg {
                            instrument_id: leg_id.into(),
                            instrument: Instrument::of_symbol(leg_id).unwrap(),
                            quantity_delta: delta,
                        }],
                    },
                },
            )
        }

        // The claim is on the CONTRACT, never on the broker leg id.
        let single = opt_fill(
            1,
            "A",
            OrderSource::Seat("demo".into()),
            "XSP260706P09004000",
        );
        let claimed = Projections::from_events(&single);
        assert_eq!(
            claimed.owner_of("A", "XSP:2026-07-06:P:480"),
            Some("seat:demo")
        );
        assert_eq!(
            claimed.owner_of("A", "XSP"),
            None,
            "the bare underlying is a CAP key, not a claim key"
        );
        assert_eq!(
            claimed.owner_of("A", "XSP260706P09004000"),
            None,
            "a leg id is not a claim key"
        );
        assert_eq!(
            claimed.owned_positions("A", "seat:demo"),
            vec![held(
                Instrument::of_symbol("XSP260706P09004000").unwrap(),
                Decimal::NEGATIVE_ONE
            )],
            "the leg resolves to its contract's claim, so the leg net is served"
        );

        // Settlement of the short leg attributes to the underlying's owner.
        let mut evs = single;
        evs.push(settlement_leg(50, "A", "XSP260706P09004000", Decimal::ONE));
        let ps = Projections::from_events(&evs);
        assert!(
            ps.positions_by_source("A", "seat:demo").is_empty(),
            "the settlement offset attributed to the owner and converged its net"
        );

        // Two sources on the SAME leg -- the contradiction arm. The
        // owner takes the settlement delta; nothing is poisoned.
        let mut two = opt_fill(
            1,
            "A",
            OrderSource::Seat("demo".into()),
            "XSP260706P09004000",
        );
        two.extend(opt_fill(
            10,
            "A",
            OrderSource::EodFlatten,
            "XSP260706P09004000",
        ));
        two.push(settlement_leg(
            50,
            "A",
            "XSP260706P09004000",
            Decimal::new(2, 0),
        ));
        let pt = Projections::from_events(&two);
        let leg = Instrument::of_symbol("XSP260706P09004000").unwrap();
        assert_eq!(
            pt.positions_by_source("A", "seat:demo"),
            vec![held(leg.clone(), Decimal::ONE)],
            "-1 own fill + 2 settlement, all on the owner"
        );
        assert_eq!(
            pt.positions_by_source("A", "eod_flatten"),
            vec![held(leg, Decimal::NEGATIVE_ONE)],
            "the non-claiming source keeps its own fill"
        );
    }

    // ----------------------------------------------------------------------
    // One claim key per option CONTRACT, so two seats share an account.
    // ----------------------------------------------------------------------

    /// The SPXW vertical shape both seats send: one Sell, one Buy, side-distinct.
    fn vertical(
        iid: Uuid,
        acct: &str,
        seat: &str,
        short: i64,
        long: i64,
        effect: PositionIntentEffect,
    ) -> OrderIntent {
        let leg = |strike: i64, side: Side| Leg {
            instrument: Instrument::Option {
                root: "SPX".into(),
                expiry: date(2026, 9, 13),
                strike: Decimal::new(strike, 0),
                right: OptionRight::Put,
            },
            side,
            ratio: 1,
            effect: Some(effect),
        };
        OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: acct.into(),
            source: OrderSource::Seat(seat.into()),
            ref_price: Decimal::new(5800, 0),
            ref_price_asof: "2026-09-13T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![leg(short, Side::Sell), leg(long, Side::Buy)],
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

    fn vertical_leg_fill(id: i64, acct: &str, iid: Uuid, broker_id: &str, side: Side) -> Event {
        ev(
            id,
            acct,
            EventKind::LegFilled {
                intent_id: iid,
                broker: "first".into(),
                order_id: format!("o{id}"),
                instrument_id: broker_id.into(),
                side,
                price: Decimal::new(20, 2),
                quantity: Decimal::ONE,
                fee: None,
                fee_in_kind: None,
                execution_id: format!("e{id}"),
                fill_source: FillSource::BrokerWire,
                role: None,
                tranche: None,
            },
        )
    }

    fn opt_leg_key(broker_id: &str) -> Instrument {
        Instrument::of_symbol(broker_id).unwrap()
    }

    #[test]
    fn claim_keys_names_one_contract_per_leg_and_the_symbol_for_equity() {
        let v = vertical(
            taji_brokerage::ids::mint("intent"),
            "A",
            "demo",
            5800,
            5780,
            PositionIntentEffect::Open,
        );
        assert_eq!(
            claim_keys(&v.kind),
            vec![
                "SPX:2026-09-13:P:5780".to_string(),
                "SPX:2026-09-13:P:5800".to_string()
            ],
            "one key per contract, sorted"
        );
        let equity = equity_kind("QQQ", Side::Buy, 5);
        assert_eq!(claim_keys(&equity), vec![underlying_key(&equity)]);
    }

    #[test]
    fn an_option_vertical_claims_both_contracts_and_each_fill_is_owned_by_the_opener() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ev(
                1,
                "A",
                EventKind::IntentReceived {
                    intent: vertical(iid, "A", "demo", 5800, 5780, PositionIntentEffect::Open),
                },
            ),
            ev(
                2,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "first".into(),
                    order_id: "o1".into(),
                },
            ),
            vertical_leg_fill(3, "A", iid, "SPXW260913P05800000", Side::Sell),
            vertical_leg_fill(4, "A", iid, "SPXW260913P05780000", Side::Buy),
        ];
        let p = Projections::from_events(&evs);
        for broker_id in ["SPXW260913P05800000", "SPXW260913P05780000"] {
            assert_eq!(
                p.owner_of_instrument("A", &opt_leg_key(broker_id)),
                Some("seat:demo"),
                "{broker_id} attributes to its contract's owner"
            );
        }
        let mut claimed: Vec<String> = p
            .claims("A")
            .into_iter()
            .map(|(k, _)| k)
            .filter(|k| k.starts_with("SPX:"))
            .collect();
        claimed.sort_unstable();
        assert_eq!(
            claimed,
            vec!["SPX:2026-09-13:P:5780", "SPX:2026-09-13:P:5800"]
        );
    }

    #[test]
    fn a_contract_is_released_when_flat_while_its_sibling_stays_claimed() {
        let (open_id, close_id) = (
            taji_brokerage::ids::mint("intent"),
            taji_brokerage::ids::mint("intent"),
        );
        let close = {
            let mut i = vertical(
                close_id,
                "A",
                "demo",
                5800,
                5780,
                PositionIntentEffect::Close,
            );
            if let OrderKind::Spread { legs, .. } = &mut i.kind {
                // A one-leg close of the SHORT contract only.
                legs.retain(|l| {
                    matches!(l.instrument, Instrument::Option { strike, .. } if strike == Decimal::new(5800, 0))
                });
                legs[0].side = Side::Buy;
            }
            i
        };
        let evs = vec![
            ev(
                1,
                "A",
                EventKind::IntentReceived {
                    intent: vertical(open_id, "A", "demo", 5800, 5780, PositionIntentEffect::Open),
                },
            ),
            ev(
                2,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: open_id,
                    broker: "first".into(),
                    order_id: "o1".into(),
                },
            ),
            vertical_leg_fill(3, "A", open_id, "SPXW260913P05800000", Side::Sell),
            vertical_leg_fill(4, "A", open_id, "SPXW260913P05780000", Side::Buy),
            ev(
                5,
                "A",
                EventKind::OrderTerminated {
                    intent_id: open_id,
                    order_id: "o1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "first".into(),
                    why: None,
                },
            ),
            ev(6, "A", EventKind::IntentReceived { intent: close }),
            ev(
                7,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: close_id,
                    broker: "first".into(),
                    order_id: "o2".into(),
                },
            ),
            vertical_leg_fill(8, "A", close_id, "SPXW260913P05800000", Side::Buy),
            ev(
                9,
                "A",
                EventKind::OrderTerminated {
                    intent_id: close_id,
                    order_id: "o2".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "first".into(),
                    why: None,
                },
            ),
        ];
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.owner_of("A", "SPX:2026-09-13:P:5800"),
            None,
            "the short contract is flat and nothing works on it"
        );
        assert_eq!(
            p.owner_of("A", "SPX:2026-09-13:P:5780"),
            Some("seat:demo"),
            "the long leg is still held, so its own key stays claimed"
        );
    }

    #[test]
    fn two_seats_hold_different_contracts_on_one_account() {
        let (demo, demo2) = (
            taji_brokerage::ids::mint("intent"),
            taji_brokerage::ids::mint("intent"),
        );
        let evs = vec![
            ev(
                1,
                "A",
                EventKind::IntentReceived {
                    intent: vertical(demo, "A", "demo", 5800, 5780, PositionIntentEffect::Open),
                },
            ),
            ev(
                2,
                "A",
                EventKind::IntentReceived {
                    intent: vertical(demo2, "A", "demo2", 5700, 5680, PositionIntentEffect::Open),
                },
            ),
        ];
        let p = Projections::from_events(&evs);
        let mut others: Vec<String> = p
            .claims("A")
            .into_iter()
            .filter(|(_, owner)| owner != "seat:demo2")
            .map(|(k, _)| k)
            .collect();
        others.sort_unstable();
        assert_eq!(
            others,
            vec!["SPX:2026-09-13:P:5780", "SPX:2026-09-13:P:5800"],
            "demo2 sees only demo's two contracts"
        );
    }

    #[test]
    fn settlement_releases_every_settled_contract() {
        let iid = taji_brokerage::ids::mint("intent");
        let settled = |broker_id: &str, delta: Decimal| SettledLeg {
            instrument_id: broker_id.into(),
            instrument: opt_leg_key(broker_id),
            quantity_delta: delta,
        };
        let evs = vec![
            ev(
                1,
                "A",
                EventKind::IntentReceived {
                    intent: vertical(iid, "A", "demo", 5800, 5780, PositionIntentEffect::Open),
                },
            ),
            ev(
                2,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "first".into(),
                    order_id: "o1".into(),
                },
            ),
            vertical_leg_fill(3, "A", iid, "SPXW260913P05800000", Side::Sell),
            vertical_leg_fill(4, "A", iid, "SPXW260913P05780000", Side::Buy),
            ev(
                5,
                "A",
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "o1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "first".into(),
                    why: None,
                },
            ),
            ev(
                6,
                "A",
                EventKind::PositionAdjusted {
                    source: TerminalSource::Settlement,
                    reason: "SPXW settled".into(),
                    adjustment_id: "expiry:SPX:2026-09-13:0".into(),
                    body: AdjustmentBody::ComboSettlement {
                        underlying: "SPX".into(),
                        settlement_date: date(2026, 9, 13),
                        held_release: Decimal::ZERO,
                        legs: vec![
                            settled("SPXW260913P05800000", Decimal::ONE),
                            settled("SPXW260913P05780000", Decimal::NEGATIVE_ONE),
                        ],
                    },
                },
            ),
        ];
        let p = Projections::from_events(&evs);
        assert!(
            p.claims("A").is_empty(),
            "every settled contract released: {:?}",
            p.claims("A")
        );
    }

    /// A same-side pair narrows on (right, strike) -- but only when the broker id spells them.
    /// An id that does not parse leaves the side match ambiguous and folds unattributed.
    #[test]
    fn a_same_side_pair_folds_unattributed_when_the_id_does_not_parse() {
        let iid = taji_brokerage::ids::mint("intent");
        let mut intent = vertical(iid, "A", "demo", 5800, 5780, PositionIntentEffect::Open);
        if let OrderKind::Spread { legs, .. } = &mut intent.kind {
            for leg in legs {
                leg.side = Side::Sell;
            }
        }
        let evs = vec![
            ev(1, "A", EventKind::IntentReceived { intent }),
            ev(
                2,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "first".into(),
                    order_id: "o1".into(),
                },
            ),
            vertical_leg_fill(3, "A", iid, "XSP260706P09009000", Side::Sell),
        ];
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.owner_of_instrument("A", &opt_leg_key("XSP260706P09009000")),
            None,
            "a fill matching two legs on one side, with no readable strike, resolves to no contract"
        );
    }

    /// A parsed strike that names none of the same-side legs is not a licence to pick the other
    /// one: it folds unattributed, the same fail-closed answer an unreadable id gets.
    #[test]
    fn a_strike_matching_no_declared_leg_folds_unattributed() {
        let iid = taji_brokerage::ids::mint("intent");
        let mut intent = vertical(iid, "A", "demo", 5800, 5780, PositionIntentEffect::Open);
        if let OrderKind::Spread { legs, .. } = &mut intent.kind {
            for leg in legs {
                leg.side = Side::Sell;
            }
        }
        let evs = vec![
            ev(1, "A", EventKind::IntentReceived { intent }),
            ev(
                2,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "first".into(),
                    order_id: "o1".into(),
                },
            ),
            vertical_leg_fill(3, "A", iid, "SPXW260913P05750000", Side::Sell),
        ];
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.owner_of_instrument("A", &opt_leg_key("SPXW260913P05750000")),
            None,
            "a strike no declared leg carries resolves to no contract"
        );
    }

    #[test]
    fn occ_right_strike_reads_both_vendor_spellings() {
        assert_eq!(
            occ_right_strike("SPXW260903P07640000"),
            Some((OptionRight::Put, Decimal::new(7640, 0))),
            "8-digit strike in thousandths"
        );
        assert_eq!(
            occ_right_strike("SPXW260903C07790000"),
            Some((OptionRight::Call, Decimal::new(7790, 0)))
        );
        assert_eq!(
            occ_right_strike("SPXW 260803C7605"),
            Some((OptionRight::Call, Decimal::new(7605, 0))),
            "plain integer strike"
        );
        assert_eq!(
            occ_right_strike("SPXW 260803P7545"),
            Some((OptionRight::Put, Decimal::new(7545, 0)))
        );
        assert_eq!(
            occ_right_strike("SPXW260903P07642500"),
            Some((OptionRight::Put, Decimal::new(76425, 1))),
            "a half-strike survives the divide by a thousand"
        );
        // The strike compares equal to an intent's own spelling whatever its scale.
        assert_eq!(
            occ_right_strike("SPXW260903P07640000").map(|(_, k)| k),
            Some(Decimal::new(764_000, 2))
        );
        assert_eq!(
            occ_right_strike("opt-5800P"),
            None,
            "no yyMMdd before the right"
        );
        assert_eq!(
            occ_right_strike("SPXW260903P"),
            None,
            "no strike after the right"
        );
        assert_eq!(occ_right_strike("XSP"), None);
    }

    /// A condor as a venue fills it: two Sells and two Buys, so side alone
    /// names two legs on every fill. Each leg still owns its own contract.
    fn condor(iid: Uuid, acct: &str, effect: PositionIntentEffect) -> OrderIntent {
        let leg = |strike: i64, right: OptionRight, side: Side| Leg {
            instrument: Instrument::Option {
                root: "SPX".into(),
                expiry: date(2026, 9, 3),
                strike: Decimal::new(strike, 0),
                right,
            },
            side,
            ratio: 1,
            effect: Some(effect),
        };
        OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: acct.into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(7700, 0),
            ref_price_asof: "2026-09-03T13:45:50Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![
                    leg(7640, OptionRight::Put, Side::Sell),
                    leg(7615, OptionRight::Put, Side::Buy),
                    leg(7790, OptionRight::Call, Side::Sell),
                    leg(7815, OptionRight::Call, Side::Buy),
                ],
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(30, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    /// The four 8-digit-strike leg ids of that fixture, with the side each filled on.
    const CONDOR_LEGS: [(&str, Side); 4] = [
        ("SPXW260903P07640000", Side::Sell),
        ("SPXW260903P07615000", Side::Buy),
        ("SPXW260903C07790000", Side::Sell),
        ("SPXW260903C07815000", Side::Buy),
    ];

    #[test]
    fn a_condor_attributes_each_leg_to_its_own_contract() {
        let iid = taji_brokerage::ids::mint("intent");
        let mut evs = vec![
            ev(
                1,
                "A",
                EventKind::IntentReceived {
                    intent: condor(iid, "A", PositionIntentEffect::Open),
                },
            ),
            ev(
                2,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "first".into(),
                    order_id: "o1".into(),
                },
            ),
        ];
        for (i, (leg_id, side)) in CONDOR_LEGS.iter().enumerate() {
            evs.push(vertical_leg_fill(3 + i as i64, "A", iid, leg_id, *side));
        }
        evs.push(ev(
            7,
            "A",
            EventKind::OrderTerminated {
                intent_id: iid,
                order_id: "o1".into(),
                state: TerminalState::Filled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "first".into(),
                why: None,
            },
        ));
        let p = Projections::from_events(&evs);
        for (leg_id, _) in CONDOR_LEGS {
            assert_eq!(
                p.owner_of_instrument("A", &opt_leg_key(leg_id)),
                Some("seat:demo"),
                "{leg_id} names its owner"
            );
        }
        assert!(
            p.unowned_positions("A").is_empty(),
            "a held condor pages nobody: {:?}",
            p.unowned_positions("A")
        );

        // The close: three of the four contracts go flat, and only those three release.
        let close = taji_brokerage::ids::mint("intent");
        let mut partial = evs.clone();
        partial.push(ev(
            8,
            "A",
            EventKind::IntentReceived {
                intent: condor(close, "A", PositionIntentEffect::Close),
            },
        ));
        partial.push(ev(
            9,
            "A",
            EventKind::OrderAcked {
                native_id: None,
                intent_id: close,
                broker: "first".into(),
                order_id: "o2".into(),
            },
        ));
        // The closing intent reverses every side; fill all but the 7815 call.
        for (i, (leg_id, side)) in CONDOR_LEGS.iter().take(3).enumerate() {
            let flip = match side {
                Side::Buy => Side::Sell,
                Side::Sell => Side::Buy,
            };
            partial.push(vertical_leg_fill(10 + i as i64, "A", close, leg_id, flip));
        }
        let mut full = partial.clone();
        partial.push(ev(
            13,
            "A",
            EventKind::OrderTerminated {
                intent_id: close,
                order_id: "o2".into(),
                state: TerminalState::PartiallyFilled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "first".into(),
                why: None,
            },
        ));
        let pp = Projections::from_events(&partial);
        assert_eq!(
            pp.claims("A")
                .into_iter()
                .map(|(k, _)| k)
                .collect::<Vec<_>>(),
            vec!["SPX:2026-09-03:C:7815"],
            "only the leg still held keeps its claim"
        );

        full.push(vertical_leg_fill(
            13,
            "A",
            close,
            "SPXW260903C07815000",
            Side::Sell,
        ));
        full.push(ev(
            14,
            "A",
            EventKind::OrderTerminated {
                intent_id: close,
                order_id: "o2".into(),
                state: TerminalState::Filled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "first".into(),
                why: None,
            },
        ));
        let pf = Projections::from_events(&full);
        assert!(
            pf.claims("A").is_empty(),
            "every contract flat releases every claim: {:?}",
            pf.claims("A")
        );
    }

    /// Each leg of a vertical claims its own contract, and a filled vertical releases neither:
    /// the short leg's key carries -1 and the long leg's +1, so both are occupied. A summed
    /// flatness check over the pair would have called the whole position flat.
    #[test]
    fn each_legs_contract_keeps_its_own_claim_and_neither_is_released() {
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "A".into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![
                    Leg {
                        instrument: Instrument::Option {
                            root: "XSP".into(),
                            expiry: date(2026, 7, 6),
                            strike: Decimal::new(480, 0),
                            right: OptionRight::Put,
                        },
                        side: Side::Sell,
                        ratio: 1,
                        effect: Some(PositionIntentEffect::Open),
                    },
                    Leg {
                        instrument: Instrument::Option {
                            root: "XSP".into(),
                            expiry: date(2026, 7, 6),
                            strike: Decimal::new(470, 0),
                            right: OptionRight::Put,
                        },
                        side: Side::Buy,
                        ratio: 1,
                        effect: Some(PositionIntentEffect::Open),
                    },
                ],
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::new(95, 2)),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        let leg_fill = |id: i64, leg_id: &str, side: Side| {
            ev(
                id,
                "A",
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                    instrument_id: leg_id.into(),
                    side,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: format!("e{id}"),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            )
        };
        let evs = vec![
            ev(1, "A", EventKind::IntentReceived { intent }),
            ev(
                2,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            ),
            leg_fill(3, "XSP260706P09004000", Side::Sell),
            leg_fill(4, "XSP260706P09001000", Side::Buy),
            ev(
                5,
                "A",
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
        let p = Projections::from_events(&evs);
        for key in ["XSP:2026-07-06:P:480", "XSP:2026-07-06:P:470"] {
            assert_eq!(
                p.owner_of("A", key),
                Some("seat:demo"),
                "{key} carries an open leg, so its claim stands"
            );
        }
        assert_eq!(p.owned_positions("A", "seat:demo").len(), 2);
    }

    /// A key owned by SOMEBODY ELSE and an unowned non-zero position are two
    /// different answers and stay separated.
    #[test]
    fn another_owners_key_and_unowned_positions_stay_separate() {
        let mut evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 5),
            true,
            Some(TerminalState::Filled),
        );
        evs.extend(seat_order(
            20,
            "A",
            "beta",
            future_kind("MNQZ26", Side::Buy, 1),
            true,
            Some(TerminalState::Filled),
        ));
        // A human opens SPY through stadium: no claim, so it is UNOWNED.
        evs.extend(equity_fill_src(
            40,
            "A",
            OrderSource::Human,
            "SPY",
            Side::Buy,
            Decimal::new(9, 0),
        ));
        let p = Projections::from_events(&evs);
        assert_eq!(p.owner_of("A", "MNQZ26"), Some("seat:beta"));
        assert_eq!(
            p.unowned_positions("A"),
            vec![held(
                Instrument::Equity {
                    symbol: "SPY".into()
                },
                Decimal::new(9, 0)
            )],
            "a human-opened position is unowned, and poisons nothing"
        );
        assert_eq!(
            p.owned_positions("A", "seat:alpha"),
            vec![held(
                Instrument::Equity {
                    symbol: "QQQ".into()
                },
                Decimal::new(5, 0)
            )],
        );
    }

    /// Clause O's reason for existing, pinned as a REFUSAL: a stale `filled_by_source`
    /// slice must never authorise a close.
    ///
    /// The shape: a seat fills +3
    /// and claims the key; a human sells 3 through stadium on the SAME key (an
    /// attributed fill, so nothing is contradicted); the aggregate is FLAT, the claim
    /// releases, and the seat's by-source slice still reads +3. Proving Z/D/M on
    /// that slice would return `Qualifies { held_net: 3 }` -- a `Sell 3` permitted through a
    /// latched halt against a flat account, i.e. a naked short. A following source-less
    /// `LegOffset` makes it worse, not better: the account is then genuinely short.
    /// Clause O refuses both, because the key is unowned.
    #[test]
    fn an_unowned_key_proves_no_close_even_with_a_stale_by_source_slice() {
        let mut evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 3),
            true,
            Some(TerminalState::Filled),
        );
        // A human sells the same 3 THROUGH stadium: attributed, no contradiction, and it
        // takes the account flat.
        let human = equity_fill_src(
            20,
            "A",
            OrderSource::Human,
            "QQQ",
            Side::Sell,
            Decimal::new(3, 0),
        );
        let EventKind::IntentReceived { intent } = &human[0].kind else {
            unreachable!("fixture builds IntentReceived first")
        };
        let hid = intent.intent_id;
        evs.extend(human);
        evs.push(ev(
            29,
            "A",
            EventKind::OrderTerminated {
                intent_id: hid,
                order_id: "o20".into(),
                state: TerminalState::Filled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "sim".into(),
                why: None,
            },
        ));
        let p = Projections::from_events(&evs);
        // The precondition of the hazard, stated so a future change that removes it also
        // removes this test's meaning loudly.
        assert!(p.positions("A").is_empty(), "the account is FLAT");
        assert_eq!(p.owner_of("A", "QQQ"), None, "released at flat");
        assert_eq!(
            p.positions_by_source("A", "seat:alpha"),
            vec![held(
                Instrument::Equity {
                    symbol: "QQQ".into()
                },
                Decimal::new(3, 0)
            )],
            "and the by-source slice is STALE -- it remembers a position that is gone"
        );
        assert!(
            p.owned_positions("A", "seat:alpha").is_empty(),
            "the ownership-derived book, which is what the predicate reads, is empty"
        );
        match p.reduce_only_close("A", "seat:alpha", &equity_kind("QQQ", Side::Sell, 3)) {
            ReduceOnlyVerdict::Refused { why } => assert!(
                why.contains("clause O") && why.contains("UNOWNED"),
                "expected the ownership refusal, got {why:?}"
            ),
            other => panic!("a flat account must not authorise a Sell 3: {other:?}"),
        }
        // And with a source-less LegOffset: the
        // account is now SHORT 1, and the predicate must still refuse.
        evs.push(leg_offset_equity(
            50,
            "A",
            "QQQ",
            Decimal::new(-1, 0),
            "adj-drop",
        ));
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.expected_qty(
                "A",
                &Instrument::Equity {
                    symbol: "QQQ".into()
                }
            ),
            Decimal::NEGATIVE_ONE,
        );
        assert!(matches!(
            p.reduce_only_close("A", "seat:alpha", &equity_kind("QQQ", Side::Sell, 3)),
            ReduceOnlyVerdict::Refused { .. }
        ));
    }

    /// Clause O's other arm: a key owned by ANOTHER source refuses by name
    /// in the co-tenancy shape, rather than falling through to clause Z's flat message.
    #[test]
    fn a_key_owned_by_another_source_refuses_under_clause_o() {
        let evs = seat_order(
            1,
            "A",
            "beta",
            equity_kind("QQQ", Side::Buy, 5),
            true,
            Some(TerminalState::Filled),
        );
        let p = Projections::from_events(&evs);
        match p.reduce_only_close("A", "seat:alpha", &equity_kind("QQQ", Side::Sell, 5)) {
            ReduceOnlyVerdict::Refused { why } => assert!(
                why.contains("clause O") && why.contains("seat:beta"),
                "the refusal must name the actual owner: {why:?}"
            ),
            other => panic!("expected clause O, got {other:?}"),
        }
    }

    /// The deliberate widening clause O brings with it: a human
    /// ADDING to a key the seat owns moves the aggregate the owner already manages,
    /// so the owner may close the whole of it -- and clause M still stops exactly at
    /// zero, because it now bounds an account-level net with an account-level working
    /// sum.
    #[test]
    fn an_owner_may_close_a_human_add_on_its_own_key_but_never_past_zero() {
        let mut evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 3),
            true,
            Some(TerminalState::Filled),
        );
        evs.extend(equity_fill_src(
            20,
            "A",
            OrderSource::Human,
            "QQQ",
            Side::Buy,
            Decimal::new(5, 0),
        ));
        let p = Projections::from_events(&evs);
        assert_eq!(p.owner_of("A", "QQQ"), Some("seat:alpha"));
        match p.reduce_only_close("A", "seat:alpha", &equity_kind("QQQ", Side::Sell, 8)) {
            ReduceOnlyVerdict::Qualifies {
                held_net,
                working_reducing,
                ..
            } => {
                assert_eq!(held_net, Decimal::new(8, 0), "the AGGREGATE owned net");
                assert_eq!(working_reducing, Decimal::ZERO);
            }
            other => panic!("the owner may flatten its own key's aggregate: {other:?}"),
        }
        assert!(
            matches!(
                p.reduce_only_close("A", "seat:alpha", &equity_kind("QQQ", Side::Sell, 9)),
                ReduceOnlyVerdict::Refused { .. }
            ),
            "one share past the aggregate crosses zero and must refuse"
        );
    }

    /// The ownership record is fold-derived, so a venue
    /// restart REPLAYS it -- byte-identically, claims and all.
    /// There is no persisted schema to migrate and no `Err` payload left to
    /// stabilize.
    #[test]
    fn the_ownership_record_replays_byte_identically() {
        let mut evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 100),
            true,
            Some(TerminalState::Filled),
        );
        evs.extend(equity_fill_src(
            20,
            "A",
            OrderSource::EodFlatten,
            "QQQ",
            Side::Sell,
            Decimal::new(60, 0),
        ));
        evs.push(leg_offset_equity(
            50,
            "A",
            "QQQ",
            Decimal::new(-40, 0),
            "adopt:QQQ:1",
        ));
        evs.extend(seat_order(
            60,
            "A",
            "beta",
            future_kind("MNQZ26", Side::Buy, 1),
            true,
            Some(TerminalState::Filled),
        ));
        let a = Projections::from_events(&evs);
        let b = Projections::from_events(&evs);
        assert_eq!(a.owner_of("A", "QQQ"), b.owner_of("A", "QQQ"));
        assert_eq!(a.owner_of("A", "MNQZ26"), b.owner_of("A", "MNQZ26"));
        assert_eq!(
            a.owned_positions("A", "seat:alpha"),
            b.owned_positions("A", "seat:alpha"),
        );
        assert_eq!(a.unowned_positions("A"), b.unowned_positions("A"));
        assert_eq!(
            a.positions_by_source("A", "seat:alpha"),
            b.positions_by_source("A", "seat:alpha"),
        );
    }

    // =============================================================================================
    // the ownership DECLARATION. A record of this fold's answer, never an input to it.
    // =============================================================================================

    /// A seat's own filled position declares that seat as the owner.
    #[test]
    fn a_seats_position_declares_that_seat_as_its_owner() {
        let evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 100),
            true,
            Some(TerminalState::Filled),
        );
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.current_declaration("A", &[]),
            vec![DeclaredPosition {
                instrument_id: "QQQ".into(),
                net: Decimal::new(100, 0),
                owner: Owner::Seat {
                    source_key: "seat:alpha".into()
                },
            }]
        );
    }

    /// A position nobody in stadium opened declares `Unknown` -- AFFIRMATIVELY, which is
    /// what the operator asked for. A missing row and a row saying "nobody" are different facts,
    /// and only the second one is a statement.
    #[test]
    fn a_position_no_source_ever_claimed_declares_unknown() {
        let evs = vec![leg_offset_equity(
            10,
            "A",
            "TLT",
            Decimal::new(5, 0),
            "adopt:TLT:0",
        )];
        let p = Projections::from_events(&evs);
        assert_eq!(p.owner_of("A", "TLT"), None, "precondition: unclaimed");
        assert_eq!(
            p.current_declaration("A", &[]),
            vec![DeclaredPosition {
                instrument_id: "TLT".into(),
                net: Decimal::new(5, 0),
                owner: Owner::Unknown,
            }]
        );
    }

    /// The ownership table, restated as a declaration: a human delta on a key a seat OWNS does not
    /// move the ownership. The net changes and the owner does not.
    #[test]
    fn a_human_delta_on_an_owned_key_still_declares_the_owner() {
        let mut evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 100),
            true,
            Some(TerminalState::Filled),
        );
        evs.push(leg_offset_equity(
            50,
            "A",
            "QQQ",
            Decimal::new(-40, 0),
            "adopt:QQQ:0",
        ));
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.current_declaration("A", &[]),
            vec![DeclaredPosition {
                instrument_id: "QQQ".into(),
                net: Decimal::new(60, 0),
                owner: Owner::Seat {
                    source_key: "seat:alpha".into()
                },
            }]
        );
    }

    /// An account holding nothing declares the EMPTY list, which is affirmative: "the reconciler
    /// looked and there is nothing here" reads differently from "no pass has ever declared".
    #[test]
    fn an_account_holding_nothing_declares_an_empty_list_which_is_not_the_same_as_never() {
        let mut evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 100),
            true,
            Some(TerminalState::Filled),
        );
        evs.push(leg_offset_equity(
            50,
            "A",
            "QQQ",
            Decimal::new(-100, 0),
            "adopt:QQQ:0",
        ));
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.current_declaration("A", &[]),
            Vec::<DeclaredPosition>::new()
        );
        assert_eq!(p.declared("A"), None, "and nothing has DECLARED it yet");
    }

    /// A position the venue holds and the fold has NO fill for is declared -- `Unknown`, at
    /// the venue's signed net. The fold alone cannot see it, which is why the pass's own
    /// out-of-scope set is an argument.
    #[test]
    fn an_out_of_scope_position_declares_unknown_with_the_venues_net() {
        let p = Projections::from_events(&[]);
        assert_eq!(
            p.current_declaration(
                "A",
                &[OutOfScopePosition {
                    instrument_id: "AAPL".into(),
                    broker_qty: Decimal::new(100, 0),
                    avg_entry_price: None,
                    current_price: None,
                    unconfirmed: false,
                }]
            ),
            vec![DeclaredPosition {
                instrument_id: "AAPL".into(),
                net: Decimal::new(100, 0),
                owner: Owner::Unknown,
            }]
        );
    }

    /// The collision rule, pinned rather than assumed: the FOLD entry wins. It cannot occur by
    /// construction (an out-of-scope leg is outside the compare set, which holds every nonzero
    /// fold net), so the only way to know the rule is to state it here.
    #[test]
    fn a_fold_position_outranks_an_out_of_scope_entry_with_the_same_id() {
        let evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 100),
            true,
            Some(TerminalState::Filled),
        );
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.current_declaration(
                "A",
                &[OutOfScopePosition {
                    instrument_id: "QQQ".into(),
                    broker_qty: Decimal::new(7, 0),
                    avg_entry_price: None,
                    current_price: None,
                    unconfirmed: false,
                }]
            ),
            vec![DeclaredPosition {
                instrument_id: "QQQ".into(),
                net: Decimal::new(100, 0),
                owner: Owner::Seat {
                    source_key: "seat:alpha".into()
                },
            }]
        );
    }

    /// The audit is clean when the recorded declaration matches the fold, and names the
    /// disagreement when it does not. Nothing about it halts: it is compared at the SAME prefix,
    /// so a divergence is a bad RECORD, and the fold is authoritative.
    #[test]
    fn the_audit_is_empty_when_the_record_agrees_and_names_the_instrument_when_it_does_not() {
        let base = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 100),
            true,
            Some(TerminalState::Filled),
        );

        let mut agreeing = base.clone();
        agreeing.push(ev(
            90,
            "A",
            EventKind::OwnershipDeclared {
                account: "A".into(),
                positions: vec![DeclaredPosition {
                    instrument_id: "QQQ".into(),
                    net: Decimal::new(100, 0),
                    owner: Owner::Seat {
                        source_key: "seat:alpha".into(),
                    },
                }],
            },
        ));
        assert_eq!(
            Projections::from_events(&agreeing).audit_declarations(),
            Vec::new()
        );

        let mut disagreeing = base;
        disagreeing.push(ev(
            90,
            "A",
            EventKind::OwnershipDeclared {
                account: "A".into(),
                positions: vec![DeclaredPosition {
                    instrument_id: "QQQ".into(),
                    net: Decimal::new(100, 0),
                    owner: Owner::Seat {
                        source_key: "seat:beta".into(),
                    },
                }],
            },
        ));
        assert_eq!(
            Projections::from_events(&disagreeing).audit_declarations(),
            vec![DeclarationDivergence {
                account: "A".into(),
                instrument_id: "QQQ".into(),
                declared: Some(Owner::Seat {
                    source_key: "seat:beta".into()
                }),
                recomputed: Some(Owner::Seat {
                    source_key: "seat:alpha".into()
                }),
            }]
        );
    }

    /// The ONE pair the audit skips. A declared `Unknown` the fold cannot recompute is the
    /// reconciler's observation of the venue, and the audit has no pass -- so it is not a
    /// disagreement, and warning about it on every boot would flap the row the writer just wrote.
    /// A declared SEAT owner the fold lacks is still a divergence: that one is a claim the
    /// fold is authoritative over.
    #[test]
    fn an_unknown_the_fold_cannot_see_is_not_an_audit_divergence() {
        let declaring = |owner: Owner| {
            vec![ev(
                90,
                "A",
                EventKind::OwnershipDeclared {
                    account: "A".into(),
                    positions: vec![DeclaredPosition {
                        instrument_id: "AAPL".into(),
                        net: Decimal::new(100, 0),
                        owner,
                    }],
                },
            )]
        };

        assert_eq!(
            Projections::from_events(&declaring(Owner::Unknown)).audit_declarations(),
            Vec::new()
        );
        assert_eq!(
            Projections::from_events(&declaring(Owner::Seat {
                source_key: "seat:alpha".into()
            }))
            .audit_declarations(),
            vec![DeclarationDivergence {
                account: "A".into(),
                instrument_id: "AAPL".into(),
                declared: Some(Owner::Seat {
                    source_key: "seat:alpha".into()
                }),
                recomputed: None,
            }]
        );
    }

    /// Only boot writes a declaration, so a fill after it is the book moving between boots, not a
    /// bad record: the audit compares the row with the fold at the row.
    #[test]
    fn a_fill_after_the_declaration_is_not_an_audit_divergence() {
        let mut evs = vec![ev(
            0,
            "A",
            EventKind::OwnershipDeclared {
                account: "A".into(),
                positions: Vec::new(),
            },
        )];
        evs.extend(seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 100),
            true,
            Some(TerminalState::Filled),
        ));
        assert_eq!(
            Projections::from_events(&evs).audit_declarations(),
            Vec::new()
        );
    }

    /// An OLD journal -- one written before this variant existed, carrying no declaration at all
    /// -- folds exactly as it did, and its audit is EMPTY. An account with nothing to compare
    /// against is not a divergence; reporting its whole book as undeclared would make the audit
    /// a permanent warning about journals that are entirely correct.
    #[test]
    fn a_journal_with_no_declaration_folds_as_before_and_audits_clean() {
        let evs = seat_order(
            1,
            "A",
            "alpha",
            equity_kind("QQQ", Side::Buy, 100),
            true,
            Some(TerminalState::Filled),
        );
        let p = Projections::from_events(&evs);
        assert_eq!(p.declared("A"), None);
        assert_eq!(p.audit_declarations(), Vec::new());
        assert_eq!(p.owner_of("A", "QQQ"), Some("seat:alpha"));
        assert_eq!(p.positions("A").len(), 1);
    }

    /// A declaration is a NO-OP on every position store: declaring a position must not create,
    /// move or claim one. This is the property that makes it safe to be a record.
    #[test]
    fn folding_a_declaration_moves_no_position_and_claims_no_key() {
        let evs = vec![ev(
            1,
            "A",
            EventKind::OwnershipDeclared {
                account: "A".into(),
                positions: vec![DeclaredPosition {
                    instrument_id: "QQQ".into(),
                    net: Decimal::new(100, 0),
                    owner: Owner::Seat {
                        source_key: "seat:alpha".into(),
                    },
                }],
            },
        )];
        let p = Projections::from_events(&evs);
        assert!(p.positions("A").is_empty());
        assert_eq!(p.owner_of("A", "QQQ"), None);
        assert!(p.claims("A").is_empty());
        assert_eq!(p.declared("A").map(<[_]>::len), Some(1));
    }

    /// An intent-less `LegFilled` writes NOTHING to `filled_by_source`
    /// (fail-closed, byte-mirror of `leg_underlying`); the aggregate `filled` still
    /// folds it. Benign aggregate/by-source divergence, synthetic-test-only.
    #[test]
    fn intent_less_fill_writes_nothing_to_by_source() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ev(
                1,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                },
            ),
            ev(
                2,
                "A",
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                    instrument_id: "XSP260706P09023000".into(),
                    side: Side::Sell,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e1".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        ];
        let p = Projections::from_events(&evs);
        // Aggregate saw the fill (option-leg fallback).
        assert_eq!(
            p.expected_qty("A", &Instrument::of_symbol("XSP260706P09023000").unwrap()),
            Decimal::new(-1, 0)
        );
        assert_eq!(p.positions("A").len(), 1, "aggregate holds the position");
        // But nothing is attributed by source (unattributed, fail-closed).
        assert!(p.positions_by_source("A", "seat:alpha").is_empty());
    }

    #[test]
    fn a_fill_then_its_correction_folds_to_the_corrected_cost_and_quantity() {
        let mut evs = equity_working_src(
            1,
            "5RH00000",
            OrderSource::Seat("alpha".into()),
            "AAA",
            Side::Buy,
            Decimal::new(100, 0),
        );
        let EventKind::IntentReceived { intent } = &evs[0].kind else {
            unreachable!()
        };
        let iid = intent.intent_id;
        evs.push(ev(
            3,
            "5RH00000",
            EventKind::LegFilled {
                intent_id: iid,
                broker: "sim".into(),
                order_id: "o1".into(),
                instrument_id: "AAA".into(),
                side: Side::Buy,
                price: Decimal::new(1000, 2),
                quantity: Decimal::new(100, 0),
                fee: None,
                fee_in_kind: None,
                execution_id: "x.1".into(),
                fill_source: FillSource::BrokerWire,
                role: None,
                tranche: None,
            },
        ));
        evs.push(ev(
            4,
            "5RH00000",
            EventKind::FillCorrected {
                intent_id: iid,
                broker: "sim".into(),
                order_id: "o1".into(),
                execution_id: "x.2".into(),
                replaces: "x.1".into(),
                price: Decimal::new(1200, 2),
                quantity: Decimal::new(80, 0),
                fee: None,
            },
        ));
        let key = Instrument::Equity {
            symbol: "AAA".into(),
        };
        let p = Projections::from_events(&evs);
        assert_eq!(p.position("5RH00000", &key), Decimal::new(80, 0));
        assert_eq!(
            p.positions_by_source("5RH00000", "seat:alpha"),
            [held(key.clone(), Decimal::new(80, 0))]
        );
        let corrected = Projections::from_events(&crate::event::corrected(&evs));
        assert_eq!(corrected.position("5RH00000", &key), Decimal::new(80, 0));
    }

    /// `open_sells` is generalized on BOTH axes (exec AND source) and
    /// respects the open-set lifecycle.
    #[test]
    fn open_sells_generalized_across_exec_and_source() {
        /// An acked-not-terminated equity intent (stays OPEN: no fill, no terminal).
        fn open_equity(
            id: i64,
            stream: &str,
            source: OrderSource,
            symbol: &str,
            side: Side,
            exec: Exec,
        ) -> (Vec<Event>, Uuid) {
            let iid = taji_brokerage::ids::mint("intent");
            let intent = OrderIntent {
                hedge_ref: None,
                intent_id: iid,
                account: stream.into(),
                source,
                ref_price: Decimal::new(500, 0),
                ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
                kind: OrderKind::Order {
                    instrument: Instrument::Equity {
                        symbol: symbol.into(),
                    },
                    side,
                    qty: Decimal::new(10, 0),
                    entry: Some(exec),
                    exits: vec![],
                    tif: Tif::Day,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                },
            };
            (
                vec![
                    ev(id, stream, EventKind::IntentReceived { intent }),
                    ev(
                        id + 1,
                        stream,
                        EventKind::OrderAcked {
                            native_id: None,
                            intent_id: iid,
                            broker: "sim".into(),
                            order_id: format!("o{id}"),
                        },
                    ),
                ],
                iid,
            )
        }
        let alpha = || OrderSource::Seat("alpha".into());

        // Exec axis: an open Moo sell, and an open Market/Day sell, both register.
        let (evs, _) = open_equity(1, "A", alpha(), "QQQ", Side::Sell, Exec::Moo);
        assert!(
            Projections::from_events(&evs).open_sells("A", "QQQ"),
            "open Moo sell"
        );
        let (evs, _) = open_equity(1, "A", alpha(), "QQQ", Side::Sell, Exec::Market);
        assert!(
            Projections::from_events(&evs).open_sells("A", "QQQ"),
            "open Market/Day sell"
        );

        // Source axis: an open sell under a NON-alpha
        // source still registers -- the guard is source-AGNOSTIC.
        let (evs, _) = open_equity(
            1,
            "A",
            OrderSource::EodFlatten,
            "QQQ",
            Side::Sell,
            Exec::Market,
        );
        assert!(
            Projections::from_events(&evs).open_sells("A", "QQQ"),
            "open sell under a non-alpha source still registers"
        );

        // An open BUY does not register; a sell on QQQ is not a sell on SPY.
        let (evs, _) = open_equity(1, "A", alpha(), "QQQ", Side::Buy, Exec::Moo);
        assert!(
            !Projections::from_events(&evs).open_sells("A", "QQQ"),
            "open buy is not a sell"
        );
        let (evs, _) = open_equity(1, "A", alpha(), "QQQ", Side::Sell, Exec::Moo);
        assert!(
            !Projections::from_events(&evs).open_sells("A", "SPY"),
            "sell on QQQ is not on SPY"
        );

        // After OrderTerminated, the sell is no longer open.
        let (mut evs, iid) = open_equity(1, "A", alpha(), "QQQ", Side::Sell, Exec::Moo);
        evs.push(ev(
            3,
            "A",
            EventKind::OrderTerminated {
                intent_id: iid,
                order_id: "o1".into(),
                state: TerminalState::Canceled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "third".into(),
                why: None,
            },
        ));
        assert!(
            !Projections::from_events(&evs).open_sells("A", "QQQ"),
            "terminated sell is not open"
        );

        // A cancel-pending sell (CancelRequested, no terminal) STILL counts.
        let (mut evs, iid) = open_equity(1, "A", alpha(), "QQQ", Side::Sell, Exec::Moo);
        evs.push(ev(
            3,
            "A",
            EventKind::CancelRequested {
                intent_id: iid,
                order_id: "o1".into(),
                broker: "third".into(),
                reason: "walk rung 3 timeout".into(),
            },
        ));
        assert!(
            Projections::from_events(&evs).open_sells("A", "QQQ"),
            "a cancel-pending sell still counts (still in `open` until OrderTerminated)"
        );
    }

    // -- the fold-proven reduce-only predicate ---

    /// An equity `IntentReceived` + `OrderAcked` and NO fill: an order that is WORKING on the
    /// account (acked, not terminated) and therefore consumes clause-M capacity.
    fn equity_working_src(
        id: i64,
        stream: &str,
        source: OrderSource,
        symbol: &str,
        side: Side,
        qty: Decimal,
    ) -> Vec<Event> {
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: stream.into(),
            source,
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.into(),
                },
                side,
                qty,
                entry: Some(Exec::Moc),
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
            ev(id, stream, EventKind::IntentReceived { intent }),
            ev(
                id + 1,
                stream,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: format!("o{id}"),
                },
            ),
        ]
    }

    fn equity_kind(symbol: &str, side: Side, qty: i64) -> OrderKind {
        OrderKind::Order {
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
        }
    }

    #[test]
    fn underlying_key_names_an_options_chain_underlying() {
        let opt = |root: &str| Instrument::Option {
            root: root.into(),
            expiry: date(2026, 9, 13),
            strike: Decimal::new(5800, 0),
            right: OptionRight::Put,
        };
        let order = |instrument: Instrument| OrderKind::Order {
            instrument,
            side: Side::Sell,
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
        assert_eq!(underlying_key(&order(opt("SPXW"))), "SPX");
        assert_eq!(underlying_key(&order(opt("SPX"))), "SPX");
        assert_eq!(underlying_key(&order(opt("SPY"))), "SPY");
        let spread = OrderKind::Spread {
            legs: vec![Leg {
                instrument: opt("SPXW"),
                side: Side::Sell,
                ratio: 1,
                effect: None,
            }],
            qty: Decimal::ONE,
            net: NetPrice::Credit(Decimal::ONE),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        assert_eq!(underlying_key(&spread), "SPX");
        let future = Instrument::Future {
            root: "MNQ".into(),
            year: 2026,
            month: 12,
        };
        assert_eq!(underlying_key(&order(future.clone())), future.id());
    }

    /// **THE structural test of the reduce-only predicate**: an intent that OPENS,
    /// adds, or over-reaches must be incapable of qualifying, whatever it claims about itself.
    ///
    /// Table-driven over one journal per case rather than one shared fixture, because the
    /// clauses being separated (Z vs D vs M) differ in what the FOLD holds, not in what the
    /// candidate says.
    #[test]
    fn reduce_only_close_admits_no_opening_intent() {
        let alpha = || OrderSource::Seat("alpha".into());
        let skey = "seat:alpha";
        let five = Decimal::new(5, 0);

        // Every case: (label, journal events, candidate kind, expected verdict shape).
        enum Want {
            Qualifies { held_net: i64, working: i64 },
            RefusedContaining(&'static str),
        }

        let long5 = || equity_fill_src(1, "A", alpha(), "QQQ", Side::Buy, five);
        let short5 = || equity_fill_src(1, "A", alpha(), "QQQ", Side::Sell, five);

        let mut long5_with_working_sell = long5();
        long5_with_working_sell.extend(equity_working_src(
            50,
            "A",
            alpha(),
            "QQQ",
            Side::Sell,
            five,
        ));

        let all_close_condor = OrderKind::Spread {
            legs: (0..4)
                .map(|k| Leg {
                    instrument: Instrument::Option {
                        root: "SPX".into(),
                        expiry: date(2026, 7, 6),
                        strike: Decimal::new(4900 + k * 10, 0),
                        right: if k < 2 {
                            OptionRight::Put
                        } else {
                            OptionRight::Call
                        },
                    },
                    side: if k % 2 == 0 { Side::Sell } else { Side::Buy },
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Close),
                })
                .collect(),
            qty: Decimal::ONE,
            net: NetPrice::Credit(Decimal::new(137, 2)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        assert!(
            is_all_close(&all_close_condor),
            "the K case must really be all-Close stamped, or it proves nothing"
        );

        let cases: Vec<(&str, Vec<Event>, OrderKind, Want)> = vec![
            // Three journals that read as clause O, each for its own precise reason:
            // an empty journal claimed nothing, a claim on QQQ says nothing about SPY,
            // and a key `beta` claimed is not `alpha`'s to close. Clause Z's own case
            // is the one below them -- OWNED and flat.
            (
                "O: flat book -- nothing was ever claimed",
                Vec::new(),
                equity_kind("QQQ", Side::Sell, 1),
                Want::RefusedContaining("clause O"),
            ),
            (
                "O: the claim is on a DIFFERENT symbol",
                long5(),
                equity_kind("SPY", Side::Sell, 1),
                Want::RefusedContaining("clause O"),
            ),
            (
                "O: the key is claimed by a DIFFERENT source",
                equity_fill_src(
                    1,
                    "A",
                    OrderSource::Seat("beta".into()),
                    "QQQ",
                    Side::Buy,
                    five,
                ),
                equity_kind("QQQ", Side::Sell, 1),
                Want::RefusedContaining("clause O"),
            ),
            (
                "Z: OWNED and flat -- a working entry that has not filled",
                seat_order(
                    1,
                    "A",
                    "alpha",
                    equity_kind("QQQ", Side::Buy, 5),
                    false,
                    None,
                ),
                equity_kind("QQQ", Side::Sell, 1),
                Want::RefusedContaining("clause Z"),
            ),
            (
                "D: same-side add on a long",
                long5(),
                equity_kind("QQQ", Side::Buy, 1),
                Want::RefusedContaining("clause D"),
            ),
            (
                "D: same-side add on a short",
                short5(),
                equity_kind("QQQ", Side::Sell, 1),
                Want::RefusedContaining("clause D"),
            ),
            (
                "M: qty = |net| + 1 would flip the sign",
                long5(),
                equity_kind("QQQ", Side::Sell, 6),
                Want::RefusedContaining("clause M"),
            ),
            (
                "M: stacking -- a working sell 5 already consumes the whole net",
                long5_with_working_sell,
                equity_kind("QQQ", Side::Sell, 1),
                Want::RefusedContaining("clause M"),
            ),
            (
                "K: an all-Close-stamped option Spread -- the stamp buys nothing",
                long5(),
                all_close_condor,
                Want::RefusedContaining("clause K"),
            ),
            (
                "K: Crypto",
                long5(),
                OrderKind::Order {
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
                },
                Want::RefusedContaining("clause K"),
            ),
            (
                "qty 0 closes nothing",
                long5(),
                equity_kind("QQQ", Side::Sell, 0),
                Want::RefusedContaining("is not positive"),
            ),
            (
                "qty -1 is not a close either",
                long5(),
                equity_kind("QQQ", Side::Sell, -1),
                Want::RefusedContaining("is not positive"),
            ),
            (
                "D both signs: a short closed by a Buy inside its magnitude",
                short5(),
                equity_kind("QQQ", Side::Buy, 3),
                Want::Qualifies {
                    held_net: -5,
                    working: 0,
                },
            ),
            (
                "the exact flatten: Sell the whole long",
                long5(),
                equity_kind("QQQ", Side::Sell, 5),
                Want::Qualifies {
                    held_net: 5,
                    working: 0,
                },
            ),
        ];

        for (label, events, kind, want) in cases {
            let p = Projections::from_events(&events);
            let got = p.reduce_only_close("A", skey, &kind);
            match (want, &got) {
                (
                    Want::Qualifies { held_net, working },
                    ReduceOnlyVerdict::Qualifies {
                        held_net: h,
                        working_reducing: w,
                        ..
                    },
                ) => {
                    assert_eq!(*h, Decimal::new(held_net, 0), "{label}: held_net");
                    assert_eq!(*w, Decimal::new(working, 0), "{label}: working_reducing");
                }
                (Want::RefusedContaining(needle), ReduceOnlyVerdict::Refused { why }) => {
                    assert!(
                        why.contains(needle),
                        "{label}: expected a refusal naming {needle:?}, got {why:?}"
                    );
                }
                (Want::Qualifies { .. }, other) => {
                    panic!("{label}: expected Qualifies, got {other:?}")
                }
                (Want::RefusedContaining(needle), other) => {
                    panic!("{label}: expected Refused({needle:?}), got {other:?}")
                }
            }
        }
    }

    /// The stacking term is what makes clause M sound, so it is pinned on its own: it counts
    /// across SOURCES (a short is source-agnostic -- `open_sells`' rationale), it counts a
    /// cancel-pending order, and it stops exactly at the boundary rather than one either side.
    #[test]
    fn reduce_only_close_charges_working_reducers_from_every_source() {
        let alpha = || OrderSource::Seat("alpha".into());
        let mut evs = equity_fill_src(1, "A", alpha(), "QQQ", Side::Buy, Decimal::new(10, 0));
        // A working sell from a DIFFERENT source still consumes alpha's capacity.
        evs.extend(equity_working_src(
            50,
            "A",
            OrderSource::EodFlatten,
            "QQQ",
            Side::Sell,
            Decimal::new(4, 0),
        ));
        let p = Projections::from_events(&evs);

        match p.reduce_only_close("A", "seat:alpha", &equity_kind("QQQ", Side::Sell, 6)) {
            ReduceOnlyVerdict::Qualifies {
                held_net,
                working_reducing,
                ..
            } => {
                assert_eq!(held_net, Decimal::new(10, 0));
                assert_eq!(
                    working_reducing,
                    Decimal::new(4, 0),
                    "a working sell from ANY source is charged"
                );
            }
            other => panic!("6 + 4 == 10 must qualify exactly at the boundary, got {other:?}"),
        }
        assert!(
            matches!(
                p.reduce_only_close("A", "seat:alpha", &equity_kind("QQQ", Side::Sell, 7)),
                ReduceOnlyVerdict::Refused { .. }
            ),
            "7 + 4 > 10 must refuse"
        );

        // A cancel-pending working sell still counts: it stays in `open`.
        let mut with_cancel = evs.clone();
        let pending = match &evs[3].kind {
            EventKind::IntentReceived { intent } => intent.intent_id,
            other => panic!("expected the working sell's IntentReceived, got {other:?}"),
        };
        with_cancel.push(ev(
            80,
            "A",
            EventKind::CancelRequested {
                intent_id: pending,
                order_id: "o50".into(),
                broker: "sim".into(),
                reason: "operator".into(),
            },
        ));
        assert!(
            matches!(
                Projections::from_events(&with_cancel).reduce_only_close(
                    "A",
                    "seat:alpha",
                    &equity_kind("QQQ", Side::Sell, 7)
                ),
                ReduceOnlyVerdict::Refused { .. }
            ),
            "a cancel-pending reducer still consumes capacity until its terminal"
        );
    }

    #[test]
    fn a_working_spread_leg_saturates_rather_than_overflows() {
        let iid = taji_brokerage::ids::mint("intent");
        let leg = |contract: &str, side, ratio| Leg {
            instrument: Instrument::of_symbol(contract).unwrap(),
            side,
            ratio,
            effect: None,
        };
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "A".into(),
            source: OrderSource::Seat("beta".into()),
            ref_price: Decimal::ONE,
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![leg("MNQZ26", Side::Buy, 1), leg("MNQH7", Side::Sell, 2)],
                qty: Decimal::MAX,
                net: taji_brokerage::intent::NetPrice::Even,
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        };
        let p = Projections::from_events(&[
            ev(1, "A", EventKind::IntentReceived { intent }),
            ev(
                2,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "o1".into(),
                },
            ),
        ]);
        let key = Instrument::Future {
            root: "MNQ".into(),
            year: 2027,
            month: 3,
        };
        assert_eq!(p.working_reducing_qty("A", &key, Side::Sell), Decimal::MAX);
    }

    /// Futures qualify on the same terms as equities (clause K admits both), and the key is the
    /// CONTRACT -- the same key `leg_instrument` folds a future's fills under.
    #[test]
    fn reduce_only_close_covers_futures_on_their_contract_key() {
        let iid = taji_brokerage::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: "A".into(),
            source: OrderSource::Seat("beta".into()),
            ref_price: Decimal::new(20000, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 12,
                },
                side: Side::Buy,
                qty: Decimal::new(2, 0),
                entry: Some(taji_brokerage::intent::Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let evs = vec![
            ev(1, "A", EventKind::IntentReceived { intent }),
            ev(
                2,
                "A",
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "o1".into(),
                },
            ),
            ev(
                3,
                "A",
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "o1".into(),
                    instrument_id: "MNQZ26".into(),
                    side: Side::Buy,
                    price: Decimal::new(2000000, 2),
                    quantity: Decimal::new(2, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e1".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        ];
        let p = Projections::from_events(&evs);
        let sell = |qty: i64| OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Sell,
            qty: Decimal::new(qty, 0),
            entry: Some(taji_brokerage::intent::Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        match p.reduce_only_close("A", "seat:beta", &sell(2)) {
            ReduceOnlyVerdict::Qualifies { key, held_net, .. } => {
                assert_eq!(
                    key,
                    Instrument::Future {
                        root: "MNQ".into(),
                        year: 2026,
                        month: 12
                    }
                );
                assert_eq!(held_net, Decimal::new(2, 0));
            }
            other => panic!("a full futures flatten must qualify, got {other:?}"),
        }
        assert!(matches!(
            p.reduce_only_close("A", "seat:beta", &sell(3)),
            ReduceOnlyVerdict::Refused { .. }
        ));
        // A different contract is a different key -- and a flat one.
        let other_contract = OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2027,
                month: 3,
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
        };
        assert!(matches!(
            p.reduce_only_close("A", "seat:beta", &other_contract),
            ReduceOnlyVerdict::Refused { .. }
        ));
        let spread = OrderKind::Spread {
            legs: vec![
                Leg {
                    instrument: Instrument::Future {
                        root: "MNQ".into(),
                        year: 2026,
                        month: 12,
                    },
                    side: Side::Sell,
                    ratio: 1,
                    effect: None,
                },
                Leg {
                    instrument: Instrument::Future {
                        root: "MNQ".into(),
                        year: 2027,
                        month: 3,
                    },
                    side: Side::Buy,
                    ratio: 1,
                    effect: None,
                },
            ],
            qty: Decimal::ONE,
            net: taji_brokerage::intent::NetPrice::Debit(Decimal::new(150, 0)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        assert_eq!(
            leg_instrument(Some(&spread), "MNQH7"),
            Some(Instrument::Future {
                root: "MNQ".into(),
                year: 2027,
                month: 3
            })
        );
        match p.reduce_only_close("A", "seat:beta", &spread) {
            ReduceOnlyVerdict::Refused { why } => assert!(why.contains("clause K")),
            other => panic!("a spread never qualifies, got {other:?}"),
        }
    }
}

/// the OVERFLOW BATTERY. One test per arithmetic OPERATOR in this file's
/// production code, each DRIVING the real accumulator with real journal events
/// and asserting the saturated outcome. None of these constructs the expected
/// error: every one folds `Projections::from_events` over events carrying
/// `Decimal::MAX` operands and reads the production accessor.
///
/// **Operators, not labels.** There are **12 arithmetic operators under 11
/// numbered site labels**: site 9 carries two, a `qty * ratio` MULTIPLY (9b) and
/// the accumulation it feeds (9a), so `s9_*` and `s9b_*` are both site-9 tests.
/// Eleven of the twelve are guarded and have a test here; the twelfth (site 3, the
/// floored all-Close `held` decrement) keeps a bare operator and is covered
/// instead by
/// `decimal_range_is_symmetric_so_the_floored_held_decrement_cannot_overflow`,
/// which pins the range symmetry the boundedness proof rests on.
///
/// Without its guard, each of these tests panics with `rust_decimal`'s "Addition
/// overflowed" / "Subtraction overflowed" (`s9b_*`: "Multiplication overflowed").
/// That is what makes them regression tests rather than descriptions.
///
/// When auditing this battery, check what the helpers hold CONSTANT, not just
/// which accessors are called: a [`combo`] fixed at `ratio: 1` could never reach
/// the multiply's overflow arm.
#[cfg(test)]
mod overflow_battery {
    use super::*;
    use crate::event::*;
    use taji_brokerage::FillSource;

    fn held(instrument: Instrument, qty: Decimal) -> Position {
        Position {
            instrument,
            qty,
            basis: None,
            mark: None,
        }
    }
    use jiff::civil::date;
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::{
        Instrument, Leg, NetPrice, OptionRight, OrderIntent, PositionIntentEffect, Tif,
    };

    fn ev(id: i64, stream: &str, kind: EventKind) -> Event {
        Event {
            id: EventId(id),
            stream_id: stream.into(),
            ts: "2026-07-06T14:30:00Z".parse().unwrap(),
            committed_at: "2026-07-06T14:30:00Z".parse().unwrap(),
            kind,
        }
    }

    /// A one-leg SELL combo at `ratio: 1` -- the shape every battery test EXCEPT
    /// `s9b_*` uses. That hardcoded `ratio: 1` is exactly why this helper could
    /// not reach site 9b's `qty * ratio` multiply (`qty * 1` never overflows):
    /// see [`combo_leg`] and
    /// `s9b_leg_ratio_multiply_saturates_instead_of_panicking`.
    fn combo(iid: Uuid, acct: &str, qty: Decimal, effect: PositionIntentEffect) -> OrderIntent {
        combo_leg(iid, acct, qty, effect, 1, Side::Sell)
    }

    /// [`combo`] with the leg's `ratio` and `side` exposed. Everything else --
    /// underlying, strike, expiry, right -- is identical, so the pre-ack leg key
    /// is still [`pre_ack_leg_key`] and a ratio-parameterized event stream folds
    /// into the same store as the rest of the battery.
    fn combo_leg(
        iid: Uuid,
        acct: &str,
        qty: Decimal,
        effect: PositionIntentEffect,
        ratio: u32,
        side: Side,
    ) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: acct.into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![Leg {
                    instrument: Instrument::Option {
                        root: "XSP".into(),
                        expiry: date(2026, 7, 6),
                        strike: Decimal::new(480, 0),
                        right: OptionRight::Put,
                    },
                    side,
                    ratio,
                    effect: Some(effect),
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

    /// An `IntentReceived` + `OrderAcked` pair -> the intent is OPEN (working).
    fn acked(id: i64, acct: &str, qty: Decimal, effect: PositionIntentEffect) -> Vec<Event> {
        acked_leg(id, acct, qty, effect, 1, Side::Sell)
    }

    /// [`acked`] over a [`combo_leg`] -- the OPEN-working event pair with the
    /// leg's `ratio` and `side` exposed.
    fn acked_leg(
        id: i64,
        acct: &str,
        qty: Decimal,
        effect: PositionIntentEffect,
        ratio: u32,
        side: Side,
    ) -> Vec<Event> {
        let iid = taji_brokerage::ids::mint("intent");
        vec![
            ev(
                id,
                acct,
                EventKind::IntentReceived {
                    intent: combo_leg(iid, acct, qty, effect, ratio, side),
                },
            ),
            ev(
                id + 1,
                acct,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: format!("o{id}"),
                },
            ),
        ]
    }

    /// The contract a [`combo_leg`] leg declares, which `position_inner` adds open targets on.
    /// Distinct from [`leg_key`], the contract the `LegFilled` / `LegOffset` sites use.
    fn pre_ack_leg_key() -> Instrument {
        Instrument::Option {
            root: "XSP".into(),
            expiry: date(2026, 7, 6),
            strike: Decimal::new(480, 0),
            right: OptionRight::Put,
        }
    }

    /// An `IntentReceived` + `OrderAcked` + `Filled` terminal -> `held` accrues.
    fn filled_terminal(id: i64, acct: &str, qty: Decimal) -> Vec<Event> {
        let iid = taji_brokerage::ids::mint("intent");
        let mut evs = vec![
            ev(
                id,
                acct,
                EventKind::IntentReceived {
                    intent: combo(iid, acct, qty, PositionIntentEffect::Open),
                },
            ),
            ev(
                id + 1,
                acct,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: format!("o{id}"),
                },
            ),
        ];
        evs.push(ev(
            id + 2,
            acct,
            EventKind::OrderTerminated {
                intent_id: iid,
                order_id: format!("o{id}"),
                state: TerminalState::Filled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "third".into(),
                why: None,
            },
        ));
        evs
    }

    fn fill(id: i64, acct: &str, iid: Uuid, qty: Decimal) -> Event {
        ev(
            id,
            acct,
            EventKind::LegFilled {
                intent_id: iid,
                broker: "third".into(),
                order_id: "o1".into(),
                instrument_id: "XSP260706P09032000".into(),
                side: Side::Buy,
                price: Decimal::ONE,
                quantity: qty,
                fee: None,
                fee_in_kind: None,
                execution_id: format!("e{id}"),
                fill_source: FillSource::BrokerWire,
                role: None,
                tranche: None,
            },
        )
    }

    fn legoffset(id: i64, acct: &str, delta: Decimal) -> Event {
        ev(
            id,
            acct,
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "overflow battery".into(),
                adjustment_id: format!("adopt:leg:{id}"),
                body: AdjustmentBody::LegOffset {
                    instrument_id: "XSP260706P09032000".into(),
                    instrument: leg_key(),
                    quantity_delta: delta,
                },
            },
        )
    }

    fn settlement(id: i64, acct: &str, held_release: Decimal, legs: Vec<SettledLeg>) -> Event {
        ev(
            id,
            acct,
            EventKind::PositionAdjusted {
                source: TerminalSource::Settlement,
                reason: "overflow battery".into(),
                adjustment_id: format!("expiry:XSP:2026-07-06:{id}"),
                body: AdjustmentBody::ComboSettlement {
                    underlying: "XSP".into(),
                    settlement_date: date(2026, 7, 6),
                    held_release,
                    legs,
                },
            },
        )
    }

    fn sleg(delta: Decimal) -> SettledLeg {
        SettledLeg {
            instrument_id: "XSP260706P09032000".into(),
            instrument: leg_key(),
            quantity_delta: delta,
        }
    }

    fn leg_key() -> Instrument {
        Instrument::of_symbol("XSP260706P09032000").unwrap()
    }

    /// Site 1: `filled_by_source` on `LegFilled`. Two `Decimal::MAX` BUY fills
    /// under ONE owning intent (so the by-source arm runs) saturate the
    /// by-source net rather than panicking.
    #[test]
    fn filled_by_source_saturates_instead_of_panicking() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ev(
                1,
                "A",
                EventKind::IntentReceived {
                    intent: combo(iid, "A", Decimal::ONE, PositionIntentEffect::Open),
                },
            ),
            fill(2, "A", iid, Decimal::MAX),
            fill(3, "A", iid, Decimal::MAX),
        ];
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.positions_by_source("A", "seat:demo"),
            vec![held(leg_key(), Decimal::MAX)],
            "by-source net saturates UP (both fills are BUY, so the true sum is +2*MAX)"
        );
    }

    /// Site 2: the aggregate `filled` net on `LegFilled`. INTENT-LESS fills, so
    /// the site-1 by-source arm is skipped and this site is the one under test.
    #[test]
    fn filled_aggregate_saturates_instead_of_panicking() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            fill(1, "A", iid, Decimal::MAX),
            fill(2, "A", iid, Decimal::MAX),
        ];
        let p = Projections::from_events(&evs);
        assert_eq!(p.expected_qty("A", &leg_key()), Decimal::MAX);
    }

    /// Site 2, the NEGATIVE direction: two `Decimal::MAX` SELL fills net to
    /// `-2*MAX`, so the saturation must land on `Decimal::MIN`, not `MAX`. This
    /// is the test that catches a `saturate` that always returns `MAX`.
    #[test]
    fn filled_aggregate_saturates_toward_min_on_a_negative_net() {
        let iid = taji_brokerage::ids::mint("intent");
        let sell = |id: i64| {
            ev(
                id,
                "A",
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                    instrument_id: "XSP260706P09032000".into(),
                    side: Side::Sell,
                    price: Decimal::ONE,
                    quantity: Decimal::MAX,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: format!("e{id}"),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            )
        };
        let p = Projections::from_events(&[sell(1), sell(2)]);
        assert_eq!(p.expected_qty("A", &leg_key()), Decimal::MIN);
    }

    /// Site 3 is the ONE arithmetic in production `projection.rs` that keeps a
    /// bare operator, because `Decimal`'s range is SYMMETRIC. Pinned here so a
    /// future `rust_decimal` whose `MIN` is not `-MAX` (the two's-complement
    /// shape) breaks this test rather than silently reintroducing a panic in the
    /// floored all-Close `held` decrement.
    #[test]
    fn decimal_range_is_symmetric_so_the_floored_held_decrement_cannot_overflow() {
        assert_eq!(Decimal::MIN, -Decimal::MAX, "Decimal is sign-magnitude");
        assert_eq!(Decimal::MIN.abs(), Decimal::MAX, "abs() never overflows");
        // `held` in [0, MAX], `mag` = combo_contracts().abs() in [0, MAX] =>
        // `held - mag` in [-MAX, MAX] = [MIN, MAX]: representable at both ends.
        assert_eq!(Decimal::ZERO.checked_sub(Decimal::MAX), Some(Decimal::MIN));
        assert_eq!(Decimal::MAX.checked_sub(Decimal::ZERO), Some(Decimal::MAX));
    }

    /// Site 4: the `held` gross accumulation on a `Filled` terminal. Two
    /// `Decimal::MAX` opening combos saturate `held` rather than panicking.
    #[test]
    fn held_accumulation_saturates_instead_of_panicking() {
        let mut evs = filled_terminal(1, "A", Decimal::MAX);
        evs.extend(filled_terminal(10, "A", Decimal::MAX));
        let p = Projections::from_events(&evs);
        assert_eq!(p.held_contracts("A", "XSP"), Decimal::MAX);
    }

    /// Site 5: the `filled` net on a `HumanReported` `LegOffset`.
    #[test]
    fn legoffset_filled_saturates_instead_of_panicking() {
        let p = Projections::from_events(&[
            legoffset(1, "A", Decimal::MAX),
            legoffset(2, "A", Decimal::MAX),
        ]);
        assert_eq!(p.expected_qty("A", &leg_key()), Decimal::MAX);
    }

    /// Site 6: the `filled` net on a `ComboSettlement` leg.
    #[test]
    fn settlement_leg_filled_saturates_instead_of_panicking() {
        let p = Projections::from_events(&[
            settlement(1, "A", Decimal::ZERO, vec![sleg(Decimal::MAX)]),
            settlement(2, "A", Decimal::ZERO, vec![sleg(Decimal::MAX)]),
        ]);
        assert_eq!(p.expected_qty("A", &leg_key()), Decimal::MAX);
    }

    /// Site 7: the `held` release SUBTRACTION. `held_release` is documented
    /// `>= 0` but is a bare `Decimal` on a JSONB body, so a journal row carrying
    /// `Decimal::MIN` turns `held - held_release` into an addition of magnitudes.
    /// The saturated result then floors through `.max(ZERO)` unchanged.
    #[test]
    fn settlement_release_subtraction_saturates_instead_of_panicking() {
        let mut evs = filled_terminal(1, "A", Decimal::MAX);
        evs.push(settlement(10, "A", Decimal::MIN, vec![]));
        let p = Projections::from_events(&evs);
        assert_eq!(p.held_contracts("A", "XSP"), Decimal::MAX);
    }

    /// Site 8: `filled_by_source` for a SOURCE-LESS delta, on the
    /// exactly-one-nonzero-source attribution arm.
    #[test]
    fn source_less_delta_attribution_saturates_instead_of_panicking() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ev(
                1,
                "A",
                EventKind::IntentReceived {
                    intent: combo(iid, "A", Decimal::ONE, PositionIntentEffect::Open),
                },
            ),
            fill(2, "A", iid, Decimal::MAX),
            legoffset(3, "A", Decimal::MAX),
        ];
        let p = Projections::from_events(&evs);
        assert_eq!(
            p.positions_by_source("A", "seat:demo"),
            vec![held(leg_key(), Decimal::MAX)],
            "the delta was attributed to the sole nonzero source, saturating"
        );
    }

    /// Site 9a: `position`'s open-leg ACCUMULATION (the `+`). Two OPEN
    /// `Decimal::MAX` combos contribute to the SAME pre-ack leg key.
    #[test]
    fn position_open_leg_accumulation_saturates_and_reports() {
        let mut evs = acked(1, "A", Decimal::MAX, PositionIntentEffect::Open);
        evs.extend(acked(10, "A", Decimal::MAX, PositionIntentEffect::Open));
        let p = Projections::from_events(&evs);
        let key = pre_ack_leg_key();
        // Both legs are SELL, so the true target is -2*MAX -> saturates to MIN.
        let err = p.try_position("A", &key).unwrap_err();
        assert_eq!(err.site, "position");
        assert_eq!(err.saturated, Decimal::MIN);
        assert_eq!(
            p.position("A", &key),
            Decimal::MIN,
            "the infallible wrapper returns the SAME saturated value the fallible door reports"
        );
    }

    /// Site 9b: the `qty * ratio` MULTIPLY that FEEDS site 9a -- the second
    /// operator under the site-9 label.
    ///
    /// **Why it was uncovered, stated plainly.** Every other test here builds its
    /// intent through [`combo`], which hardcodes `ratio: 1`; `qty * 1` is always
    /// representable, so control never entered the multiply's overflow arm and
    /// the battery only ever drove `proj_accumulate`: reverting `checked_mul` to a
    /// bare `*` left every other test green. Green meant uncovered.
    ///
    /// **What this test drives.** A ratio-2 leg carrying `Decimal::MAX` qty,
    /// folded through the real `Projections::from_events` and read through the
    /// real accessors -- nothing here re-implements the arithmetic or constructs
    /// the expected `ProjectionOverflow`. `q` is still ZERO when the multiply
    /// runs (a single open intent, no fills), so the multiply is the ONLY
    /// operator that can overflow on this path: the assertion cannot be
    /// satisfied by the site-9a add. Under a bare `*` this unwinds inside
    /// `from_events`'s consumer with `rust_decimal-1.42.0`
    /// `arithmetic_impls.rs:232 "Multiplication overflowed"`.
    ///
    /// **Both signs are driven** because [`saturate`] keys the sign off the LEFT
    /// operand only -- a rule justified for `+`/`-` and correct for `*` here ONLY
    /// because `Leg::ratio` is a `u32` validated `>= 1`, so the rhs can
    /// never be negative. See [`saturate`]'s doc for that argument in full; this
    /// test is its executable half.
    #[test]
    fn s9b_leg_ratio_multiply_saturates_instead_of_panicking() {
        for (side, expected) in [(Side::Sell, Decimal::MIN), (Side::Buy, Decimal::MAX)] {
            let evs = acked_leg(1, "A", Decimal::MAX, PositionIntentEffect::Open, 2, side);
            let p = Projections::from_events(&evs);

            let err = p.try_position("A", &pre_ack_leg_key()).unwrap_err();
            assert_eq!(err.site, "position");
            assert_eq!(err.account, "A");
            assert_eq!(
                err.saturated, expected,
                "{side:?} x ratio 2 x MAX saturates to the extreme carrying the TRUE \
                 product's sign, not an unconditional MAX"
            );
            assert_eq!(
                p.position("A", &pre_ack_leg_key()),
                expected,
                "the infallible wrapper returns the SAME saturated value the fallible door reports"
            );
        }

        // A REPRESENTABLE ratio > 1 is byte-unchanged from the bare `*`: the
        // guard is a checked multiply, not a saturating no-op that would report
        // an overflow (or drop the ratio) on healthy input.
        let evs = acked_leg(
            1,
            "B",
            Decimal::from(3),
            PositionIntentEffect::Open,
            2,
            Side::Buy,
        );
        assert_eq!(
            Projections::from_events(&evs).try_position("B", &pre_ack_leg_key()),
            Ok(Decimal::from(6)),
            "ratio 2 x qty 3 -> +6 open target"
        );
    }

    /// Site 10: `position_contracts`. The gate's rule-5 OPEN side reads the
    /// fallible door, so the overflow arrives as a typed `ProjectionOverflow`
    /// naming the site, the account and the underlying.
    #[test]
    fn s10_position_contracts_overflow_is_a_typed_error_not_a_panic() {
        let mut evs = acked(1, "A", Decimal::MAX, PositionIntentEffect::Open);
        evs.extend(acked(10, "A", Decimal::MAX, PositionIntentEffect::Open));
        let p = Projections::from_events(&evs);

        let err = p.try_position_contracts("A", "XSP").unwrap_err();
        assert_eq!(err.site, "position_contracts");
        assert_eq!(err.account, "A");
        assert_eq!(err.key, "XSP");
        assert_eq!(err.saturated, Decimal::MAX, "gross exposure saturates UP");
        assert!(
            err.detail.contains("position_contracts") || err.detail.contains("held + open-working"),
            "detail names the accumulator: {}",
            err.detail
        );
        assert_eq!(
            p.position_contracts("A", "XSP"),
            Decimal::MAX,
            "the infallible wrapper delegates to the SAME impl"
        );
        // A healthy fold still returns Ok with the exact value.
        let healthy =
            Projections::from_events(&acked(1, "B", Decimal::from(2), PositionIntentEffect::Open));
        assert_eq!(
            healthy.try_position_contracts("B", "XSP"),
            Ok(Decimal::from(2))
        );
    }

    /// Site 11: `working_all_close_contracts`, reached from rule 5's close branch.
    #[test]
    fn s11_working_all_close_contracts_overflow_is_a_typed_error_not_a_panic() {
        let mut evs = acked(1, "A", Decimal::MAX, PositionIntentEffect::Close);
        evs.extend(acked(10, "A", Decimal::MAX, PositionIntentEffect::Close));
        let p = Projections::from_events(&evs);

        let err = p.try_working_all_close_contracts("A", "XSP").unwrap_err();
        assert_eq!(err.site, "working_all_close_contracts");
        assert_eq!(err.account, "A");
        assert_eq!(err.key, "XSP");
        assert_eq!(err.saturated, Decimal::MAX);
        assert_eq!(p.working_all_close_contracts("A", "XSP"), Decimal::MAX);
        // A healthy fold still returns Ok with the exact value.
        let healthy = Projections::from_events(&acked(
            1,
            "B",
            Decimal::from(3),
            PositionIntentEffect::Close,
        ));
        assert_eq!(
            healthy.try_working_all_close_contracts("B", "XSP"),
            Ok(Decimal::from(3))
        );
    }

    /// The saturation helper's own contract, both directions and both operators.
    /// `saturate` keys the sign off the LEFT operand; a helper that always
    /// returned `MAX` would pass every gross-exposure test above and fail here.
    #[test]
    fn saturation_keys_the_sign_off_the_left_operand() {
        assert_eq!(
            proj_saturating_add(Decimal::MAX, Decimal::ONE, "t", "k"),
            Decimal::MAX
        );
        assert_eq!(
            proj_saturating_add(Decimal::MIN, -Decimal::ONE, "t", "k"),
            Decimal::MIN
        );
        assert_eq!(
            proj_saturating_sub(Decimal::MAX, Decimal::MIN, "t", "k"),
            Decimal::MAX
        );
        assert_eq!(
            proj_saturating_sub(Decimal::MIN, Decimal::MAX, "t", "k"),
            Decimal::MIN
        );
        // Representable operands are byte-unchanged from the bare operators.
        assert_eq!(
            proj_saturating_add(Decimal::from(4), Decimal::from(3), "t", "k"),
            Decimal::from(7)
        );
        assert_eq!(
            proj_saturating_sub(Decimal::from(4), Decimal::from(3), "t", "k"),
            Decimal::ONE
        );
    }
}
