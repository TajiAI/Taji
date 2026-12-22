//! Typed per-leg discrepancy records and their journaled lifecycle:
//! `Opened -> Sighted* -> Confirmed | Resolved`, plus one `Overdue` page.
//!
//! A reconcile pass reports sightings ([`crate::reconcile::PassFindings`]); [`transitions`] turns
//! them into lifecycle rows against [`open_breaks`], the one fold of those rows. Nothing here
//! reads a clock or keeps state between passes, so a restart resumes from the journal alone.
//! The error book is [`error_book`] over that fold: every confirmed, unresolved break.

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use uuid::Uuid;

use crate::event::{AdjustmentBody, Event, EventKind, NewEvent, TerminalSource, TerminalState};
use crate::halt::HaltTaxonomy;

/// Seconds a break may stay Pending on an account that never goes quiet before it pages once.
/// 60x the 5 s poll, longer than any observed fill burst (the longest converged in 3.5 s), and
/// under the 900 s stall rail so a stale gap pages before the rail would.
pub const PENDING_AGE_BOUND_SECS: i64 = 300;

/// Seconds a break our working orders could close waits for the venue's order read to show the
/// fill before it confirms: Alpaca's order read trailed its positions read by 0.27 s and 0.67 s
/// (paper), and a gap still there this long after is not that lag.
pub const READ_LAG_BOUND_SECS: i64 = 5;

/// `UUIDv5(Uuid::NAMESPACE_URL, b"https://stadium.trading/break-id/v1")`, pinned: changing it
/// would re-mint every open break's id across a restart.
pub const BREAK_NAMESPACE: Uuid = Uuid::from_u128(0x8639_9e2a_edba_526e_ab73_cc18_c7a7_bfb4);

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum DiscrepancyKind {
    SignFlipped,
    PositionMissing,
    QuantityShort,
    QuantityExcess,
    /// Phase A found no venue order for an unacked intent; `structure == [intent_id]`.
    OrderMissing,
    UnconfirmedQuantity,
    /// A crypto leg short of its book by at most [`CRYPTO_FEE_CEILING`] of its unmeasured buys
    /// ([`in_kind_fees`]): the venue took its fee in the credited asset.
    CryptoFee,
    /// The pass refused the venue's fill: its id names no `Instrument`; `expected` 0, `actual`
    /// the venue's quantity.
    UnspelledLeg,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Discrepancy {
    pub break_id: Uuid,
    pub account: String,
    /// The Phase E leg id, as the venue spells it.
    pub instrument: String,
    /// `Projections::owner_of_instrument` at sighting, `source_key` form.
    pub owner: Option<String>,
    pub kind: DiscrepancyKind,
    pub expected: Decimal,
    pub actual: Decimal,
    /// Intents with a (broker, execution_id)-deduped `LegFilled` on this leg, journal order.
    pub structure: Vec<Uuid>,
}

/// Unchanged across two consecutive sightings = the account was quiet.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuietMark {
    /// How many order events the account's stream holds in the pass's read, which replay keeps
    /// where it reassigns ids: an order submitted after one pass journals its `IntentReceived`
    /// before the wire, so the next pass sees it move.
    pub last_order_event: i64,
    /// Execution quantity the venue reports on this leg over our orders.
    pub venue_cum: Decimal,
    /// What our working orders on this leg may still execute in the gap's direction. Nonzero,
    /// the gap may be our own fill the venue's order read has not caught up with, so the break
    /// waits up to [`READ_LAG_BOUND_SECS`] rather than confirming.
    #[serde(default, skip_serializing_if = "Decimal::is_zero")]
    pub in_flight: Decimal,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub enum Action {
    Adopt,
    Halt,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub enum PageSeverity {
    None,
    Info,
    Critical,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "DiscrepancyRule")]
pub struct Rule {
    pub action: Action,
    pub page: PageSeverity,
}

/// One field per kind: decode IS the completeness check. No serde default, ever.
/// `CryptoFee` has no field: it is the venue's fee, never an owner's call ([`CRYPTO_FEE_RULE`]).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct DiscrepancyPolicy {
    pub sign_flipped: Rule,
    pub position_missing: Rule,
    pub quantity_short: Rule,
    pub quantity_excess: Rule,
    pub order_missing: Rule,
    pub unconfirmed_quantity: Rule,
}

impl DiscrepancyPolicy {
    #[must_use]
    pub fn rule(&self, kind: DiscrepancyKind) -> Rule {
        match kind {
            DiscrepancyKind::SignFlipped => self.sign_flipped,
            DiscrepancyKind::PositionMissing => self.position_missing,
            DiscrepancyKind::QuantityShort => self.quantity_short,
            DiscrepancyKind::QuantityExcess => self.quantity_excess,
            DiscrepancyKind::OrderMissing => self.order_missing,
            DiscrepancyKind::UnconfirmedQuantity => self.unconfirmed_quantity,
            DiscrepancyKind::CryptoFee => CRYPTO_FEE_RULE,
            DiscrepancyKind::UnspelledLeg => VENUE_RULE,
        }
    }
}

/// A venue's highest published crypto fee tier, taker 0.25% (read
/// 2026-10-06): the most any fill's in-kind fee can be; a bound for classification, never a fee.
pub const CRYPTO_FEE_CEILING: Decimal = Decimal::from_parts(25, 0, 0, false, 4);

/// A buy's truncation allowance: the finest quantity any crypto venue states (Alpaca's 9 places).
pub const CRYPTO_QUANTITY_UNIT: Decimal = Decimal::from_parts(1, 0, 0, false, 9);

/// An in-kind fee is a venue fact: the book adopts it, whoever owns the leg.
pub const CRYPTO_FEE_RULE: Rule = Rule {
    action: Action::Adopt,
    page: PageSeverity::Info,
};

/// The venue's answer for a break whose owner declared nothing.
pub const VENUE_RULE: Rule = Rule {
    action: Action::Halt,
    page: PageSeverity::Critical,
};

/// The human's policy: the human also trades at the venue, so for the human owner the venue's
/// book is the truth. An unconfirmed quantity is not a book, so its verdict stays `Halt`: a
/// surfaced break the human is never held to ([`crate::boot::break_scope`]).
pub const HUMAN_POLICY: DiscrepancyPolicy = {
    const ADOPT: Rule = Rule {
        action: Action::Adopt,
        page: PageSeverity::Info,
    };
    DiscrepancyPolicy {
        sign_flipped: ADOPT,
        position_missing: ADOPT,
        quantity_short: ADOPT,
        quantity_excess: ADOPT,
        order_missing: ADOPT,
        unconfirmed_quantity: VENUE_RULE,
    }
};

/// The taxonomy a confirmed `Halt` is raised under.
#[must_use]
pub fn halt_taxonomy(kind: DiscrepancyKind) -> HaltTaxonomy {
    match kind {
        DiscrepancyKind::PositionMissing => HaltTaxonomy::HumanFlatten,
        DiscrepancyKind::UnconfirmedQuantity | DiscrepancyKind::UnspelledLeg => {
            HaltTaxonomy::UnconfirmedVenueState
        }
        DiscrepancyKind::QuantityShort
        | DiscrepancyKind::QuantityExcess
        | DiscrepancyKind::SignFlipped
        | DiscrepancyKind::OrderMissing
        | DiscrepancyKind::CryptoFee => HaltTaxonomy::ReconcileIrreconcilable,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Resolution {
    Converged,
    Adopted,
    /// An operator moved the book to the venue ([`operator_resolution`]).
    Operator {
        reason: String,
    },
}

/// Last `PolicyDeclared` row per source wins (a reconnecting seat re-declares).
#[must_use]
pub fn declared_policies(events: &[Event]) -> BTreeMap<String, DiscrepancyPolicy> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::PolicyDeclared { source, policy } => Some((source.clone(), *policy)),
            _ => None,
        })
        .collect()
}

/// What an `Adopt` writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdoptLedger {
    /// A quantity kind: offset the one typed filled key to the venue's net.
    LegOffset {
        instrument: taji_brokerage::intent::Instrument,
    },
    /// `QuantityExcess` or `SignFlipped`: the venue holds shares Taji never saw fill, so the key
    /// takes the venue's net at its average on one row, else at no basis (`None`), never Taji's.
    VenueAdopted {
        instrument: taji_brokerage::intent::Instrument,
        venue_avg: Option<Decimal>,
    },
    /// `QuantityShort` or `QuantityExcess` a split explains ([`SplitRatio::explains`]): the key
    /// takes the venue's net and its basis scales by the ratio.
    Split {
        instrument: taji_brokerage::intent::Instrument,
        ratio: SplitRatio,
    },
    /// `OrderMissing`: the lost intent's terminal.
    LostIntent { intent_id: Uuid },
}

/// A split's ratio, every `from` shares having become `to`; both positive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplitRatio {
    pub from: Decimal,
    pub to: Decimal,
}

impl SplitRatio {
    /// Whether the split takes `d`'s book to the venue's net: to within a share, which a venue
    /// pays in cash rather than hold as a fraction.
    #[must_use]
    pub fn explains(&self, d: &Discrepancy) -> bool {
        (d.expected * self.to / self.from - d.actual).abs() < Decimal::ONE
    }
}

/// Pure. `None` when `expected == actual`. First match wins.
#[must_use]
pub fn classify(expected: Decimal, actual: Decimal) -> Option<DiscrepancyKind> {
    let zero = Decimal::ZERO;
    if expected == actual {
        None
    } else if expected != zero
        && actual != zero
        && expected.is_sign_negative() != actual.is_sign_negative()
    {
        Some(DiscrepancyKind::SignFlipped)
    } else if actual == zero {
        Some(DiscrepancyKind::PositionMissing)
    } else if actual.abs() < expected.abs() {
        Some(DiscrepancyKind::QuantityShort)
    } else {
        Some(DiscrepancyKind::QuantityExcess)
    }
}

/// Deterministic, so a replay and two writers at one `now` mint one id and dedupe to one row.
#[must_use]
pub fn break_id(account: &str, instrument: &str, now: jiff::Timestamp) -> Uuid {
    Uuid::new_v5(
        &BREAK_NAMESPACE,
        format!("{account}\0{instrument}\0{}", now.as_nanosecond()).as_bytes(),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenBreak {
    /// Latest Opened/Sighted payload.
    pub current: Discrepancy,
    pub quiet: QuietMark,
    /// The Opened row's `ts`.
    pub opened_at: jiff::Timestamp,
    /// Sighted rows so far.
    pub sightings: u32,
    pub confirmed: Option<(Action, PageSeverity)>,
    pub overdue: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum BreakFoldError {
    /// A Sighted/Confirmed/Overdue/Resolved row whose break_id has no open Opened row.
    #[error("{kind} row for break {break_id} has no open DiscrepancyOpened row")]
    Orphan { kind: &'static str, break_id: Uuid },
}

/// THE fold of the lifecycle rows. Keyed by instrument; a resolved break is absent; an orphan
/// row is `Err`, which every caller treats as "cannot reconcile". A row for an already resolved
/// break is skipped: an operator resolves outside the pass, so a pass that folded first can land
/// its rows after the `Resolved`.
pub fn open_breaks(events: &[Event]) -> Result<BTreeMap<String, OpenBreak>, BreakFoldError> {
    let mut open: BTreeMap<String, OpenBreak> = BTreeMap::new();
    let mut closed: BTreeSet<Uuid> = BTreeSet::new();
    for e in events {
        if let Some(break_id) = lifecycle_break_id(&e.kind)
            && closed.contains(&break_id)
        {
            tracing::warn!(
                target: "stadium_discrepancy",
                %break_id,
                kind = e.kind.discriminant(),
                "lifecycle row for a resolved break; late writer, skipped"
            );
            continue;
        }
        match &e.kind {
            EventKind::DiscrepancyOpened { discrepancy, quiet } => {
                open.insert(
                    discrepancy.instrument.clone(),
                    OpenBreak {
                        current: discrepancy.clone(),
                        quiet: quiet.clone(),
                        opened_at: e.ts,
                        sightings: 0,
                        confirmed: None,
                        overdue: false,
                    },
                );
            }
            EventKind::DiscrepancySighted {
                discrepancy, quiet, ..
            } => {
                let b = open_row(
                    &mut open,
                    &e.kind,
                    &discrepancy.instrument,
                    discrepancy.break_id,
                )?;
                b.current = discrepancy.clone();
                b.quiet = quiet.clone();
                b.sightings += 1;
            }
            EventKind::DiscrepancyConfirmed {
                break_id,
                instrument,
                applied,
                page,
                ..
            } => {
                open_row(&mut open, &e.kind, instrument, *break_id)?.confirmed =
                    Some((*applied, *page));
            }
            EventKind::DiscrepancyOverdue {
                break_id,
                instrument,
                ..
            } => {
                open_row(&mut open, &e.kind, instrument, *break_id)?.overdue = true;
            }
            EventKind::DiscrepancyResolved {
                break_id,
                instrument,
                ..
            } => {
                open_row(&mut open, &e.kind, instrument, *break_id)?;
                open.remove(instrument);
                closed.insert(*break_id);
            }
            _ => {}
        }
    }
    Ok(open)
}

/// The break a non-Opened lifecycle row names.
fn lifecycle_break_id(kind: &EventKind) -> Option<Uuid> {
    match kind {
        EventKind::DiscrepancySighted { discrepancy, .. } => Some(discrepancy.break_id),
        EventKind::DiscrepancyConfirmed { break_id, .. }
        | EventKind::DiscrepancyOverdue { break_id, .. }
        | EventKind::DiscrepancyResolved { break_id, .. } => Some(*break_id),
        _ => None,
    }
}

fn open_row<'a>(
    open: &'a mut BTreeMap<String, OpenBreak>,
    kind: &EventKind,
    instrument: &str,
    break_id: Uuid,
) -> Result<&'a mut OpenBreak, BreakFoldError> {
    match open.get_mut(instrument) {
        Some(b) if b.current.break_id == break_id => Ok(b),
        _ => Err(BreakFoldError::Orphan {
            kind: kind.discriminant(),
            break_id,
        }),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transition {
    Opened {
        discrepancy: Discrepancy,
        quiet: QuietMark,
    },
    Sighted {
        discrepancy: Discrepancy,
        quiet: QuietMark,
        n: u32,
    },
    Confirmed {
        discrepancy: Discrepancy,
        applied: Action,
        page: PageSeverity,
        reason: String,
    },
    /// Emitted immediately after a `Confirmed { applied: Adopt }` for the same break.
    Adopted {
        discrepancy: Discrepancy,
        ledger: AdoptLedger,
    },
    Overdue {
        discrepancy: Discrepancy,
        age_secs: i64,
    },
    Resolved {
        break_id: Uuid,
        account: String,
        instrument: String,
        resolution: Resolution,
    },
}

/// Pure. Per instrument over `open ∪ sightings`:
///  - sighted, not open                      -> Opened (break_id minted from `now`)
///  - sighted, open, unconfirmed, identical  -> the owner's rule ([`confirm`])
///    (identical = same kind, expected, actual, and QuietMark as the open break's); while
///    `in_flight` is nonzero and the break younger than [`READ_LAG_BOUND_SECS`], nothing
///  - sighted, open, unconfirmed, different  -> Sighted { n: sightings + 1 }; and, once
///    `now - opened_at >= PENDING_AGE_BOUND_SECS` and not yet overdue, also Overdue
///  - sighted, open, confirmed, identical    -> nothing: a confirmed Halt is latched off the
///    open fold (`PassReport::open`), not off a re-emitted row. Never re-adopts: an adopted
///    break is Resolved in the same batch.
///  - sighted, open, confirmed, different    -> Sighted { n: sightings + 1 } alone, so the
///    error book's quantity is the gap the venue shows now.
///  - open, not sighted                      -> Resolved { Converged }, confirmed or not
///
/// `adoptable`: the typed key per instrument with exactly one nonzero filled key; `listed`: the
/// venue's positions this pass read; `splits`: per instrument, the split a corporate-actions
/// source states since the leg last moved ([`crate::reconcile::SplitSource`]).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn transitions(
    account: &str,
    open: &BTreeMap<String, OpenBreak>,
    sightings: &[(Discrepancy, QuietMark)],
    now: jiff::Timestamp,
    policies: &BTreeMap<String, DiscrepancyPolicy>,
    adoptable: &BTreeMap<String, taji_brokerage::intent::Instrument>,
    listed: &[taji_brokerage::execution::InstrumentPosition],
    splits: &BTreeMap<String, SplitRatio>,
) -> Vec<Transition> {
    let sighted: BTreeMap<&str, &(Discrepancy, QuietMark)> = sightings
        .iter()
        .map(|s| (s.0.instrument.as_str(), s))
        .collect();
    let instruments: BTreeSet<&str> = open
        .keys()
        .map(String::as_str)
        .chain(sighted.keys().copied())
        .collect();
    let mut out = Vec::new();
    for instrument in instruments {
        match (open.get(instrument), sighted.get(instrument)) {
            (None, Some((d, q))) => out.push(Transition::Opened {
                discrepancy: Discrepancy {
                    break_id: break_id(account, instrument, now),
                    ..d.clone()
                },
                quiet: q.clone(),
            }),
            // Confirmed once, journaled once: boot latches a confirmed Halt off the open fold.
            (
                Some(
                    b @ OpenBreak {
                        current,
                        confirmed: Some(_),
                        ..
                    },
                ),
                Some((d, q)),
            ) => {
                if !identical(b, d, q) {
                    out.push(Transition::Sighted {
                        discrepancy: Discrepancy {
                            break_id: current.break_id,
                            ..d.clone()
                        },
                        quiet: q.clone(),
                        n: b.sightings + 1,
                    });
                }
            }
            (Some(b), Some((d, q))) => {
                let age_secs = now.as_second() - b.opened_at.as_second();
                if identical(b, d, q) {
                    if q.in_flight.is_zero() || age_secs >= READ_LAG_BOUND_SECS {
                        out.extend(confirm(&b.current, policies, adoptable, listed, splits));
                    }
                    continue;
                }
                let discrepancy = Discrepancy {
                    break_id: b.current.break_id,
                    ..d.clone()
                };
                out.push(Transition::Sighted {
                    discrepancy: discrepancy.clone(),
                    quiet: q.clone(),
                    n: b.sightings + 1,
                });
                if age_secs >= PENDING_AGE_BOUND_SECS && !b.overdue {
                    out.push(Transition::Overdue {
                        discrepancy,
                        age_secs,
                    });
                }
            }
            (Some(b), None) => out.push(Transition::Resolved {
                break_id: b.current.break_id,
                account: account.to_string(),
                instrument: instrument.to_string(),
                resolution: Resolution::Converged,
            }),
            (None, None) => unreachable!("instrument drawn from open ∪ sightings"),
        }
    }
    out
}

/// Same kind, expected, actual, and QuietMark as the open break's latest sighting.
fn identical(b: &OpenBreak, d: &Discrepancy, q: &QuietMark) -> bool {
    d.kind == b.current.kind
        && d.expected == b.current.expected
        && d.actual == b.current.actual
        && *q == b.quiet
}

/// The owner's rule applied to a break confirming now; the rule is looked up on the confirmed
/// kind. An `Adopt` with nothing to write is journaled as the `Halt` the venue actually took.
fn confirm(
    d: &Discrepancy,
    policies: &BTreeMap<String, DiscrepancyPolicy>,
    adoptable: &BTreeMap<String, taji_brokerage::intent::Instrument>,
    listed: &[taji_brokerage::execution::InstrumentPosition],
    splits: &BTreeMap<String, SplitRatio>,
) -> Vec<Transition> {
    // Only a `Seat` source claims (projection), so an unowned leg is the human's.
    let human = crate::projection::source_key(&taji_brokerage::intent::OrderSource::Human);
    let declared = policies.get(d.owner.as_deref().unwrap_or(&human));
    let rule = if d.kind == DiscrepancyKind::CryptoFee {
        CRYPTO_FEE_RULE
    } else {
        declared.map_or(VENUE_RULE, |p| p.rule(d.kind))
    };
    let halt = |page, reason: String| Transition::Confirmed {
        discrepancy: d.clone(),
        applied: Action::Halt,
        page,
        reason,
    };
    if rule.action == Action::Halt {
        let reason = if declared.is_some() {
            "policy Halt".to_string()
        } else {
            format!("no policy declared for {:?}", d.owner)
        };
        return vec![halt(rule.page, reason)];
    }
    let ledger = match d.kind {
        DiscrepancyKind::OrderMissing => d
            .structure
            .first()
            .map(|&intent_id| AdoptLedger::LostIntent { intent_id }),
        _ => adoptable
            .get(&crate::projection::canonical_id(&d.instrument))
            .map(|k| match d.kind {
                DiscrepancyKind::QuantityShort | DiscrepancyKind::QuantityExcess
                    if splits.get(&d.instrument).is_some_and(|r| r.explains(d)) =>
                {
                    AdoptLedger::Split {
                        instrument: k.clone(),
                        ratio: splits[&d.instrument],
                    }
                }
                DiscrepancyKind::QuantityExcess | DiscrepancyKind::SignFlipped => {
                    AdoptLedger::VenueAdopted {
                        instrument: k.clone(),
                        venue_avg: crate::reconcile::listed_row(listed, &d.instrument)
                            .and_then(|p| p.avg_entry_price),
                    }
                }
                _ => AdoptLedger::LegOffset {
                    instrument: k.clone(),
                },
            }),
    };
    match ledger {
        Some(ledger) => vec![
            Transition::Confirmed {
                discrepancy: d.clone(),
                applied: Action::Adopt,
                page: rule.page,
                reason: "policy Adopt".into(),
            },
            Transition::Adopted {
                discrepancy: d.clone(),
                ledger,
            },
        ],
        None => vec![halt(
            PageSeverity::Critical,
            format!(
                "policy Adopt refused: expected exactly one nonzero filled key for {}",
                d.instrument
            ),
        )],
    }
}

/// `venue_broker` stamps an adopted lost intent's terminal, as Phase A's did; a lost intent in
/// `unplaced` ([`crate::reconcile::unplaced`]) ends `Rejected`, the venue having no such order.
#[must_use]
pub fn to_events(
    account: &str,
    now: jiff::Timestamp,
    t: &[Transition],
    venue_broker: &str,
    unplaced: &BTreeSet<Uuid>,
) -> Vec<NewEvent> {
    t.iter()
        .flat_map(|t| {
            let kinds = match t.clone() {
                Transition::Adopted {
                    discrepancy: d,
                    ledger: AdoptLedger::LegOffset { instrument },
                } => adopted_rows(
                    &d,
                    AdjustmentBody::LegOffset {
                        instrument_id: d.instrument.clone(),
                        instrument,
                        quantity_delta: offset(&d),
                    },
                ),
                Transition::Adopted {
                    discrepancy: d,
                    ledger:
                        AdoptLedger::VenueAdopted {
                            instrument,
                            venue_avg,
                        },
                } => adopted_rows(
                    &d,
                    AdjustmentBody::VenueAdopted {
                        instrument_id: d.instrument.clone(),
                        instrument,
                        quantity_delta: offset(&d),
                        venue_avg,
                    },
                ),
                Transition::Adopted {
                    discrepancy: d,
                    ledger: AdoptLedger::Split { instrument, ratio },
                } => adopted_rows(
                    &d,
                    AdjustmentBody::Split {
                        instrument_id: d.instrument.clone(),
                        instrument,
                        quantity_delta: offset(&d),
                        ratio_from: ratio.from,
                        ratio_to: ratio.to,
                    },
                ),
                Transition::Adopted {
                    discrepancy: d,
                    ledger: AdoptLedger::LostIntent { intent_id },
                } => lost_intent_rows(
                    &d,
                    intent_id,
                    venue_broker,
                    Resolution::Adopted,
                    unplaced.contains(&intent_id),
                ),
                other => vec![one_event(other)],
            };
            kinds.into_iter().map(|k| NewEvent::new(account, now, k))
        })
        .collect()
}

/// A policy adopt's ledger row, then the break resolved.
fn adopted_rows(d: &Discrepancy, body: AdjustmentBody) -> Vec<EventKind> {
    let reason = match (&body, d.kind) {
        (_, DiscrepancyKind::CryptoFee) => format!(
            "in-kind crypto fee adopted from the venue: {} book {}, venue {} (break {})",
            d.instrument, d.expected, d.actual, d.break_id
        ),
        (AdjustmentBody::VenueAdopted { venue_avg, .. }, _) => format!(
            "adopted per {} policy: {:?} on {}, expected {}, venue {} at {} (break {})",
            d.owner.as_deref().unwrap_or_default(),
            d.kind,
            d.instrument,
            d.expected,
            d.actual,
            venue_avg.map_or_else(
                || "no basis: the venue states no average entry".to_string(),
                |avg| format!("its average entry {avg}")
            ),
            d.break_id
        ),
        (
            AdjustmentBody::Split {
                ratio_from,
                ratio_to,
                ..
            },
            _,
        ) => format!(
            "adopted per {} policy: {:?} on {}, expected {}, venue {}: a {ratio_to}-for-{ratio_from} \
             split (break {})",
            d.owner.as_deref().unwrap_or_default(),
            d.kind,
            d.instrument,
            d.expected,
            d.actual,
            d.break_id
        ),
        _ => format!(
            "adopted per {} policy: {:?} on {}, expected {}, venue {} (break {})",
            d.owner.as_deref().unwrap_or_default(),
            d.kind,
            d.instrument,
            d.expected,
            d.actual,
            d.break_id
        ),
    };
    vec![
        EventKind::PositionAdjusted {
            source: TerminalSource::HumanReported,
            reason,
            adjustment_id: format!("adopt:{}", d.break_id),
            body,
        },
        EventKind::DiscrepancyResolved {
            break_id: d.break_id,
            account: d.account.clone(),
            instrument: d.instrument.clone(),
            resolution: Resolution::Adopted,
        },
    ]
}

/// A lost intent's terminal, stamped with the venue, then the break resolved: `Rejected` where
/// the venue lists no order under the ref it echoes (`unplaced`), else `Unknown`.
fn lost_intent_rows(
    d: &Discrepancy,
    intent_id: Uuid,
    venue_broker: &str,
    resolution: Resolution,
    unplaced: bool,
) -> Vec<EventKind> {
    let (state, why) = if unplaced {
        let why = format!("not placed: {venue_broker} has no such order");
        (TerminalState::Rejected, Some(why))
    } else {
        (TerminalState::Unknown, None)
    };
    vec![
        EventKind::OrderTerminated {
            intent_id,
            order_id: intent_id.to_string(),
            state,
            terminal_source: TerminalSource::ReconcilerLostIntent,
            broker: venue_broker.to_string(),
            why,
        },
        EventKind::DiscrepancyResolved {
            break_id: d.break_id,
            account: d.account.clone(),
            instrument: d.instrument.clone(),
            resolution,
        },
    ]
}

fn one_event(t: Transition) -> EventKind {
    match t {
        Transition::Opened { discrepancy, quiet } => {
            EventKind::DiscrepancyOpened { discrepancy, quiet }
        }
        Transition::Sighted {
            discrepancy,
            quiet,
            n,
        } => EventKind::DiscrepancySighted {
            discrepancy,
            quiet,
            n,
        },
        Transition::Confirmed {
            discrepancy: d,
            applied,
            page,
            ..
        } => EventKind::DiscrepancyConfirmed {
            break_id: d.break_id,
            account: d.account,
            instrument: d.instrument,
            kind: d.kind,
            expected: d.expected,
            actual: d.actual,
            applied,
            page,
        },
        Transition::Overdue {
            discrepancy: d,
            age_secs,
        } => EventKind::DiscrepancyOverdue {
            break_id: d.break_id,
            account: d.account,
            instrument: d.instrument,
            kind: d.kind,
            expected: d.expected,
            actual: d.actual,
            age_secs,
        },
        Transition::Resolved {
            break_id,
            account,
            instrument,
            resolution,
        } => EventKind::DiscrepancyResolved {
            break_id,
            account,
            instrument,
            resolution,
        },
        Transition::Adopted { .. } => unreachable!("to_events expands Adopted"),
    }
}

/// The book offset that moves `expected` to the venue's `actual`.
fn offset(d: &Discrepancy) -> Decimal {
    d.actual - d.expected
}

/// The fold after `t` is applied to `open`: what [`open_breaks`] returns once `t`'s rows land.
#[must_use]
pub fn apply(
    open: &BTreeMap<String, OpenBreak>,
    t: &[Transition],
    now: jiff::Timestamp,
) -> BTreeMap<String, OpenBreak> {
    let mut after = open.clone();
    for t in t {
        match t {
            Transition::Opened { discrepancy, quiet } => {
                after.insert(
                    discrepancy.instrument.clone(),
                    OpenBreak {
                        current: discrepancy.clone(),
                        quiet: quiet.clone(),
                        opened_at: now,
                        sightings: 0,
                        confirmed: None,
                        overdue: false,
                    },
                );
            }
            Transition::Sighted {
                discrepancy, quiet, ..
            } => {
                if let Some(b) = after.get_mut(&discrepancy.instrument) {
                    b.current = discrepancy.clone();
                    b.quiet = quiet.clone();
                    b.sightings += 1;
                }
            }
            Transition::Confirmed {
                discrepancy,
                applied,
                page,
                ..
            } => {
                if let Some(b) = after.get_mut(&discrepancy.instrument) {
                    b.confirmed = Some((*applied, *page));
                }
            }
            Transition::Overdue { discrepancy, .. } => {
                if let Some(b) = after.get_mut(&discrepancy.instrument) {
                    b.overdue = true;
                }
            }
            Transition::Adopted { discrepancy, .. } => {
                after.remove(&discrepancy.instrument);
            }
            Transition::Resolved { instrument, .. } => {
                after.remove(instrument);
            }
        }
    }
    after
}

/// One error-book item: a confirmed, unresolved break. `quantity = actual - expected` of the
/// latest sighting. Parked here until adopted by policy or resolved by an operator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorItem {
    pub break_id: Uuid,
    pub owner: Option<String>,
    pub kind: DiscrepancyKind,
    pub expected: Decimal,
    pub actual: Decimal,
    pub quantity: Decimal,
    pub opened_at: jiff::Timestamp,
}

/// Keyed by instrument. An adopted break is resolved in its confirming batch, so every item
/// is a `Halt`.
#[must_use]
pub fn error_book(open: &BTreeMap<String, OpenBreak>) -> BTreeMap<String, ErrorItem> {
    open.iter()
        .filter(|(_, b)| b.confirmed.is_some())
        .map(|(k, b)| {
            let d = &b.current;
            (
                k.clone(),
                ErrorItem {
                    break_id: d.break_id,
                    owner: d.owner.clone(),
                    kind: d.kind,
                    expected: d.expected,
                    actual: d.actual,
                    quantity: offset(d),
                    opened_at: b.opened_at,
                },
            )
        })
        .collect()
}

/// One compare-set leg's numbers this pass (`reconcile::run`), before any row it writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegBalance {
    pub ours: Decimal,
    pub credit: Decimal,
    pub broker: Decimal,
    /// Settlement-suppressed: excluded from the check, named in the report.
    pub suppressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SumBreach {
    pub instrument: String,
    pub ours: Decimal,
    pub credit: Decimal,
    pub adopted: Decimal,
    pub error: Decimal,
    pub broker: Decimal,
    pub break_id: Option<Uuid>,
}

/// Per leg: `ours + credit + adopted + error == broker`, where `adopted` is this pass's adopt
/// offset and `error` the leg's error-book quantity after `t`. A suppressed leg, or one with
/// a pending break, is not checked. Holds by construction; a breach is a bookkeeping defect.
#[must_use]
pub fn sum_check(
    balances: &BTreeMap<String, LegBalance>,
    after: &BTreeMap<String, OpenBreak>,
    t: &[Transition],
) -> Vec<SumBreach> {
    let book = error_book(after);
    balances
        .iter()
        .filter(|(leg, b)| !b.suppressed && after.get(*leg).is_none_or(|o| o.confirmed.is_some()))
        .filter_map(|(leg, b)| {
            let adopted = t
                .iter()
                .find_map(|t| match t {
                    Transition::Adopted {
                        discrepancy: d,
                        ledger:
                            AdoptLedger::LegOffset { .. }
                            | AdoptLedger::VenueAdopted { .. }
                            | AdoptLedger::Split { .. },
                    } if d.instrument == *leg => Some(offset(d)),
                    _ => None,
                })
                .unwrap_or(Decimal::ZERO);
            let item = book.get(leg);
            let error = item.map_or(Decimal::ZERO, |i| i.quantity);
            (b.ours + b.credit + adopted + error != b.broker).then(|| SumBreach {
                instrument: leg.clone(),
                ours: b.ours,
                credit: b.credit,
                adopted,
                error,
                broker: b.broker,
                break_id: item.map(|i| i.break_id),
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OperatorRefusal {
    #[error("break {0} is not open on this account")]
    NotOpen(Uuid),
    #[error("break {0} is pending, not confirmed: the next pass confirms or converges it")]
    NotConfirmed(Uuid),
    #[error("a reason is required")]
    EmptyReason,
    #[error(
        "break {break_id} is a lost order with no intent to terminate, or a leg no instrument \
         spells; fix it at the venue"
    )]
    NotAdoptable { break_id: Uuid },
    #[error("break {break_id}: Taji holds no single key for the instrument; name its class")]
    ClassRequired { break_id: Uuid },
    #[error("break {break_id}: the venue reports no average entry price for the position")]
    NoBasis { break_id: Uuid },
}

/// An operator's adopt: the `VenueAdopted` moving the owner's book to the venue's quantity and
/// basis (`venue_avg`), then `Resolved { Operator }`, for one append; for an `OrderMissing` break,
/// the lost intent's terminal (stamped `venue_broker`) in place of the offset. The key is
/// `adoptable`'s ([`crate::reconcile::adoptable_keys`]), else `class_key`, the one the operator's
/// class names. Halts nothing and clears nothing.
#[allow(clippy::too_many_arguments)]
pub fn operator_resolution(
    account: &str,
    open: &BTreeMap<String, OpenBreak>,
    break_id: Uuid,
    issued_by: &str,
    reason: &str,
    adoptable: &BTreeMap<String, taji_brokerage::intent::Instrument>,
    class_key: Option<taji_brokerage::intent::Instrument>,
    venue_avg: Option<Decimal>,
    venue_broker: &str,
    now: jiff::Timestamp,
) -> Result<Vec<NewEvent>, OperatorRefusal> {
    let b = open
        .values()
        .find(|b| b.current.break_id == break_id)
        .ok_or(OperatorRefusal::NotOpen(break_id))?;
    if b.confirmed.is_none() {
        return Err(OperatorRefusal::NotConfirmed(break_id));
    }
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(OperatorRefusal::EmptyReason);
    }
    let d = &b.current;
    if d.kind == DiscrepancyKind::UnspelledLeg {
        return Err(OperatorRefusal::NotAdoptable { break_id });
    }
    if d.kind == DiscrepancyKind::OrderMissing {
        let intent_id = *d
            .structure
            .first()
            .ok_or(OperatorRefusal::NotAdoptable { break_id })?;
        let resolution = Resolution::Operator {
            reason: reason.to_string(),
        };
        return Ok(
            lost_intent_rows(d, intent_id, venue_broker, resolution, false)
                .into_iter()
                .map(|k| NewEvent::new(account, now, k))
                .collect(),
        );
    }
    let key = adoptable
        .get(&crate::projection::canonical_id(&d.instrument))
        .cloned()
        .or(class_key)
        .ok_or(OperatorRefusal::ClassRequired { break_id })?;
    if !d.actual.is_zero() && venue_avg.is_none() {
        return Err(OperatorRefusal::NoBasis { break_id });
    }
    Ok(vec![
        NewEvent::new(
            account,
            now,
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: format!("operator {issued_by}: {reason}"),
                adjustment_id: format!("operator:{break_id}"),
                body: AdjustmentBody::VenueAdopted {
                    instrument_id: d.instrument.clone(),
                    instrument: key,
                    quantity_delta: offset(d),
                    venue_avg,
                },
            },
        ),
        NewEvent::new(
            account,
            now,
            EventKind::DiscrepancyResolved {
                break_id,
                account: account.to_string(),
                instrument: d.instrument.clone(),
                resolution: Resolution::Operator {
                    reason: reason.to_string(),
                },
            },
        ),
    ])
}

/// A venue-held position Taji never filled, adopted into the book at the venue's `net` and basis
/// by the first exit asked of it: one `VenueAdopted` on `key`, which folds as a leg with no prior
/// fill. Deduped per instrument and `as_of`, so a re-append of the same rows lands once.
pub fn adopt_position(
    account: &str,
    issued_by: &str,
    reason: &str,
    key: taji_brokerage::intent::Instrument,
    net: Decimal,
    venue_avg: Decimal,
    as_of: jiff::Timestamp,
) -> Vec<NewEvent> {
    let instrument_id = key.id();
    vec![NewEvent::new(
        account,
        as_of,
        EventKind::PositionAdjusted {
            source: TerminalSource::HumanReported,
            reason: format!("operator {issued_by}: {reason}"),
            adjustment_id: format!("operator:position:{instrument_id}:{as_of}"),
            body: AdjustmentBody::VenueAdopted {
                instrument_id,
                instrument: key,
                quantity_delta: net,
                venue_avg: Some(venue_avg),
            },
        },
    )]
}

/// A crypto leg's in-kind fees as the journal states them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InKindFees {
    /// A buy's fee by execution id: a `CryptoFee` adoption's shortfall split over the buys it covers.
    pub measured: BTreeMap<String, Decimal>,
    /// Per `instrument_id`, the buys no adoption has covered yet: `(execution id, quantity)`, journal order.
    pub unmeasured: BTreeMap<String, Vec<(String, Decimal)>>,
}

/// One walk over `account`'s journal: a buy of some quantity stating no `fee_in_kind` waits on its leg until a
/// `LegOffset` or `VenueAdopted` on that leg takes it; a `CryptoFee` adoption on a `Crypto` key has
/// its shortfall split over the buys it takes by quantity, each share rounded toward zero at the fee's scale and the
/// last taking the remainder. Read off the adoption's `adopt:<break_id>`, never its `reason`.
#[must_use]
pub fn in_kind_fees(events: &[Event], account: &str) -> InKindFees {
    let mut fees = InKindFees::default();
    let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
    let mut kinds: BTreeMap<Uuid, DiscrepancyKind> = BTreeMap::new();
    for e in events.iter().filter(|e| e.stream_id == account) {
        match &e.kind {
            EventKind::LegFilled {
                broker,
                execution_id,
                instrument_id,
                side,
                quantity,
                fee_in_kind,
                ..
            } => {
                if seen.insert((broker, execution_id))
                    && *side == taji_brokerage::intent::Side::Buy
                    && !quantity.is_zero()
                    && fee_in_kind.is_none()
                {
                    fees.unmeasured
                        .entry(instrument_id.clone())
                        .or_default()
                        .push((execution_id.clone(), *quantity));
                }
            }
            EventKind::DiscrepancyOpened { discrepancy, .. }
            | EventKind::DiscrepancySighted { discrepancy, .. } => {
                kinds.insert(discrepancy.break_id, discrepancy.kind);
            }
            EventKind::PositionAdjusted {
                adjustment_id,
                body:
                    AdjustmentBody::LegOffset {
                        instrument_id,
                        instrument,
                        quantity_delta,
                    },
                ..
            } => {
                let taken = fees.unmeasured.remove(instrument_id).unwrap_or_default();
                let crypto = matches!(
                    instrument,
                    taji_brokerage::intent::Instrument::Crypto { .. }
                );
                let fee = adjustment_id
                    .strip_prefix("adopt:")
                    .and_then(|id| id.parse::<Uuid>().ok())
                    .filter(|id| crypto && kinds.get(id) == Some(&DiscrepancyKind::CryptoFee))
                    .and((*quantity_delta < Decimal::ZERO).then(|| -*quantity_delta));
                if let (Some(fee), Some(((last, _), rest))) = (fee, taken.split_last()) {
                    let total: Decimal = taken.iter().map(|(_, q)| *q).sum();
                    let mut left = fee;
                    for (id, q) in rest {
                        let share = (fee * q / total).round_dp_with_strategy(
                            fee.scale(),
                            rust_decimal::RoundingStrategy::ToZero,
                        );
                        left -= share;
                        fees.measured.insert(id.clone(), share);
                    }
                    fees.measured.insert(last.clone(), left);
                }
            }
            EventKind::PositionAdjusted {
                body: AdjustmentBody::VenueAdopted { instrument_id, .. },
                ..
            } => {
                fees.unmeasured.remove(instrument_id);
            }
            _ => {}
        }
    }
    fees
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::EventId;

    const ACCT: &str = "5RH00000";

    fn t0() -> jiff::Timestamp {
        "2026-07-06T14:40:00Z".parse().unwrap()
    }

    fn at(secs: i64) -> jiff::Timestamp {
        t0() + jiff::SignedDuration::from_secs(secs)
    }

    fn sighting(kind: DiscrepancyKind, expected: i64, actual: i64) -> Discrepancy {
        Discrepancy {
            break_id: Uuid::nil(),
            account: ACCT.into(),
            instrument: "VLO".into(),
            owner: Some("seat:alpha".into()),
            kind,
            expected: Decimal::new(expected, 0),
            actual: Decimal::new(actual, 0),
            structure: vec![],
        }
    }

    fn quiet(last_order_event: i64) -> QuietMark {
        QuietMark {
            last_order_event,
            venue_cum: Decimal::ZERO,
            in_flight: Decimal::ZERO,
        }
    }

    /// One pass with no policy declared: every confirmation takes `VENUE_RULE`.
    fn pass(
        journal: &mut Vec<Event>,
        sightings: &[(Discrepancy, QuietMark)],
        now: jiff::Timestamp,
    ) -> Vec<Transition> {
        pass_with(journal, sightings, now, &BTreeMap::new(), &[])
    }

    /// One pass: fold `journal` and its policies, compute the transitions for `sightings` at
    /// `now` with `adoptable` over the venue's `listed` positions, append their rows.
    fn pass_with(
        journal: &mut Vec<Event>,
        sightings: &[(Discrepancy, QuietMark)],
        now: jiff::Timestamp,
        adoptable: &BTreeMap<String, taji_brokerage::intent::Instrument>,
        listed: &[taji_brokerage::execution::InstrumentPosition],
    ) -> Vec<Transition> {
        let open = open_breaks(journal).unwrap();
        let t = transitions(
            ACCT,
            &open,
            sightings,
            now,
            &declared_policies(journal),
            adoptable,
            listed,
            &BTreeMap::new(),
        );
        for ne in to_events(ACCT, now, &t, "first", &BTreeSet::new()) {
            journal.push(Event {
                id: EventId(journal.len() as i64 + 1),
                stream_id: ne.stream_id,
                ts: ne.ts,
                committed_at: ne.ts,
                kind: ne.kind,
            });
        }
        t
    }

    fn journal(kinds: Vec<EventKind>) -> Vec<Event> {
        kinds
            .into_iter()
            .enumerate()
            .map(|(i, kind)| Event {
                id: EventId(i as i64 + 1),
                stream_id: ACCT.into(),
                ts: t0(),
                committed_at: t0(),
                kind,
            })
            .collect()
    }

    fn coin_buy(execution_id: &str, quantity: Decimal, fee_in_kind: Option<Decimal>) -> EventKind {
        EventKind::LegFilled {
            intent_id: Uuid::nil(),
            broker: "first".into(),
            order_id: execution_id.into(),
            instrument_id: "BTC/USD".into(),
            side: taji_brokerage::intent::Side::Buy,
            price: Decimal::new(60_000, 0),
            quantity,
            fee: None,
            fee_in_kind,
            execution_id: execution_id.into(),
            fill_source: taji_brokerage::FillSource::BrokerWire,
            role: None,
            tranche: None,
        }
    }

    /// The break `id` sighted as `kind` on BTC/USD, then its adoption offsetting `delta`.
    fn adopted(id: u128, kind: DiscrepancyKind, delta: Decimal) -> [EventKind; 2] {
        let break_id = Uuid::from_u128(id);
        [
            EventKind::DiscrepancyOpened {
                discrepancy: Discrepancy {
                    break_id,
                    instrument: "BTC/USD".into(),
                    ..sighting(kind, 0, 0)
                },
                quiet: quiet(1),
            },
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "adopted".into(),
                adjustment_id: format!("adopt:{break_id}"),
                body: AdjustmentBody::LegOffset {
                    instrument_id: "BTC/USD".into(),
                    instrument: taji_brokerage::intent::Instrument::Crypto {
                        pair: "BTC/USD".into(),
                    },
                    quantity_delta: delta,
                },
            },
        ]
    }

    #[test]
    fn a_fee_adoption_splits_over_the_buys_it_covers_by_quantity() {
        let mut kinds = vec![
            coin_buy("b1", Decimal::ONE, None),
            coin_buy("b2", Decimal::new(3, 0), None),
        ];
        kinds.extend(adopted(
            1,
            DiscrepancyKind::CryptoFee,
            Decimal::new(-100, 4),
        ));
        let fees = in_kind_fees(&journal(kinds), ACCT);
        assert_eq!(
            fees.measured,
            BTreeMap::from([
                ("b1".to_string(), Decimal::new(25, 4)),
                ("b2".to_string(), Decimal::new(75, 4)),
            ])
        );
        assert!(fees.unmeasured.is_empty(), "{:?}", fees.unmeasured);
    }

    /// The venue takes a fee in kind on a coin alone: an equity-keyed `CryptoFee` charges nothing.
    #[test]
    fn an_equity_keyed_fee_adoption_charges_no_buy() {
        let mut kinds = vec![coin_buy("b1", Decimal::ONE, None)];
        kinds.extend(adopted(1, DiscrepancyKind::CryptoFee, Decimal::new(-25, 4)));
        if let EventKind::PositionAdjusted {
            body: AdjustmentBody::LegOffset { instrument, .. },
            ..
        } = &mut kinds[2]
        {
            *instrument = taji_brokerage::intent::Instrument::Equity {
                symbol: "BTC/USD".into(),
            };
        }
        let fees = in_kind_fees(&journal(kinds), ACCT);
        assert!(fees.measured.is_empty(), "{:?}", fees.measured);
    }

    #[test]
    fn a_buy_before_an_ordinary_offset_pays_no_later_fee() {
        let mut kinds = vec![coin_buy("b1", Decimal::ONE, None)];
        kinds.extend(adopted(
            1,
            DiscrepancyKind::QuantityShort,
            Decimal::new(-5, 1),
        ));
        kinds.push(coin_buy("b2", Decimal::ONE, None));
        kinds.extend(adopted(2, DiscrepancyKind::CryptoFee, Decimal::new(-25, 4)));
        let fees = in_kind_fees(&journal(kinds), ACCT);
        assert_eq!(
            fees.measured,
            BTreeMap::from([("b2".to_string(), Decimal::new(25, 4))])
        );
    }

    /// A buy of no quantity received nothing to pay a fee in kind from.
    #[test]
    fn a_zero_quantity_buy_carries_no_share_of_a_fee() {
        let mut kinds = vec![
            coin_buy("b1", Decimal::ZERO, None),
            coin_buy("b2", Decimal::ZERO, None),
        ];
        kinds.extend(adopted(1, DiscrepancyKind::CryptoFee, Decimal::new(-25, 4)));
        assert_eq!(in_kind_fees(&journal(kinds), ACCT), InKindFees::default());
    }

    #[test]
    fn a_buy_stating_its_fee_in_kind_is_never_listed() {
        let fees = in_kind_fees(
            &journal(vec![coin_buy(
                "b1",
                Decimal::ONE,
                Some(Decimal::new(25, 4)),
            )]),
            ACCT,
        );
        assert_eq!(fees, InKindFees::default());
        let listed = in_kind_fees(&journal(vec![coin_buy("b1", Decimal::ONE, None)]), ACCT);
        assert_eq!(
            listed.unmeasured,
            BTreeMap::from([(
                "BTC/USD".to_string(),
                vec![("b1".to_string(), Decimal::ONE)]
            )])
        );
    }

    fn short() -> (Discrepancy, QuietMark) {
        (sighting(DiscrepancyKind::QuantityShort, 26, 1), quiet(1))
    }

    #[test]
    fn classify_takes_the_first_matching_rule() {
        let c = |e: i64, a: i64| classify(Decimal::new(e, 0), Decimal::new(a, 0));
        assert_eq!(c(5, 5), None);
        assert_eq!(c(0, 0), None);
        assert_eq!(c(5, -3), Some(DiscrepancyKind::SignFlipped));
        assert_eq!(c(5, 0), Some(DiscrepancyKind::PositionMissing));
        assert_eq!(c(-2, -1), Some(DiscrepancyKind::QuantityShort));
        assert_eq!(c(5, 7), Some(DiscrepancyKind::QuantityExcess));
        assert_eq!(c(0, 3), Some(DiscrepancyKind::QuantityExcess));
    }

    #[test]
    fn break_id_is_a_function_of_account_instrument_and_now() {
        assert_eq!(break_id(ACCT, "VLO", t0()), break_id(ACCT, "VLO", t0()));
        assert_ne!(break_id(ACCT, "VLO", t0()), break_id(ACCT, "VLO", at(5)));
        assert_ne!(break_id(ACCT, "VLO", t0()), break_id(ACCT, "NTAP", t0()));
    }

    #[test]
    fn the_fold_follows_each_lifecycle_step() {
        let mut j = Vec::new();
        pass(&mut j, &[short()], t0());
        let open = open_breaks(&j).unwrap();
        let b = &open["VLO"];
        assert_eq!(
            (b.opened_at, b.sightings, b.confirmed, b.overdue),
            (t0(), 0, None, false)
        );
        let id = b.current.break_id;
        assert_eq!(id, break_id(ACCT, "VLO", t0()));

        let moved = (sighting(DiscrepancyKind::PositionMissing, 26, 0), quiet(2));
        pass(&mut j, std::slice::from_ref(&moved), at(5));
        let b = &open_breaks(&j).unwrap()["VLO"];
        assert_eq!(
            (b.current.kind, b.sightings, b.quiet.clone()),
            (DiscrepancyKind::PositionMissing, 1, quiet(2))
        );
        assert_eq!(b.current.break_id, id, "a sighting keeps the break's id");

        pass(&mut j, std::slice::from_ref(&moved), at(10));
        assert_eq!(
            open_breaks(&j).unwrap()["VLO"].confirmed,
            Some((Action::Halt, PageSeverity::Critical))
        );

        j.push(Event {
            id: EventId(99),
            stream_id: ACCT.into(),
            ts: at(11),
            committed_at: at(11),
            kind: EventKind::DiscrepancyOverdue {
                break_id: id,
                account: ACCT.into(),
                instrument: "VLO".into(),
                kind: DiscrepancyKind::PositionMissing,
                expected: Decimal::new(26, 0),
                actual: Decimal::ZERO,
                age_secs: 300,
            },
        });
        assert!(open_breaks(&j).unwrap()["VLO"].overdue);

        pass(&mut j, &[], at(15));
        assert!(open_breaks(&j).unwrap().is_empty(), "resolved is absent");
    }

    #[test]
    fn a_lifecycle_row_without_its_opened_row_is_an_orphan() {
        let mut j = Vec::new();
        pass(&mut j, &[short()], t0());
        pass(
            &mut j,
            &[(sighting(DiscrepancyKind::PositionMissing, 26, 0), quiet(2))],
            at(5),
        );
        pass(
            &mut j,
            &[(sighting(DiscrepancyKind::PositionMissing, 26, 0), quiet(2))],
            at(10),
        );
        let mut overdue = j[1].clone();
        overdue.kind = EventKind::DiscrepancyOverdue {
            break_id: open_breaks(&j[..1]).unwrap()["VLO"].current.break_id,
            account: ACCT.into(),
            instrument: "VLO".into(),
            kind: DiscrepancyKind::QuantityShort,
            expected: Decimal::new(26, 0),
            actual: Decimal::ONE,
            age_secs: 300,
        };
        pass(&mut j, &[], at(15));
        // j = [Opened, Sighted, Confirmed, Resolved]; each non-Opened row alone is an orphan.
        for row in [&j[1], &j[2], &overdue, &j[3]] {
            assert!(
                matches!(
                    open_breaks(std::slice::from_ref(row)),
                    Err(BreakFoldError::Orphan { .. })
                ),
                "{:?}",
                row.kind
            );
        }
    }

    #[test]
    fn each_transition_rule() {
        // Not open -> Opened, id minted from `now`.
        let mut j = Vec::new();
        let t = pass(&mut j, &[short()], t0());
        assert!(
            matches!(&t[..], [Transition::Opened { discrepancy, .. }] if discrepancy.break_id == break_id(ACCT, "VLO", t0()))
        );

        // Open, unconfirmed, different, young -> Sighted only.
        let other = (sighting(DiscrepancyKind::QuantityShort, 26, 2), quiet(1));
        let t = pass(&mut j, std::slice::from_ref(&other), at(5));
        assert!(
            matches!(&t[..], [Transition::Sighted { n: 1, .. }]),
            "{t:?}"
        );

        // Open, unconfirmed, identical to the latest sighting -> Confirmed with the venue rule.
        let t = pass(&mut j, std::slice::from_ref(&other), at(10));
        assert!(
            matches!(
                &t[..],
                [Transition::Confirmed {
                    applied: Action::Halt,
                    ..
                }]
            ),
            "{t:?}"
        );

        // Open, confirmed, sighted differently -> Sighted alone.
        let t = pass(&mut j, &[short()], at(15));
        assert!(
            matches!(&t[..], [Transition::Sighted { n: 2, discrepancy: s, .. }] if s.actual == Decimal::ONE),
            "{t:?}"
        );

        // Open, not sighted -> Resolved, confirmed or not.
        let t = pass(&mut j, &[], at(20));
        assert!(
            matches!(
                &t[..],
                [Transition::Resolved {
                    resolution: Resolution::Converged,
                    ..
                }]
            ),
            "{t:?}"
        );

        // Open, unconfirmed, different, past the bound -> Sighted and Overdue.
        let mut j = Vec::new();
        pass(&mut j, &[short()], t0());
        let t = pass(
            &mut j,
            &[(sighting(DiscrepancyKind::QuantityShort, 26, 2), quiet(1))],
            at(PENDING_AGE_BOUND_SECS),
        );
        assert!(
            matches!(&t[..], [Transition::Sighted { .. }, Transition::Overdue { age_secs, .. }] if *age_secs == PENDING_AGE_BOUND_SECS),
            "{t:?}"
        );
    }

    #[test]
    fn overdue_is_written_once_across_differing_sightings_past_the_bound() {
        let mut j = Vec::new();
        pass(&mut j, &[short()], t0());
        let mut overdue = 0;
        for (k, last) in [(0, 2), (1, 3), (2, 4)] {
            let t = pass(
                &mut j,
                &[(short().0, quiet(last))],
                at(PENDING_AGE_BOUND_SECS + 5 * k),
            );
            assert!(!t.iter().any(|t| matches!(t, Transition::Confirmed { .. })));
            overdue += t
                .iter()
                .filter(|t| matches!(t, Transition::Overdue { .. }))
                .count();
        }
        assert_eq!(overdue, 1);
    }

    #[test]
    fn a_pass_that_confirms_past_the_bound_is_not_overdue() {
        let mut j = Vec::new();
        pass(&mut j, &[short()], t0());
        let t = pass(&mut j, &[short()], at(PENDING_AGE_BOUND_SECS + 60));
        assert!(matches!(&t[..], [Transition::Confirmed { .. }]), "{t:?}");
    }

    const HALT: Rule = VENUE_RULE;
    const ADOPT_INFO: Rule = Rule {
        action: Action::Adopt,
        page: PageSeverity::Info,
    };

    fn table(quantity: Rule) -> DiscrepancyPolicy {
        DiscrepancyPolicy {
            sign_flipped: HALT,
            position_missing: quantity,
            quantity_short: quantity,
            quantity_excess: quantity,
            order_missing: Rule {
                action: Action::Adopt,
                page: PageSeverity::None,
            },
            unconfirmed_quantity: HALT,
        }
    }

    fn declared(j: &mut Vec<Event>, source: &str, policy: DiscrepancyPolicy) {
        j.push(Event {
            id: EventId(j.len() as i64 + 1),
            stream_id: ACCT.into(),
            ts: t0(),
            committed_at: t0(),
            kind: EventKind::PolicyDeclared {
                source: source.into(),
                policy,
            },
        });
    }

    fn vlo_key() -> BTreeMap<String, taji_brokerage::intent::Instrument> {
        BTreeMap::from([(
            "VLO".to_string(),
            taji_brokerage::intent::Instrument::Equity {
                symbol: "VLO".into(),
            },
        )])
    }

    /// Open, then confirm `s` on a quiet account; the confirming pass's transitions.
    fn confirm_once(
        j: &mut Vec<Event>,
        s: (Discrepancy, QuietMark),
        adoptable: &BTreeMap<String, taji_brokerage::intent::Instrument>,
    ) -> Vec<Transition> {
        pass_with(j, std::slice::from_ref(&s), t0(), adoptable, &[]);
        pass_with(j, &[s], at(5), adoptable, &[])
    }

    #[test]
    fn the_last_declaration_per_source_wins() {
        assert!(declared_policies(&[]).is_empty());
        let mut j = Vec::new();
        declared(&mut j, "seat:alpha", table(HALT));
        declared(&mut j, "seat:alpha", table(ADOPT_INFO));
        declared(&mut j, "seat:beta", table(HALT));
        let p = declared_policies(&j);
        assert_eq!(p.len(), 2);
        assert_eq!(p["seat:alpha"], table(ADOPT_INFO));
    }

    #[test]
    fn an_owner_adopt_with_one_filled_key_confirms_then_adopts_the_leg() {
        let mut j = Vec::new();
        declared(&mut j, "seat:alpha", table(ADOPT_INFO));
        let t = confirm_once(&mut j, short(), &vlo_key());
        assert!(
            matches!(
                &t[..],
                [
                    Transition::Confirmed {
                        applied: Action::Adopt,
                        page: PageSeverity::Info,
                        ..
                    },
                    Transition::Adopted {
                        ledger: AdoptLedger::LegOffset { .. },
                        ..
                    }
                ]
            ),
            "{t:?}"
        );
        let rows: Vec<&str> = j[j.len() - 3..]
            .iter()
            .map(|e| e.kind.discriminant())
            .collect();
        assert_eq!(
            rows,
            [
                "DiscrepancyConfirmed",
                "PositionAdjusted",
                "DiscrepancyResolved"
            ]
        );
        let EventKind::PositionAdjusted {
            adjustment_id,
            body: AdjustmentBody::LegOffset { quantity_delta, .. },
            ..
        } = &j[j.len() - 2].kind
        else {
            panic!("{:?}", j[j.len() - 2].kind);
        };
        let id = break_id(ACCT, "VLO", t0());
        assert_eq!(
            (adjustment_id.as_str(), *quantity_delta),
            (format!("adopt:{id}").as_str(), Decimal::new(-25, 0))
        );
        assert!(
            open_breaks(&j).unwrap().is_empty(),
            "an adopted break is resolved"
        );
    }

    /// A 1-for-10 reverse split takes 100 to 10: the adopt is the split's ratio. A ratio that
    /// does not take the book to the venue's net (an outside sale beside it) stays a leg offset.
    #[test]
    fn a_quantity_break_a_split_explains_is_adopted_as_its_ratio() {
        let reverse = SplitRatio {
            from: Decimal::TEN,
            to: Decimal::ONE,
        };
        let confirming = |actual: i64| {
            let mut j = Vec::new();
            declared(&mut j, "seat:alpha", table(ADOPT_INFO));
            let s = (
                sighting(DiscrepancyKind::QuantityShort, 100, actual),
                quiet(1),
            );
            pass_with(&mut j, std::slice::from_ref(&s), t0(), &vlo_key(), &[]);
            let open = open_breaks(&j).unwrap();
            let t = transitions(
                ACCT,
                &open,
                &[s],
                at(5),
                &declared_policies(&j),
                &vlo_key(),
                &[],
                &BTreeMap::from([("VLO".to_string(), reverse)]),
            );
            to_events(ACCT, at(5), &t, "sim", &BTreeSet::new())
        };
        let rows = confirming(10);
        let Some(EventKind::PositionAdjusted { body, .. }) = rows.get(1).map(|r| &r.kind) else {
            panic!("{rows:?}");
        };
        assert_eq!(
            *body,
            AdjustmentBody::Split {
                instrument_id: "VLO".into(),
                instrument: vlo_key()["VLO"].clone(),
                quantity_delta: Decimal::new(-90, 0),
                ratio_from: Decimal::TEN,
                ratio_to: Decimal::ONE,
            }
        );
        let rows = confirming(8);
        assert!(
            matches!(
                rows.get(1).map(|r| &r.kind),
                Some(EventKind::PositionAdjusted {
                    body: AdjustmentBody::LegOffset { .. },
                    ..
                })
            ),
            "{rows:?}"
        );
    }

    /// A human's fill claims nothing (projection), so its leg is unowned and the human's
    /// declared policy answers for it.
    #[test]
    fn the_human_policy_adopts_a_missing_unowned_position() {
        let mut j = Vec::new();
        declared(&mut j, "human", HUMAN_POLICY);
        let missing = Discrepancy {
            owner: None,
            ..sighting(DiscrepancyKind::PositionMissing, 10, 0)
        };
        let t = confirm_once(&mut j, (missing, quiet(1)), &vlo_key());
        assert!(
            matches!(
                &t[..],
                [
                    Transition::Confirmed {
                        applied: Action::Adopt,
                        ..
                    },
                    Transition::Adopted { .. }
                ]
            ),
            "{t:?}"
        );
    }

    #[test]
    fn the_human_policy_halts_an_unconfirmed_quantity() {
        let mut j = Vec::new();
        declared(&mut j, "human", HUMAN_POLICY);
        let unconfirmed = Discrepancy {
            owner: None,
            ..sighting(DiscrepancyKind::UnconfirmedQuantity, 0, 3)
        };
        let t = confirm_once(&mut j, (unconfirmed, quiet(1)), &vlo_key());
        assert!(
            matches!(
                &t[..],
                [Transition::Confirmed {
                    applied: Action::Halt,
                    page: PageSeverity::Critical,
                    ..
                }]
            ),
            "{t:?}"
        );
    }

    /// The venue holds VLO Taji never saw fill: the human's adopt books the leg at the venue's
    /// average (keeping Taji's own would misstate the realized), and at no
    /// basis where the venue states none on one row; either way the break resolves.
    #[test]
    fn a_policy_adopt_of_an_excess_takes_the_venues_average_or_no_basis() {
        let excess = || {
            let d = Discrepancy {
                owner: None,
                ..sighting(DiscrepancyKind::QuantityExcess, 2, 7)
            };
            (d, quiet(1))
        };
        let listed = |avg: Option<Decimal>| taji_brokerage::execution::InstrumentPosition {
            instrument_id: "VLO".into(),
            side_quantity: Decimal::new(7, 0),
            avg_entry_price: avg,
            current_price: None,
        };
        let confirm = |listed: &[taji_brokerage::execution::InstrumentPosition]| {
            let mut j = Vec::new();
            declared(&mut j, "human", HUMAN_POLICY);
            pass_with(&mut j, &[excess()], t0(), &vlo_key(), listed);
            let t = pass_with(&mut j, &[excess()], at(5), &vlo_key(), listed);
            (t, j)
        };

        let avg = Decimal::new(2808, 2);
        let (t, j) = confirm(&[listed(Some(avg))]);
        assert!(matches!(&t[..], [_, Transition::Adopted { .. }]), "{t:?}");
        let EventKind::PositionAdjusted {
            body:
                AdjustmentBody::VenueAdopted {
                    quantity_delta,
                    venue_avg,
                    ..
                },
            ..
        } = &j[j.len() - 2].kind
        else {
            panic!("{:?}", j[j.len() - 2].kind);
        };
        assert_eq!(
            (*quantity_delta, *venue_avg),
            (Decimal::new(5, 0), Some(avg))
        );

        assert!(open_breaks(&j).unwrap().is_empty());

        for listed in [vec![listed(None)], vec![], vec![listed(Some(avg)); 2]] {
            let (t, j) = confirm(&listed);
            assert!(matches!(&t[..], [_, Transition::Adopted { .. }]), "{t:?}");
            assert!(
                matches!(
                    &j[j.len() - 2].kind,
                    EventKind::PositionAdjusted {
                        body: AdjustmentBody::VenueAdopted { quantity_delta, venue_avg: None, .. },
                        ..
                    } if *quantity_delta == Decimal::new(5, 0)
                ),
                "{:?}",
                j[j.len() - 2].kind
            );
            assert!(open_breaks(&j).unwrap().is_empty());
        }
    }

    #[test]
    fn an_owner_adopt_without_one_filled_key_is_journaled_as_the_halt_taken() {
        let mut j = Vec::new();
        declared(&mut j, "seat:alpha", table(ADOPT_INFO));
        let t = confirm_once(&mut j, short(), &BTreeMap::new());
        assert!(
            matches!(&t[..], [Transition::Confirmed { applied: Action::Halt, page: PageSeverity::Critical, reason, .. }]
                if reason == "policy Adopt refused: expected exactly one nonzero filled key for VLO"),
            "{t:?}"
        );
    }

    #[test]
    fn an_owner_halt_or_no_owner_or_no_declaration_halts() {
        let mut j = Vec::new();
        declared(&mut j, "seat:alpha", table(HALT));
        let t = confirm_once(&mut j, short(), &vlo_key());
        assert!(
            matches!(&t[..], [Transition::Confirmed { applied: Action::Halt, page: PageSeverity::Critical, reason, .. }] if reason == "policy Halt"),
            "{t:?}"
        );

        for owner in [None, Some("seat:beta")] {
            let mut j = Vec::new();
            declared(&mut j, "seat:alpha", table(ADOPT_INFO));
            let (mut d, q) = short();
            d.owner = owner.map(str::to_string);
            let t = confirm_once(&mut j, (d, q), &vlo_key());
            assert!(
                matches!(&t[..], [Transition::Confirmed { applied, page, reason, .. }]
                    if Rule { action: *applied, page: *page } == VENUE_RULE
                        && *reason == format!("no policy declared for {owner:?}")),
                "{t:?}"
            );
        }
    }

    #[test]
    fn an_owner_adopt_on_a_lost_intent_writes_its_terminal() {
        let intent = Uuid::from_u128(7);
        let mut j = Vec::new();
        declared(&mut j, "seat:alpha", table(HALT));
        let mut d = sighting(DiscrepancyKind::OrderMissing, 0, 0);
        d.structure = vec![intent];
        let t = confirm_once(&mut j, (d, quiet(1)), &BTreeMap::new());
        assert!(
            matches!(&t[..], [
                Transition::Confirmed { applied: Action::Adopt, page: PageSeverity::None, .. },
                Transition::Adopted { ledger: AdoptLedger::LostIntent { intent_id }, .. },
            ] if *intent_id == intent),
            "{t:?}"
        );
        assert!(matches!(
            &j[j.len() - 2].kind,
            EventKind::OrderTerminated {
                intent_id,
                state: TerminalState::Unknown,
                terminal_source: TerminalSource::ReconcilerLostIntent,
                broker,
                ..
            } if *intent_id == intent && broker == "first"
        ));
    }

    /// A confirmed break is journaled once: an identical re-sighting writes nothing (a newer
    /// policy included), a changed one its `Sighted` alone.
    #[test]
    fn a_resighted_confirmed_break_is_not_confirmed_again() {
        let mut j = Vec::new();
        declared(&mut j, "seat:alpha", table(HALT));
        confirm_once(&mut j, short(), &vlo_key());
        declared(&mut j, "seat:alpha", table(ADOPT_INFO));
        let t = pass_with(&mut j, &[short()], at(10), &vlo_key(), &[]);
        assert!(t.is_empty(), "{t:?}");
        let (mut d, q) = short();
        d.actual = Decimal::new(3, 0);
        let t = pass_with(&mut j, &[(d, q)], at(11), &vlo_key(), &[]);
        assert!(matches!(&t[..], [Transition::Sighted { .. }]), "{t:?}");
        assert!(open_breaks(&j).unwrap()["VLO"].confirmed.is_some());
    }

    /// Open `short()`, then confirm the Halt under the venue rule.
    fn confirmed_halt() -> Vec<Event> {
        let mut j = Vec::new();
        pass(&mut j, &[short()], t0());
        pass(&mut j, &[short()], at(5));
        j
    }

    fn row(j: &mut Vec<Event>, ts: jiff::Timestamp, kind: EventKind) {
        j.push(Event {
            id: EventId(j.len() as i64 + 1),
            stream_id: ACCT.into(),
            ts,
            committed_at: ts,
            kind,
        });
    }

    #[test]
    fn the_error_book_holds_confirmed_breaks_only() {
        let mut j = Vec::new();
        pass(&mut j, &[short()], t0());
        assert!(error_book(&open_breaks(&j).unwrap()).is_empty(), "pending");
        pass(&mut j, &[short()], at(5));
        let book = error_book(&open_breaks(&j).unwrap());
        assert_eq!(
            book["VLO"],
            ErrorItem {
                break_id: break_id(ACCT, "VLO", t0()),
                owner: Some("seat:alpha".into()),
                kind: DiscrepancyKind::QuantityShort,
                expected: Decimal::new(26, 0),
                actual: Decimal::ONE,
                quantity: Decimal::new(-25, 0),
                opened_at: t0(),
            }
        );
    }

    #[test]
    fn apply_is_the_fold_of_the_rows_the_transitions_write() {
        let mut j = Vec::new();
        declared(&mut j, "seat:alpha", table(ADOPT_INFO));
        let steps: Vec<(Vec<(Discrepancy, QuietMark)>, jiff::Timestamp)> = vec![
            (vec![short()], t0()),
            (
                vec![(sighting(DiscrepancyKind::QuantityShort, 26, 2), quiet(1))],
                at(5),
            ),
            (vec![short()], at(PENDING_AGE_BOUND_SECS)),
            (vec![short()], at(PENDING_AGE_BOUND_SECS + 5)),
            (vec![short()], at(PENDING_AGE_BOUND_SECS + 10)),
            (vec![], at(PENDING_AGE_BOUND_SECS + 15)),
        ];
        let mut kinds = std::collections::HashSet::new();
        for (adoptable, sightings_at) in [(BTreeMap::new(), &steps), (vlo_key(), &steps)] {
            let mut j = j.clone();
            for (s, now) in sightings_at {
                let open = open_breaks(&j).unwrap();
                let t = pass_with(&mut j, s, *now, &adoptable, &[]);
                kinds.extend(t.iter().map(std::mem::discriminant));
                assert_eq!(apply(&open, &t, *now), open_breaks(&j).unwrap(), "{t:?}");
            }
        }
        assert_eq!(kinds.len(), 6, "every transition kind applied");
    }

    #[test]
    fn a_confirmed_break_sighted_differently_tracks_the_venue() {
        let mut j = confirmed_halt();
        let before = open_breaks(&j).unwrap()["VLO"].clone();
        let moved = (sighting(DiscrepancyKind::QuantityShort, 26, 21), quiet(1));
        let t = pass(&mut j, &[moved], at(10));
        assert!(
            matches!(&t[..], [Transition::Sighted { n: 1, .. }]),
            "{t:?}"
        );
        let b = &open_breaks(&j).unwrap()["VLO"];
        assert_eq!(
            (b.current.actual, b.current.break_id, b.confirmed),
            (
                Decimal::new(21, 0),
                before.current.break_id,
                before.confirmed
            )
        );
        assert_eq!(
            error_book(&open_breaks(&j).unwrap())["VLO"].quantity,
            Decimal::new(-5, 0)
        );

        let t = pass(&mut j, &[short()], at(15));
        assert!(matches!(&t[..], [Transition::Sighted { n: 2, .. }]));
        let t = pass(&mut j, &[short()], at(20));
        assert!(t.is_empty(), "identical: {t:?}");
    }

    #[test]
    fn a_row_for_a_resolved_break_is_skipped_and_an_unknown_one_is_an_orphan() {
        let mut j = confirmed_halt();
        pass(&mut j, &[], at(10));
        let late = j[1].clone();
        assert!(matches!(late.kind, EventKind::DiscrepancyConfirmed { .. }));
        let sighted = EventKind::DiscrepancySighted {
            discrepancy: Discrepancy {
                break_id: break_id(ACCT, "VLO", t0()),
                ..sighting(DiscrepancyKind::QuantityShort, 26, 21)
            },
            quiet: quiet(1),
            n: 1,
        };
        row(&mut j, at(11), sighted.clone());
        row(&mut j, at(11), late.kind);
        assert!(open_breaks(&j).unwrap().is_empty());

        let EventKind::DiscrepancySighted {
            discrepancy, quiet, ..
        } = sighted
        else {
            unreachable!()
        };
        let mut unknown = Vec::new();
        row(
            &mut unknown,
            at(11),
            EventKind::DiscrepancySighted {
                discrepancy: Discrepancy {
                    break_id: Uuid::from_u128(1),
                    ..discrepancy
                },
                quiet,
                n: 1,
            },
        );
        assert!(matches!(
            open_breaks(&unknown),
            Err(BreakFoldError::Orphan { .. })
        ));
    }

    fn balance(ours: i64, credit: i64, broker: i64) -> LegBalance {
        LegBalance {
            ours: Decimal::new(ours, 0),
            credit: Decimal::new(credit, 0),
            broker: Decimal::new(broker, 0),
            suppressed: false,
        }
    }

    #[test]
    fn the_sum_check_passes_every_balanced_leg() {
        // Explained credit, no break.
        let open = BTreeMap::new();
        let b = BTreeMap::from([("VLO".to_string(), balance(26, -25, 1))]);
        assert!(sum_check(&b, &open, &[]).is_empty());

        // Confirmed Halt: the error item carries the gap.
        let j = confirmed_halt();
        let open = open_breaks(&j).unwrap();
        let b = BTreeMap::from([("VLO".to_string(), balance(26, 0, 1))]);
        assert!(sum_check(&b, &open, &[]).is_empty());

        // Adopted this pass: the offset carries it, the item is gone.
        let mut j = Vec::new();
        declared(&mut j, "seat:alpha", table(ADOPT_INFO));
        pass_with(&mut j, &[short()], t0(), &vlo_key(), &[]);
        let open = open_breaks(&j).unwrap();
        let t = transitions(
            ACCT,
            &open,
            &[short()],
            at(5),
            &declared_policies(&j),
            &vlo_key(),
            &[],
            &BTreeMap::new(),
        );
        assert!(matches!(&t[..], [_, Transition::Adopted { .. }]));
        assert!(sum_check(&b, &apply(&open, &t, at(5)), &t).is_empty());

        // Suppressed, and pending: not checked.
        let off = BTreeMap::from([(
            "VLO".to_string(),
            LegBalance {
                suppressed: true,
                ..balance(26, 0, 0)
            },
        )]);
        assert!(sum_check(&off, &BTreeMap::new(), &[]).is_empty());
        let mut j = Vec::new();
        pass(&mut j, &[short()], t0());
        let pending = BTreeMap::from([("VLO".to_string(), balance(26, 0, 7))]);
        assert!(sum_check(&pending, &open_breaks(&j).unwrap(), &[]).is_empty());
    }

    #[test]
    fn an_item_off_by_one_breaches_naming_its_break() {
        let open = open_breaks(&confirmed_halt()).unwrap();
        let b = BTreeMap::from([("VLO".to_string(), balance(26, 0, 2))]);
        assert_eq!(
            sum_check(&b, &open, &[]),
            vec![SumBreach {
                instrument: "VLO".into(),
                ours: Decimal::new(26, 0),
                credit: Decimal::ZERO,
                adopted: Decimal::ZERO,
                error: Decimal::new(-25, 0),
                broker: Decimal::new(2, 0),
                break_id: Some(break_id(ACCT, "VLO", t0())),
            }]
        );
    }

    #[test]
    fn an_operator_resolution_refuses_what_it_cannot_book() {
        fn resolve(
            open: &BTreeMap<String, OpenBreak>,
            id: Uuid,
            reason: &str,
            keys: &BTreeMap<String, taji_brokerage::intent::Instrument>,
        ) -> Result<Vec<NewEvent>, OperatorRefusal> {
            let basis = Some(Decimal::new(40, 0));
            operator_resolution(
                ACCT,
                open,
                id,
                "desk",
                reason,
                keys,
                None,
                basis,
                "sim",
                at(20),
            )
        }
        let id = break_id(ACCT, "VLO", t0());
        let open = open_breaks(&confirmed_halt()).unwrap();
        let other = Uuid::from_u128(1);
        assert_eq!(
            resolve(&open, other, "x", &vlo_key()),
            Err(OperatorRefusal::NotOpen(other))
        );
        for reason in ["", "  "] {
            assert_eq!(
                resolve(&open, id, reason, &vlo_key()),
                Err(OperatorRefusal::EmptyReason)
            );
        }
        assert_eq!(
            resolve(&open, id, "x", &BTreeMap::new()),
            Err(OperatorRefusal::ClassRequired { break_id: id })
        );
        assert_eq!(
            operator_resolution(
                ACCT,
                &open,
                id,
                "desk",
                "x",
                &vlo_key(),
                None,
                None,
                "sim",
                at(20)
            ),
            Err(OperatorRefusal::NoBasis { break_id: id })
        );
        let mut lost = Vec::new();
        confirm_once(
            &mut lost,
            (sighting(DiscrepancyKind::OrderMissing, 0, 0), quiet(1)),
            &vlo_key(),
        );
        assert_eq!(
            resolve(&open_breaks(&lost).unwrap(), id, "x", &vlo_key()),
            Err(OperatorRefusal::NotAdoptable { break_id: id })
        );
        let mut j = Vec::new();
        pass(&mut j, &[short()], t0());
        assert_eq!(
            resolve(&open_breaks(&j).unwrap(), id, "x", &vlo_key()),
            Err(OperatorRefusal::NotConfirmed(id))
        );
    }

    /// A lost intent never reached the venue, so the operator's way out is the terminal the
    /// policy `Adopt` would have written, resolved by the operator.
    #[test]
    fn an_operator_resolution_terminates_a_lost_intent() {
        let id = break_id(ACCT, "VLO", t0());
        let intent_id = Uuid::from_u128(7);
        let mut d = sighting(DiscrepancyKind::OrderMissing, 0, 0);
        d.structure = vec![intent_id];
        let mut j = Vec::new();
        confirm_once(&mut j, (d, quiet(1)), &vlo_key());
        let rows = operator_resolution(
            ACCT,
            &open_breaks(&j).unwrap(),
            id,
            "desk",
            "never sent",
            &BTreeMap::new(),
            None,
            None,
            "sim",
            at(20),
        )
        .unwrap();
        assert_eq!(
            rows.into_iter().map(|r| r.kind).collect::<Vec<_>>(),
            vec![
                EventKind::OrderTerminated {
                    intent_id,
                    order_id: intent_id.to_string(),
                    state: TerminalState::Unknown,
                    terminal_source: TerminalSource::ReconcilerLostIntent,
                    broker: "sim".into(),
                    why: None,
                },
                EventKind::DiscrepancyResolved {
                    break_id: id,
                    account: ACCT.into(),
                    instrument: "VLO".into(),
                    resolution: Resolution::Operator {
                        reason: "never sent".into()
                    },
                },
            ]
        );
    }

    #[test]
    fn an_operator_resolution_offsets_the_book_then_resolves() {
        let id = break_id(ACCT, "VLO", t0());
        let mut j = confirmed_halt();
        let rows = operator_resolution(
            ACCT,
            &open_breaks(&j).unwrap(),
            id,
            "desk",
            " sold by hand ",
            &vlo_key(),
            Some(taji_brokerage::intent::Instrument::Equity {
                symbol: "OTHER".into(),
            }),
            Some(Decimal::new(40, 0)),
            "sim",
            at(20),
        )
        .unwrap();
        match rows.iter().map(|r| &r.kind).collect::<Vec<_>>().as_slice() {
            [
                EventKind::PositionAdjusted {
                    source: TerminalSource::HumanReported,
                    reason,
                    adjustment_id,
                    body:
                        AdjustmentBody::VenueAdopted {
                            instrument_id,
                            instrument: key,
                            quantity_delta,
                            venue_avg,
                        },
                },
                EventKind::DiscrepancyResolved {
                    break_id: r,
                    instrument,
                    resolution: Resolution::Operator { reason: why },
                    ..
                },
            ] => {
                assert_eq!(reason, "operator desk: sold by hand");
                assert_eq!(adjustment_id, &format!("operator:{id}"));
                assert_eq!(
                    (instrument_id.as_str(), *quantity_delta, *venue_avg),
                    ("VLO", Decimal::new(-25, 0), Some(Decimal::new(40, 0)))
                );
                assert_eq!(
                    key,
                    &vlo_key()["VLO"],
                    "a named class never overrides the key"
                );
                assert_eq!(
                    (*r, instrument.as_str(), why.as_str()),
                    (id, "VLO", "sold by hand")
                );
            }
            other => panic!("{other:?}"),
        }
        for ne in rows {
            row(&mut j, ne.ts, ne.kind);
        }
        assert!(open_breaks(&j).unwrap().is_empty());
    }

    /// A position Taji never saw fill takes the operator's class and the venue's basis.
    #[test]
    fn an_operator_adopts_an_unfilled_position_under_a_named_class() {
        let id = break_id(ACCT, "KO", t0());
        let mut ko = sighting(DiscrepancyKind::QuantityExcess, 0, 5);
        ko.instrument = "KO".into();
        ko.owner = None;
        let mut j = Vec::new();
        confirm_once(&mut j, (ko, quiet(1)), &BTreeMap::new());
        let open = open_breaks(&j).unwrap();
        let equity = || taji_brokerage::intent::Instrument::Equity {
            symbol: "KO".into(),
        };
        let basis = Some(Decimal::new(4210, 2));
        let adopt = |class: Option<taji_brokerage::intent::Instrument>, avg| {
            operator_resolution(
                ACCT,
                &open,
                id,
                "desk",
                "bought by hand",
                &BTreeMap::new(),
                class,
                avg,
                "sim",
                at(20),
            )
        };
        assert_eq!(
            adopt(None, basis),
            Err(OperatorRefusal::ClassRequired { break_id: id })
        );
        assert_eq!(
            adopt(Some(equity()), None),
            Err(OperatorRefusal::NoBasis { break_id: id })
        );
        assert_eq!(
            adopt(Some(equity()), basis)
                .unwrap()
                .into_iter()
                .map(|r| r.kind)
                .collect::<Vec<_>>(),
            vec![
                EventKind::PositionAdjusted {
                    source: TerminalSource::HumanReported,
                    reason: "operator desk: bought by hand".into(),
                    adjustment_id: format!("operator:{id}"),
                    body: AdjustmentBody::VenueAdopted {
                        instrument_id: "KO".into(),
                        instrument: equity(),
                        quantity_delta: Decimal::new(5, 0),
                        venue_avg: basis,
                    },
                },
                EventKind::DiscrepancyResolved {
                    break_id: id,
                    account: ACCT.into(),
                    instrument: "KO".into(),
                    resolution: Resolution::Operator {
                        reason: "bought by hand".into()
                    },
                },
            ]
        );
    }

    #[tokio::test]
    async fn adopt_position_folds_the_venue_net_at_its_basis_once() {
        use crate::journal::{Journal, mem::MemJournal};
        let pfe = taji_brokerage::intent::Instrument::Equity {
            symbol: "PFE".into(),
        };
        let rows = adopt_position(
            ACCT,
            "human",
            "close by desk",
            pfe.clone(),
            Decimal::new(2, 0),
            Decimal::new(10, 0),
            t0(),
        );
        let j = MemJournal::new();
        j.append_money(&rows).await.unwrap();
        j.append_money(&rows).await.unwrap();
        let events = j.events_since(ACCT, None).await.unwrap();
        assert_eq!(events.len(), 1, "the re-append dedupes");
        let book = crate::projection::Projections::from_events(&events).positions(ACCT);
        assert_eq!(
            book.iter()
                .map(|p| (&p.instrument, p.qty))
                .collect::<Vec<_>>(),
            vec![(&pfe, Decimal::new(2, 0))]
        );
        assert!(matches!(
            &events[0].kind,
            EventKind::PositionAdjusted {
                body: AdjustmentBody::VenueAdopted { venue_avg, .. },
                ..
            } if *venue_avg == Some(Decimal::new(10, 0))
        ));
    }
}
