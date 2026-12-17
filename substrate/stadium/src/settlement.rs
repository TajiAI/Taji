//! Settlement synthesis: the journal+calendar-driven step that converges a cash-settled 0DTE
//! book to venue truth. European cash settlement produces NO closing venue
//! order (the residual condor "expires worthless at 16:00"), so without
//! this step the gross `held` store leaks by the combo magnitude every settled
//! night, and the position cap then refuses the next entry. The step synthesizes ONE Settlement-
//! provenance `PositionAdjusted` (`ComboSettlement` body) per (account,
//! underlying, expiry-date, episode): per-leg filled offsets AND the gross-held
//! release, applied in ONE atomic fold.
//!
//! # Pure/IO split (the reconcile `run()`/`reconcile_pass` precedent)
//! [`plan_settlement`] is PURE: (local events, calendar-derived session facts,
//! `now`) -> the plan. No IO, no clock reads, no venue calls. [`settlement_pass`]
//! is the IO wrapper: read the journal, apply the foreign-close
//! cross-check and the venue-flat gate through the QUERY-ONLY [`ReconcileOps`]
//! view, commit the single event. The account's reconcile task drives it
//! (one task), post-close (16:00 full / 13:00 half-day, from stadium's NYSE
//! calendar) and at boot (catch-up); the scheduling belongs to the host.
//!
//! # Fail-closed posture (all guards refuse, never guess)
//! - A MIXED-EXPIRY intent on the underlying still carrying exposure (open,
//!   or nonzero own fills): `Refused` (a calendar-spread consumer needs the
//!   per-leg bridge first). One closed long ago refuses nothing: its legs are
//!   unattributable, so they are never released.
//! - Refusals are per underlying: a refused one never stops the next from
//!   settling, and surfaces once nothing else is due.
//! - structural slot-granularity refusal: the release is SLOT-granular
//!   (`held[(acct,U)] -> 0`) while leg exclusions are LEG-granular, so ANY
//!   journaled intent touching U that is not all-legs-expired-on-or-before-D
//!   and still carries exposure (open, or nonzero own fills) refuses the
//!   underlying outright -- release-to-zero must never erase live exposure.
//! - Intent-less fills: unattributable -> excluded -> the normal fail-closed
//!   reconcile path owns any divergence they cause. Never guessed.
//! - foreign-close cross-check (`settlement_pass`): an UN-ACKED venue
//!   order with fills on expiry-attributable legs inside the expiry session
//!   REFUSES synthesis -- a human flattening near the close (or with the node
//!   down over a weekend) must surface as the HumanFlatten halt at the
//!   deadline, not be silently relabeled as expiry.
//! - Venue-flat gate (`settlement_pass`): synthesis waits until EVERY
//!   expiry-attributable leg with nonzero local net is ABSENT from venue
//!   positions (all-or-nothing per underlying) -- the venue's expired-position drop
//!   timing is UNOBSERVED (not observed), and synthesizing while the venue
//!   still lists the legs would spring a spurious per-leg-mismatch
//!   `Irreconcilable` on every settled night.
//! - Overdue backstop: past the deadline (next session open) a still-due
//!   settlement returns [`SettlementPlan::Overdue`]; the host's driver
//!   latches `HaltTaxonomy::SettlementOverdue`, `HaltScope::Source` + page. An
//!   expired European option still listed next morning is a real anomaly.
//!
//! # What settlement does NOT do
//! No venue order, no intent, no actor involvement; no settlement-price or PnL
//! computation (quantities only -- cash truth is the broker); no reconcile
//! classification change beyond the Phase E guard (reconcile.rs); no
//! `Reconciled`-summary emission (observability = the journaled event itself +
//! tracing + the halt path).
//!
//! # Scheduling
//! The host asks [`SettlementSession::latest_closed`] on each of its reconcile
//! ticks, from the first after the close, until the session answers not due,
//! refused or overdue; the venue-flat gate holds synthesis until the venue
//! drops the legs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rust_decimal::Decimal;
use taji_brokerage::InstrumentClass;
use taji_brokerage::intent::{Instrument, OrderKind};

use crate::error::StadiumError;
use crate::event::{AdjustmentBody, Event, EventKind, NewEvent, SettledLeg};
use crate::journal::Journal;
use crate::projection::{Projections, canonical_id, underlying_key};
use crate::reconcile_ops::ReconcileOps;

/// One expiry date's settlement window: `[settlement_ts, deadline_ts)`.
/// `settlement_ts` = that session's NYSE close (16:00 full / 13:00 half-day);
/// `deadline_ts` = the NEXT session's open (weekend/holiday-correct). Built
/// from stadium's own calendar; injected into the pure `reconcile::run()` as
/// DATA (the expected_refs precedent) for the Phase E expiry guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettlementWindow {
    pub settlement_ts: jiff::Timestamp,
    pub deadline_ts: jiff::Timestamp,
}

impl SettlementWindow {
    /// The window for an expiry date, from stadium's NYSE calendar. `None` for
    /// a non-trading date (no real option expires on one) -- an absent window
    /// means the Phase E guard never suppresses for that date (fail-closed).
    pub fn for_expiry(date: jiff::civil::Date) -> Option<Self> {
        Some(Self {
            settlement_ts: taji_brokerage::calendar::session_end_utc(date)?,
            deadline_ts: next_session_open(date)?,
        })
    }

    /// `settlement_ts <= now < deadline_ts`.
    pub fn contains(&self, now: jiff::Timestamp) -> bool {
        self.settlement_ts <= now && now < self.deadline_ts
    }
}

/// The first NYSE session open STRICTLY AFTER `date` (weekend- and
/// holiday-correct: a Friday expiry's deadline is Monday's open, or Tuesday's
/// over a Monday holiday). Bounded scan; `None` only on a calendar hole no
/// real date produces.
pub fn next_session_open(date: jiff::civil::Date) -> Option<jiff::Timestamp> {
    let mut d = date.tomorrow().ok()?;
    for _ in 0..15 {
        if let Some(open) = taji_brokerage::calendar::session_open_utc(d) {
            return Some(open);
        }
        d = d.tomorrow().ok()?;
    }
    None
}

/// Calendar facts for ONE session's settlement, carried as DATA (no wall reads
/// anywhere in this module -- the caller supplies `now` from its injected
/// `Clock`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettlementSession {
    /// NYSE session date of the expiry (ET-derived, never a UTC date --
    /// project_taji_date_convention_traps).
    pub date: jiff::civil::Date,
    /// Session open -- the `since` bound for the foreign-close
    /// cross-check's `orders_since` read.
    pub open_ts: jiff::Timestamp,
    /// Session close = settlement time (16:00 full / 13:00 half-day).
    pub settlement_ts: jiff::Timestamp,
    /// Next session open -- the overdue deadline.
    pub deadline_ts: jiff::Timestamp,
}

impl SettlementSession {
    /// The last session whose close is at or before `now`: the one a pass at
    /// `now` settles, with every earlier expiry.
    pub fn latest_closed(now: jiff::Timestamp) -> Option<Self> {
        let mut date = crate::auction::et_date(now);
        for _ in 0..15 {
            if let Some(session) = Self::for_date(date)
                && session.settlement_ts <= now
            {
                return Some(session);
            }
            date = date.yesterday().ok()?;
        }
        None
    }

    /// Build the session facts for a trading date from stadium's NYSE
    /// calendar. `None` on a weekend/holiday (no session, nothing settles).
    pub fn for_date(date: jiff::civil::Date) -> Option<Self> {
        Some(Self {
            date,
            open_ts: taji_brokerage::calendar::session_open_utc(date)?,
            settlement_ts: taji_brokerage::calendar::session_end_utc(date)?,
            deadline_ts: next_session_open(date)?,
        })
    }
}

/// The pure planner's verdict for one (account, session).
#[derive(Debug, Clone, PartialEq)]
pub enum SettlementPlan {
    /// Nothing to settle (pre-close, or no attributable exposure).
    NotDue,
    /// Settlement is due: `event` is the ONE `ComboSettlement` to commit once
    /// the venue-flat gate and the foreign-close cross-check clear. (Boxed:
    /// the event payload dwarfs the other variants.)
    Due {
        event: Box<NewEvent>,
        /// Expiry-attributable legs with NONZERO local net -- the venue-flat
        /// gate requires EVERY one of these ABSENT from venue positions
        /// (all-or-nothing per underlying).
        legs_awaiting_venue: Vec<String>,
        /// ALL expiry-attributable legs (nonzero or not) -- the
        /// foreign-close cross-check's match set.
        attributable_legs: Vec<String>,
    },
    /// Past the deadline (next session open) and still due -- the host's
    /// driver latches `HaltTaxonomy::SettlementOverdue` (Source scope) + page.
    Overdue { underlying: String, reason: String },
    /// Structural refusal (mixed-expiry intent, or a
    /// not-expired-attributable intent still carrying exposure on the
    /// underlying). Loud; never a release.
    Refused { reason: String },
}

/// Deduped per-intent per-leg fill nets (dedupe by `(broker, execution_id)`,
/// mirroring the projection/reconcile folds).
fn per_intent_leg_nets(local_events: &[Event]) -> BTreeMap<uuid::Uuid, BTreeMap<String, Decimal>> {
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    let mut out: BTreeMap<uuid::Uuid, BTreeMap<String, Decimal>> = BTreeMap::new();
    for e in local_events {
        if let EventKind::LegFilled {
            intent_id,
            broker,
            instrument_id,
            side,
            quantity,
            execution_id,
            ..
        } = &e.kind
        {
            if !seen.insert((broker.clone(), execution_id.clone())) {
                continue;
            }
            let signed = match side {
                taji_brokerage::intent::Side::Buy => *quantity,
                taji_brokerage::intent::Side::Sell => -*quantity,
            };
            *out.entry(*intent_id)
                .or_default()
                .entry(instrument_id.clone())
                .or_default() += signed;
        }
    }
    out
}

fn is_option_spread(kind: &OrderKind) -> bool {
    matches!(kind, OrderKind::Spread { .. }) && kind.class() == InstrumentClass::Option
}

/// The single shared expiry of an option intent's declared legs, if they all
/// agree. `None` for a mixed-expiry intent or a non-option kind.
fn single_expiry(kind: &OrderKind) -> Option<jiff::civil::Date> {
    if kind.class() != InstrumentClass::Option {
        return None;
    }
    let mut it = kind.legs().iter().map(|l| match l.instrument {
        Instrument::Option { expiry, .. } => Some(expiry),
        _ => None,
    });
    let first = it.next()??;
    it.all(|d| d == Some(first)).then_some(first)
}

/// Journal-only leg attribution, shared VERBATIM by the planner and the
/// reconcile Phase E guard: the set of expiry dates leg `leg` is attributable
/// to. `Some(dates)` only when the leg has at least one touching intent (via
/// its deduped fills) AND every touching intent is a single-expiry
/// option `Spread` with a journaled `IntentReceived`. `None` = unattributable
/// (intent-less fill, mixed-expiry or non-option toucher) -- callers must
/// fail closed (exclude from settlement; never suppress the flatten trigger).
pub fn leg_expiry_attribution(
    local_events: &[Event],
    leg: &str,
) -> Option<BTreeSet<jiff::civil::Date>> {
    let mut intents: BTreeMap<uuid::Uuid, &OrderKind> = BTreeMap::new();
    for e in local_events {
        if let EventKind::IntentReceived { intent } = &e.kind {
            intents.insert(intent.intent_id, &intent.kind);
        }
    }
    let mut touching: BTreeSet<uuid::Uuid> = BTreeSet::new();
    for e in local_events {
        if let EventKind::LegFilled {
            intent_id,
            instrument_id,
            ..
        } = &e.kind
            && instrument_id == leg
        {
            touching.insert(*intent_id);
        }
    }
    if touching.is_empty() {
        return None;
    }
    let mut dates = BTreeSet::new();
    for iid in &touching {
        let kind = intents.get(iid)?; // intent-less fill -> unattributable
        dates.insert(single_expiry(kind)?); // mixed/non-option -> unattributable
    }
    Some(dates)
}

/// PURE planner: (account, full local journal prefix, session facts, now) ->
/// the settlement plan. Deterministic: two derivations over the same inputs
/// byte-agree (asserted in tests). Multi-underlying books settle one
/// underlying per pass (BTreeMap order; the tick cadence converges
/// the rest); a refused underlying is skipped, and its refusal is the plan
/// only when no other underlying is due.
pub fn plan_settlement(
    account: &str,
    local_events: &[Event],
    session: &SettlementSession,
    now: jiff::Timestamp,
) -> SettlementPlan {
    if now < session.settlement_ts {
        return SettlementPlan::NotDue;
    }

    // Fold the journal once (the same fold the gate reads -- single source of
    // truth for `held`).
    let proj = Projections::from_events(local_events);
    let nets = per_intent_leg_nets(local_events);

    // Intent facts + the open (acked-not-terminated) set.
    let mut intents: BTreeMap<uuid::Uuid, (String, OrderKind)> = BTreeMap::new();
    let mut open: BTreeSet<uuid::Uuid> = BTreeSet::new();
    for e in local_events {
        match &e.kind {
            EventKind::IntentReceived { intent } => {
                intents.insert(
                    intent.intent_id,
                    (intent.account.clone(), intent.kind.clone()),
                );
            }
            EventKind::OrderAcked { intent_id, .. } => {
                open.insert(*intent_id);
            }
            EventKind::OrderTerminated { intent_id, .. } => {
                open.remove(intent_id);
            }
            _ => {}
        }
    }

    // Candidate underlyings: every option intent's underlying on this account.
    let mut candidates: BTreeSet<String> = BTreeSet::new();
    for (acct, kind) in intents.values() {
        if acct == account && is_option_spread(kind) {
            candidates.insert(underlying_key(kind));
        }
    }

    let mut refusals: Vec<String> = Vec::new();
    'candidates: for u in candidates {
        // ── Refusal scan over EVERY intent touching this underlying. ──
        for (iid, (acct, kind)) in &intents {
            if acct != account || underlying_key(kind) != u {
                continue;
            }
            let exposed = open.contains(iid)
                || nets
                    .get(iid)
                    .is_some_and(|m| m.values().any(|q| *q != Decimal::ZERO));
            match kind {
                OrderKind::Spread { .. } if is_option_spread(kind) => {
                    let Some(expiry) = single_expiry(kind) else {
                        // MIXED-EXPIRY with exposure: structurally refused
                        // (loud) -- a calendar-spread consumer needs the
                        // per-leg bridge.
                        if exposed {
                            refusals.push(format!(
                                "settlement refused for {account}/{u}: intent {iid} declares \
                                 mixed-expiry legs -- calendar spreads are outside the \
                                 single-expiry settlement contract"
                            ));
                            continue 'candidates;
                        }
                        continue;
                    };
                    if expiry > session.date {
                        // slot-granularity guard: an unexpired intent
                        // still carrying exposure on U makes release-to-zero
                        // unsound (it would erase live exposure from the
                        // gate's risk store -- the fail-DANGEROUS direction).
                        if exposed {
                            refusals.push(format!(
                                "settlement refused for {account}/{u}: intent {iid} \
                                 (expiry {expiry}) is not expired on or before \
                                 {} and still carries exposure -- release-to-zero \
                                 would erase live exposure",
                                session.date
                            ));
                            continue 'candidates;
                        }
                    }
                }
                // A non-option intent sharing the underlying key (e.g. an
                // equity trade on the same symbol string) has no expiry and
                // still-live exposure semantics settlement cannot reason
                // about: refuse if it carries any.
                _ => {
                    if exposed {
                        refusals.push(format!(
                            "settlement refused for {account}/{u}: non-option intent \
                             {iid} shares the underlying key and still carries \
                             exposure -- refusing to release over it"
                        ));
                        continue 'candidates;
                    }
                }
            }
        }

        // ── Attributable legs for (U, <= session.date). ──
        let mut leg_ids: BTreeSet<String> = BTreeSet::new();
        for (iid, per_leg) in &nets {
            let Some((acct, kind)) = intents.get(iid) else {
                continue; // intent-less fills: unattributable, excluded
            };
            if acct != account || underlying_key(kind) != u {
                continue;
            }
            leg_ids.extend(per_leg.keys().cloned());
        }
        let attributable: Vec<String> = leg_ids
            .iter()
            .filter(|leg| {
                // Every intent touching the leg (across ALL underlyings) must
                // be single-expiry <= session date AND on THIS underlying --
                // a leg shared with any other book is excluded (fail-closed).
                leg_expiry_attribution(local_events, leg).is_some_and(|dates| {
                    dates.iter().all(|d| *d <= session.date)
                        && nets.iter().all(|(iid, per_leg)| {
                            !per_leg.contains_key(leg.as_str())
                                || intents
                                    .get(iid)
                                    .is_some_and(|(_, kind)| underlying_key(kind) == u)
                        })
                })
            })
            .cloned()
            .collect();

        // Nonzero attributable nets, with the TYPED key the fills folded
        // under (enumerated from positions() -- never the intent-less
        // fallback).
        let positions = proj.positions(account);
        let nonzero: Vec<(&taji_brokerage::intent::Instrument, Decimal, &String)> = attributable
            .iter()
            .filter_map(|leg| {
                positions
                    .iter()
                    .find(|p| p.instrument.id() == canonical_id(leg))
                    .map(|p| (&p.instrument, p.qty, leg))
            })
            .collect();

        let held = proj.held_contracts(account, &u);
        let due_nets = !nonzero.is_empty();
        let due_held = held > Decimal::ZERO && !attributable.is_empty();
        if !due_nets && !due_held {
            continue;
        }

        if now >= session.deadline_ts {
            return SettlementPlan::Overdue {
                underlying: u.clone(),
                reason: format!(
                    "settlement for {account}/{u} ({}) still due at the next session open \
                     ({}): held {held}, {} leg(s) with nonzero net -- an expired European \
                     position persisting past the deadline is a real anomaly",
                    session.date,
                    session.deadline_ts,
                    nonzero.len()
                ),
            };
        }

        // ── Build the ONE ComboSettlement (everything resolved
        //    here, serialized on the event; the fold applies blindly). ──
        let n = local_events
            .iter()
            .filter(|e| {
                matches!(&e.kind,
                    EventKind::PositionAdjusted {
                        body: AdjustmentBody::ComboSettlement { underlying, settlement_date, .. },
                        ..
                    } if *underlying == u && *settlement_date == session.date)
            })
            .count();
        let legs: Vec<SettledLeg> = nonzero
            .iter()
            .map(|(key, net, leg)| SettledLeg {
                instrument_id: (*leg).clone(),
                instrument: (*key).clone(),
                quantity_delta: -*net,
            })
            .collect();
        let body = AdjustmentBody::ComboSettlement {
            underlying: u.clone(),
            settlement_date: session.date,
            held_release: held,
            legs,
        };
        let event = NewEvent::new(
            account,
            now,
            EventKind::PositionAdjusted {
                source: body.provenance(),
                reason: format!(
                    "{u} {} expiry cash-settled: {} leg net(s) offset, {held} gross held \
                     combo contract(s) released (episode {n})",
                    session.date,
                    nonzero.len()
                ),
                adjustment_id: format!("expiry:{u}:{}:{n}", session.date),
                body,
            },
        );
        return SettlementPlan::Due {
            event: Box::new(event),
            legs_awaiting_venue: nonzero.iter().map(|(_, _, leg)| (*leg).clone()).collect(),
            attributable_legs: attributable,
        };
    }
    if refusals.is_empty() {
        SettlementPlan::NotDue
    } else {
        SettlementPlan::Refused {
            reason: refusals.join("; "),
        }
    }
}

/// The IO pass outcome (the host driver's decision surface).
#[derive(Debug, Clone, PartialEq)]
pub enum SettlementOutcome {
    NotDue,
    /// The venue still lists expiry-attributable legs -- wait for the next
    /// tick (all-or-nothing per underlying; the drop timing is unobserved).
    AwaitingVenueFlat {
        still_listed: Vec<String>,
    },
    /// An un-acked venue order with fills on expiry-attributable legs
    /// exists inside the expiry session -- a possible out-of-band human close.
    /// Synthesis refused; the refusal falls through fail-closed (the Phase E
    /// guard expires at the deadline and HumanFlatten fires with its halt).
    RefusedForeignClose {
        reason: String,
    },
    /// One of OUR OWN acked venue orders carries executions on
    /// an expiry-attributable leg that are NOT YET in the local journal (the
    /// `(broker, execution_id)` unique has not landed). Synthesizing over stale
    /// nets here would commit a ComboSettlement the next reconcile then patches
    /// with the missing fills -> a phantom net inversion (false money-fact +
    /// spurious HumanFlatten). Distinct from `RefusedForeignClose`: the cause is
    /// our own un-journaled fills, not a foreign order, so the runbook is "the
    /// reconciler will patch and the NEXT pass settles" -- a TRANSIENT refusal.
    /// Fail-closed: if the fills are never journaled it degrades to the Phase E
    /// `Overdue` -> `SettlementOverdue` halt (no liveness hole).
    RefusedOwnUnjournaled {
        reason: String,
    },
    /// Structural refusal from the planner (mixed-expiry).
    Refused {
        reason: String,
    },
    /// The ONE event committed (`deduped` = a re-run structurally deduped on
    /// the `expiry:` key -- a no-op).
    Settled {
        deduped: bool,
    },
    /// Past the deadline and still due -- the caller latches
    /// `HaltTaxonomy::SettlementOverdue` (Source scope) + page.
    Overdue {
        underlying: String,
        reason: String,
    },
}

/// IO wrapper: fold the journal, run the pure planner, apply the
/// foreign-close cross-check and the venue-flat gate via the QUERY-ONLY view,
/// commit the single event. `Err` propagates to the host driver's existing
/// escalation (journal-down -> Global halt; venue-poll failures ride the
/// reconcile retry-budget class).
pub async fn settlement_pass<J: Journal>(
    journal: &Arc<J>,
    ops: &Arc<dyn ReconcileOps>,
    token: &str,
    account: &str,
    session: &SettlementSession,
    now: jiff::Timestamp,
) -> Result<SettlementOutcome, StadiumError> {
    // Full-history read: `held` and attribution accumulate across sessions --
    // a range-limited window would under-release (the reconcile `since` frame
    // does not apply here).
    let local = journal.events_since(account, None).await?;
    let plan = plan_settlement(account, &local, session, now);
    let (event, legs_awaiting_venue, attributable_legs) = match plan {
        SettlementPlan::NotDue => return Ok(SettlementOutcome::NotDue),
        SettlementPlan::Refused { reason } => return Ok(SettlementOutcome::Refused { reason }),
        SettlementPlan::Overdue { underlying, reason } => {
            return Ok(SettlementOutcome::Overdue { underlying, reason });
        }
        SettlementPlan::Due {
            event,
            legs_awaiting_venue,
            attributable_legs,
        } => (event, legs_awaiting_venue, attributable_legs),
    };

    // ── foreign-close cross-check: any UN-ACKED venue order with
    //    fills on an expiry-attributable leg inside the expiry session refuses
    //    synthesis (a silently-lost HumanFlatten halt is a stop-the-line
    //    signal lost). Leans on the venue orders-LIST being truthful for
    //    foreign/filled orders -- the surface already gated as a STOP. ──
    let ours: BTreeSet<String> = local
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderAcked { order_id, .. } => Some(order_id.clone()),
            _ => None,
        })
        .collect();
    // Every `(broker, execution_id)` fill this account has
    // already journaled. Our OWN acked order is exempt from the foreign-close
    // refusal ONLY once its venue executions on attributable legs are all on
    // file -- otherwise synthesis would run on stale nets the next reconcile
    // then patches (phantom net inversion).
    let journaled_execs: BTreeSet<&str> = local
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::LegFilled { execution_id, .. } => Some(execution_id.as_str()),
            _ => None,
        })
        .collect();
    let attributable: BTreeSet<&str> = attributable_legs.iter().map(String::as_str).collect();
    let venue_orders = ops
        .orders_since(token, account, session.open_ts)
        .await
        .map_err(|e| StadiumError::Brokerage(e.to_string()))?;
    for vo in &venue_orders {
        let own = ours.contains(&vo.order_id);
        for leg in &vo.legs {
            if leg.executions.is_empty() || !attributable.contains(leg.instrument_id.as_str()) {
                continue;
            }
            if !own {
                // foreign close: an un-acked venue order with fills on an
                // attributable leg is a possible out-of-band human close.
                return Ok(SettlementOutcome::RefusedForeignClose {
                    reason: format!(
                        "settlement refused for {account}: un-acked venue order {} has fills \
                         on expiry-attributable leg {} inside the expiry session -- possible \
                         out-of-band human close; falling through fail-closed (HumanFlatten \
                         at the deadline)",
                        vo.order_id, leg.instrument_id
                    ),
                });
            }
            // Our OWN acked order -- refuse if ANY execution on this
            // attributable leg is not yet journaled locally. A missing/absent
            // execution_id cannot be confirmed on file, so it counts as
            // un-journaled (fail-closed).
            let unjournaled = leg.executions.iter().any(|ex| {
                ex.execution_id
                    .as_deref()
                    .is_none_or(|id| !journaled_execs.contains(id))
            });
            if unjournaled {
                return Ok(SettlementOutcome::RefusedOwnUnjournaled {
                    reason: format!(
                        "settlement refused for {account}: our own acked order {} has \
                         venue fills on expiry-attributable leg {} not yet in the local \
                         journal -- refusing to synthesize over stale nets; the reconciler \
                         patches the fills and the next pass settles (fail-closed to \
                         SettlementOverdue at the deadline)",
                        vo.order_id, leg.instrument_id
                    ),
                });
            }
        }
    }

    // ── Venue-flat gate: EVERY attributable leg with nonzero local net must
    //    be ABSENT from venue positions (all-or-nothing per underlying). ──
    let venue_positions = ops
        .positions(token, account)
        .await
        .map_err(|e| StadiumError::Brokerage(e.to_string()))?;
    let still_listed: Vec<String> = legs_awaiting_venue
        .iter()
        .filter(|leg| {
            venue_positions
                .iter()
                .any(|p| p.instrument_id == **leg && p.side_quantity != Decimal::ZERO)
        })
        .cloned()
        .collect();
    if !still_listed.is_empty() {
        return Ok(SettlementOutcome::AwaitingVenueFlat { still_listed });
    }

    // ── Commit the ONE event (one append; a re-run structurally dedupes on
    //    the ("reconciler", "expiry:...") key). ──
    let outcomes = journal.append_money_reporting(&[*event]).await?;
    Ok(SettlementOutcome::Settled {
        deduped: outcomes[0].existing.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{EventId, TerminalSource, TerminalState};
    use crate::journal::mem::MemJournal;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Mutex;
    use taji_brokerage::EquitySession;
    use taji_brokerage::FillSource;
    use taji_brokerage::error::BrokerageError;
    use taji_brokerage::execution::{Execution, InstrumentPosition, LegState, OrderSnapshot};
    use taji_brokerage::intent::{
        Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderSource, PositionIntentEffect,
        Side, Tif,
    };

    const ACCT: &str = "5RH00000";

    fn ev(id: i64, kind: EventKind) -> Event {
        Event {
            id: EventId(id),
            stream_id: ACCT.into(),
            ts: "2026-07-06T14:30:00Z".parse().unwrap(),
            committed_at: "2026-07-06T14:30:00Z".parse().unwrap(),
            kind,
        }
    }

    /// 2026-07-06 (Mon, full session): open 13:30Z, close 20:00Z, next open
    /// 2026-07-07T13:30Z.
    fn session() -> SettlementSession {
        SettlementSession::for_date(jiff::civil::date(2026, 7, 6)).unwrap()
    }

    fn post_close() -> jiff::Timestamp {
        "2026-07-06T20:05:00Z".parse().unwrap()
    }

    /// An XSP condor intent with per-leg expiries, all-Open, qty 4.
    fn condor(iid: uuid::Uuid, expiries: &[jiff::civil::Date]) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: iid,
            account: ACCT.into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: expiries
                    .iter()
                    .enumerate()
                    .map(|(i, expiry)| Leg {
                        instrument: Instrument::Option {
                            root: "XSP".into(),
                            expiry: *expiry,
                            strike: Decimal::new(480 + i as i64, 0),
                            right: OptionRight::Put,
                        },
                        side: Side::Sell,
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
        }
    }

    /// Entry + ack + one fill (-4 on `leg`) + Filled terminal: held 4, net -4.
    fn filled_entry(id0: i64, expiry: jiff::civil::Date, leg: &str, order_id: &str) -> Vec<Event> {
        let iid = taji_brokerage::ids::mint("intent");
        vec![
            ev(
                id0,
                EventKind::IntentReceived {
                    intent: condor(iid, &[expiry]),
                },
            ),
            ev(
                id0 + 1,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: order_id.into(),
                },
            ),
            ev(
                id0 + 2,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: order_id.into(),
                    instrument_id: leg.into(),
                    side: Side::Sell,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::new(4, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: format!("e-{id0}"),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            ev(
                id0 + 3,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: order_id.into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "third".into(),
                    why: None,
                },
            ),
        ]
    }

    #[test]
    fn plan_not_due_before_close() {
        let evs = filled_entry(1, jiff::civil::date(2026, 7, 6), "XSP260706P09004000", "o1");
        let plan = plan_settlement(
            ACCT,
            &evs,
            &session(),
            "2026-07-06T19:00:00Z".parse().unwrap(),
        );
        assert_eq!(plan, SettlementPlan::NotDue);
    }

    /// M-5: a NON-OPTION intent (an equity on symbol "XSP") that shares the
    /// option underlying key AND still carries exposure (here acked -> open)
    /// REFUSES settlement -- release-to-zero cannot reason about a live equity
    /// position on the same key, so it must not erase it (the `_ =>` non-option
    /// arm). Exercises the arm the golden battery left uncovered.
    #[test]
    fn plan_refuses_non_option_sharing_underlying_with_exposure() {
        let opt_iid = taji_brokerage::ids::mint("intent");
        let eq_iid = taji_brokerage::ids::mint("intent");
        let equity = OrderIntent {
            hedge_ref: None,
            intent_id: eq_iid,
            account: ACCT.into(),
            source: OrderSource::Seat("demo".into()),
            ref_price: Decimal::new(500, 0),
            ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "XSP".into(),
                },
                side: Side::Buy,
                qty: Decimal::new(10, 0),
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
            // An XSP option intent makes "XSP" a settlement candidate; its expiry
            // == session date, so the option arm passes without refusing.
            ev(
                1,
                EventKind::IntentReceived {
                    intent: condor(opt_iid, &[jiff::civil::date(2026, 7, 6)]),
                },
            ),
            // The equity on the SAME key, acked -> in the open set -> exposure.
            ev(2, EventKind::IntentReceived { intent: equity }),
            ev(
                3,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: eq_iid,
                    broker: "third".into(),
                    order_id: "eq1".into(),
                },
            ),
        ];
        let plan = plan_settlement(ACCT, &evs, &session(), post_close());
        assert!(
            matches!(&plan, SettlementPlan::Refused { reason }
                if reason.contains("non-option intent") && reason.contains("XSP")),
            "a live non-option position on the shared key must refuse, got {plan:?}"
        );
    }

    /// The leak shape: entry filled, expiry passes, no closing order. Due after
    /// the close with the ONE self-contained event: held_release 4 (release-to-
    /// zero), one leg delta +4 on the TYPED key, the reserved `expiry:` dedupe
    /// id, Settlement provenance paired by construction. Two fresh derivations
    /// byte-agree (determinism).
    #[test]
    fn plan_due_after_close_builds_the_one_event() {
        let evs = filled_entry(1, jiff::civil::date(2026, 7, 6), "XSP260706P09004000", "o1");
        let plan = plan_settlement(ACCT, &evs, &session(), post_close());
        let SettlementPlan::Due {
            event,
            legs_awaiting_venue,
            attributable_legs,
        } = &plan
        else {
            panic!("expected Due, got {plan:?}");
        };
        assert_eq!(legs_awaiting_venue, &vec!["XSP260706P09004000".to_string()]);
        assert_eq!(attributable_legs, &vec!["XSP260706P09004000".to_string()]);
        assert_eq!(event.stream_id, ACCT, "event on the account's own stream");
        let EventKind::PositionAdjusted {
            source,
            adjustment_id,
            body,
            ..
        } = &event.kind
        else {
            panic!("expected PositionAdjusted");
        };
        assert_eq!(*source, TerminalSource::Settlement);
        assert_eq!(adjustment_id, "expiry:XSP:2026-07-06:0");
        let AdjustmentBody::ComboSettlement {
            underlying,
            settlement_date,
            held_release,
            legs,
        } = body
        else {
            panic!("expected ComboSettlement");
        };
        assert_eq!(underlying, "XSP");
        assert_eq!(*settlement_date, jiff::civil::date(2026, 7, 6));
        assert_eq!(*held_release, Decimal::new(4, 0));
        assert_eq!(legs.len(), 1);
        assert_eq!(legs[0].instrument_id, "XSP260706P09004000");
        assert_eq!(
            legs[0].instrument,
            Instrument::of_symbol("XSP260706P09004000").unwrap(),
            "typed key = the exact key the fills folded under"
        );
        assert_eq!(legs[0].quantity_delta, Decimal::new(4, 0), "-(-4) = +4");
        // Determinism: a second fresh derivation byte-agrees.
        assert_eq!(plan, plan_settlement(ACCT, &evs, &session(), post_close()));
    }

    /// Walk: a human flatten DURING the day already zeroed the nets via
    /// LegOffset and halted; the settlement step then finds held 4 with zero
    /// nets and emits an honest held-only release (empty legs).
    #[test]
    fn plan_held_only_release_after_intraday_legoffset() {
        let mut evs = filled_entry(1, jiff::civil::date(2026, 7, 6), "XSP260706P09004000", "o1");
        evs.push(ev(
            10,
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
        let plan = plan_settlement(ACCT, &evs, &session(), post_close());
        let SettlementPlan::Due {
            event,
            legs_awaiting_venue,
            ..
        } = &plan
        else {
            panic!("expected Due (held-only), got {plan:?}");
        };
        assert!(legs_awaiting_venue.is_empty(), "no nonzero nets to await");
        let EventKind::PositionAdjusted { body, .. } = &event.kind else {
            unreachable!()
        };
        let AdjustmentBody::ComboSettlement {
            held_release, legs, ..
        } = body
        else {
            unreachable!()
        };
        assert_eq!(*held_release, Decimal::new(4, 0));
        assert!(
            legs.is_empty(),
            "release Q, no nets to offset -- an honest fact"
        );
    }

    /// Repeat-episode counter: a late-discovered fill journaled AFTER episode 0
    /// re-creates nonzero nets; episode 1 is a NEW fact with dedupe suffix :1.
    #[test]
    fn plan_episode_counter_increments() {
        let mut evs = filled_entry(1, jiff::civil::date(2026, 7, 6), "XSP260706P09004000", "o1");
        // Episode 0 already journaled (held released, net offset).
        evs.push(ev(
            10,
            EventKind::PositionAdjusted {
                source: TerminalSource::Settlement,
                reason: "episode 0".into(),
                adjustment_id: "expiry:XSP:2026-07-06:0".into(),
                body: AdjustmentBody::ComboSettlement {
                    underlying: "XSP".into(),
                    settlement_date: jiff::civil::date(2026, 7, 6),
                    held_release: Decimal::new(4, 0),
                    legs: vec![SettledLeg {
                        instrument_id: "XSP260706P09004000".into(),
                        instrument: Instrument::of_symbol("XSP260706P09004000").unwrap(),
                        quantity_delta: Decimal::new(4, 0),
                    }],
                },
            },
        ));
        // A late-discovered fill on the same intent re-creates a nonzero net.
        let iid = match &evs[0].kind {
            EventKind::IntentReceived { intent } => intent.intent_id,
            _ => unreachable!(),
        };
        evs.push(ev(
            11,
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
                execution_id: "e-late".into(),
                fill_source: FillSource::ReconcilerDiscovery,
                role: None,
                tranche: None,
            },
        ));
        let plan = plan_settlement(ACCT, &evs, &session(), post_close());
        let SettlementPlan::Due { event, .. } = &plan else {
            panic!("expected Due episode 1, got {plan:?}");
        };
        let EventKind::PositionAdjusted { adjustment_id, .. } = &event.kind else {
            unreachable!()
        };
        assert_eq!(adjustment_id, "expiry:XSP:2026-07-06:1");
    }

    /// A calendar spread on `root` (expiries 2026-07-06 and 2026-07-07),
    /// received and acked: open, so it carries exposure.
    fn open_calendar(id0: i64, root: &str) -> Vec<Event> {
        let iid = taji_brokerage::ids::mint("intent");
        let mut intent = condor(
            iid,
            &[jiff::civil::date(2026, 7, 6), jiff::civil::date(2026, 7, 7)],
        );
        if let OrderKind::Spread { legs, .. } = &mut intent.kind {
            for leg in legs {
                if let Instrument::Option { root: r, .. } = &mut leg.instrument {
                    *r = root.into();
                }
            }
        }
        vec![
            ev(id0, EventKind::IntentReceived { intent }),
            ev(
                id0 + 1,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: format!("cal-{id0}"),
                },
            ),
        ]
    }

    /// A mixed-expiry intent still carrying exposure is structurally refused:
    /// a calendar-spread consumer needs the per-leg bridge first.
    #[test]
    fn plan_refuses_open_mixed_expiry_intent() {
        let mut evs = filled_entry(1, jiff::civil::date(2026, 7, 6), "XSP260706P09004000", "o1");
        evs.extend(open_calendar(10, "XSP"));
        let plan = plan_settlement(ACCT, &evs, &session(), post_close());
        assert!(
            matches!(&plan, SettlementPlan::Refused { reason } if reason.contains("mixed-expiry")),
            "got {plan:?}"
        );
    }

    /// A calendar spread closed long ago carries no exposure, so its
    /// underlying still settles.
    #[test]
    fn plan_settles_past_a_closed_mixed_expiry_intent() {
        let mut evs = filled_entry(1, jiff::civil::date(2026, 7, 6), "XSP260706P09004000", "o1");
        let mut calendar = open_calendar(10, "XSP");
        let EventKind::OrderAcked { intent_id, .. } = calendar[1].kind else {
            unreachable!()
        };
        calendar.push(ev(
            12,
            EventKind::OrderTerminated {
                intent_id,
                order_id: "cal-10".into(),
                state: TerminalState::Canceled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "third".into(),
                why: None,
            },
        ));
        evs.extend(calendar);
        let plan = plan_settlement(ACCT, &evs, &session(), post_close());
        assert!(matches!(&plan, SettlementPlan::Due { .. }), "got {plan:?}");
    }

    /// One refused underlying (SPY, sorting first) does not stop the next
    /// from settling.
    #[test]
    fn plan_settles_the_next_underlying_past_a_refused_one() {
        let mut evs = open_calendar(1, "SPY");
        evs.extend(filled_entry(
            10,
            jiff::civil::date(2026, 7, 6),
            "XSP260706P09004000",
            "o1",
        ));
        let plan = plan_settlement(ACCT, &evs, &session(), post_close());
        let SettlementPlan::Due { event, .. } = &plan else {
            panic!("expected Due for XSP, got {plan:?}");
        };
        let EventKind::PositionAdjusted { adjustment_id, .. } = &event.kind else {
            unreachable!()
        };
        assert_eq!(adjustment_id, "expiry:XSP:2026-07-06:0");
    }

    /// slot-granularity refusal: an OPEN unexpired intent on the same
    /// underlying refuses the release outright -- release-to-zero must never
    /// erase live exposure from the gate's risk store.
    #[test]
    fn plan_refuses_unexpired_open_intent_on_underlying() {
        let iid = taji_brokerage::ids::mint("intent");
        let mut evs = filled_entry(1, jiff::civil::date(2026, 7, 6), "XSP260706P09004000", "o1");
        evs.push(ev(
            10,
            EventKind::IntentReceived {
                intent: condor(iid, &[jiff::civil::date(2026, 7, 7)]),
            },
        ));
        evs.push(ev(
            11,
            EventKind::OrderAcked {
                native_id: None,
                intent_id: iid,
                broker: "third".into(),
                order_id: "o2".into(),
            },
        ));
        let plan = plan_settlement(ACCT, &evs, &session(), post_close());
        assert!(
            matches!(&plan, SettlementPlan::Refused { reason } if reason.contains("still carries exposure")),
            "got {plan:?}"
        );
    }

    /// An unexpired intent already TERMINATED but
    /// with live fills (nonzero net) also refuses.
    #[test]
    fn plan_refuses_unexpired_filled_intent_on_underlying() {
        let mut evs = filled_entry(1, jiff::civil::date(2026, 7, 6), "XSP260706P09004000", "o1");
        evs.extend(filled_entry(
            10,
            jiff::civil::date(2026, 7, 7),
            "XSP260706P09005000",
            "o2",
        ));
        let plan = plan_settlement(ACCT, &evs, &session(), post_close());
        assert!(
            matches!(&plan, SettlementPlan::Refused { reason } if reason.contains("still carries exposure")),
            "got {plan:?}"
        );
    }

    /// Guard battery (e), plan half: past the deadline a still-due settlement
    /// is Overdue (the driver latches `SettlementOverdue`, Source scope).
    #[test]
    fn plan_overdue_past_deadline() {
        let evs = filled_entry(1, jiff::civil::date(2026, 7, 6), "XSP260706P09004000", "o1");
        let plan = plan_settlement(
            ACCT,
            &evs,
            &session(),
            "2026-07-07T13:31:00Z".parse().unwrap(), // past next session open
        );
        assert!(
            matches!(&plan, SettlementPlan::Overdue { underlying, .. } if underlying == "XSP"),
            "got {plan:?}"
        );
    }

    /// Intent-less fills are unattributable -> excluded -> nothing due (the
    /// normal fail-closed reconcile path owns the divergence). Never guessed.
    #[test]
    fn plan_ignores_intent_less_fills() {
        let evs = vec![ev(
            1,
            EventKind::LegFilled {
                intent_id: taji_brokerage::ids::mint("intent"), // no IntentReceived on file
                broker: "third".into(),
                order_id: "o9".into(),
                instrument_id: "XSP260706P09021000".into(),
                side: Side::Sell,
                price: Decimal::new(20, 2),
                quantity: Decimal::new(4, 0),
                fee: None,
                fee_in_kind: None,
                execution_id: "e-orphan".into(),
                fill_source: FillSource::BrokerWire,
                role: None,
                tranche: None,
            },
        )];
        let plan = plan_settlement(ACCT, &evs, &session(), post_close());
        assert_eq!(plan, SettlementPlan::NotDue);
    }

    // ---- settlement_pass (IO) against a scriptable ReconcileOps double ----

    struct FakeOps {
        positions: Mutex<Vec<InstrumentPosition>>,
        orders: Mutex<Vec<OrderSnapshot>>,
    }

    impl FakeOps {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                positions: Mutex::new(Vec::new()),
                orders: Mutex::new(Vec::new()),
            })
        }
        fn set_positions(&self, p: Vec<InstrumentPosition>) {
            *self.positions.lock().unwrap() = p;
        }
        fn set_orders(&self, o: Vec<OrderSnapshot>) {
            *self.orders.lock().unwrap() = o;
        }
    }

    impl ReconcileOps for FakeOps {
        fn broker_id(&self) -> &'static str {
            "third"
        }
        fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
            Some(intent.intent_id.to_string())
        }
        fn order_status(
            &self,
            _token: &str,
            _order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            Box::pin(async { Err(BrokerageError::Provider("not scripted".into())) })
        }
        fn orders_since(
            &self,
            _token: &str,
            _account: &str,
            _since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            let o = self.orders.lock().unwrap().clone();
            Box::pin(async move { Ok(o) })
        }
        fn positions(
            &self,
            _token: &str,
            _account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            let p = self.positions.lock().unwrap().clone();
            Box::pin(async move { Ok(p) })
        }
    }

    async fn seed_journal(j: &Arc<MemJournal>) {
        let evs = filled_entry(1, jiff::civil::date(2026, 7, 6), "XSP260706P09004000", "o1");
        let new_events: Vec<NewEvent> = evs
            .iter()
            .map(|e| NewEvent::new(e.stream_id.clone(), e.ts, e.kind.clone()))
            .collect();
        j.append_money(&new_events).await.unwrap();
    }

    /// Venue-flat gate: the venue still lists an expiry-attributable leg with
    /// nonzero local net -> AwaitingVenueFlat, NOTHING committed (drop
    /// timing unobserved; premature synthesis would spring a spurious
    /// Irreconcilable).
    #[tokio::test]
    async fn pass_awaits_venue_flat() {
        let j = Arc::new(MemJournal::new());
        seed_journal(&j).await;
        let ops = FakeOps::new();
        ops.set_positions(vec![InstrumentPosition {
            instrument_id: "XSP260706P09004000".into(),
            side_quantity: Decimal::new(-4, 0),
            avg_entry_price: None,
            current_price: None,
        }]);
        let before = j.events_since(ACCT, None).await.unwrap().len();
        let out = settlement_pass(
            &j,
            &(ops.clone() as Arc<dyn ReconcileOps>),
            "tok",
            ACCT,
            &session(),
            post_close(),
        )
        .await
        .unwrap();
        assert_eq!(
            out,
            SettlementOutcome::AwaitingVenueFlat {
                still_listed: vec!["XSP260706P09004000".to_string()]
            }
        );
        assert_eq!(
            j.events_since(ACCT, None).await.unwrap().len(),
            before,
            "nothing committed while the venue still lists the leg"
        );
    }

    /// Happy path + idempotency: venue flat -> ONE event committed; a re-run
    /// structurally dedupes on the `expiry:` key (row count unchanged).
    #[tokio::test]
    async fn pass_settles_when_venue_flat_and_rerun_dedupes() {
        let j = Arc::new(MemJournal::new());
        seed_journal(&j).await;
        let ops = FakeOps::new(); // positions empty = venue flat
        let out = settlement_pass(
            &j,
            &(ops.clone() as Arc<dyn ReconcileOps>),
            "tok",
            ACCT,
            &session(),
            post_close(),
        )
        .await
        .unwrap();
        assert_eq!(out, SettlementOutcome::Settled { deduped: false });
        let after_first = j.events_since(ACCT, None).await.unwrap();
        assert_eq!(
            after_first
                .iter()
                .filter(|e| matches!(&e.kind, EventKind::PositionAdjusted { .. }))
                .count(),
            1,
            "exactly ONE ComboSettlement committed"
        );
        // Post-settlement the projection is flat and released.
        let proj = Projections::from_events(&after_first);
        assert!(proj.positions(ACCT).is_empty());
        assert_eq!(proj.position_contracts(ACCT, "XSP"), Decimal::ZERO);
        // Re-run: idempotent by CONVERGENCE -- the journal now holds the
        // settlement, so the plan derives NotDue (nothing due, nothing
        // appended). The OTHER idempotency layer -- a re-derivation from the
        // pre-commit prefix hitting the reserved ("reconciler", "expiry:...")
        // dedupe key -- is the mechanism, proven in journal_contract step 7
        // (Mem + Pg) and exercised below by re-appending the committed event.
        let out2 = settlement_pass(
            &j,
            &(ops as Arc<dyn ReconcileOps>),
            "tok",
            ACCT,
            &session(),
            post_close(),
        )
        .await
        .unwrap();
        assert_eq!(out2, SettlementOutcome::NotDue);
        assert_eq!(
            j.events_since(ACCT, None).await.unwrap().len(),
            after_first.len(),
            "re-run appends nothing"
        );
        // Structural-dedupe layer: re-appending the SAME synthesis output (the
        // crash-window shape: derived from the pre-commit prefix) is a
        // no-op on the expiry: key.
        let committed = after_first
            .iter()
            .find(|e| matches!(&e.kind, EventKind::PositionAdjusted { .. }))
            .unwrap();
        let replay = NewEvent::new(
            committed.stream_id.clone(),
            committed.ts,
            committed.kind.clone(),
        );
        let outcomes = j.append_money_reporting(&[replay]).await.unwrap();
        assert!(
            outcomes[0].existing.is_some(),
            "a re-derived settlement event structurally dedupes (T4)"
        );
        assert_eq!(
            j.events_since(ACCT, None).await.unwrap().len(),
            after_first.len(),
            "structural dedupe adds no row"
        );
    }

    /// foreign-close cross-check: an UN-ACKED venue order with fills on
    /// an expiry-attributable leg inside the session REFUSES synthesis (a
    /// possible human close must surface as HumanFlatten at the deadline, not
    /// be relabeled as expiry). Our OWN acked order does NOT trip it; neither
    /// does a foreign order on an unrelated leg.
    #[tokio::test]
    async fn pass_refuses_foreign_close_on_attributable_leg() {
        let j = Arc::new(MemJournal::new());
        seed_journal(&j).await;
        let ops = FakeOps::new(); // venue flat (the human's close removed the position)
        let foreign = OrderSnapshot {
            native_id: None,
            order_id: "human-close-1".into(), // NOT in our acked set
            ref_id: None,
            state: "filled".into(),
            cancelable: false,
            legs: vec![LegState {
                instrument_id: "XSP260706P09004000".into(),
                side: Side::Buy,
                executions: vec![Execution {
                    corrects: None,
                    price: Decimal::new(30, 2),
                    quantity: Decimal::new(4, 0),
                    timestamp: "2026-07-06T19:58:00Z".into(),
                    execution_id: Some("x-human".into()),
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
        };
        ops.set_orders(vec![foreign]);
        let before = j.events_since(ACCT, None).await.unwrap().len();
        let out = settlement_pass(
            &j,
            &(ops.clone() as Arc<dyn ReconcileOps>),
            "tok",
            ACCT,
            &session(),
            post_close(),
        )
        .await
        .unwrap();
        assert!(
            matches!(&out, SettlementOutcome::RefusedForeignClose { reason }
                if reason.contains("human-close-1") && reason.contains("XSP260706P09004000")),
            "got {out:?}"
        );
        assert_eq!(
            j.events_since(ACCT, None).await.unwrap().len(),
            before,
            "refusal commits nothing"
        );

        // Negative control 1: our OWN acked order (o1) with fills is fine.
        ops.set_orders(vec![OrderSnapshot {
            native_id: None,
            order_id: "o1".into(), // acked by us
            ref_id: None,
            state: "filled".into(),
            cancelable: false,
            legs: vec![LegState {
                instrument_id: "XSP260706P09004000".into(),
                side: Side::Sell,
                executions: vec![Execution {
                    corrects: None,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::new(4, 0),
                    timestamp: "2026-07-06T14:31:00Z".into(),
                    execution_id: Some("e-1".into()),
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
        }]);
        let out = settlement_pass(
            &j,
            &(ops.clone() as Arc<dyn ReconcileOps>),
            "tok",
            ACCT,
            &session(),
            post_close(),
        )
        .await
        .unwrap();
        assert_eq!(out, SettlementOutcome::Settled { deduped: false });

        // Negative control 2 (fresh journal): a foreign order on an UNRELATED
        // leg does not refuse.
        let j2 = Arc::new(MemJournal::new());
        seed_journal(&j2).await;
        let ops2 = FakeOps::new();
        ops2.set_orders(vec![OrderSnapshot {
            native_id: None,
            order_id: "human-other".into(),
            ref_id: None,
            state: "filled".into(),
            cancelable: false,
            legs: vec![LegState {
                instrument_id: "XSP260706P09011000".into(),
                side: Side::Buy,
                executions: vec![Execution {
                    corrects: None,
                    price: Decimal::new(30, 2),
                    quantity: Decimal::ONE,
                    timestamp: "2026-07-06T15:00:00Z".into(),
                    execution_id: Some("x-other".into()),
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
        }]);
        let out = settlement_pass(
            &j2,
            &(ops2 as Arc<dyn ReconcileOps>),
            "tok",
            ACCT,
            &session(),
            post_close(),
        )
        .await
        .unwrap();
        assert_eq!(out, SettlementOutcome::Settled { deduped: false });
    }

    /// Our OWN acked order (o1) whose venue fills on an
    /// expiry-attributable leg are NOT YET in the local journal REFUSES synthesis
    /// -- synthesizing over stale nets would be patched by the next reconcile into
    /// a phantom net inversion (false money-fact + spurious HumanFlatten). Distinct
    /// from the JOURNALED own-order case (negative control 1 in
    /// `pass_refuses_foreign_close_on_attributable_leg`, which PROCEEDS to Settled).
    #[tokio::test]
    async fn pass_refuses_own_order_with_unjournaled_fills() {
        let j = Arc::new(MemJournal::new());
        seed_journal(&j).await; // journals order o1 with execution_id "e-1"
        let ops = FakeOps::new(); // venue flat (positions empty)
        // OUR own acked order o1, attributable leg opt-480P, but the venue reports
        // an execution id we have NOT journaled ("e-unposted").
        ops.set_orders(vec![OrderSnapshot {
            native_id: None,
            order_id: "o1".into(),
            ref_id: None,
            state: "filled".into(),
            cancelable: false,
            legs: vec![LegState {
                instrument_id: "XSP260706P09004000".into(),
                side: Side::Sell,
                executions: vec![Execution {
                    corrects: None,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::new(4, 0),
                    timestamp: "2026-07-06T14:31:00Z".into(),
                    execution_id: Some("e-unposted".into()),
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
        }]);
        let before = j.events_since(ACCT, None).await.unwrap().len();
        let out = settlement_pass(
            &j,
            &(ops.clone() as Arc<dyn ReconcileOps>),
            "tok",
            ACCT,
            &session(),
            post_close(),
        )
        .await
        .unwrap();
        assert!(
            matches!(&out, SettlementOutcome::RefusedOwnUnjournaled { reason }
                if reason.contains("o1") && reason.contains("XSP260706P09004000")),
            "own order with an un-journaled fill must refuse, got {out:?}"
        );
        assert_eq!(
            j.events_since(ACCT, None).await.unwrap().len(),
            before,
            "refusal commits nothing"
        );

        // Sub-case: a venue execution with NO execution_id also refuses (it
        // cannot be confirmed on file -> fail-closed).
        ops.set_orders(vec![OrderSnapshot {
            native_id: None,
            order_id: "o1".into(),
            ref_id: None,
            state: "filled".into(),
            cancelable: false,
            legs: vec![LegState {
                instrument_id: "XSP260706P09004000".into(),
                side: Side::Sell,
                executions: vec![Execution {
                    corrects: None,
                    price: Decimal::new(20, 2),
                    quantity: Decimal::new(4, 0),
                    timestamp: "2026-07-06T14:31:00Z".into(),
                    execution_id: None,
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
        }]);
        let out = settlement_pass(
            &j,
            &(ops.clone() as Arc<dyn ReconcileOps>),
            "tok",
            ACCT,
            &session(),
            post_close(),
        )
        .await
        .unwrap();
        assert!(
            matches!(out, SettlementOutcome::RefusedOwnUnjournaled { .. }),
            "an execution with no exec-id must refuse (fail-closed): {out:?}"
        );
    }

    /// Window arithmetic: Friday expiry's deadline is MONDAY's open (weekend-
    /// correct); a holiday-bridged date scans further.
    /// Before Monday 2026-07-06's close the last closed session is Thursday's:
    /// Friday 2026-07-03 is the Independence Day holiday.
    #[test]
    fn latest_closed_walks_back_over_a_holiday_weekend() {
        let at = |ts: &str| {
            SettlementSession::latest_closed(ts.parse().unwrap())
                .unwrap()
                .date
        };
        assert_eq!(at("2026-07-06T19:59:00Z"), jiff::civil::date(2026, 7, 2));
        assert_eq!(at("2026-07-06T20:00:00Z"), jiff::civil::date(2026, 7, 6));
    }

    #[test]
    fn settlement_window_deadline_is_next_session_open() {
        // Fri 2026-07-10 -> deadline Mon 2026-07-13 13:30Z (EDT).
        let w = SettlementWindow::for_expiry(jiff::civil::date(2026, 7, 10)).unwrap();
        assert_eq!(
            w.settlement_ts,
            "2026-07-10T20:00:00Z".parse::<jiff::Timestamp>().unwrap()
        );
        assert_eq!(
            w.deadline_ts,
            "2026-07-13T13:30:00Z".parse::<jiff::Timestamp>().unwrap()
        );
        assert!(w.contains("2026-07-11T00:00:00Z".parse().unwrap()));
        assert!(!w.contains("2026-07-13T13:30:00Z".parse().unwrap()));
        // Half-day: 2026-11-27 closes 13:00 ET = 18:00Z.
        let h = SettlementWindow::for_expiry(jiff::civil::date(2026, 11, 27)).unwrap();
        assert_eq!(
            h.settlement_ts,
            "2026-11-27T18:00:00Z".parse::<jiff::Timestamp>().unwrap()
        );
        // Weekend date: no window (no session).
        assert_eq!(
            SettlementWindow::for_expiry(jiff::civil::date(2026, 7, 11)),
            None
        );
    }
}
