//! The fill-path accounting fold — "did anything actually FILL?", answered
//! from the journal rather than from a counter.
//!
//! # Why this exists
//!
//! A seat can emit a basket of auction buy intents that are every one refused at
//! place by the broker and terminalized a minute later by the reconciler as
//! `ReconcilerLostIntent`, while the source is unhalted,
//! the decision log looks perfect, and the seat's own view is that it bought a
//! basket. Only the journal shows it: this fold names that shape so nobody has to
//! hand-query the journal for it.
//!
//! # Why a journal fold and not a counter
//!
//! Three reasons, in order of weight:
//!
//! 1. **A counter cannot survive a restart.** A node may restart several times
//!    in a session, and process-local counters reset on every one, so the
//!    cumulative "did the day's fills happen" question is unanswerable from them
//!    by construction. The journal is durable (`Journal::durable`) and is the
//!    only record that spans a restart.
//! 2. **A counter can drift from the ledger, and that drift is the bug class
//!    we are hunting.** If the counter says 8 fills and the journal holds 7, the
//!    counter is now a second source of truth that disagrees with the money
//!    record — the ledger-vs-venue divergence family. A fold cannot disagree
//!    with its own input.
//! 3. **It needs no money-lane change.** This module is a pure read-only fold
//!    over `&[Event]`, in the shape of [`crate::projection::Projections`]. It
//!    cannot reject, delay, or reorder an order.
//!
//! The in-process counters are *also* wired at the dispatch seam, because a
//! never-incremented counter reads as "no activity", not as broken. They answer a
//! different question (this process's activity since boot) and are not what the fill-path summary
//! reads.
//!
//! # The stage identity
//!
//! An intent that reaches a fill passes through: `IntentReceived` ->
//! (`IntentRejected` | `OrderAcked`) -> `LegFilled`* -> `OrderTerminated`; a
//! venue refusing the POST skips the ack: `IntentReceived` -> `OrderTerminated`.
//! The conservation law this module exposes is
//!
//! ```text
//! intents == acked + rejected_pre_wire + venue_refused
//!            + lost_at_place + rejected_at_place + in_flight
//! acked   == filled_orders + acked_unfilled
//! ```
//!
//! and the lost-at-place signature — the thing that must never be silent — is,
//! for a basket of 8, `intents: 8, rejected_pre_wire: 0, acked: 0,
//! filled_orders: 0, lost_at_place: 8`.

use crate::event::{Event, EventKind, TerminalSource, TerminalState};
use crate::gate::RejectReason;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// One account's fill-path accounting, folded from that account's journal
/// events.
///
/// `Serialize` only — this type is never read
/// back, so it carries no `Deserialize` and no `#[serde(default)]`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FillPathSummary {
    /// Distinct `IntentReceived` intents. The denominator of the day.
    pub intents: u64,
    /// Distinct intents the risk gate refused BEFORE the wire
    /// (`IntentRejected` with any reason but `VenueRefused`). Not a defect on its
    /// own: a refusal means no order exists, which is the fail-closed direction.
    pub rejected_pre_wire: u64,
    /// Distinct intents the venue or its adapter refused with no order minted
    /// (`IntentRejected{VenueRefused}`: a 429, a shape the adapter does not send,
    /// a request never written, a word the account does not hold).
    pub venue_refused: u64,
    /// Distinct intents that reached `OrderAcked` — i.e. an order genuinely
    /// existed at the venue.
    pub acked: u64,
    /// Distinct intents with at least one `LegFilled`.
    pub filled_orders: u64,
    /// Total `LegFilled` events. Exceeds `filled_orders` for multi-leg orders
    /// and for partial fills, so the two are reported separately rather than
    /// one being derived from the other.
    pub legs_filled: u64,
    /// Distinct intents with an `OrderTerminated`.
    pub terminated: u64,
    /// Of those, the ones whose terminal state is `Filled`.
    pub terminated_filled: u64,
    /// **The lost-at-place signature.** Intents terminalized as
    /// `TerminalSource::ReconcilerLostIntent` that were NEVER acked: the
    /// journal recorded the intent, no order ever materialized at the venue,
    /// and the gate never refused it. That combination means the place attempt
    /// itself failed and journaled nothing — `actor.rs`'s catch-all drops every
    /// non-`OrderRejected` `BrokerageError`, so the dispatch-seam log line is
    /// the only other record it happened.
    ///
    /// Definitively terminal, unlike [`in_flight`](Self::in_flight): a nonzero
    /// value here is never a timing artifact.
    pub lost_at_place: u64,
    /// Intents terminalized with no ack and not declared lost: the venue refused
    /// the POST (`OrderTerminated{Rejected, BrokerWire}`), so no order exists.
    pub rejected_at_place: u64,
    /// Acked orders with no fill and no terminal yet — genuinely working at the
    /// venue. Expected to be nonzero mid-session; expected to be zero at EOD.
    pub working: u64,
    /// Acked-and-terminal intents that never filled (expired, canceled,
    /// rejected after the ack). A MOO exit that terminates `Expired` and never fills lives here.
    pub acked_unfilled: u64,
    /// Intents with no reject, no ack and no terminal. **Transient by nature**
    /// — an intent dispatched microseconds before the serve has not been acked
    /// yet — so a small nonzero value mid-tick is normal. A value that PERSISTS
    /// across ticks is the same pathology as `lost_at_place` before the
    /// reconciler notices it.
    pub in_flight: u64,
    /// Terminal-state histogram (`Filled`/`Expired`/`Canceled`/`Rejected`/
    /// `Unknown` -> count), so an all-`Expired` exit batch is legible without
    /// re-querying the journal.
    pub terminals_by_state: BTreeMap<String, u64>,
}

impl FillPathSummary {
    /// Fold one account's fill path. Events whose `stream_id` is not `account`
    /// are ignored, so this may be handed a multi-account slice.
    ///
    /// Every stage is counted over a `BTreeSet<Uuid>` of intent ids rather than
    /// by incrementing on each event: the journal legitimately holds repeated
    /// events per intent (multiple `LegFilled` for a multi-leg order; a
    /// dedupe-replayed ack), and counting events would inflate the stage counts
    /// and break the conservation law the doc advertises.
    pub fn from_events(events: &[Event], account: &str) -> Self {
        let mut intents: BTreeSet<Uuid> = BTreeSet::new();
        let mut rejected: BTreeSet<Uuid> = BTreeSet::new();
        let mut venue_refused: BTreeSet<Uuid> = BTreeSet::new();
        let mut acked: BTreeSet<Uuid> = BTreeSet::new();
        let mut filled: BTreeSet<Uuid> = BTreeSet::new();
        let mut terminated: BTreeSet<Uuid> = BTreeSet::new();
        let mut lost: BTreeSet<Uuid> = BTreeSet::new();
        let mut terminal_state: BTreeMap<Uuid, TerminalState> = BTreeMap::new();
        let mut legs_filled: u64 = 0;
        let mut terminals_by_state: BTreeMap<String, u64> = BTreeMap::new();

        for e in events {
            if e.stream_id != account {
                continue;
            }
            match &e.kind {
                EventKind::IntentReceived { intent } => {
                    intents.insert(intent.intent_id);
                }
                EventKind::IntentRejected {
                    intent_id,
                    reason: RejectReason::VenueRefused { .. },
                } => {
                    venue_refused.insert(*intent_id);
                }
                EventKind::IntentRejected { intent_id, .. } => {
                    rejected.insert(*intent_id);
                }
                EventKind::OrderAcked { intent_id, .. } => {
                    acked.insert(*intent_id);
                }
                EventKind::LegFilled { intent_id, .. } => {
                    filled.insert(*intent_id);
                    legs_filled = legs_filled.saturating_add(1);
                }
                EventKind::OrderTerminated {
                    intent_id,
                    state,
                    terminal_source,
                    ..
                } => {
                    terminated.insert(*intent_id);
                    // Last terminal wins for the histogram. A contradicting
                    // second terminal is a `ProtocolContradiction` that halts
                    // GLOBALLY at the writer (`reconcile.rs`), so it cannot
                    // reach here silently; overwriting is therefore the honest
                    // read of "this order's terminal state".
                    terminal_state.insert(*intent_id, *state);
                    if matches!(terminal_source, TerminalSource::ReconcilerLostIntent) {
                        lost.insert(*intent_id);
                    }
                }
                // Not fill-path stages. Enumerated rather than caught by `_` so
                // that a NEW `EventKind` carrying an order lifecycle stage
                // cannot be silently omitted from this accounting -- the exact
                // hole the dispatch seam closes the same way.
                EventKind::DiscrepancyOpened { .. }
                | EventKind::DiscrepancySighted { .. }
                | EventKind::DiscrepancyConfirmed { .. }
                | EventKind::DiscrepancyOverdue { .. }
                | EventKind::DiscrepancyResolved { .. }
                | EventKind::PolicyDeclared { .. }
                | EventKind::Halted { .. }
                | EventKind::PositionAdjusted { .. }
                | EventKind::CancelRequested { .. }
                // An ack's late id and a fill's correction move no stage.
                | EventKind::NativeIdLearned { .. }
                | EventKind::OrderAdopted { .. }
                | EventKind::FillCorrected { .. }
                // A reprice moves no order between stages: the intent stays
                // acked-and-working across a replace, and `OrderReplaced` is the
                // old order's retirement AND the new one's ack in one row, so
                // both sides of the swap are already counted by the `OrderAcked`
                // that put the intent in `acked`.
                | EventKind::ReplaceRequested { .. }
                | EventKind::OrderReplaced { .. }
                | EventKind::SeatDecision { .. }
                // A broker's account-value observation. It names no intent and
                // no venue order, so it enters no stage of this accounting --
                // classified explicitly for the reason above rather than left
                // to a wildcard.
                | EventKind::AccountMarked { .. }
                // A statement about who OWNS a position, which is not a stage an order passes
                // through. It names no intent and no venue order either.
                | EventKind::OwnershipDeclared { .. }
                // An exercise is keyed by a contract, not an intent: no stage.
                | EventKind::ExerciseRequested { .. }
                | EventKind::ExerciseAnswered { .. } => {}
            }
        }

        for state in terminal_state.values() {
            *terminals_by_state.entry(format!("{state:?}")).or_insert(0) += 1;
        }

        // `lost_at_place` is the reconciler-declared-lost set MINUS anything
        // that did get an ack. An intent that was acked and later declared lost
        // is a different (and stranger) animal than one that never reached the
        // venue, and conflating them would overstate the lost-at-place signature.
        let lost_at_place = lost.difference(&acked).count() as u64;
        let rejected_at_place = terminated
            .iter()
            .filter(|id| !acked.contains(id) && !lost.contains(id))
            .count() as u64;
        let working = acked.difference(&terminated).count() as u64;
        let terminated_filled = terminal_state
            .values()
            .filter(|s| matches!(s, TerminalState::Filled))
            .count() as u64;
        let acked_unfilled = acked
            .intersection(&terminated)
            .filter(|id| !filled.contains(id))
            .count() as u64;
        // An intent with no reject, no ack and no terminal has not reached any
        // outcome yet. Set arithmetic, not subtraction of counts: an intent can
        // appear in more than one of those sets.
        let in_flight = intents
            .iter()
            .filter(|id| {
                !rejected.contains(id)
                    && !venue_refused.contains(id)
                    && !acked.contains(id)
                    && !terminated.contains(id)
            })
            .count() as u64;

        Self {
            intents: intents.len() as u64,
            rejected_pre_wire: rejected.len() as u64,
            venue_refused: venue_refused.len() as u64,
            acked: acked.len() as u64,
            filled_orders: filled.len() as u64,
            legs_filled,
            terminated: terminated.len() as u64,
            terminated_filled,
            lost_at_place,
            rejected_at_place,
            working,
            acked_unfilled,
            in_flight,
            terminals_by_state,
        }
    }

    /// The fill-path criterion, as a machine-checkable predicate: every intent became
    /// an order, and every order filled.
    ///
    /// Deliberately strict — `working` and `in_flight` both make it false, so it
    /// is only meaningful at a quiescent point (EOD, or after a batch has
    /// settled). Mid-session use [`anomalies`](Self::anomalies), which
    /// distinguishes transient from terminal.
    pub fn fully_filled(&self) -> bool {
        self.intents > 0
            && self.acked == self.intents
            && self.filled_orders == self.intents
            && self.lost_at_place == 0
            && self.rejected_pre_wire == 0
    }

    /// The "with any gap explained" half: one line per pathological stage, in
    /// severity order. Empty means the fill path is clean.
    ///
    /// `working` and `in_flight` are deliberately NOT listed — they are normal
    /// mid-session states, and reporting them as anomalies would train the
    /// operator to ignore this list, which is how a real signal gets lost.
    pub fn anomalies(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.lost_at_place > 0 {
            out.push(format!(
                "{} intent(s) never reached the venue and were never gate-refused \
                 (ReconcilerLostIntent with no ack) -- the place attempt itself failed. \
                 This is the lost-at-place signature; check the stadium_dispatch error log.",
                self.lost_at_place
            ));
        }
        if self.rejected_at_place > 0 {
            out.push(format!(
                "{} intent(s) refused at place by the venue (a Rejected terminal from the \
                 wire, no ack) -- no order exists; the terminal's why carries the venue's words.",
                self.rejected_at_place
            ));
        }
        if self.acked_unfilled > 0 {
            out.push(format!(
                "{} order(s) existed at the venue and terminated WITHOUT filling \
                 (expired/canceled/rejected-at-venue) -- see terminals_by_state. \
                 For an auction order this means the auction passed us by.",
                self.acked_unfilled
            ));
        }
        if self.venue_refused > 0 {
            out.push(format!(
                "{} intent(s) refused by the venue or its adapter before any order existed \
                 (a 429, an unsupported or unsent shape, an undeclared word).",
                self.venue_refused
            ));
        }
        if self.rejected_pre_wire > 0 {
            out.push(format!(
                "{} intent(s) refused by the risk gate before the wire. Fail-closed \
                 (no order exists), but a nonzero count means the seat is emitting \
                 intents the gate will not pass.",
                self.rejected_pre_wire
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::EventId;
    use rust_decimal::Decimal;
    use taji_brokerage::EquitySession;
    use taji_brokerage::FillSource;
    use taji_brokerage::intent::{
        Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif,
    };

    const ACCOUNT: &str = "alpha-dryrun";

    fn ts(s: i64) -> jiff::Timestamp {
        jiff::Timestamp::from_second(s).expect("valid ts")
    }

    fn ev(kind: EventKind) -> Event {
        ev_on(ACCOUNT, kind)
    }

    fn ev_on(stream: &str, kind: EventKind) -> Event {
        Event {
            id: EventId(1),
            stream_id: stream.to_string(),
            ts: ts(1_800_000_000),
            committed_at: ts(1_800_000_000),
            kind,
        }
    }

    fn intent(id: Uuid, symbol: &str) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: id,
            account: ACCOUNT.to_string(),
            source: OrderSource::Seat("alpha".into()),
            ref_price: Decimal::from(100),
            ref_price_asof: ts(1_800_000_000),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.to_string(),
                },
                side: Side::Buy,
                qty: Decimal::from(10),
                entry: Some(Exec::Moc),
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

    fn received(id: Uuid, symbol: &str) -> Event {
        ev(EventKind::IntentReceived {
            intent: intent(id, symbol),
        })
    }

    fn acked(id: Uuid, order: &str) -> Event {
        ev(EventKind::OrderAcked {
            native_id: None,
            intent_id: id,
            order_id: order.to_string(),
            broker: "sim".to_string(),
        })
    }

    fn leg_filled(id: Uuid, symbol: &str, order: &str) -> Event {
        ev(EventKind::LegFilled {
            intent_id: id,
            order_id: order.to_string(),
            execution_id: format!("exec-{order}"),
            instrument_id: symbol.to_string(),
            side: Side::Buy,
            quantity: Decimal::from(10),
            price: Decimal::from(100),
            fee: None,
            fee_in_kind: None,
            broker: "sim".to_string(),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        })
    }

    fn terminated(id: Uuid, order: &str, state: TerminalState, src: TerminalSource) -> Event {
        ev(EventKind::OrderTerminated {
            intent_id: id,
            order_id: order.to_string(),
            state,
            terminal_source: src,
            broker: "sim".to_string(),
            why: None,
        })
    }

    /// THE regression test. Reconstructs the lost-at-place journal shape of an
    /// 8-name auction basket -- 8 `IntentReceived`, zero acks, zero fills, 8
    /// reconciler-declared-lost terminals -- and requires the summary to NAME
    /// it. Without it this shape was indistinguishable from a clean session on
    /// every observable the node exposed.
    #[test]
    fn the_lost_at_place_signature_is_named_not_silent() {
        const BASKET: [&str; 8] = ["INTC", "CRDO", "HUT", "DELL", "FLEX", "UMC", "VSH", "QQQ"];
        let mut events = Vec::new();
        let ids: Vec<Uuid> = (0..8)
            .map(|_| taji_brokerage::ids::mint("intent"))
            .collect();
        for (i, sym) in BASKET.iter().enumerate() {
            events.push(received(ids[i], sym));
        }
        // The reconciler terminalized all 8 a minute later. No ack, no fill --
        // the place attempt returned `Unsupported` and journaled nothing.
        for (i, _) in BASKET.iter().enumerate() {
            events.push(terminated(
                ids[i],
                &format!("lost-{i}"),
                TerminalState::Unknown,
                TerminalSource::ReconcilerLostIntent,
            ));
        }

        let s = FillPathSummary::from_events(&events, ACCOUNT);
        assert_eq!(s.intents, 8, "all 8 intents were journaled");
        assert_eq!(s.acked, 0, "no order ever existed at the venue");
        assert_eq!(s.filled_orders, 0);
        assert_eq!(s.legs_filled, 0);
        assert_eq!(s.rejected_pre_wire, 0, "the gate never refused them");
        assert_eq!(
            s.lost_at_place, 8,
            "every intent must be attributed to the place-time failure"
        );
        assert!(!s.fully_filled());
        let anomalies = s.anomalies();
        assert!(
            anomalies
                .iter()
                .any(|a| a.contains("lost-at-place signature")),
            "the operator must be pointed at the mechanism, got {anomalies:?}"
        );
    }

    /// The clean shape: 8 intents, 8 acks, 8 fills, 8 `Filled`
    /// terminals, no anomalies.
    #[test]
    fn a_clean_basket_reports_fully_filled_with_no_anomalies() {
        const BASKET: [&str; 8] = ["INTC", "CRDO", "HUT", "DELL", "FLEX", "UMC", "VSH", "QQQ"];
        let mut events = Vec::new();
        let ids: Vec<Uuid> = (0..8)
            .map(|_| taji_brokerage::ids::mint("intent"))
            .collect();
        for (i, sym) in BASKET.iter().enumerate() {
            let order = format!("sim-ord-{}", i + 1);
            events.push(received(ids[i], sym));
            events.push(acked(ids[i], &order));
            events.push(leg_filled(ids[i], sym, &order));
            events.push(terminated(
                ids[i],
                &order,
                TerminalState::Filled,
                TerminalSource::BrokerWire,
            ));
        }

        let s = FillPathSummary::from_events(&events, ACCOUNT);
        assert_eq!(s.intents, 8);
        assert_eq!(s.acked, 8);
        assert_eq!(s.filled_orders, 8);
        assert_eq!(s.legs_filled, 8);
        assert_eq!(s.terminated_filled, 8);
        assert_eq!(s.lost_at_place, 0);
        assert_eq!(s.working, 0);
        assert_eq!(s.acked_unfilled, 0);
        assert_eq!(s.in_flight, 0);
        assert!(s.fully_filled());
        assert!(
            s.anomalies().is_empty(),
            "a clean path must produce NO anomaly lines, got {:?}",
            s.anomalies()
        );
    }

    /// MOO exits that expire unfilled. Distinct from the
    /// lost-at-place shape -- the orders DID exist at the venue -- and the summary must
    /// say so with a different anomaly.
    #[test]
    fn expired_exits_report_acked_unfilled_not_lost_at_place() {
        let mut events = Vec::new();
        let ids: Vec<Uuid> = (0..7)
            .map(|_| taji_brokerage::ids::mint("intent"))
            .collect();
        for (i, id) in ids.iter().enumerate() {
            let order = format!("moo-{i}");
            events.push(received(*id, "INTC"));
            events.push(acked(*id, &order));
            // 3 of 7 filled at the open; 4 expired -- the observed 07-21 shape.
            if i < 3 {
                events.push(leg_filled(*id, "INTC", &order));
                events.push(terminated(
                    *id,
                    &order,
                    TerminalState::Filled,
                    TerminalSource::BrokerWire,
                ));
            } else {
                events.push(terminated(
                    *id,
                    &order,
                    TerminalState::Expired,
                    TerminalSource::BrokerWire,
                ));
            }
        }

        let s = FillPathSummary::from_events(&events, ACCOUNT);
        assert_eq!(s.intents, 7);
        assert_eq!(s.acked, 7, "every exit order DID reach the venue");
        assert_eq!(s.filled_orders, 3);
        assert_eq!(s.acked_unfilled, 4);
        assert_eq!(
            s.lost_at_place, 0,
            "an expired order is NOT a lost intent -- conflating them would \
             misdirect the operator to the wrong mechanism"
        );
        assert_eq!(s.terminals_by_state.get("Expired"), Some(&4));
        assert_eq!(s.terminals_by_state.get("Filled"), Some(&3));
        let anomalies = s.anomalies();
        assert!(
            anomalies.iter().any(|a| a.contains("WITHOUT filling")),
            "got {anomalies:?}"
        );
        assert!(
            !anomalies.iter().any(|a| a.contains("lost-at-place")),
            "must NOT blame the place path, got {anomalies:?}"
        );
    }

    /// A multi-leg order fills several legs under ONE intent. `legs_filled` must
    /// count events while `filled_orders` counts intents -- if `filled_orders`
    /// counted events it would exceed `intents` and break the conservation law.
    #[test]
    fn multi_leg_fills_inflate_legs_but_not_filled_orders() {
        let id = taji_brokerage::ids::mint("intent");
        let events = vec![
            received(id, "SPXW"),
            acked(id, "ord-1"),
            leg_filled(id, "leg-a", "ord-1"),
            leg_filled(id, "leg-b", "ord-1"),
            leg_filled(id, "leg-c", "ord-1"),
            leg_filled(id, "leg-d", "ord-1"),
            terminated(
                id,
                "ord-1",
                TerminalState::Filled,
                TerminalSource::BrokerWire,
            ),
        ];
        let s = FillPathSummary::from_events(&events, ACCOUNT);
        assert_eq!(s.intents, 1);
        assert_eq!(s.filled_orders, 1, "one INTENT filled");
        assert_eq!(s.legs_filled, 4, "four LEGS filled");
        assert!(s.fully_filled());
    }

    /// A gate refusal is not a lost intent: no order exists, which is the
    /// fail-closed direction. It must be reported in its own bucket.
    #[test]
    fn a_gate_refusal_is_counted_separately_from_a_place_failure() {
        let id = taji_brokerage::ids::mint("intent");
        let events = vec![
            received(id, "NQ"),
            ev(EventKind::IntentRejected {
                intent_id: id,
                reason: crate::gate::RejectReason::StaleRefPrice {
                    age_ms: 300_000,
                    max_age_ms: 90_000,
                },
            }),
        ];
        let s = FillPathSummary::from_events(&events, ACCOUNT);
        assert_eq!(s.rejected_pre_wire, 1);
        assert_eq!(s.lost_at_place, 0);
        assert_eq!(s.in_flight, 0, "a rejected intent is NOT in flight");
        assert!(!s.fully_filled());
    }

    /// The module's first conservation law.
    fn assert_conserved(s: &FillPathSummary) {
        assert_eq!(
            s.intents,
            s.acked
                + s.rejected_pre_wire
                + s.venue_refused
                + s.lost_at_place
                + s.rejected_at_place
                + s.in_flight,
            "{s:?}"
        );
    }

    /// The venue refused the POST: the actor journals `OrderTerminated{Rejected, BrokerWire}`
    /// with no ack and no `IntentRejected`. The intent lands in its own bucket, the
    /// conservation law holds, and the anomalies name it.
    #[test]
    fn a_venue_refusal_at_place_is_counted_and_named() {
        let id = taji_brokerage::ids::mint("intent");
        let events = vec![
            received(id, "SPY"),
            terminated(
                id,
                &id.to_string(),
                TerminalState::Rejected,
                TerminalSource::BrokerWire,
            ),
        ];
        let s = FillPathSummary::from_events(&events, ACCOUNT);
        assert_eq!((s.intents, s.acked, s.lost_at_place), (1, 0, 0));
        assert_eq!(s.rejected_at_place, 1);
        assert_eq!(s.in_flight, 0);
        assert_conserved(&s);
        let anomalies = s.anomalies();
        assert!(
            anomalies.iter().any(|a| a.contains("refused at place")),
            "got {anomalies:?}"
        );
    }

    /// A venue 429 is journaled `IntentRejected{VenueRefused}`: the venue refused it, not the
    /// risk gate, and the anomalies say which.
    #[test]
    fn a_venue_refusal_is_not_worded_as_the_risk_gates() {
        let id = taji_brokerage::ids::mint("intent");
        let events = vec![
            received(id, "SPY"),
            ev(EventKind::IntentRejected {
                intent_id: id,
                reason: crate::gate::RejectReason::VenueRefused {
                    broker: "sim".into(),
                    detail: "429 rate limited, retry after 1 s".into(),
                },
            }),
        ];
        let s = FillPathSummary::from_events(&events, ACCOUNT);
        assert_eq!((s.venue_refused, s.rejected_pre_wire), (1, 0));
        assert_eq!(s.in_flight, 0);
        assert_conserved(&s);
        let anomalies = s.anomalies();
        assert!(
            !anomalies.iter().any(|a| a.contains("risk gate")),
            "got {anomalies:?}"
        );
        assert!(
            anomalies.iter().any(|a| a.contains("refused by the venue")),
            "got {anomalies:?}"
        );
    }

    /// An intent dispatched but not yet acked is `in_flight`, NOT
    /// `lost_at_place`. Getting this wrong would fire a lost-at-place anomaly on every
    /// healthy tick that happens to land mid-dispatch, which trains the operator
    /// to ignore the list.
    #[test]
    fn a_freshly_dispatched_intent_is_in_flight_not_lost() {
        let id = taji_brokerage::ids::mint("intent");
        let s = FillPathSummary::from_events(&[received(id, "SPY")], ACCOUNT);
        assert_eq!(s.in_flight, 1);
        assert_eq!(s.lost_at_place, 0);
        assert!(
            s.anomalies().is_empty(),
            "an in-flight intent must raise NO anomaly, got {:?}",
            s.anomalies()
        );
    }

    /// Acked-and-working: mid-session normal, no anomaly.
    #[test]
    fn an_acked_working_order_raises_no_anomaly() {
        let id = taji_brokerage::ids::mint("intent");
        let events = vec![received(id, "SPY"), acked(id, "ord-1")];
        let s = FillPathSummary::from_events(&events, ACCOUNT);
        assert_eq!(s.working, 1);
        assert_eq!(s.acked_unfilled, 0, "not terminal yet -- not yet a failure");
        assert!(s.anomalies().is_empty());
    }

    /// The fold is account-scoped. A sibling account's events on another stream
    /// must not leak into this account's accounting -- `events_in_range` is
    /// account-keyed and a journal may be shared.
    #[test]
    fn another_accounts_events_are_ignored() {
        let mine = taji_brokerage::ids::mint("intent");
        let theirs = taji_brokerage::ids::mint("intent");
        let events = vec![
            received(mine, "SPY"),
            acked(mine, "ord-1"),
            leg_filled(mine, "SPY", "ord-1"),
            ev_on(
                "beta-dryrun",
                EventKind::IntentReceived {
                    intent: intent(theirs, "NQ"),
                },
            ),
            ev_on(
                "beta-dryrun",
                EventKind::OrderTerminated {
                    intent_id: theirs,
                    order_id: "lost-1".to_string(),
                    state: TerminalState::Unknown,
                    terminal_source: TerminalSource::ReconcilerLostIntent,
                    broker: "sim".to_string(),
                    why: None,
                },
            ),
        ];
        let s = FillPathSummary::from_events(&events, ACCOUNT);
        assert_eq!(s.intents, 1, "only this account's intent");
        assert_eq!(
            s.lost_at_place, 0,
            "the OTHER account's lost intent must not appear here"
        );
    }

    /// A dedupe-replayed ack (the same intent acked twice) must not double-count
    /// a stage. `ON CONFLICT DO NOTHING` means the journal can hold one row per
    /// dedupe key, but `events_in_range` windows overlap across ticks and a
    /// caller may hand us the same event twice.
    #[test]
    fn repeated_events_for_one_intent_do_not_inflate_stage_counts() {
        let id = taji_brokerage::ids::mint("intent");
        let events = vec![
            received(id, "SPY"),
            received(id, "SPY"),
            acked(id, "ord-1"),
            acked(id, "ord-1"),
            terminated(
                id,
                "ord-1",
                TerminalState::Filled,
                TerminalSource::BrokerWire,
            ),
            terminated(
                id,
                "ord-1",
                TerminalState::Filled,
                TerminalSource::BrokerWire,
            ),
        ];
        let s = FillPathSummary::from_events(&events, ACCOUNT);
        assert_eq!(s.intents, 1);
        assert_eq!(s.acked, 1);
        assert_eq!(s.terminated, 1);
        assert_eq!(
            s.terminals_by_state.get("Filled"),
            Some(&1),
            "the histogram counts INTENTS, not terminal events"
        );
    }

    /// An intent that WAS acked and is later declared lost is not a
    /// place-failure. Pinning this keeps `lost_at_place` meaning exactly one
    /// thing.
    #[test]
    fn an_acked_then_lost_intent_is_not_counted_as_lost_at_place() {
        let id = taji_brokerage::ids::mint("intent");
        let events = vec![
            received(id, "SPY"),
            acked(id, "ord-1"),
            terminated(
                id,
                "ord-1",
                TerminalState::Unknown,
                TerminalSource::ReconcilerLostIntent,
            ),
        ];
        let s = FillPathSummary::from_events(&events, ACCOUNT);
        assert_eq!(s.acked, 1);
        assert_eq!(
            s.lost_at_place, 0,
            "it reached the venue -- the place path is not the mechanism"
        );
        assert_eq!(
            s.acked_unfilled, 1,
            "it is an acked order that never filled"
        );
    }

    /// `fully_filled` must be false on an empty journal. A node that has emitted
    /// nothing has not satisfied the criterion -- it has merely not failed it, and reading
    /// "true" there would let a seat that never decided anything pass the
    /// criterion.
    #[test]
    fn an_empty_journal_is_not_fully_filled() {
        let s = FillPathSummary::from_events(&[], ACCOUNT);
        assert_eq!(s.intents, 0);
        assert!(
            !s.fully_filled(),
            "zero intents must NOT read as a satisfied fill path"
        );
        assert!(s.anomalies().is_empty());
    }
}
