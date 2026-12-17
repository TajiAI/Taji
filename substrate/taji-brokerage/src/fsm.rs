//! The plan-scoped trade FSM: a plan's state DERIVED by folding events, never
//! stored beside the model. `ExitPlan` gains no state — the six pure ops stay
//! path-independent — and nothing here has serde derives, on purpose, for the
//! reason [`crate::state::OrderState`] has none: an unserializable type stays
//! permanently outside the journal's hardening law.
//!
//! Pure: no async, no journal, no venue identity.
//!
//! # Relation to [`crate::state::OrderState`]
//! `OrderState` is per-ORDER. [`PlanState`] is per-PLAN, keyed through a
//! [`PlanBinding`]. Neither wraps the other.
//!
//! # One live residency tier
//! Every exit is supervised — there is no venue-resident edge here
//! (native-pair cancel-on-fill, resting place-then-cancel ordering) because no
//! venue in this tree can reach one. Those are edges a venue-resident tier would add between the
//! states below; the states themselves are complete.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use rust_decimal::Decimal;
use uuid::Uuid;

use crate::order::{ExitPlan, Leg};

/// The exit legs of one tranche are a two-element set, so their order is
/// arbitrary — it exists only to key [`PlanBinding::legs`] deterministically.
/// Implemented here rather than derived on [`Leg`] so the model stays
/// untouched by the FSM's storage needs.
impl PartialOrd for Leg {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Leg {
    fn cmp(&self, other: &Self) -> Ordering {
        fn rank(leg: Leg) -> u8 {
            match leg {
                Leg::Take => 0,
                Leg::Stop => 1,
            }
        }
        rank(*self).cmp(&rank(*other))
    }
}

/// The plan's half of idempotency: which `intent_id` stands for which
/// tranche leg. Minted ONCE per plan and stored; a retry reuses it rather than
/// minting again, which is what makes a resubmit reach the venue's dedupe on
/// the same key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanBinding {
    /// The one composite the plan's entry is, and the plan's tranche id at each
    /// of its tranche indices (`residency::EntryOrder`); `None` for a
    /// Position-anchored plan unless a caller hand-binds a group it placed.
    pub entry: Option<(Uuid, Vec<String>)>,
    /// `(tranche_id, leg) -> intent_id`.
    pub legs: BTreeMap<(String, Leg), Uuid>,
}

impl PlanBinding {
    /// Mint one `intent_id` per exit leg — the target where a tranche has one,
    /// the stop unless it is `stop_off` — beside the caller's entry.
    ///
    /// Construct ONCE per plan. The residency compile is the production
    /// caller; fixtures call it directly.
    pub fn mint(plan: &ExitPlan, entry: Option<(Uuid, Vec<String>)>) -> Self {
        let mut legs = BTreeMap::new();
        for tranche in &plan.tranches {
            if tranche.take.is_some() {
                legs.insert(
                    (tranche.id.clone(), Leg::Take),
                    taji_types::ids::mint("intent"),
                );
            }
            if !tranche.stop_off {
                legs.insert(
                    (tranche.id.clone(), Leg::Stop),
                    taji_types::ids::mint("intent"),
                );
            }
        }
        Self { entry, legs }
    }

    /// The tranche leg this intent stands for, if the plan authored it.
    pub fn leg_of(&self, intent_id: Uuid) -> Option<(&str, Leg)> {
        self.legs
            .iter()
            .find(|(_, bound)| **bound == intent_id)
            .map(|((tranche_id, leg), _)| (tranche_id.as_str(), *leg))
    }

    /// Whether `intent_id` is the plan's entry, and the tranche an entry fill
    /// at `tranche` (`LegFilled::tranche`) is: the one indexed, else the only
    /// one, else `None` for a fill the whole entry takes.
    pub fn entry_tranche_of(&self, intent_id: Uuid, tranche: Option<u32>) -> Option<Option<&str>> {
        let (_, tranches) = self.entry.as_ref().filter(|(id, _)| *id == intent_id)?;
        Some(match (tranche, tranches.as_slice()) {
            (Some(i), _) => tranches.get(i as usize).map(String::as_str),
            (None, [only]) => Some(only.as_str()),
            (None, _) => None,
        })
    }
}

/// Why the shares the plan is drawn over stopped being the shares that exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BasisCause {
    /// An execution on this instrument the plan did not author.
    ExternalFill,
    /// The reconciler discovered an execution nobody had journaled.
    ReconcilerCorrection,
    CorporateAction,
}

/// One tranche's protective position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectionState {
    Armed,
    /// An exit order is routed and not yet confirmed filled.
    ExitInFlight {
        leg: Leg,
    },
    /// The OCO race's window, first-class and by name: one leg filled, its sibling is
    /// still live at the venue and the cancel has not been confirmed. Every
    /// double-exit hazard lives inside this state and nowhere else.
    ExitFilledCancelPending {
        filled: Leg,
    },
    Closed,
}

/// The plan's own standing, distinct from any tranche's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Armed,
    /// The plan stops routing and says why. STICKY — re-arming is
    /// a ceremony (a one-object guardian raise) that does not exist
    /// yet, and a plan that re-armed itself would route against a basis no one
    /// re-approved.
    Suspended(BasisCause),
    Closed,
}

/// A plan's state. Construct with [`PlanState::attach`].
#[derive(Debug, Clone, PartialEq)]
pub struct PlanState {
    pub plan: ExitPlan,
    pub binding: PlanBinding,
    /// `tranche_id -> shares of the entry it has executed`.
    pub entry_filled: BTreeMap<String, Decimal>,
    /// `tranche_id -> ` its protective position.
    pub protection: BTreeMap<String, ProtectionState>,
    pub standing: Standing,
}

/// What the plan wants done, as descriptions: nothing here acts on them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanAction {
    /// The other leg of a tranche whose first leg just filled. PROTECTIVE, not
    /// routing: it reduces exposure, so it survives suspension.
    CancelSibling { tranche_id: String, leg: Leg },
}

fn sibling(leg: Leg) -> Leg {
    match leg {
        Leg::Take => Leg::Stop,
        Leg::Stop => Leg::Take,
    }
}

impl PlanState {
    /// Attach a plan to its binding: every tranche armed, nothing filled.
    pub fn attach(plan: ExitPlan, binding: PlanBinding) -> Self {
        let protection = plan
            .tranches
            .iter()
            .map(|tranche| (tranche.id.clone(), ProtectionState::Armed))
            .collect();
        Self {
            plan,
            binding,
            entry_filled: BTreeMap::new(),
            protection,
            standing: Standing::Armed,
        }
    }

    /// What the plan wants done right now.
    ///
    /// Suspend-not-route holds BY CONSTRUCTION: routing-class actions are
    /// produced by [`Self::routing_actions`], which is reached only while
    /// `standing == Armed`. [`PlanAction::CancelSibling`] is deliberately not
    /// one of them — cancel-on-fill is first-priority and a protective
    /// cancel reduces exposure. Suspension blocks new exposure, never a
    /// protective cancel.
    pub fn actionable(&self) -> Vec<PlanAction> {
        let mut actions: Vec<PlanAction> = self
            .protection
            .iter()
            .filter_map(|(tranche_id, state)| match state {
                ProtectionState::ExitFilledCancelPending { filled } => {
                    Some(PlanAction::CancelSibling {
                        tranche_id: tranche_id.clone(),
                        leg: sibling(*filled),
                    })
                }
                _ => None,
            })
            .collect();
        if self.standing == Standing::Armed {
            actions.extend(self.routing_actions());
        }
        actions
    }

    /// Actions that would put NEW exposure on a venue. Empty — the
    /// supervised tier routes from the residency compile, not from here — and
    /// the seam venue-resident variants land in, inside the `Armed` guard
    /// above rather than beside it.
    fn routing_actions(&self) -> Vec<PlanAction> {
        Vec::new()
    }
}
