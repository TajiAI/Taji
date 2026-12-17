//! Neutral multi-leg order state machine. Folds a per-intent event stream into
//! one neutral terminal + per-leg position truth. THE novel correctness surface
//! of the engine. Invariants: idempotent replay, no double-count, monotone
//! terminal, per-leg qty conservation.
//!
//! ## Contract
//! - The fold is TOTAL: no panic, no Result. Contradictions are DATA
//!   (`anomalies`), consumed by the reconciler's pre-pass, which reserves the
//!   pass (`PassFindings::Reserved`) for any intent kind.
//!   A panic here would crash boot-replay on a classifiable incident.
//! - Dedup precedes legality: an already-seen execution_id / ack order_id /
//!   terminal label is a benign no-op in ANY state, including terminal.
//! - Executions are facts, terminals are claims, facts outrank claims:
//!   genuinely-new fills ALWAYS fold into the legs (projections and flatten
//!   paths need true exposure precisely when the history is contradictory),
//!   but for one whose quantity or cost `Decimal` cannot hold, an anomaly;
//!   `state` resolves Filled from complete legs above any claim label.
//! - Anomalies are keyed by the offending event's identity, so re-delivery
//!   never double-records: fold(S ++ S) == fold(S) by FULL struct equality.

use crate::event::{EventKind, TerminalState};
use rust_decimal::Decimal;
use std::collections::{BTreeMap, BTreeSet};
#[cfg(test)]
use taji_brokerage::FillSource;

/// THE order-state enum, re-exported at its historical path. Its definition
/// moved to the vocabulary crate (`taji_brokerage::state`) because the push-path
/// payload `OrderStateUpdate` needs it and that crate cannot import from this one.
/// Every `stadium::lifecycle::OrderState` path in this crate and in the venue
/// compiles unchanged; there is one type, not two.
pub use taji_brokerage::OrderState;

/// A journal-bound terminal CLAIM widens into the resolved-truth vocabulary.
/// Total and trivial -- `TerminalState` is a strict subset of `OrderState`.
///
/// There is deliberately NO reverse conversion. `OrderState` carries
/// non-terminal positions (`PendingIntent`, `Acked`, `PartiallyFilled`) that
/// must never reach a journal row, and it is DERIVED truth where executions
/// outrank claims -- so mapping backwards would either lose that precedence or
/// smuggle a non-terminal into the claim vocabulary. The one direction is the
/// whole point of keeping the two types distinct.
impl From<TerminalState> for OrderState {
    fn from(t: TerminalState) -> Self {
        match t {
            // Claim honored even when legs lag: the reconciler's Phase D audits
            // local-vs-broker divergence, this fold does not paper over it.
            TerminalState::Filled => OrderState::Filled,
            TerminalState::Canceled => OrderState::Canceled,
            TerminalState::Rejected => OrderState::Rejected,
            TerminalState::Expired => OrderState::Expired,
            TerminalState::Unknown => OrderState::Unknown,
            TerminalState::PartiallyFilled => OrderState::TerminalPartial,
        }
    }
}

/// What `apply` did with one event. `Contradicted` also appends an `Anomaly`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    Applied,
    BenignDuplicate,
    Contradicted,
    Ignored,
}

/// Genuinely-new information that contradicts established truth. Deliberately
/// NOT non_exhaustive: the reconciler matches exhaustively, so adding a class
/// forces an explicit classification decision (fail-closed by construction).
#[derive(Debug, Clone, PartialEq)]
pub enum Anomaly {
    /// New execution delivered for an order the broker rejected.
    FillAfterReject {
        option_id: String,
        execution_id: String,
        quantity: Decimal,
    },
    /// Rejected claim delivered while executions already exist locally.
    RejectAfterFill { filled_legs: usize },
    /// A leg's deduped quantity exceeds target_qty x ratio.
    OverFill {
        option_id: String,
        execution_id: String,
        filled_qty: Decimal,
        target: Decimal,
    },
    /// Execution for an option_id that is not a leg of this order.
    UnknownLeg {
        option_id: String,
        execution_id: String,
    },
    /// Second, DIFFERENT broker order_id acked for one intent (double-submit class).
    ConflictingAck {
        canonical_order_id: String,
        new_order_id: String,
    },
    /// Terminal claim contradicting the effective terminal at delivery time.
    ConflictingTerminalClaim {
        kept: TerminalState,
        rejected: TerminalState,
    },
    /// Execution whose quantity or cost leaves `Decimal`'s range: folded into
    /// no leg.
    OutOfRange {
        option_id: String,
        execution_id: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct LegFill {
    pub filled_qty: Decimal,
    /// Exact cost accumulator (sum of price x qty). Division is deferred to
    /// `avg_price()` so the stored value is invariant under commit-order
    /// permutation (an incremental weighted mean re-rounds at every step).
    pub cost: Decimal,
    /// 0 = sentinel for a leg NOT in the order (UnknownLeg anomaly recorded).
    pub target_ratio: u32,
}

impl LegFill {
    pub fn avg_price(&self) -> Decimal {
        if self.filled_qty.is_zero() {
            Decimal::ZERO
        } else {
            self.cost / self.filled_qty
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderLifecycle {
    pub target_qty: Decimal,
    /// Resolved by precedence: execution-derived Filled > installed claim >
    /// execution progress. A composite's executions never derive Filled: its
    /// entry's fill reads PartiallyFilled until the terminal claims the group.
    /// Recomputed after every apply.
    pub state: OrderState,
    /// The installed terminal claim (first-writer-wins; Unknown is lattice
    /// bottom). Retained even when execution truth overrides the label.
    pub terminal_claim: Option<TerminalState>,
    pub legs: BTreeMap<String, LegFill>,
    /// A composite (bracket, OTO, multibracket, OCO): `legs` are its entry's,
    /// and exits rest past the entry's fill, so only a terminal closes it.
    pub exits_rest: bool,
    /// Non-empty => the reconciler reserves the pass on this intent.
    pub anomalies: Vec<Anomaly>,
    /// A `FillCorrected` lowered a fill: a `Filled` claim the legs fall short
    /// of was busted, not outrun by fills still to land.
    pub busted: bool,
    seen_executions: BTreeSet<String>,
    seen_ack_order_ids: BTreeSet<String>,
    canonical_order_id: Option<String>,
    seen_claims: Vec<TerminalState>,
    /// Venue order ids an `OrderReplaced` retired. A terminal on one of these is
    /// a fact about an order that no longer exists, so it must not install a
    /// claim and must not read as a contradiction.
    superseded_order_ids: BTreeSet<String>,
    /// Each fill by the id it was journaled under, the first of its correction
    /// chain: its leg, price and quantity as last corrected.
    fills: BTreeMap<String, (String, Decimal, Decimal)>,
}

impl OrderLifecycle {
    /// Fold a per-intent event stream (commit order) into the lifecycle.
    /// TOTAL: defined for every event sequence, every prefix, every
    /// re-delivery interleaving. Never panics, never errors.
    pub fn fold(
        target_qty: Decimal,
        leg_ratios: &BTreeMap<String, u32>,
        events: &[EventKind],
        exits_rest: bool,
    ) -> Self {
        let legs = leg_ratios
            .iter()
            .map(|(opt, r)| {
                (
                    opt.clone(),
                    LegFill {
                        filled_qty: Decimal::ZERO,
                        cost: Decimal::ZERO,
                        target_ratio: *r,
                    },
                )
            })
            .collect();
        let mut lc = OrderLifecycle {
            target_qty,
            state: OrderState::PendingIntent,
            terminal_claim: None,
            legs,
            exits_rest,
            anomalies: Vec::new(),
            busted: false,
            seen_executions: BTreeSet::new(),
            seen_ack_order_ids: BTreeSet::new(),
            canonical_order_id: None,
            seen_claims: Vec::new(),
            superseded_order_ids: BTreeSet::new(),
            fills: BTreeMap::new(),
        };
        for ev in events {
            lc.apply(ev);
        }
        lc
    }

    /// Streaming form. Classifies THEN mutates in one path (no drift between
    /// a legality check and the application, the bug class the old
    /// panic-based transition-legality check had).
    pub fn apply(&mut self, ev: &EventKind) -> Disposition {
        let d = match ev {
            EventKind::OrderAcked { order_id, .. } => self.apply_ack(order_id),
            EventKind::LegFilled {
                instrument_id,
                price,
                quantity,
                execution_id,
                ..
            } => self.apply_fill(instrument_id, *price, *quantity, execution_id),
            EventKind::OrderTerminated {
                order_id, state, ..
            } => self.apply_terminal(order_id, *state),
            // The request-before-wire row states an ASK, never an outcome, so
            // nothing about this order's truth has changed yet -- the
            // `CancelRequested` disposition exactly.
            EventKind::ReplaceRequested { .. } => Disposition::Ignored,
            EventKind::OrderReplaced {
                old_order_id,
                new_order_id,
                ..
            } => self.apply_replaced(old_order_id, new_order_id),
            EventKind::FillCorrected {
                execution_id,
                replaces,
                price,
                quantity,
                ..
            } => self.apply_correction(execution_id, replaces, *price, *quantity),
            // Every producer refuses before the wire, so nothing rested.
            EventKind::IntentRejected { .. } if self.state == OrderState::PendingIntent => {
                self.terminal_claim = Some(TerminalState::Rejected);
                self.seen_claims.push(TerminalState::Rejected);
                Disposition::Applied
            }
            _ => Disposition::Ignored,
        };
        self.state = self.resolve_state();
        d
    }

    fn apply_ack(&mut self, order_id: &str) -> Disposition {
        if !self.seen_ack_order_ids.insert(order_id.to_string()) {
            return Disposition::BenignDuplicate; // re-delivered ack: idempotent
        }
        match &self.canonical_order_id {
            None => {
                self.canonical_order_id = Some(order_id.to_string());
                Disposition::Applied
            }
            Some(canon) => {
                self.anomalies.push(Anomaly::ConflictingAck {
                    canonical_order_id: canon.clone(),
                    new_order_id: order_id.to_string(),
                });
                Disposition::Contradicted
            }
        }
    }

    fn apply_fill(
        &mut self,
        option_id: &str,
        price: Decimal,
        quantity: Decimal,
        execution_id: &str,
    ) -> Disposition {
        if !self.seen_executions.insert(execution_id.to_string()) {
            return Disposition::BenignDuplicate; // seen exec id: ALWAYS benign, any state
        }
        // Genuinely-new execution. Money truth ALWAYS folds into the legs —
        // contradictions append anomalies, they never suppress reported qty —
        // unless `Decimal` cannot hold it.
        let mut disposition = Disposition::Applied;
        if self.terminal_claim == Some(TerminalState::Rejected) {
            self.anomalies.push(Anomaly::FillAfterReject {
                option_id: option_id.into(),
                execution_id: execution_id.into(),
                quantity,
            });
            disposition = Disposition::Contradicted;
        }
        let known = self.legs.contains_key(option_id);
        if !known {
            self.anomalies.push(Anomaly::UnknownLeg {
                option_id: option_id.into(),
                execution_id: execution_id.into(),
            });
            disposition = Disposition::Contradicted;
        }
        let target_qty = self.target_qty;
        let (held_qty, held_cost) = self
            .legs
            .get(option_id)
            .map_or((Decimal::ZERO, Decimal::ZERO), |l| (l.filled_qty, l.cost));
        let folded = held_qty.checked_add(quantity).zip(
            price
                .checked_mul(quantity)
                .and_then(|cost| held_cost.checked_add(cost)),
        );
        let Some((filled_qty, cost)) = folded else {
            self.anomalies.push(Anomaly::OutOfRange {
                option_id: option_id.into(),
                execution_id: execution_id.into(),
            });
            return Disposition::Contradicted;
        };
        let leg = self.legs.entry(option_id.to_string()).or_insert(LegFill {
            filled_qty: Decimal::ZERO,
            cost: Decimal::ZERO,
            target_ratio: 0,
        });
        leg.filled_qty = filled_qty;
        leg.cost = cost;
        self.fills.insert(
            execution_id.to_string(),
            (option_id.to_string(), price, quantity),
        );
        if known {
            let target = target_qty * Decimal::from(leg.target_ratio);
            if leg.filled_qty > target {
                let filled_qty = leg.filled_qty;
                self.anomalies.push(Anomaly::OverFill {
                    option_id: option_id.into(),
                    execution_id: execution_id.into(),
                    filled_qty,
                    target,
                });
                disposition = Disposition::Contradicted;
            }
        }
        disposition
    }

    /// The venue's correction of the fill journaled as `replaces`: its price
    /// and quantity replace that fill's in its leg, as `event::corrected` does
    /// to the journal's rows. A correction of a fill not on file is ignored there
    /// too.
    fn apply_correction(
        &mut self,
        execution_id: &str,
        replaces: &str,
        price: Decimal,
        quantity: Decimal,
    ) -> Disposition {
        if !self.seen_executions.insert(execution_id.to_string()) {
            return Disposition::BenignDuplicate;
        }
        let Some((option_id, was_price, was_qty)) = self.fills.get(replaces).cloned() else {
            return Disposition::Ignored;
        };
        let Some(leg) = self.legs.get_mut(&option_id) else {
            return Disposition::Ignored;
        };
        let folded = (leg.filled_qty - was_qty).checked_add(quantity).zip(
            price
                .checked_mul(quantity)
                .and_then(|cost| (leg.cost - was_price * was_qty).checked_add(cost)),
        );
        let Some((filled_qty, cost)) = folded else {
            self.anomalies.push(Anomaly::OutOfRange {
                option_id,
                execution_id: execution_id.into(),
            });
            return Disposition::Contradicted;
        };
        leg.filled_qty = filled_qty;
        leg.cost = cost;
        self.busted |= quantity < was_qty;
        self.fills
            .insert(replaces.to_string(), (option_id, price, quantity));
        Disposition::Applied
    }

    /// The atomic swap: retire `old`, enter `new`, SAME intent, one step.
    ///
    /// The order id is re-keyed rather than acked a second time, so it never
    /// reaches [`apply_ack`](Self::apply_ack) and can never raise
    /// [`Anomaly::ConflictingAck`] -- a replacement is not a second submit. The
    /// state is untouched: an intent is continuously working across a reprice,
    /// with no fold step at which it reads closed.
    fn apply_replaced(&mut self, old: &str, new: &str) -> Disposition {
        if self.seen_ack_order_ids.contains(new) {
            return Disposition::BenignDuplicate; // re-delivered swap: idempotent
        }
        self.superseded_order_ids.insert(old.to_string());
        // The new id enters the ack set so a later re-delivered `OrderAcked`
        // for it dedupes benignly rather than reading as a conflicting ack.
        self.seen_ack_order_ids.insert(new.to_string());
        if self.canonical_order_id.as_deref() == Some(old) {
            self.canonical_order_id = Some(new.to_string());
        }
        // A CHILD-leg replace retires a venue-minted leg the parent intent never
        // acked, so the canonical id legitimately does not match. The superseded
        // set still grows -- that is the whole of what this row means for it.
        Disposition::Applied
    }

    fn apply_terminal(&mut self, order_id: &str, s: TerminalState) -> Disposition {
        // A terminal on an order a replace already retired is a fact about
        // something that no longer exists. `OrderReplaced` IS that order's
        // retirement, so this closes nothing, installs no claim and records no
        // anomaly -- benign, in ANY state, exactly as a re-delivered execution
        // id is.
        if self.superseded_order_ids.contains(order_id) {
            return Disposition::BenignDuplicate;
        }
        if self.seen_claims.contains(&s) {
            return Disposition::BenignDuplicate;
        }
        self.seen_claims.push(s);
        let exec_filled = self.execution_complete();

        // Quantity-contradicting claim: executions already prove Filled.
        // Execution truth outranks the claim; record, do NOT install.
        // `PartiallyFilled` joins the three: it asserts the venue executed LESS
        // than everything, and the executions already prove otherwise. Same
        // resolution -- execution truth outranks the claim.
        if exec_filled
            && matches!(
                s,
                TerminalState::Canceled
                    | TerminalState::Rejected
                    | TerminalState::Expired
                    | TerminalState::PartiallyFilled
            )
        {
            self.anomalies.push(Anomaly::ConflictingTerminalClaim {
                kept: TerminalState::Filled,
                rejected: s,
            });
            return Disposition::Contradicted;
        }
        // Rejected while partial executions exist: a rejected order cannot
        // have executions. Record; claim still installs below (fail-closed —
        // the reconciler halts on the anomaly either way).
        let mut contradicted = false;
        if s == TerminalState::Rejected {
            let filled_legs = self
                .legs
                .values()
                .filter(|l| l.filled_qty > Decimal::ZERO)
                .count();
            if filled_legs > 0 {
                self.anomalies
                    .push(Anomaly::RejectAfterFill { filled_legs });
                contradicted = true;
            }
        }
        let disposition = match self.terminal_claim {
            None => {
                self.terminal_claim = Some(s);
                Disposition::Applied
            }
            // Unknown is the lattice bottom: any concrete claim upgrades it.
            Some(TerminalState::Unknown) if s != TerminalState::Unknown => {
                self.terminal_claim = Some(s);
                Disposition::Applied
            }
            // Unknown after a concrete claim adds nothing.
            Some(_) if s == TerminalState::Unknown => Disposition::BenignDuplicate,
            Some(existing) => {
                if s == TerminalState::Filled && exec_filled {
                    Disposition::Applied // corroborated by executions: consistent
                } else {
                    self.anomalies.push(Anomaly::ConflictingTerminalClaim {
                        kept: existing,
                        rejected: s,
                    });
                    Disposition::Contradicted
                }
            }
        };
        if contradicted {
            Disposition::Contradicted
        } else {
            disposition
        }
    }

    /// Precedence: execution-derived Filled > installed claim > progress. A
    /// composite derives no Filled from executions (`exits_rest`): only its
    /// terminal closes the group. A cancel or expiry over a fill is the venue
    /// done with part executed, whichever word it used: `TerminalPartial`. A
    /// `Filled` claim whose fills were busted below the order is done with
    /// what is left, as FIX keeps a done order's status at its lowered CumQty
    /// after a Trade Cancel: `TerminalPartial`, or `Canceled` with none left.
    fn resolve_state(&self) -> OrderState {
        if self.execution_complete() {
            return OrderState::Filled;
        }
        let filled = self.legs.values().any(|l| l.filled_qty > Decimal::ZERO);
        if let Some(c) = self.terminal_claim {
            return match c {
                TerminalState::Canceled | TerminalState::Expired if filled => {
                    OrderState::TerminalPartial
                }
                TerminalState::Filled if self.busted && filled => OrderState::TerminalPartial,
                TerminalState::Filled if self.busted => OrderState::Canceled,
                _ => c.into(),
            };
        }
        if filled {
            OrderState::PartiallyFilled
        } else if self.canonical_order_id.is_some() {
            OrderState::Acked
        } else {
            OrderState::PendingIntent
        }
    }

    /// All KNOWN legs (ratio > 0) at/above target; requires at least one known
    /// leg. Ratio-0 sentinel legs (UnknownLeg anomalies) are excluded — they
    /// already poison the lifecycle via `anomalies`.
    pub fn entry_full(&self) -> bool {
        let mut any = false;
        for f in self.legs.values().filter(|f| f.target_ratio > 0) {
            any = true;
            if f.filled_qty < self.target_qty * Decimal::from(f.target_ratio) {
                return false;
            }
        }
        any
    }

    fn execution_complete(&self) -> bool {
        !self.exits_rest && self.entry_full()
    }

    /// Monotone: once true, never false again (claims never uninstall; legs
    /// only accumulate; Unknown never replaces a concrete claim). The terminal
    /// SET is `OrderState::is_terminal`'s to define -- restating it here would
    /// be a second copy free to drift from the vocabulary's.
    pub fn is_terminal(&self) -> bool {
        self.state.is_terminal()
    }

    /// The reconciler's channel: non-empty anomalies => a reserved pass.
    pub fn is_contradicted(&self) -> bool {
        !self.anomalies.is_empty()
    }

    /// The venue id the order rests under now: its ack's, or the replacement
    /// that retired it.
    pub fn order_id(&self) -> Option<&str> {
        self.canonical_order_id.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{EventKind, TerminalSource, TerminalState};
    use rust_decimal::Decimal;
    use taji_brokerage::intent::Side;
    use uuid::Uuid;

    fn ratios() -> std::collections::BTreeMap<String, u32> {
        [
            "XSP260706P09023000",
            "XSP260706P09022000",
            "XSP260706C09016000",
            "XSP260706C09017000",
        ]
        .iter()
        .map(|s| (s.to_string(), 1u32))
        .collect()
    }
    /// qty-1 fill at $0.20 — the common case.
    fn fill(iid: Uuid, opt: &str, exec: &str) -> EventKind {
        fill_px(iid, opt, exec, Decimal::new(20, 2), Decimal::ONE)
    }
    fn fill_px(iid: Uuid, opt: &str, exec: &str, price: Decimal, qty: Decimal) -> EventKind {
        EventKind::LegFilled {
            intent_id: iid,
            broker: "third".into(),
            order_id: "o1".into(),
            instrument_id: opt.into(),
            side: Side::Sell,
            price,
            quantity: qty,
            fee: None,
            fee_in_kind: None,
            execution_id: exec.into(),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        }
    }
    fn ack(iid: Uuid) -> EventKind {
        ack_oid(iid, "o1")
    }
    fn ack_oid(iid: Uuid, oid: &str) -> EventKind {
        EventKind::OrderAcked {
            native_id: None,
            intent_id: iid,
            broker: "third".into(),
            order_id: oid.into(),
        }
    }
    fn term(iid: Uuid, state: TerminalState) -> EventKind {
        EventKind::OrderTerminated {
            intent_id: iid,
            order_id: "o1".into(),
            state,
            terminal_source: TerminalSource::BrokerWire,
            broker: "third".into(),
            why: None,
        }
    }
    fn all_fills(iid: Uuid) -> Vec<EventKind> {
        vec![
            fill(iid, "XSP260706P09023000", "e1"),
            fill(iid, "XSP260706P09022000", "e2"),
            fill(iid, "XSP260706C09016000", "e3"),
            fill(iid, "XSP260706C09017000", "e4"),
        ]
    }

    // ── Happy paths ──────────────────────────────────────────────────────────

    #[test]
    fn condor_all_legs_filled_reaches_filled() {
        let iid = taji_brokerage::ids::mint("intent");
        let mut evs = vec![ack(iid)];
        evs.extend(all_fills(iid));
        evs.push(term(iid, TerminalState::Filled));
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert_eq!(lc.state, OrderState::Filled);
        assert_eq!(lc.legs.len(), 4);
        for f in lc.legs.values() {
            assert_eq!(f.filled_qty, Decimal::ONE);
        }
        assert!(lc.anomalies.is_empty());
        assert_eq!(lc.terminal_claim, Some(TerminalState::Filled));
    }

    #[test]
    fn partial_fill_before_terminal_is_partially_filled() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![ack(iid), fill(iid, "XSP260706P09023000", "e1")];
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert_eq!(lc.state, OrderState::PartiallyFilled);
        assert!(!lc.is_terminal());
    }

    #[test]
    fn a_composites_entry_fill_is_not_its_terminal() {
        let iid = taji_brokerage::ids::mint("intent");
        let entry = BTreeMap::from([("F".to_string(), 1)]);
        let evs = vec![ack(iid), fill(iid, "F", "e1")];
        let mut lc = OrderLifecycle::fold(Decimal::ONE, &entry, &evs, true);
        assert_eq!(lc.state, OrderState::PartiallyFilled);
        assert!(!lc.is_terminal());
        assert_eq!(
            lc.apply(&term(iid, TerminalState::Filled)),
            Disposition::Applied
        );
        assert_eq!(lc.state, OrderState::Filled);
        assert!(lc.is_terminal());
        assert!(lc.anomalies.is_empty());
        let single = OrderLifecycle::fold(Decimal::ONE, &entry, &evs, false);
        assert_eq!(single.state, OrderState::Filled);
    }

    #[test]
    fn a_composites_cancel_after_its_entry_fill_is_no_contradiction() {
        let iid = taji_brokerage::ids::mint("intent");
        let entry = BTreeMap::from([("F".to_string(), 1)]);
        let evs = vec![
            ack(iid),
            fill(iid, "F", "e1"),
            term(iid, TerminalState::Canceled),
        ];
        let lc = OrderLifecycle::fold(Decimal::ONE, &entry, &evs, true);
        assert_eq!(lc.state, OrderState::TerminalPartial);
        assert!(lc.anomalies.is_empty());
    }

    #[test]
    fn a_rejected_intent_reads_rejected() {
        let iid = taji_brokerage::ids::mint("intent");
        let rejected = EventKind::IntentRejected {
            intent_id: iid,
            reason: crate::gate::RejectReason::SourceKill {
                source: "seat:t".into(),
            },
        };
        let lc = OrderLifecycle::fold(
            Decimal::ONE,
            &ratios(),
            std::slice::from_ref(&rejected),
            false,
        );
        assert_eq!(lc.state, OrderState::Rejected);
        assert_eq!(lc.terminal_claim, Some(TerminalState::Rejected));
        assert!(lc.anomalies.is_empty());
        let twice = OrderLifecycle::fold(
            Decimal::ONE,
            &ratios(),
            &[rejected.clone(), rejected],
            false,
        );
        assert_eq!(twice, lc, "re-delivery is idempotent");
    }

    // ── Intra-leg TRANCHED partial ───

    #[test]
    fn intra_leg_tranched_partial_sums_qty_and_exact_avg_price() {
        // ONE leg fills across TWO distinct execution_ids summing to target
        // (target_qty = 2, ratio 1): e5a 1 @ $0.20 + e5b 1 @ $0.30.
        let iid = taji_brokerage::ids::mint("intent");
        let two = Decimal::TWO;
        let evs = vec![
            ack(iid),
            fill_px(
                iid,
                "XSP260706P09023000",
                "e5a",
                Decimal::new(20, 2),
                Decimal::ONE,
            ),
            fill_px(
                iid,
                "XSP260706P09023000",
                "e5b",
                Decimal::new(30, 2),
                Decimal::ONE,
            ),
        ];
        let lc = OrderLifecycle::fold(two, &ratios(), &evs, false);
        let leg = &lc.legs["XSP260706P09023000"];
        assert_eq!(leg.filled_qty, two, "two tranches sum to target");
        assert_eq!(
            leg.cost,
            Decimal::new(50, 2),
            "cost = sum(price*qty), exact"
        );
        assert_eq!(
            leg.avg_price(),
            Decimal::new(25, 2),
            "avg exact, single division"
        );
        assert_eq!(
            lc.state,
            OrderState::PartiallyFilled,
            "other legs still open"
        );
        assert!(lc.anomalies.is_empty());
        // Re-delivering tranche e5a between and after: byte-identical lifecycle.
        let mut with_dups = evs.clone();
        with_dups.insert(2, evs[1].clone());
        with_dups.push(evs[1].clone());
        assert_eq!(OrderLifecycle::fold(two, &ratios(), &with_dups, false), lc);
    }

    /// A fill whose cost leaves `Decimal`'s range is an anomaly, never a
    /// panic: the fold stays total, and the legs keep what they held.
    #[test]
    fn a_fill_past_decimals_range_is_an_anomaly_not_a_panic() {
        let iid = taji_brokerage::ids::mint("intent");
        let leg = "XSP260706P09023000";
        let evs = vec![
            ack(iid),
            fill(iid, leg, "e1"),
            fill_px(iid, leg, "e2", Decimal::MAX, Decimal::TWO),
        ];
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert_eq!(lc.legs[leg].filled_qty, Decimal::ONE);
        assert_eq!(lc.legs[leg].cost, Decimal::new(20, 2));
        assert_eq!(
            lc.anomalies,
            vec![Anomaly::OutOfRange {
                option_id: leg.into(),
                execution_id: "e2".into(),
            }]
        );
        let mut again = evs.clone();
        again.push(evs[2].clone());
        assert_eq!(
            OrderLifecycle::fold(Decimal::ONE, &ratios(), &again, false),
            lc
        );
    }

    // ── Benign duplicates: idempotent no-ops, NEVER contradictions ─────

    #[test]
    fn duplicate_execution_id_does_not_double_count() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ack(iid),
            fill(iid, "XSP260706P09023000", "e1"),
            fill(iid, "XSP260706P09023000", "e1"),
        ];
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert_eq!(
            lc.legs["XSP260706P09023000"].filled_qty,
            Decimal::ONE,
            "dup exec ignored"
        );
        assert!(lc.anomalies.is_empty());
    }

    #[test]
    fn duplicate_execution_after_filled_is_benign_noop() {
        // The script: same execution_id re-delivered AFTER the order
        // is Filled. Old contract panicked here; corrected contract: no-op.
        let iid = taji_brokerage::ids::mint("intent");
        let mut evs = vec![ack(iid)];
        evs.extend(all_fills(iid));
        evs.push(term(iid, TerminalState::Filled));
        let base = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert_eq!(base.state, OrderState::Filled);
        let mut redelivered = evs.clone();
        redelivered.push(fill(iid, "XSP260706P09023000", "e1")); // same exec id, post-terminal
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &redelivered, false);
        assert_eq!(lc, base, "post-terminal dup exec is a benign no-op");
        assert!(lc.anomalies.is_empty());
    }

    #[test]
    fn reack_after_terminal_is_benign() {
        let iid = taji_brokerage::ids::mint("intent");
        let mut evs = vec![ack(iid)];
        evs.extend(all_fills(iid));
        evs.push(term(iid, TerminalState::Filled));
        let base = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        let mut redelivered = evs.clone();
        redelivered.push(ack(iid)); // same order_id re-acked post-terminal
        assert_eq!(
            OrderLifecycle::fold(Decimal::ONE, &ratios(), &redelivered, false),
            base
        );
    }

    // ── Terminal precedence ─────────────────────────────────────────────

    #[test]
    fn cancel_then_late_fill_resolves_to_filled_no_anomaly() {
        // The cancel-vs-fill race: cancel claim journaled, then the
        // fill that beat it arrives. Executions outrank claims: state ends
        // Filled, the Canceled claim is retained for forensics, NO anomaly.
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ack(iid),
            fill(iid, "XSP260706P09023000", "e1"),
            fill(iid, "XSP260706P09022000", "e2"),
            fill(iid, "XSP260706C09016000", "e3"),
            term(iid, TerminalState::Canceled),
            fill(iid, "XSP260706C09017000", "e4"),
        ];
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert_eq!(
            lc.state,
            OrderState::Filled,
            "execution truth wins the race"
        );
        assert_eq!(
            lc.terminal_claim,
            Some(TerminalState::Canceled),
            "claim kept for forensics"
        );
        assert!(lc.anomalies.is_empty(), "legal race, not a contradiction");
        assert!(lc.is_terminal());
    }

    fn corrected(iid: Uuid, exec: &str, replaces: &str, price: Decimal, qty: Decimal) -> EventKind {
        EventKind::FillCorrected {
            intent_id: iid,
            broker: "third".into(),
            order_id: "o1".into(),
            execution_id: exec.into(),
            replaces: replaces.into(),
            price,
            quantity: qty,
            fee: None,
        }
    }

    /// A correction that lowers a filled order's fills is a bust; one that
    /// moves only the price, its other fills still to land, leaves it `Filled`.
    #[test]
    fn only_a_lowering_correction_busts_a_filled_claim() {
        let iid = taji_brokerage::ids::mint("intent");
        let leg = std::collections::BTreeMap::from([("F".to_string(), 1)]);
        let base = vec![
            ack(iid),
            fill_px(iid, "F", "e1", Decimal::ONE, Decimal::from(4)),
            term(iid, TerminalState::Filled),
        ];
        let cases = [
            (
                Decimal::from(4),
                Decimal::from(4),
                OrderState::Filled,
                false,
            ),
            (
                Decimal::from(2),
                Decimal::from(2),
                OrderState::TerminalPartial,
                true,
            ),
            (Decimal::ZERO, Decimal::ZERO, OrderState::Canceled, true),
        ];
        for (qty, filled, state, busted) in cases {
            let mut evs = base.clone();
            evs.push(corrected(iid, "e1~c", "e1", Decimal::TWO, qty));
            let lc = OrderLifecycle::fold(Decimal::from(10), &leg, &evs, false);
            assert_eq!(
                (lc.state, lc.legs["F"].filled_qty, lc.busted),
                (state, filled, busted),
                "corrected to {qty}"
            );
            assert_eq!(lc.legs["F"].cost, Decimal::TWO * qty);
            assert_eq!(
                OrderLifecycle::fold(Decimal::from(10), &leg, &[evs.clone(), evs].concat(), false),
                lc
            );
        }
    }

    #[test]
    fn a_cancel_or_expiry_over_a_partial_fill_is_terminal_partial() {
        let iid = taji_brokerage::ids::mint("intent");
        let leg = std::collections::BTreeMap::from([("F".to_string(), 1)]);
        for claim in [TerminalState::Canceled, TerminalState::Expired] {
            let evs = vec![
                ack(iid),
                fill_px(iid, "F", "e1", Decimal::ONE, Decimal::from(2)),
                term(iid, claim),
            ];
            let lc = OrderLifecycle::fold(Decimal::from(5), &leg, &evs, false);
            assert_eq!(
                lc.state,
                OrderState::TerminalPartial,
                "{claim:?} over 2 of 5"
            );
            assert_eq!(lc.terminal_claim, Some(claim), "the venue's word is kept");
            assert_eq!(lc.legs["F"].filled_qty, Decimal::from(2));
            assert!(lc.anomalies.is_empty());
        }
    }

    #[test]
    fn canceled_claim_when_execution_filled_is_conflicting_terminal_anomaly() {
        // Reverse order: legs already prove Filled, THEN a Canceled claim
        // arrives. A fully-executed order cannot be canceled — contradiction.
        let iid = taji_brokerage::ids::mint("intent");
        let mut evs = vec![ack(iid)];
        evs.extend(all_fills(iid));
        evs.push(term(iid, TerminalState::Canceled));
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert_eq!(lc.state, OrderState::Filled, "execution truth kept");
        assert_eq!(
            lc.anomalies,
            vec![Anomaly::ConflictingTerminalClaim {
                kept: TerminalState::Filled,
                rejected: TerminalState::Canceled
            }]
        );
        // Re-delivery of the same claim must not double-record the anomaly.
        let mut redelivered = evs.clone();
        redelivered.push(term(iid, TerminalState::Canceled));
        assert_eq!(
            OrderLifecycle::fold(Decimal::ONE, &ratios(), &redelivered, false),
            lc
        );
    }

    #[test]
    fn filled_claim_with_incomplete_legs_is_honored_then_completed_by_late_fills() {
        // Terminal claim precedes the executions (re-ordered delivery / crash
        // segment merge). Claim honored (state Filled, is_terminal true — the
        // record wait ends); legs carry only what was actually seen
        // (reconciler Phase D owns local-vs-broker divergence); late fills
        // complete the legs with no anomaly.
        let iid = taji_brokerage::ids::mint("intent");
        let head = vec![ack(iid), term(iid, TerminalState::Filled)];
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &head, false);
        assert_eq!(lc.state, OrderState::Filled);
        assert!(lc.is_terminal());
        assert!(
            lc.legs.values().all(|f| f.filled_qty.is_zero()),
            "fold never invents qty"
        );
        assert!(lc.anomalies.is_empty());
        let mut evs = head;
        evs.extend(all_fills(iid));
        let lc2 = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert_eq!(lc2.state, OrderState::Filled);
        assert!(lc2.legs.values().all(|f| f.filled_qty == Decimal::ONE));
        assert!(
            lc2.anomalies.is_empty(),
            "post-claim completion is the legal race shape"
        );
    }

    #[test]
    fn unknown_terminal_is_not_terminal_and_concrete_claim_upgrades_it() {
        let iid = taji_brokerage::ids::mint("intent");
        let lc = OrderLifecycle::fold(
            Decimal::ONE,
            &ratios(),
            &[ack(iid), term(iid, TerminalState::Unknown)],
            false,
        );
        assert_eq!(lc.state, OrderState::Unknown);
        assert!(
            !lc.is_terminal(),
            "Unknown = reconciler-owned, a later pass may still learn more"
        );
        let lc2 = OrderLifecycle::fold(
            Decimal::ONE,
            &ratios(),
            &[
                ack(iid),
                term(iid, TerminalState::Unknown),
                term(iid, TerminalState::Canceled),
            ],
            false,
        );
        assert_eq!(
            lc2.state,
            OrderState::Canceled,
            "concrete claim upgrades lattice-bottom Unknown"
        );
        assert!(lc2.anomalies.is_empty());
    }

    // ── Genuine contradictions: recorded, never panic, money truth kept ─

    #[test]
    fn fill_after_reject_records_anomaly_and_still_counts_quantity() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ack(iid),
            term(iid, TerminalState::Rejected),
            fill(iid, "XSP260706P09023000", "e9"),
        ];
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert_eq!(lc.state, OrderState::Rejected);
        assert_eq!(
            lc.legs["XSP260706P09023000"].filled_qty,
            Decimal::ONE,
            "broker-reported money truth is never suppressed"
        );
        assert_eq!(lc.anomalies.len(), 1);
        assert!(matches!(lc.anomalies[0], Anomaly::FillAfterReject { .. }));
    }

    #[test]
    fn overfill_with_distinct_exec_ids_records_anomaly_and_true_quantity() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![
            ack(iid),
            fill(iid, "XSP260706P09023000", "e1"),
            fill(iid, "XSP260706P09023000", "e1b"),
        ];
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert_eq!(
            lc.legs["XSP260706P09023000"].filled_qty,
            Decimal::TWO,
            "true delivered qty kept"
        );
        assert!(
            lc.anomalies
                .iter()
                .any(|a| matches!(a, Anomaly::OverFill { .. }))
        );
    }

    #[test]
    fn conflicting_ack_order_id_records_anomaly_once() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![ack_oid(iid, "o1"), ack_oid(iid, "o2")];
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert_eq!(
            lc.anomalies,
            vec![Anomaly::ConflictingAck {
                canonical_order_id: "o1".into(),
                new_order_id: "o2".into()
            }]
        );
        // Re-delivery of the conflicting ack: benign duplicate, no growth.
        let mut redelivered = evs.clone();
        redelivered.push(ack_oid(iid, "o2"));
        assert_eq!(
            OrderLifecycle::fold(Decimal::ONE, &ratios(), &redelivered, false),
            lc
        );
    }

    #[test]
    fn fill_on_unknown_leg_records_anomaly() {
        let iid = taji_brokerage::ids::mint("intent");
        let evs = vec![ack(iid), fill(iid, "XSP260706P09031000", "e1")];
        let lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &evs, false);
        assert!(matches!(lc.anomalies[0], Anomaly::UnknownLeg { .. }));
        assert_eq!(lc.legs["XSP260706P09031000"].filled_qty, Decimal::ONE);
        assert_eq!(
            lc.legs["XSP260706P09031000"].target_ratio, 0,
            "sentinel: not part of the order"
        );
    }

    // ── Disposition table ──

    #[test]
    fn disposition_table() {
        let iid = taji_brokerage::ids::mint("intent");
        let mut lc = OrderLifecycle::fold(Decimal::ONE, &ratios(), &[], false);
        assert_eq!(lc.apply(&ack(iid)), Disposition::Applied);
        assert_eq!(lc.apply(&ack(iid)), Disposition::BenignDuplicate);
        assert_eq!(lc.apply(&ack_oid(iid, "o2")), Disposition::Contradicted);
        assert_eq!(
            lc.apply(&fill(iid, "XSP260706P09023000", "e1")),
            Disposition::Applied
        );
        assert_eq!(
            lc.apply(&fill(iid, "XSP260706P09023000", "e1")),
            Disposition::BenignDuplicate
        );
        assert_eq!(
            lc.apply(&term(iid, TerminalState::Canceled)),
            Disposition::Applied
        );
        assert_eq!(
            lc.apply(&term(iid, TerminalState::Canceled)),
            Disposition::BenignDuplicate
        );
        // Non-lifecycle kinds are out of scope for the fold.
        assert_eq!(
            lc.apply(&EventKind::Halted {
                scope: crate::halt::HaltScope::Global,
                taxonomy: crate::halt::HaltTaxonomy::JournalUnavailable,
                reason: "x".into()
            }),
            Disposition::Ignored
        );
        // `CancelRequested` folds as `Ignored` (the `_` arm) —
        // no anomaly surface; the pre-pass lifecycle contract is unchanged.
        assert_eq!(
            lc.apply(&EventKind::CancelRequested {
                intent_id: iid,
                order_id: "o2".into(),
                broker: "sim".into(),
                reason: "walk rung 1 timeout".into(),
            }),
            Disposition::Ignored
        );
    }

    use proptest::prelude::*;

    const STATES: [TerminalState; 6] = [
        TerminalState::Filled,
        TerminalState::Canceled,
        TerminalState::Rejected,
        TerminalState::Expired,
        TerminalState::Unknown,
        TerminalState::PartiallyFilled,
    ];

    /// What one generated case injects beside the honest two-leg fill.
    #[derive(Debug, Clone)]
    struct Case {
        ratios: [u32; 2],
        replace: bool,
        second_ack: bool,
        dup_other_qty: bool,
        overfill: bool,
        unknown_leg: bool,
        /// (state index into `STATES`, on the replacement id when there is one).
        terminals: Vec<(usize, bool)>,
        exits_rest: bool,
    }

    fn case() -> impl Strategy<Value = Case> {
        (
            (1u32..=3, 1u32..=3),
            any::<[bool; 5]>(),
            prop::collection::vec((0usize..STATES.len(), any::<bool>()), 0..=2),
            any::<bool>(),
        )
            .prop_map(|((ra, rb), f, terminals, exits_rest)| Case {
                ratios: [ra, rb],
                replace: f[0],
                second_ack: f[1],
                dup_other_qty: f[2],
                overfill: f[3],
                unknown_leg: f[4],
                terminals,
                exits_rest,
            })
    }

    fn fill_on(iid: Uuid, oid: &str, opt: &str, exec: &str, qty: u32) -> EventKind {
        let mut f = fill_px(iid, opt, exec, Decimal::new(20 + qty as i64, 2), qty.into());
        if let EventKind::LegFilled { order_id, .. } = &mut f {
            *order_id = oid.into();
        }
        f
    }

    fn term_on(iid: Uuid, oid: &str, state: TerminalState) -> EventKind {
        let mut t = term(iid, state);
        if let EventKind::OrderTerminated { order_id, .. } = &mut t {
            *order_id = oid.into();
        }
        t
    }

    /// Target 2 on legs A and B: each leg fills `2 * ratio` in two executions, the
    /// second on the replacement when the case replaces `o1` with `o3`.
    fn case_events(iid: Uuid, c: &Case) -> Vec<EventKind> {
        let second = if c.replace { "o3" } else { "o1" };
        let mut evs = vec![ack(iid)];
        for (leg, r) in ["A", "B"].into_iter().zip(c.ratios) {
            let l = leg.to_lowercase();
            evs.push(fill_on(iid, "o1", leg, &format!("{l}0"), r));
            evs.push(fill_on(iid, second, leg, &format!("{l}1"), r));
        }
        if c.replace {
            evs.push(EventKind::OrderReplaced {
                intent_id: iid,
                old_order_id: "o1".into(),
                new_order_id: "o3".into(),
                new_ref: None,
                basis: 0,
                limit_price: None,
                stop_price: None,
                broker: "third".into(),
            });
        }
        if c.second_ack {
            evs.push(ack_oid(iid, "o2"));
        }
        if c.dup_other_qty {
            evs.push(fill_on(iid, "o1", "A", "a0", c.ratios[0] + 1));
        }
        if c.overfill {
            evs.push(fill_on(iid, second, "A", "a-extra", 1));
        }
        if c.unknown_leg {
            evs.push(fill_on(iid, "o1", "Z", "z0", 1));
        }
        for (s, on_new) in &c.terminals {
            let oid = if *on_new && c.replace { "o3" } else { "o1" };
            evs.push(term_on(iid, oid, STATES[*s]));
        }
        evs
    }

    /// Oracle: per-leg (qty, cost) from the FIRST delivery of each execution id,
    /// so a re-sent id with another quantity counts as first seen.
    fn oracle_legs(delivered: &[&EventKind]) -> BTreeMap<String, (Decimal, Decimal)> {
        let mut seen = BTreeSet::new();
        let mut legs: BTreeMap<String, (Decimal, Decimal)> = BTreeMap::new();
        for ev in delivered {
            if let EventKind::LegFilled {
                instrument_id: option_id,
                price,
                quantity,
                execution_id,
                ..
            } = ev
                && seen.insert(execution_id.clone())
            {
                let e = legs.entry(option_id.clone()).or_default();
                e.0 += *quantity;
                e.1 += *price * *quantity;
            }
        }
        legs
    }

    fn class(a: &Anomaly) -> &'static str {
        match a {
            Anomaly::FillAfterReject { .. } => "FillAfterReject",
            Anomaly::RejectAfterFill { .. } => "RejectAfterFill",
            Anomaly::OverFill { .. } => "OverFill",
            Anomaly::UnknownLeg { .. } => "UnknownLeg",
            Anomaly::ConflictingAck { .. } => "ConflictingAck",
            Anomaly::ConflictingTerminalClaim { .. } => "ConflictingTerminalClaim",
            Anomaly::OutOfRange { .. } => "OutOfRange",
        }
    }

    /// Oracle: the anomaly classes the delivered order raises, scanned from the
    /// fold's contract: re-delivery is inert, every new execution counts, a claim
    /// installs once per state with `Unknown` the bottom, a retired id's terminal
    /// is inert, and complete executions outrank a claim that says otherwise.
    fn oracle_classes(
        delivered: &[&EventKind],
        ratios: &BTreeMap<String, u32>,
        exits_rest: bool,
    ) -> BTreeSet<&'static str> {
        use TerminalState::*;
        let target = Decimal::TWO;
        let mut out = BTreeSet::new();
        let (mut execs, mut acks, mut retired) =
            (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let mut acked = false;
        let mut qty: BTreeMap<&str, Decimal> = BTreeMap::new();
        let (mut claims, mut claim) = (Vec::new(), None);
        for ev in delivered {
            let full = !exits_rest
                && ratios.iter().all(|(l, r)| {
                    qty.get(l.as_str()).copied().unwrap_or_default() >= target * Decimal::from(*r)
                });
            match ev {
                EventKind::OrderAcked { order_id, .. } if acks.insert(order_id.as_str()) => {
                    if acked {
                        out.insert("ConflictingAck");
                    }
                    acked = true;
                }
                EventKind::OrderReplaced {
                    old_order_id,
                    new_order_id,
                    ..
                } if acks.insert(new_order_id.as_str()) => {
                    retired.insert(old_order_id.as_str());
                }
                EventKind::LegFilled {
                    instrument_id,
                    quantity,
                    execution_id,
                    ..
                } if execs.insert(execution_id.as_str()) => {
                    if claim == Some(Rejected) {
                        out.insert("FillAfterReject");
                    }
                    let q = qty.entry(instrument_id.as_str()).or_default();
                    *q += *quantity;
                    match ratios.get(instrument_id) {
                        None => {
                            out.insert("UnknownLeg");
                        }
                        Some(r) if *q > target * Decimal::from(*r) => {
                            out.insert("OverFill");
                        }
                        Some(_) => {}
                    }
                }
                EventKind::OrderTerminated {
                    order_id, state, ..
                } if !retired.contains(order_id.as_str()) && !claims.contains(state) => {
                    claims.push(*state);
                    if full && matches!(state, Canceled | Rejected | Expired | PartiallyFilled) {
                        out.insert("ConflictingTerminalClaim");
                        continue;
                    }
                    if *state == Rejected && qty.values().any(|q| *q > Decimal::ZERO) {
                        out.insert("RejectAfterFill");
                    }
                    match claim {
                        None => claim = Some(*state),
                        Some(Unknown) if *state != Unknown => claim = Some(*state),
                        Some(_) if *state == Unknown || (*state == Filled && full) => {}
                        Some(_) => {
                            out.insert("ConflictingTerminalClaim");
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]
        #[test]
        fn adversarial_interleavings_match_the_neutral_oracle(
            c in case(),
            // Delivery = arbitrary MULTISET-with-order over base indices:
            // reorder + duplicate + omit (crash truncation) + post-terminal
            // delivery all emerge from one generator.
            picks in prop::collection::vec(0usize..64, 1..32),
        ) {
            let iid = taji_brokerage::ids::mint("intent");
            let base = case_events(iid, &c);
            let delivered: Vec<&EventKind> =
                picks.iter().map(|i| &base[i % base.len()]).collect();
            let seq: Vec<EventKind> = delivered.iter().map(|e| (*e).clone()).collect();
            let ratios: BTreeMap<String, u32> =
                ["A", "B"].into_iter().map(String::from).zip(c.ratios).collect();
            let fold = |evs: &[EventKind]| {
                OrderLifecycle::fold(Decimal::TWO, &ratios, evs, c.exits_rest)
            };
            let lc = fold(&seq);

            // ── No double-count + per-leg conservation: legs EXACTLY equal the
            //    first-delivery oracle, and their sum the distinct executions'. ──
            let expect = oracle_legs(&delivered);
            for (opt, leg) in &lc.legs {
                let (q, cost) = expect.get(opt).copied().unwrap_or_default();
                prop_assert_eq!(leg.filled_qty, q, "leg {} qty == first-delivery sum", opt);
                prop_assert_eq!(leg.cost, cost, "leg {} cost == first-delivery sum (exact)", opt);
            }
            let total: Decimal = lc.legs.values().map(|l| l.filled_qty).sum();
            prop_assert_eq!(total, expect.values().map(|e| e.0).sum::<Decimal>());

            // ── Idempotent replay: fold(S ++ S) == fold(S), anomalies included. ──
            let mut twice = seq.clone();
            twice.extend(seq.iter().cloned());
            prop_assert_eq!(&fold(&twice), &lc);

            // ── Monotone terminal and accumulation over every crash prefix. ──
            let mut was_terminal = false;
            let mut prev_qty: BTreeMap<String, Decimal> = BTreeMap::new();
            for k in 0..=seq.len() {
                let p = fold(&seq[..k]);
                prop_assert!(!was_terminal || p.is_terminal(), "terminal never regresses");
                was_terminal = p.is_terminal();
                for (opt, leg) in &p.legs {
                    let prev = prev_qty.insert(opt.clone(), leg.filled_qty)
                        .unwrap_or(Decimal::ZERO);
                    prop_assert!(leg.filled_qty >= prev, "qty never decreases");
                }
            }

            // ── Every anomaly class exactly as the oracle predicts. ──
            let got: BTreeSet<&str> = lc.anomalies.iter().map(class).collect();
            prop_assert_eq!(got, oracle_classes(&delivered, &ratios, c.exits_rest));

            // ── Execution precedence: every leg full and no resting exits => Filled. ──
            let all_full = ratios.iter().all(|(l, r)|
                expect.get(l).copied().unwrap_or_default().0 >= Decimal::TWO * Decimal::from(*r));
            if all_full && !c.exits_rest { prop_assert_eq!(lc.state, OrderState::Filled); }
        }
    }
}
