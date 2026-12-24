//! The exit-plan rules' driver half: journal what a rule decided, then move the
//! stop it asked for through the paths that already exist.
//!
//! The interpretation is not here — it is `taji_brokerage::rules`, pure and
//! tested in memory. What is here is the join: the ACCOUNT journal, and the
//! wire.
//!
//! # Passive
//!
//! It owns no feed, no subscription, no clock, no timer and no task. Whoever
//! folds fills calls [`RulesDriver::on_target_fill`]; whoever holds prices calls
//! [`RulesDriver::on_tick`]. Both take the observation instant as an argument:
//! an intent carries a `ref_price_asof`, so the instant arrives with the
//! observation it belongs to. The legs no venue holds are handed to
//! [`Exits`], which owns their feed.
//!
//! # Decision before wire
//!
//! A fire journals its own `SeatDecision` row on the SAME account stream the
//! book's fills live on, BEFORE anything reaches a venue — the same ordering
//! `IntentReceived` has against `place_order`. The row's `decision_id` is
//! deterministic, so a crash-refire structurally dedupes rather than doubling.
//! A decision row that landed before a failed actuation is correct and honest:
//! the journal says what was decided, the book says what happened.
//!
//! # Suspension does not stop it
//!
//! A stop move is PROTECTIVE — it reduces exposure — so it follows
//! `PlanAction::CancelSibling`'s precedent and survives `Standing::Suspended`.
//! Suspension blocks NEW exposure, and a fire cannot express any: `RuleFire`
//! carries one stop price and nothing else.
//!
//! # One PATCH per seat (split entry, 2026-09-01)
//!
//! An Order-anchored plan is N brackets, one per target tranche, so N pair
//! seats sit in N different venue-minted groups. A fire that moves several of
//! them issues one stop-only replace per group, addressed through the entry
//! intent the plan's own binding names for that tranche — and a partial move is
//! therefore possible, reported per tranche in `pair_replaces` and
//! `pairs_unmoved` rather than collapsed into one all-or-nothing answer.

use std::collections::HashMap;
use std::sync::Arc;

use rust_decimal::Decimal;
use stadium::actor::{CancelOutcome, ReplaceOutcome, SubmitOutcome};
use stadium::event::{EventKind, NewEvent, TerminalState};
use stadium::journal::Journal;
use taji_brokerage::amend::{AmendRoute, Seat, adjudicate};
use taji_brokerage::capabilities::{ProtectionCapability, Tri};
use taji_brokerage::fsm::PlanState;
use taji_brokerage::intent::{Exec, Instrument, OrderKind, OrderSource, Tif};
use taji_brokerage::order::{ExitPlan, Leg, RuleRef};
use taji_brokerage::residency::{
    self, NativePairSeat, ResidencyCtx, ResidencySplit, ResidentStop, SeatLegs,
};
use taji_brokerage::rules::{Rule, RuleBook, RuleFire};
use taji_brokerage::supervisor::exit_side;
use uuid::Uuid;

use crate::commands::{HumanOrder, Track};
use crate::error::{TradingError, core};
use crate::exits::{Bind, Exits};
use crate::journal::NotifyingJournal;
use crate::model::{may_rest, refusal_of};
use crate::root::TradingRoot;
use taji_brokerage::EquitySession;

/// One protective order this fire replaced, as the decision row records it.
///
/// `old_intent` is `None` for the first order a driver places on a leg: a
/// reprice is a NEW order rather than a retry, so there is no key to reuse and
/// no earlier intent to name.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replacement {
    pub tranche: String,
    pub leg: Leg,
    pub old_intent: Option<Uuid>,
    pub new_intent: Uuid,
}

/// The `detail` payload of a fire's `SeatDecision` row. `deny_unknown_fields`
/// so a stale shape loud-fails on the read side rather than dropping a field.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireDetail {
    /// `DefinitionRef::cite()` — `inline:{name}@sha256:{hex}`.
    pub definition: String,
    pub moved_to: Decimal,
    pub trigger_tranche: String,
    pub replaced: Vec<Replacement>,
    /// Tranches whose stop this fire moved by RE-PRICING the order that already
    /// holds it. They carry no [`Replacement`] row because nothing was replaced
    /// in the sense that field means -- no intent was minted, no binding
    /// re-pointed -- so without this the decision row would say the stop moved
    /// and name nothing that moved it. `moved_to` is the price.
    #[serde(default)]
    pub native_moves: Vec<String>,
}

/// One rule fire, and everything that became of it.
///
/// Every outcome is carried rather than swallowed, on every arm — a rejected
/// replacement means the stop did not move, which is the worst thing this
/// component can do quietly.
#[derive(Debug)]
pub struct RuleFired {
    /// The token journaled: `breakeven_fired` or `trail_moved`.
    pub decision: String,
    pub decision_id: String,
    pub detail: FireDetail,
    /// The venue-held protective this fire retracted, and what the cancel said.
    pub cancelled: Option<Result<CancelOutcome, TradingError>>,
    /// The replacement protective, and what its submit said. `None` when the
    /// cancel did not confirm the old one gone: placing then could leave two
    /// stops over one position, or one over a position its fill closed.
    pub submitted: Option<Result<SubmitOutcome, TradingError>>,
    /// How many levels Taji holds after the rebuild.
    pub supervised: usize,
    /// One row per pair seat this fire asked the venue to re-price: the tranche
    /// and what its PATCH said. Empty = no seat moved, the adjudicated route was
    /// not [`AmendRoute::Native`], or no seat had a bound entry to address.
    ///
    /// A VECTOR because split entry made each tranche its own venue group: N
    /// seats are N asks, and one of them can fail while the others land.
    pub pair_replaces: Vec<(String, Result<ReplaceOutcome, TradingError>)>,
    /// The native re-price of the standalone resting protective, and what it
    /// said. Separate from `pair_replace` because a split can hold both shapes
    /// at once and one field could then only report one of them.
    pub resident_replace: Option<Result<ReplaceOutcome, TradingError>>,
    /// Tranches whose stop this fire moved in the MODEL and did not move at the
    /// venue -- the RESIDUAL after adjudication: an `Unmovable` route, no bound
    /// entry to address, or a native replace that did not come back `Replaced`.
    /// Non-empty is a loud condition, never a quiet one, and it is now PER
    /// TRANCHE: a partial move is possible and is reported as one.
    pub pairs_unmoved: Vec<String>,
    /// The resident stop's tranches when this fire moved it in the model and
    /// not at the venue: its re-price, retract or replacement did not land.
    /// `working_resident` and the binding name the order that may rest: the
    /// old one, or a replacement whose submit is unconfirmed.
    pub resident_unmoved: Vec<String>,
}

/// The two v1 rules, driven over ONE plan on ONE `(account, symbol)`.
///
/// Single-tenant: a plan is drawn over one symbol's shares in one account, and
/// the level set it rebuilds belongs to that pair. A second plan is a second
/// driver.
pub struct RulesDriver {
    account: String,
    symbol: String,
    root: Arc<TradingRoot>,
    journal: Arc<NotifyingJournal>,
    /// The venue's protection declaration and the compile's context, supplied by
    /// the caller: `ExecutionOps::protection()` sits below the root and is not
    /// nameable from here, which is the property `dependency_audit` enforces.
    cap: ProtectionCapability,
    /// `ExecutionOps::supports_replace` for this account's asset class, supplied
    /// by the caller through the same channel `cap` arrives by and for the same
    /// reason: the trait sits below the root and is not nameable from here.
    /// Declared, never probed -- `Unverified` routes like `No` and is never
    /// rendered as one.
    replace_support: Tri,
    ctx: ResidencyCtx,
    exits: Arc<Exits>,
    armed: Option<Armed>,
}

struct Armed {
    state: PlanState,
    book: RuleBook,
    /// `RuleRef -> the tranche whose target fill triggers it`. A fire names its
    /// rule; the decision id keys on that rule's TRIGGER tranche, and a tick
    /// names no tranche at all, so the mapping is kept here rather than
    /// re-derived from a book that does not publish its rules.
    triggers: HashMap<RuleRef, String>,
    /// The venue-resident protective this driver currently has working, if it
    /// placed one. Tracked separately from `PlanBinding.legs` because the
    /// binding is MINTED at attach and names ids nothing ever submitted;
    /// cancelling one of those would be a cancel of an unknown intent.
    working_resident: Option<Uuid>,
}

impl RulesDriver {
    pub fn new(
        root: &Arc<TradingRoot>,
        account: &str,
        symbol: &str,
        cap: ProtectionCapability,
        replace_support: Tri,
        ctx: ResidencyCtx,
    ) -> Result<Self, TradingError> {
        Ok(Self {
            account: account.to_string(),
            symbol: symbol.to_string(),
            root: root
                .handle(account)
                .map(|_| root.clone())
                .ok_or_else(|| TradingError::UnknownAccount(account.to_string()))?,
            journal: root.journal().clone(),
            cap,
            replace_support,
            ctx,
            exits: root.exits().clone(),
            armed: None,
        })
    }

    /// Arm a plan and its rules. Each rule's [`RuleRef`](taji_brokerage::order::RuleRef)
    /// is pushed onto the tranche it triggers on — bookkeeping on the field
    /// `order.rs` already carries and still never interprets.
    ///
    /// A re-arm replaces the plan whole, as `Exits::hold` does, its held legs
    /// bound to the position held now: the plan and its rules together are
    /// the truth about what is owed.
    ///
    /// The composite holding the tranches' pairs is READ off the state's own
    /// binding (`PlanBinding::entry`) rather than passed beside it: a second
    /// copy could only disagree with the binding the fold updates.
    pub fn arm_plan(&mut self, mut state: PlanState, rules: Vec<Rule>) {
        for rule in &rules {
            if let Some(t) = state
                .plan
                .tranches
                .iter_mut()
                .find(|t| t.id == rule.after_fill_of)
                && !t.rules.contains(&rule.id)
            {
                t.rules.push(rule.id.clone());
            }
        }
        let triggers = rules
            .iter()
            .map(|r| (r.id.clone(), r.after_fill_of.clone()))
            .collect();
        let book = RuleBook::arm(state.plan.side, rules);
        let split = self.compile(&state.plan);
        self.hold(&state.plan, &split, Bind::Fresh(OrderSource::Human));
        self.armed = Some(Armed {
            state,
            book,
            triggers,
            working_resident: None,
        });
    }

    /// The plan as this driver now holds it — the binding a caller reads to see
    /// which intent stands for which leg after a fire repriced one.
    pub fn plan(&self) -> Option<&PlanState> {
        self.armed.as_ref().map(|a| &a.state)
    }

    /// A tranche's TARGET filled. Breakeven on that tranche fires; a trail on it
    /// goes active and fires on later ticks.
    pub async fn on_target_fill(
        &mut self,
        tranche_id: &str,
        asof: jiff::Timestamp,
    ) -> Result<Vec<RuleFired>, TradingError> {
        let Some(armed) = self.armed.take() else {
            return Ok(Vec::new());
        };
        let (book, fires) = armed.book.on_target_fill(tranche_id);
        self.armed = Some(Armed { book, ..armed });
        self.apply_all(fires, Trigger::Fill, asof).await
    }

    /// One observed price for `symbol`. A price for another symbol is not this
    /// driver's.
    pub async fn on_tick(
        &mut self,
        symbol: &str,
        price: Decimal,
        asof: jiff::Timestamp,
    ) -> Result<Vec<RuleFired>, TradingError> {
        if symbol != self.symbol {
            return Ok(Vec::new());
        }
        let Some(armed) = self.armed.take() else {
            return Ok(Vec::new());
        };
        let (book, fires) = armed.book.on_tick(price);
        self.armed = Some(Armed { book, ..armed });
        self.apply_all(fires, Trigger::Tick, asof).await
    }

    async fn apply_all(
        &mut self,
        fires: Vec<RuleFire>,
        trigger: Trigger,
        asof: jiff::Timestamp,
    ) -> Result<Vec<RuleFired>, TradingError> {
        let mut out = Vec::with_capacity(fires.len());
        // Emission order, which the ratchet makes order-safe: a later fire can
        // only tighten what an earlier one wrote.
        for fire in fires {
            out.push(self.apply(fire, trigger, asof).await?);
        }
        Ok(out)
    }

    async fn apply(
        &mut self,
        fire: RuleFire,
        trigger: Trigger,
        asof: jiff::Timestamp,
    ) -> Result<RuleFired, TradingError> {
        let armed = self.armed.as_ref().expect("a fire implies an armed plan");
        let px = fire.move_stops_to;
        let trigger_tranche =
            armed.triggers.get(&fire.rule).cloned().ok_or_else(|| {
                TradingError::RuleUnbound(self.symbol.clone(), fire.rule.0.clone())
            })?;

        // 1. Derive, purely, so the row can state what the actuation will do.
        //    (The in-memory model is committed below, after the append: nothing
        //    observes it before then, and an append that fails must not leave a
        //    moved model behind.)
        let next_plan = match trigger {
            Trigger::Fill => armed.state.plan.clone().fire(Some(px)),
            Trigger::Tick => armed.state.plan.clone().tighten_stops(px),
        };
        let before = self.compile(&armed.state.plan);
        let after = self.compile(&next_plan);
        let moved: Vec<String> = armed
            .state
            .plan
            .tranches
            .iter()
            .zip(&next_plan.tranches)
            .filter(|(b, a)| b.stop != a.stop)
            .map(|(_, a)| a.id.clone())
            .collect();

        let side = armed.state.plan.side;
        // The seats this fire moved in the model that sit in a venue-minted
        // group. The route is a function of the venue's declaration and the
        // seat, so it is one answer for all of them; the `from` it judges on is
        // still read off the pre-fire plan rather than assumed.
        let seats_moved: Vec<&NativePairSeat> = after
            .native_pairs
            .iter()
            .filter(|seat| seat.legs != SeatLegs::Take && moved.contains(&seat.tranche_id))
            .collect();
        let pairs_moved: Vec<String> = seats_moved.iter().map(|s| s.tranche_id.clone()).collect();
        let pair_route = seats_moved.first().map(|seat| {
            let tranche = &seat.tranche_id;
            let from = armed
                .state
                .plan
                .tranches
                .iter()
                .find(|t| &t.id == tranche)
                .map_or(px, |t| t.stop);
            let at = match seat.legs {
                SeatLegs::Stop => Seat::Standalone,
                SeatLegs::Pair | SeatLegs::Take => Seat::PairLeg,
            };
            adjudicate(
                self.replace_support,
                self.cap.duplicate_protective_ok,
                at,
                Leg::Stop,
                side,
                from,
                px,
            )
            .route
        });

        let resident = resident_move(&before, &after);
        // Adjudicated BEFORE anything is minted, because the answer decides what
        // gets minted: a native re-price moves the order that already exists, so
        // it mints no intent, re-points no binding and leaves `working_resident`
        // naming the same order.
        let resident_route = match (&resident, before.resident_stop.as_ref()) {
            (Some(_), Some(b)) => Some(
                adjudicate(
                    self.replace_support,
                    self.cap.duplicate_protective_ok,
                    Seat::Standalone,
                    Leg::Stop,
                    side,
                    b.price,
                    px,
                )
                .route,
            ),
            _ => None,
        };
        let resident_native =
            resident_route == Some(AmendRoute::Native) && armed.working_resident.is_some();
        let new_intent = resident
            .as_ref()
            .filter(|_| !resident_native)
            .map(|_| taji_types::ids::mint("intent"));
        let replaced: Vec<Replacement> = match (&resident, new_intent) {
            (Some(rs), Some(new_intent)) => rs
                .tranches
                .iter()
                .map(|tranche| Replacement {
                    tranche: tranche.clone(),
                    leg: Leg::Stop,
                    old_intent: armed.working_resident,
                    new_intent,
                })
                .collect(),
            _ => Vec::new(),
        };
        let native_moves: Vec<String> = match (&resident, resident_native) {
            (Some(rs), true) => rs.tranches.clone(),
            _ => Vec::new(),
        };

        let decision = trigger.token().to_string();
        let decision_id = self.decision_id(trigger, &trigger_tranche, px)?;
        let detail = FireDetail {
            definition: fire.definition.cite(),
            moved_to: px,
            trigger_tranche,
            replaced,
            native_moves,
        };

        // 2. Journal the decision, before any wire.
        self.journal
            .append_money(&[NewEvent::new(
                self.account.clone(),
                asof,
                EventKind::SeatDecision {
                    source: exit(),
                    decision_id: decision_id.clone(),
                    decision: decision.clone(),
                    detail: serde_json::to_value(&detail).expect("the fire detail serializes"),
                },
            )])
            .await
            .map_err(core)?;

        // 3. Commit the model. The binding moves to the new intent only once
        //    the venue may hold it, below.
        self.armed.as_mut().expect("still armed").state.plan = next_plan;

        // 4. Actuate through the seams that already exist. ONE PATCH PER
        //    TRANCHE: a multibracket's stops are one per tranche, and an ask
        //    names the tranche whose stop it moves.
        let mut pair_replaces = Vec::new();
        if pair_route == Some(AmendRoute::Native) {
            for tranche in &pairs_moved {
                let entry = self.armed.as_ref().and_then(|a| {
                    let (id, tranches) = a.state.binding.entry.as_ref()?;
                    Some((*id, tranches.iter().position(|t| t == tranche)?))
                });
                let Some((entry, at)) = entry else {
                    continue;
                };
                let outcome = self
                    .root
                    .replace_as(
                        &exit(),
                        &self.account,
                        entry,
                        Some((at, Leg::Stop)),
                        px,
                        MOVED_BY_RULE,
                    )
                    .await;
                pair_replaces.push((tranche.clone(), outcome));
            }
        }
        // The residual, per tranche. A PATCH addresses ONE group's stop leg, so
        // a partial move is possible and is reported as one -- a seat with no
        // bound entry, or one whose ask did not come back `Replaced`, is
        // unmoved, and its siblings are unaffected by that. A failed native
        // replace still does NOT fall back to cancel-then-place in the same
        // fire. For the ambiguous error kinds that is because the fallback
        // would be a second wire action taken on an ambiguous first one; a
        // `NotReplaceable` refusal is determinate and carries no such hazard,
        // so the reason there -- and now the primary one -- is journal truth:
        // the route is adjudicated BEFORE the `SeatDecision` row is
        // written, so a mid-fire degrade would mint an intent after that row
        // and leave the journal describing a native move that never happened.
        // The model has moved, the venue has not, and this list says so.
        let pairs_unmoved: Vec<String> = pairs_moved
            .iter()
            .filter(|tranche| {
                !pair_replaces.iter().any(|(t, outcome)| {
                    t == *tranche && matches!(outcome, Ok(ReplaceOutcome::Replaced { .. }))
                })
            })
            .cloned()
            .collect();
        if !pairs_unmoved.is_empty() {
            log::error!(
                "rule fire on {account}/{symbol}: the stop moved to {px} in the model but \
                 {pairs_unmoved:?} rest in a venue-minted pair that did not move at the venue \
                 (route {pair_route:?}, replace support {support:?}, outcomes {outcomes})",
                account = self.account,
                symbol = self.symbol,
                support = self.replace_support,
                outcomes = (pair_replaces.iter())
                    .map(|(tranche, outcome)| format!("{tranche}: {}", said(outcome)))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            let refused: Vec<String> = pair_replaces
                .iter()
                .filter_map(|(t, outcome)| match outcome {
                    Ok(ReplaceOutcome::NotReplaceable { detail }) => {
                        Some(format!("{t} ({detail})"))
                    }
                    _ => None,
                })
                .collect();
            if !refused.is_empty() {
                log::error!(
                    "rule fire on {}/{}: the venue REFUSED the stop PATCH for {refused:?} -- \
                     those orders are in a status it cannot replace, so they rest at their old \
                     terms while the model has moved without them",
                    self.account,
                    self.symbol,
                );
            }
        }

        // The standalone resting protective, re-priced in place where the venue
        // replaces: no cancel, no new intent, no binding move -- the order that
        // is already covering the shares simply carries a tighter price.
        let mut resident_replace = None;
        if let Some(old) = armed_resident_native(resident_native, self.armed.as_ref()) {
            let outcome = self
                .root
                .replace_as(&exit(), &self.account, old, None, px, MOVED_BY_RULE)
                .await;
            if let Ok(ReplaceOutcome::NotReplaceable { detail }) = &outcome {
                log::error!(
                    "rule fire on {}/{}: the venue REFUSED the PATCH ({detail}) for the \
                     resting protective {old} -- it is in a status the venue cannot replace, so \
                     it rests at its old terms while the model has moved to {px} without it",
                    self.account,
                    self.symbol
                );
            } else if !matches!(outcome, Ok(ReplaceOutcome::Replaced { .. })) {
                log::error!(
                    "rule fire on {}/{}: the resting protective {old} did NOT move to {px} at the \
                     venue: {}",
                    self.account,
                    self.symbol,
                    said(&outcome)
                );
            }
            resident_replace = Some(outcome);
        }
        let mut resident_unmoved = match (&resident, &resident_replace) {
            (Some(rs), Some(outcome))
                if !matches!(outcome, Ok(ReplaceOutcome::Replaced { .. })) =>
            {
                rs.tranches.clone()
            }
            _ => Vec::new(),
        };
        let mut cancelled = None;
        let mut submitted = None;
        if let (Some(rs), Some(new_intent)) = (&resident, new_intent) {
            let old = self.armed.as_ref().and_then(|a| a.working_resident);
            let on = vec![self.symbol.clone()];
            // Before the cancel: a close of the symbol leaves the old stop to it.
            let cleared = (self.exits.clearances()).in_stead(&self.account, on, None);
            if let Err(err) = &cleared {
                log::warn!(
                    "rule fire on {}/{}: the resting protective stop is not moved to {}: {err}",
                    self.account,
                    self.symbol,
                    rs.price
                );
            }
            let mut retracted = cleared.is_ok();
            if let Some(old) = old.filter(|_| cleared.is_ok()) {
                let outcome = self
                    .root
                    .cancel_as(&exit(), &self.account, old, "exit-plan rule moved the stop")
                    .await;
                retracted = gone(&outcome);
                if !retracted {
                    log::error!(
                        "rule fire on {}/{}: the resting protective {old} was NOT confirmed \
                         cancelled, so no stop at {} is placed beside it: {}",
                        self.account,
                        self.symbol,
                        rs.price,
                        said(&outcome)
                    );
                }
                cancelled = Some(outcome);
            }
            if let (true, Ok(cleared)) = (retracted, &cleared) {
                let order = self.stop_order(rs.price, rs.qty, asof);
                let placed = self
                    .root
                    .place_phased(exit(), new_intent, order, Track::Ack, cleared)
                    .await;
                // Anything but a refusal may rest: the binding follows it, so
                // the next fire's cancel retracts it before placing again.
                let may_hold = match &placed {
                    Ok(placed) => refusal_of(&placed.outcome).is_none(),
                    Err(err) => may_rest(err),
                };
                let outcome = placed
                    .map(|placed| placed.outcome)
                    .map_err(TradingError::from);
                if may_hold {
                    let armed = self.armed.as_mut().expect("still armed");
                    armed.working_resident = Some(new_intent);
                    for r in &detail.replaced {
                        armed
                            .state
                            .binding
                            .legs
                            .insert((r.tranche.clone(), r.leg), r.new_intent);
                    }
                }
                if !matches!(outcome, Ok(SubmitOutcome::Accepted { .. })) {
                    log::error!(
                        "rule fire on {}/{}: the replacement stop at {} is NOT confirmed at the \
                         venue: {}",
                        self.account,
                        self.symbol,
                        rs.price,
                        said(&outcome)
                    );
                }
                submitted = Some(outcome);
            }
            if !matches!(submitted, Some(Ok(SubmitOutcome::Accepted { .. }))) {
                resident_unmoved = rs.tranches.clone();
            }
        }

        // The legs no venue holds: rebuild the held set from the new split.
        let armed = self.armed.as_ref().expect("still armed");
        self.hold(&armed.state.plan, &after, Bind::Keep);

        Ok(RuleFired {
            decision,
            decision_id,
            detail,
            cancelled,
            submitted,
            supervised: after.supervised.len(),
            pair_replaces,
            resident_replace,
            pairs_unmoved,
            resident_unmoved,
        })
    }

    /// Deterministic, and account-free: `dedupe_keys` adds the stream and the
    /// source when it builds the key, so a crash that re-takes the same decision
    /// dedupes structurally instead of appending a second row.
    fn decision_id(
        &self,
        trigger: Trigger,
        tranche_id: &str,
        px: Decimal,
    ) -> Result<String, TradingError> {
        let armed = self.armed.as_ref().expect("a fire implies an armed plan");
        let target = armed
            .state
            .binding
            .legs
            .get(&(tranche_id.to_string(), Leg::Take))
            .ok_or_else(|| {
                TradingError::RuleUnbound(self.symbol.clone(), tranche_id.to_string())
            })?;
        Ok(match trigger {
            Trigger::Fill => format!("rule:breakeven:{target}"),
            // Each ratchet step is a distinct fact; the same step re-taken is
            // the same fact and dedupes.
            Trigger::Tick => format!("rule:trail:{target}:{}", px.normalize()),
        })
    }

    /// Hand Taji the legs no venue holds. A refused feed is
    /// logged: the fire itself already landed.
    fn hold(&self, plan: &ExitPlan, split: &ResidencySplit, bind: Bind) {
        let held = self.exits.hold(
            &self.account,
            &self.symbol,
            taji_brokerage::supervisor::levels(plan, split),
            bind,
        );
        if let Err(err) = held {
            log::warn!(
                "rules on {}/{}: the held legs: {err}",
                self.account,
                self.symbol
            );
        }
    }

    fn compile(&self, plan: &ExitPlan) -> ResidencySplit {
        residency::compile(plan, &self.cap, &self.ctx)
    }

    fn stop_order(&self, price: Decimal, qty: Decimal, asof: jiff::Timestamp) -> HumanOrder {
        HumanOrder {
            hedge_ref: None,
            account: self.account.clone(),
            // The gate prices from what the caller saw; a protective stop's own
            // trigger price is the number its notional is worth measuring.
            ref_price: price,
            ref_price_asof: asof,
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: self.symbol.clone(),
                },
                side: exit_side(
                    self.armed
                        .as_ref()
                        .expect("a replacement implies an armed plan")
                        .state
                        .plan
                        .side,
                ),
                qty,
                entry: Some(Exec::Stop(price)),
                exits: Vec::new(),
                // A protective rests until it is cancelled or replaced. Expiry
                // at the close would need a clock.
                tif: Tif::Gtc,
                // The venue refuses the flag on anything but a limit.
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }
}

/// Which fold produced a fire. It decides the plan operation, the decision
/// token and the shape of the decision id — three things that must agree, so
/// they are read off one value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trigger {
    Fill,
    Tick,
}

impl Trigger {
    fn token(self) -> &'static str {
        match self {
            Trigger::Fill => "breakeven_fired",
            Trigger::Tick => "trail_moved",
        }
    }
}

/// The one reason string every rule-driven amend gives the journal.
const MOVED_BY_RULE: &str = "exit-plan rule moved the stop";

/// A venue's answer for a log line: an error in its words, an outcome as
/// stadium names it (it has no other form).
fn said<T: std::fmt::Debug>(outcome: &Result<T, TradingError>) -> String {
    match outcome {
        Ok(outcome) => format!("{outcome:?}"),
        Err(err) => err.to_string(),
    }
}

/// Whether a cancel left nothing of the old order working and nothing of it
/// filled, so a replacement covers the same shares alone. A fill, even a
/// partial one, sold shares the replacement would sell again.
fn gone(outcome: &Result<CancelOutcome, TradingError>) -> bool {
    matches!(
        outcome,
        Ok(CancelOutcome::Canceled
            | CancelOutcome::AlreadyTerminal(
                TerminalState::Canceled | TerminalState::Rejected | TerminalState::Expired
            ))
    )
}

/// Who a rule fire acts as: the human's plan, worked by Taji.
fn exit() -> OrderSource {
    OrderSource::Exit(Box::new(OrderSource::Human))
}

/// The resting protective to re-price in place, if that is this fire's route.
fn armed_resident_native(native: bool, armed: Option<&Armed>) -> Option<Uuid> {
    native.then(|| armed?.working_resident).flatten()
}

/// The venue-resident stop of `after`, if this fire moved it. A price change is
/// the whole test: the resident stop is ONE order over the covered shares at the
/// outermost stop line, so its price moving IS the leg moving.
fn resident_move<'a>(
    before: &ResidencySplit,
    after: &'a ResidencySplit,
) -> Option<&'a ResidentStop> {
    let rs = after.resident_stop.as_ref()?;
    (before.resident_stop.as_ref().map(|b| b.price) != Some(rs.price)).then_some(rs)
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use stadium::event::TerminalSource;
    use taji_brokerage::InstrumentClass;
    use taji_brokerage::capabilities::RestingProtective;
    use taji_brokerage::error::BrokerageError;
    use taji_brokerage::execution::{InstrumentPosition, OrderSnapshot};
    use taji_brokerage::fsm::PlanBinding;
    use taji_brokerage::intent::{OrderIntent, Side};
    use taji_brokerage::order::{PlanAnchor, Tranche};
    use taji_brokerage::residency::PositionStructure;
    use taji_brokerage::traits::ExecutionOps;

    use super::*;
    use crate::config::{AccountConfig, Arm, Carry, TradingConfig};
    use crate::hub::fake::{FakeStream, hub_over};

    const ACCOUNT: &str = "SIM";
    const SYMBOL: &str = "AAPL";

    fn d(n: i64) -> Decimal {
        Decimal::new(n, 0)
    }

    async fn root(dir: &std::path::Path) -> Arc<TradingRoot> {
        root_on(dir, Carry::hub(hub_over(FakeStream::new()))).await
    }

    async fn root_on(dir: &std::path::Path, carry: Carry) -> Arc<TradingRoot> {
        TradingRoot::boot(&TradingConfig {
            carry: Some(carry),
            state_dir: dir.to_path_buf(),
            vault: None,
            egress: taji_brokerage::egress::Egress::new(),
            accounts: vec![AccountConfig {
                account: ACCOUNT.to_string(),
                arm: Arm::Sim,
                hash: String::new(),
                tail: String::new(),
            }],
            reconcile_cadence: Duration::from_secs(3600),
            seat_gates: Vec::new(),
            signed_holds: Vec::new(),
        })
        .await
        .expect("the sim arms")
    }

    /// A long 200 over a stop at 90: breakeven to 100 after TP1, a trail two
    /// under the print after TP2, the stop resting at the venue.
    fn driver(root: &Arc<TradingRoot>) -> RulesDriver {
        let cap = ProtectionCapability {
            resting_protective: RestingProtective::Yes,
            ..ProtectionCapability::default()
        };
        let ctx = ResidencyCtx {
            class: InstrumentClass::Equity,
            structure: PositionStructure::SingleLeg,
            placement_et_min: None,
        };
        let mut driver = RulesDriver::new(root, ACCOUNT, SYMBOL, cap, Tri::Unverified, ctx)
            .expect("the booted account has a handle");
        let plan = ExitPlan::from_tranches(
            PlanAnchor::Position { qty: d(200) },
            Side::Buy,
            d(1),
            vec![
                Tranche::take("tp1", d(50), d(105), d(90)),
                Tranche::take("tp2", d(50), d(110), d(90)),
                Tranche::runner("run", d(100), d(90)),
            ],
        )
        .expect("the fixture conserves");
        let binding = PlanBinding::mint(&plan, None);
        driver.arm_plan(
            PlanState::attach(plan, binding),
            vec![
                Rule::breakeven_at(RuleRef("be".into()), "tp1", d(100)),
                Rule::trail_after(RuleRef("tr".into()), "tp2", d(2)).expect("a positive offset"),
            ],
        );
        driver
    }

    fn resident(driver: &RulesDriver) -> Option<Uuid> {
        driver.armed.as_ref()?.working_resident
    }

    async fn intents(root: &TradingRoot) -> Vec<Uuid> {
        root.read_model()
            .events(ACCOUNT)
            .await
            .expect("the stream reads")
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::IntentReceived { intent } => Some(intent.intent_id),
                _ => None,
            })
            .collect()
    }

    async fn append(root: &TradingRoot, kind: EventKind) {
        root.journal()
            .append_money(&[NewEvent::new(ACCOUNT, taji_types::clock::now(), kind)])
            .await
            .expect("the row lands");
    }

    /// Breakeven places the first resident stop; TP2 then arms the trail and a
    /// print at 120 moves the resident to 118, retracting the first.
    async fn move_again(driver: &mut RulesDriver) -> RuleFired {
        let now = taji_types::clock::now();
        assert!(
            driver
                .on_target_fill("tp2", now)
                .await
                .expect("applied")
                .is_empty()
        );
        let mut fired = driver.on_tick(SYMBOL, d(120), now).await.expect("applied");
        assert_eq!(fired.len(), 1, "{fired:?}");
        fired.remove(0)
    }

    #[tokio::test]
    async fn a_confirmed_cancel_re_places_the_resident_stop() {
        let dir = tempfile::tempdir().unwrap();
        let root = root(dir.path()).await;
        let mut driver = driver(&root);
        driver
            .on_target_fill("tp1", taji_types::clock::now())
            .await
            .expect("applied");
        let first = resident(&driver).expect("breakeven placed the resident stop");

        let fire = move_again(&mut driver).await;
        assert!(
            matches!(fire.cancelled, Some(Ok(CancelOutcome::Canceled))),
            "{fire:?}"
        );
        assert!(
            matches!(fire.submitted, Some(Ok(SubmitOutcome::Accepted { .. }))),
            "{fire:?}"
        );
        let second = resident(&driver).expect("a resident");
        assert_ne!(second, first);
        assert_eq!(intents(&root).await, vec![first, second]);
        assert!(fire.resident_unmoved.is_empty(), "{fire:?}");
    }

    /// A close of the symbol out as a rule fires owns the resident stop's
    /// withdrawal; one that filled already sold the shares, and a fresh sell
    /// stop over a flat position would open a short; one whose cancel is
    /// unresolved may still be live, and a second could sell the shares twice.
    #[tokio::test]
    async fn a_resident_stop_is_not_re_placed_unless_the_old_one_is_confirmed_gone() {
        for case in ["close active", "already filled", "cancel unresolved"] {
            let dir = tempfile::tempdir().unwrap();
            let root = root(dir.path()).await;
            let mut driver = driver(&root);
            let (kept, fire) = match case {
                "close active" => {
                    driver
                        .on_target_fill("tp1", taji_types::clock::now())
                        .await
                        .expect("applied");
                    let first = resident(&driver).expect("breakeven placed the resident stop");
                    let account = driver.account.clone();
                    let close = (root.exits().clearances()).close(&account, SYMBOL, Side::Sell);
                    let fire = move_again(&mut driver).await;
                    drop(close);
                    assert!(
                        fire.cancelled.is_none() && fire.submitted.is_none(),
                        "{case}: {fire:?}"
                    );
                    (first, fire)
                }
                "already filled" => {
                    driver
                        .on_target_fill("tp1", taji_types::clock::now())
                        .await
                        .expect("applied");
                    let first = resident(&driver).expect("breakeven placed the resident stop");
                    append(
                        &root,
                        EventKind::OrderTerminated {
                            intent_id: first,
                            order_id: "filled".into(),
                            state: TerminalState::Filled,
                            terminal_source: TerminalSource::BrokerWire,
                            broker: "sim".into(),
                            why: None,
                        },
                    )
                    .await;
                    let fire = move_again(&mut driver).await;
                    assert!(
                        matches!(
                            fire.cancelled,
                            Some(Ok(CancelOutcome::AlreadyTerminal(TerminalState::Filled)))
                        ),
                        "{case}: {fire:?}"
                    );
                    assert!(fire.submitted.is_none(), "{case}: {fire:?}");
                    (first, fire)
                }
                "cancel unresolved" => {
                    // An intent on file the venue never acked: its cancel cannot resolve.
                    let unacked = OrderIntent {
                        hedge_ref: None,
                        intent_id: taji_types::ids::mint("intent"),
                        account: ACCOUNT.to_string(),
                        source: exit(),
                        ref_price: d(90),
                        ref_price_asof: taji_types::clock::now(),
                        kind: driver
                            .stop_order(d(90), d(150), taji_types::clock::now())
                            .kind,
                    };
                    let old = unacked.intent_id;
                    append(&root, EventKind::IntentReceived { intent: unacked }).await;
                    driver.armed.as_mut().unwrap().working_resident = Some(old);
                    let mut fired = driver
                        .on_target_fill("tp1", taji_types::clock::now())
                        .await
                        .expect("applied");
                    let fire = fired.remove(0);
                    assert!(
                        matches!(fire.cancelled, Some(Ok(CancelOutcome::Unresolved { .. }))),
                        "{case}: {fire:?}"
                    );
                    assert!(fire.submitted.is_none(), "{case}: {fire:?}");
                    (old, fire)
                }
                _ => unreachable!(),
            };
            assert_eq!(
                intents(&root).await,
                vec![kept],
                "{case}: no second sell stop"
            );
            assert_eq!(resident(&driver), Some(kept), "{case}");
            let binding = &driver.plan().unwrap().binding;
            assert!(
                fire.detail
                    .replaced
                    .iter()
                    .all(|r| binding.legs.get(&(r.tranche.clone(), Leg::Stop))
                        != Some(&r.new_intent)),
                "{case}: the binding names no order that was never placed"
            );
            assert!(!fire.resident_unmoved.is_empty(), "{case}: {fire:?}");
        }
    }

    /// A venue that holds the `.1`th order placed (from 0) but whose answer
    /// is lost: the submit's error is ambiguous, the stop rests.
    struct LostReply(Arc<dyn ExecutionOps>, usize, AtomicUsize);

    impl ExecutionOps for LostReply {
        fn broker_id(&self) -> &'static str {
            self.0.broker_id()
        }
        fn capabilities(&self) -> taji_brokerage::capabilities::CapabilityMatrix {
            self.0.capabilities()
        }
        fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
            self.0.expected_ref(intent)
        }
        fn lists_every_placed_ref(&self) -> bool {
            self.0.lists_every_placed_ref()
        }
        fn place_order(
            &self,
            token: &str,
            intent: &OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            let lost = self.2.fetch_add(1, Ordering::SeqCst) == self.1;
            let placed = self.0.place_order(token, intent);
            Box::pin(async move {
                let placed = placed.await?;
                if lost {
                    return Err(BrokerageError::AckedUnconfirmed(format!(
                        "{} rests; its answer was lost",
                        placed.order_id
                    )));
                }
                Ok(placed)
            })
        }
        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.0.order_status(token, order_id)
        }
        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            self.0.orders_since(token, account, since)
        }
        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            self.0.positions(token, account)
        }
        fn cancel_order(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            self.0.cancel_order(token, order_id)
        }
    }

    /// The replacement's answer was lost but the venue holds it: the next
    /// fire retracts it before placing, never stacks a third stop beside it.
    #[tokio::test]
    async fn a_replacement_whose_submit_is_ambiguous_is_the_one_retracted_next() {
        let dir = tempfile::tempdir().unwrap();
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let mut carry = Carry::hub(hub_over(FakeStream::new()));
        carry.brokers.insert(
            ACCOUNT.to_string(),
            Arc::new(LostReply(sim, 1, AtomicUsize::new(0))),
        );
        let root = root_on(dir.path(), carry).await;
        let mut driver = driver(&root);
        driver
            .on_target_fill("tp1", taji_types::clock::now())
            .await
            .expect("applied");
        let first = resident(&driver).expect("breakeven placed the resident stop");

        let fire = move_again(&mut driver).await;
        assert!(
            fire.detail
                .replaced
                .iter()
                .all(|r| r.old_intent == Some(first)),
            "{fire:?}"
        );
        assert!(
            matches!(fire.cancelled, Some(Ok(CancelOutcome::Canceled))),
            "{fire:?}"
        );
        assert!(matches!(fire.submitted, Some(Err(_))), "{fire:?}");
        let held = intents(&root).await;
        assert_eq!(held.len(), 2, "{held:?}");
        let second = held[1];
        assert_eq!(resident(&driver), Some(second), "the order that may rest");
        let binding = &driver.plan().unwrap().binding;
        assert!(
            fire.detail
                .replaced
                .iter()
                .all(|r| binding.legs.get(&(r.tranche.clone(), r.leg)) == Some(&second)),
            "the binding names the order that may rest"
        );

        let fired = driver
            .on_tick(SYMBOL, d(125), taji_types::clock::now())
            .await
            .expect("applied");
        assert_eq!(fired.len(), 1, "{fired:?}");
        let next = &fired[0];
        assert!(
            next.detail
                .replaced
                .iter()
                .all(|r| r.old_intent == Some(second)),
            "the cancel retracts the order that may rest: {next:?}"
        );
        assert!(
            matches!(next.cancelled, Some(Ok(CancelOutcome::Canceled))),
            "{next:?}"
        );
    }
}
