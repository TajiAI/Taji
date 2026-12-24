//! Block 5: the app's derived truth and its query interface.
//!
//! **Structurally read-only.** This module names no broker handle and no journal
//! writer: its one seam into storage is [`JournalReads`], which has exactly one
//! method and it reads. `tests/dependency_audit.rs` scans this file for the
//! forbidden symbols so the property survives an edit that looks harmless.
//!
//! **Derived state is never stored.** The views below are folds over the
//! journal, recomputed on boot and on every append notification. Nothing here
//! persists, and nothing may read a position from anywhere but a fold.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use rust_decimal::Decimal;
use stadium::discrepancy::{Discrepancy, DiscrepancyKind};
use stadium::error::JournalError;
use stadium::event::{AdjustmentBody, Event, EventKind, TerminalSource, TerminalState};
use stadium::fillpath::FillPathSummary;
use stadium::gate::{SourceConfig, position_limit, position_limit_key};
use stadium::halt::{HaltRecord, HaltScope, HaltTaxonomy};
use stadium::lifecycle::{OrderLifecycle, OrderState};
use stadium::projection::{
    Projections, canonical_id, claim_keys, fill_of, instrument_underlying_key, leg_instrument,
    source_key, underlying_key,
};
use taji_brokerage::execution::{Asked, GroupLink, InstrumentPosition, LegRole, OrderSnapshot};
use taji_brokerage::intent::{Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif};
use taji_brokerage::order::Leg;
use taji_brokerage::trips::{Lots, Step, multiplier};
use taji_brokerage::{Fill, Position};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::journal::JournalAppend;
use crate::model::Exec;
use crate::owner::Mark;

/// Journal READS, and nothing else. Implemented over the root's journal so the
/// read model holds a handle through which no append is nameable.
pub trait JournalReads: Send + Sync {
    fn events<'a>(
        &'a self,
        account: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>>;
}

/// Halt READS, and nothing else — [`JournalReads`]'s sibling on the halt plane.
///
/// The controller is generic over the journal type, which this module may not
/// name, so the narrowing happens where the controller is built. What comes
/// through here answers questions; nothing here can latch or discharge a halt.
pub trait HaltReads: Send + Sync {
    /// What admission would refuse on for `scope`, `Global` taking precedence.
    fn blocking(&self, scope: &HaltScope) -> Option<(HaltScope, HaltTaxonomy)>;
    /// The halt latched on EXACTLY `scope`, with no `Global` fallback.
    fn halt_of(&self, scope: &HaltScope) -> Option<HaltRecord>;
    /// Why admission would refuse `scope`: every halt's reason, `None` while none is on.
    fn halt_reason(&self, scope: &HaltScope) -> Option<String>;
}

/// Halt state for one scope, with the global latch kept apart.
///
/// Deliberately not one boolean: `blocking` lets a `Global` halt stand in for
/// every scope, so a caller that must know which scope was put in force reads
/// the scope `blocking` names, or [`Self::global`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HaltView {
    /// The global latch's own record.
    pub global: Option<HaltRecord>,
    /// The halt admission would refuse on right now, `Global` first; a hold on a seat is no halt and is not here.
    pub blocking: Option<(HaltScope, HaltTaxonomy)>,
}

impl HaltView {
    pub fn is_halted(&self) -> bool {
        self.blocking.is_some()
    }
}

/// One order as the fold sees it. `lifecycle.state` IS the order state — it is
/// not copied out beside the fold, because two spellings of one derived fact is
/// the thing this module exists not to do.
#[derive(Debug, Clone)]
pub struct OrderView {
    pub intent: OrderIntent,
    /// When the journal received the intent, UTC seconds — the one instant an
    /// order of ours is dated by, and what `orders?from=&to=` bounds on.
    pub at_utc: i64,
    pub lifecycle: OrderLifecycle,
    /// The prices the venue holds NOW when a replace moved this order ITSELF
    /// off the intent's — the last `OrderReplaced` folded after an ask that
    /// named no leg, in commit order. `None` = never replaced. The intent stays
    /// what was ASKED for.
    pub limit_now: Option<Decimal>,
    pub stop_now: Option<Decimal>,
    /// The same, for a bracket's venue-held legs, keyed by the tranche the
    /// ask named (a single bracket's is 0): an ack that answered an ask naming
    /// `Leg::Take` moved that tranche's take-profit and an ask naming
    /// `Leg::Stop` its stop, neither of which is the entry's own price.
    pub tp_now: BTreeMap<u32, Decimal>,
    pub sl_now: BTreeMap<u32, Decimal>,
    /// The desk whose seat placed it, or Taji's exit for it; `None` for a
    /// human's or agent's order.
    pub desk_id: Option<String>,
    /// The venue's own words on the terminal that ended it (a refusal).
    pub why: Option<String>,
    /// The terminal that ended it and who wrote it: the `OrderTerminated` whose
    /// state is the fold's installed claim, once the fold reads terminal.
    pub terminal: Option<(TerminalState, TerminalSource)>,
    /// When the venue acked, replaced and ended it, UTC seconds.
    pub stamps: Stamps,
    /// Whether the venue held it before Taji did: an `OrderAdopted` names it.
    pub adopted: bool,
}

/// An order's dated venue events past its receipt, read by the trading panel's Activity log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stamps {
    pub acked: Option<i64>,
    pub replaced: Vec<i64>,
    pub ended: Option<i64>,
    /// When reconcile ended it `Unknown`, as the pass that did began.
    pub unknown: Option<jiff::Timestamp>,
}

/// One account's whole derived picture at the moment it was folded.
#[derive(Debug, Clone)]
pub struct AccountView {
    /// Each `basis` is what the open position cost, [`avg_cost_fold`]'s fold;
    /// `mark` is `None`, which the fold cannot know.
    pub positions: Vec<Position>,
    pub open_orders: Vec<Uuid>,
    pub fill_path: FillPathSummary,
    /// Every execution the journal holds, oldest first.
    pub fills: Vec<Fill>,
    pub orders: BTreeMap<Uuid, OrderView>,
    /// Who owns each position's instrument, as `projection::source_key` spells a
    /// source. The fold's own attribution, carried up so a book row can say
    /// which desk holds it.
    pub owners: BTreeMap<Instrument, String>,
    /// Every VENUE order id an ack or a replace of ours ever named, live or
    /// terminal, with its intent. What a venue-held row is defined against: an
    /// id in here was placed from this root, however long ago, so the venue's
    /// listing of it is not foreign.
    pub venue_order_ids: BTreeMap<String, Uuid>,
    /// Every open discrepancy break, by instrument.
    pub breaks: Vec<BreakRow>,
    /// Every adopted or operator-resolved break's ledger offset, oldest first.
    pub adjustments: Vec<Adjustment>,
    /// What each execution booked, by execution id, the venue's outside fills
    /// included.
    pub realized: BTreeMap<String, Decimal>,
    /// The executions that closed a lot whose basis the fold cannot state.
    pub unpriced: BTreeSet<String>,
    /// Every write the fold made to an instrument's open lot, in fold order,
    /// the venue's outside fills included: what [`taji_brokerage::trips`] groups.
    pub steps: Vec<Step>,
    /// The venue's fills of orders no journal of ours names (placed outside
    /// Taji), as the fold took them.
    pub outside: Vec<taji_brokerage::VenueFill>,
}

impl AccountView {
    /// The latest adoption stamped after `after` of a short or an excess in
    /// `symbol` no fill Taji saw explains: what a split looks like to the book.
    #[must_use]
    pub fn unseen_change(&self, symbol: &str, after: i64) -> Option<&Adjustment> {
        (self.adjustments.iter().rev()).find(|a| {
            matches!(
                a.kind,
                DiscrepancyKind::QuantityShort | DiscrepancyKind::QuantityExcess
            ) && a.instrument.id() == symbol
                && a.ts.as_second() > after
        })
    }
}

/// One `PositionAdjusted` (`adopt:` or `operator:`), with the break it closed.
#[derive(Debug, Clone, PartialEq)]
pub struct Adjustment {
    pub adjustment_id: String,
    pub break_id: Uuid,
    /// The typed key the row folded under.
    pub instrument: Instrument,
    pub quantity_delta: Decimal,
    /// From the break's latest sighting row.
    pub kind: DiscrepancyKind,
    pub expected: Decimal,
    pub actual: Decimal,
    /// `Discrepancy.owner`, `source_key` form.
    pub owner: Option<String>,
    pub ts: jiff::Timestamp,
}

/// One open break between this account's book and its venue: the position
/// Taji records differs from the one the venue reports. Decimals as text.
// As `stadium::discrepancy::open_breaks` folds it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct BreakRow {
    /// The break's id, the same across its sightings.
    pub break_id: Uuid,
    /// The instrument the break is on, as the reconciler names it.
    pub instrument: String,
    pub kind: BreakKind,
    /// The net position Taji's book records.
    pub expected: String,
    /// The venue's net.
    pub actual: String,
    /// An RFC 3339 instant.
    #[schemars(with = "String")]
    pub opened_at: jiff::Timestamp,
    /// Seen identically twice: only a confirmed break can be adopted.
    pub confirmed: bool,
    /// How many times the reconciler has sighted it.
    pub sightings: u32,
}

/// What `GET /read/trading/<acct>/breaks` answers: every open break, `[]` with none.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Breaks(pub Vec<BreakRow>);

/// What kind of break it is: how Taji's book and the venue's differ.
// The reconciler's `DiscrepancyKind`, one for one.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub enum BreakKind {
    SignFlipped,
    PositionMissing,
    QuantityShort,
    QuantityExcess,
    /// An unacked intent the venue lists no order for.
    OrderMissing,
    UnconfirmedQuantity,
    /// A crypto leg short by at most the fee the venue took in the credited asset.
    CryptoFee,
    /// A venue leg id no instrument spells.
    UnspelledLeg,
}

impl From<DiscrepancyKind> for BreakKind {
    fn from(kind: DiscrepancyKind) -> Self {
        match kind {
            DiscrepancyKind::SignFlipped => Self::SignFlipped,
            DiscrepancyKind::PositionMissing => Self::PositionMissing,
            DiscrepancyKind::QuantityShort => Self::QuantityShort,
            DiscrepancyKind::QuantityExcess => Self::QuantityExcess,
            DiscrepancyKind::OrderMissing => Self::OrderMissing,
            DiscrepancyKind::UnconfirmedQuantity => Self::UnconfirmedQuantity,
            DiscrepancyKind::CryptoFee => Self::CryptoFee,
            DiscrepancyKind::UnspelledLeg => Self::UnspelledLeg,
        }
    }
}

/// Who opened the position `view` holds in `instrument` now, as
/// `projection::source_key` spells a source: the order of the first fill of
/// ours since it was last flat or flipped. A seat's claim names its owner
/// first ([`AccountView::owners`]); a human's or agent's order claims nothing,
/// so this is how their rows say whose they are. `None` where no fill of ours
/// opened it (a lot older than the journal, the venue's own).
fn opener(view: &AccountView, instrument: &Instrument) -> Option<String> {
    let steps: Vec<&taji_brokerage::trips::Step> = view
        .steps
        .iter()
        .filter(|step| &step.instrument == instrument)
        .collect();
    let opened = steps
        .iter()
        .rposition(|step| {
            step.before.is_zero()
                || (!step.after.is_zero()
                    && step.before.is_sign_negative() != step.after.is_sign_negative())
        })
        .unwrap_or(0);
    steps[opened..].iter().find_map(|step| {
        let execution = step.execution_id.as_deref()?;
        let fill = view
            .fills
            .iter()
            .find(|fill| fill.execution_id.as_deref() == Some(execution))?;
        Some(stadium::projection::source_key(
            &view.orders.get(&fill.id)?.intent.source,
        ))
    })
}

/// One position as the book renders it, in the app's own vocabulary.
///
/// The fold works in `stadium`'s [`Instrument`] keys and `taji` may not name
/// `stadium` (`tests/dependency_audit.rs`), so the key is resolved to a symbol
/// here rather than above the root.
#[derive(Debug, Clone, PartialEq)]
pub struct BookRow {
    pub instrument: Instrument,
    /// Signed net, long positive.
    pub net: Decimal,
    /// On a row of ours, what the OPEN position cost: [`avg_cost_fold`]'s fold,
    /// which a closed round trip earlier in the journal cannot move. On a
    /// venue-held row, the venue's average entry price. `None` when neither
    /// exists.
    pub basis: Option<Decimal>,
    /// The venue holds it and this root did not place it.
    pub venue_held: bool,
    /// A venue-held row an unresolved order or intent of ours names: the venue may hold it off a
    /// fill nothing has tied back ([`stadium::reconcile::OutOfScopePosition::unconfirmed`]).
    pub unconfirmed: bool,
    /// The venue's current price off the last good pass, or `None` where it
    /// sent none: the fold knows no price, and a fill is not one.
    /// [`crate::TradingModel::book`] puts a stream's newer one over it.
    pub mark: Option<Decimal>,
    /// The desk whose seat owns the instrument, or `None` on a human, agent
    /// or venue-held row.
    pub desk_id: Option<String>,
    /// Who owns it, as `projection::source_key` spells one (`human`,
    /// `agent:<id>`, `seat:<desk>/<name>`); `None` on a venue-held row.
    pub owner: Option<String>,
    /// Dollars per unit of price, [`multiplier`]'s answer.
    pub multiplier: Option<Decimal>,
    /// The UTC second `mark` is as of: a stream's print, else the pass that read the venue's.
    pub as_of: Option<i64>,
    /// How live that mark is ([`crate::Mark::liveness`]).
    pub liveness: Option<taji_types::LivenessState>,
}

impl BookRow {
    /// The instrument's id, the book's key for marks and feeds.
    #[must_use]
    pub fn symbol(&self) -> String {
        self.instrument.id()
    }

    /// `(mark − basis) × net × multiplier`, and only when all exist. A row with
    /// no basis on record, one nothing marked and one whose multiplier is not
    /// known have no honest P&L, so they have none.
    #[must_use]
    pub fn unrealized(&self) -> Option<Decimal> {
        Some((self.mark? - self.basis?) * self.net * self.multiplier?)
    }

    /// `(mark − basis) / basis × 100`, signed by the side held, to cents.
    #[must_use]
    pub fn pct(&self) -> Option<Decimal> {
        let basis = self.basis.filter(|b| !b.is_zero())?;
        Some(((self.mark? - basis) / basis * Decimal::ONE_HUNDRED * self.side()).round_dp(2))
    }

    /// `(mark − basis) / tick`, signed by the side held.
    #[must_use]
    pub fn ticks(&self, tick: Decimal) -> Option<Decimal> {
        if tick.is_zero() {
            return None;
        }
        Some(((self.mark? - self.basis?) / tick * self.side()).normalize())
    }

    fn side(&self) -> Decimal {
        if self.net.is_sign_negative() {
            -Decimal::ONE
        } else {
            Decimal::ONE
        }
    }

    /// `net × multiplier`: dollars the row moves per point.
    #[must_use]
    pub fn pnl_per_point(&self) -> Option<Decimal> {
        Some(self.net * self.multiplier?)
    }
}

/// One order the venue holds that this root did not place, as the book and the
/// chart draw it.
///
/// Everything the venue was ASKED for is optional because the adapter's `asked`
/// is: an mleg parent and a notional order cannot say, and a row that cannot say
/// draws nothing rather than a guess. `state` is the venue's own word, carried
/// raw — `OrderSnapshot::state` has exactly one legal parse site and it is in
/// stadium.
#[derive(Debug, Clone, PartialEq)]
pub struct VenueOrderRow {
    pub order_id: String,
    pub symbol: Option<String>,
    /// `symbol` as an item, read once off the venue's text.
    pub item: Option<taji_brokerage::Subject>,
    pub side: Option<Side>,
    pub exec: Option<Exec>,
    pub price: Option<Decimal>,
    /// Both legs a stop limit was asked at; `price` and `exec` fold it to its stop.
    pub limit: Option<Decimal>,
    pub stop: Option<Decimal>,
    pub qty: Option<Decimal>,
    pub tif: Option<Tif>,
    pub state: String,
    pub cancelable: bool,
    /// The other orders of its venue group, in the venue's words.
    pub group: Vec<GroupLink>,
}

impl VenueOrderRow {
    fn of(snapshot: &OrderSnapshot) -> Self {
        let asked = snapshot.asked.as_ref();
        // A stop-limit rests at its STOP until it triggers, so a stop price wins
        // over a limit one wherever both are asked.
        let (mut exec, mut price) = match asked {
            Some(Asked { stop: Some(p), .. }) => (Some(Exec::Stp), Some(*p)),
            Some(Asked { limit: Some(p), .. }) => (Some(Exec::Lmt), Some(*p)),
            _ => (None, None),
        };
        let (mut limit, mut stop) = asked.map_or((None, None), |a| (a.limit, a.stop));
        let terminal = |state: &str| {
            matches!(
                state,
                "filled" | "canceled" | "cancelled" | "expired" | "rejected" | "terminal_partial"
            )
        };
        // A group's parent may be done while the venue still works a leg of it.
        let working_leg = terminal(&snapshot.state)
            .then(|| {
                snapshot.legs.iter().find_map(|leg| {
                    let state = leg.state.as_deref().filter(|s| !terminal(s))?;
                    leg.order_id.as_ref().map(|_| (leg, state))
                })
            })
            .flatten();
        let state = working_leg.map_or(snapshot.state.as_str(), |(_, state)| state);
        if let Some((leg, _)) = working_leg
            && let Some(p) = leg.price
        {
            price = Some(p);
            (limit, stop) = match leg.role {
                Some(LegRole::Stop) => (None, Some(p)),
                Some(LegRole::Take) => (Some(p), None),
                _ => (None, None),
            };
            exec = match leg.role {
                Some(LegRole::Stop) => Some(Exec::Stp),
                Some(LegRole::Take) => Some(Exec::Lmt),
                _ => None,
            };
        }
        Self {
            order_id: snapshot.order_id.clone(),
            symbol: asked.map(|a| a.symbol.clone()),
            // The venue states the order's symbol as text only.
            item: asked
                .and_then(|a| Instrument::of_symbol(&a.symbol))
                .map(taji_brokerage::Subject::Instrument),
            side: asked.map(|a| a.side),
            exec,
            price,
            limit,
            stop,
            qty: asked.map(|a| a.qty),
            tif: asked.and_then(|a| a.tif),
            state: state.to_string(),
            cancelable: snapshot.cancelable,
            group: asked.map(|a| a.group.clone()).unwrap_or_default(),
        }
    }
}

/// What the venue holds that this root did not place, latest reconcile pass per
/// account: the positions the pass ruled out of scope, and the working orders no
/// ack of ours names — beside whether it still holds each order of ours it
/// listed, which is how a filled group's exits are known to rest.
///
/// The one derived fact in this module that is not a journal fold, and it has
/// to be: no local row explains a position or an order somebody else opened. The
/// reconcile driver writes it, [`ReadModel::venue_positions`] and
/// [`ReadModel::venue_orders`] read it, and nothing here can act on it.
#[derive(Default)]
pub(crate) struct VenueHeld(RwLock<BTreeMap<String, Held>>);

#[derive(Default)]
struct Held {
    positions: Vec<VenuePosition>,
    orders: Vec<OrderSnapshot>,
    /// Our venue order ids the last listing named, each `true` while the
    /// venue still holds it.
    ours: BTreeMap<String, bool>,
    /// Those of ours the last listing named as a cancel the venue is
    /// carrying out ([`stadium::reconcile::cancel_pending`]).
    cancel_pending: BTreeSet<String>,
    /// Those of ours the listing named with their group's members, each
    /// member's role and venue state.
    groups: BTreeMap<String, OrderSnapshot>,
    /// The venue's whole position listing as the last good pass read it, and
    /// the instant that pass began.
    seated: Option<(Vec<InstrumentPosition>, jiff::Timestamp)>,
    /// How many passes the driver has begun, and which of them seated last.
    begun: u64,
    seated_pass: u64,
    /// Until when the venue is rate limiting this account's reads.
    paused_until: Option<jiff::Timestamp>,
    /// When the current outage's first read failed, and why its latest did.
    failed: Option<(jiff::Timestamp, String)>,
    /// Per instrument ([`listed_id`]), the latest pass that listed it held
    /// whose next pass listed it reversed, or whose next two listed it flat:
    /// its position ended after that pass, whatever the fills read since.
    ended: BTreeMap<String, jiff::Timestamp>,
    /// Per instrument as listed, held on a pass and flat on the one after:
    /// that held pass's time and whether it was short, until the next pass
    /// confirms the flat or lists it again.
    flat: BTreeMap<String, (jiff::Timestamp, bool)>,
}

/// One position the venue holds that this root did not place, with the venue's
/// own prices when it sent them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VenuePosition {
    pub key: Instrument,
    /// Signed net, long positive.
    pub net: Decimal,
    /// The venue's average entry price.
    pub basis: Option<Decimal>,
    /// The venue's current price.
    pub mark: Option<Decimal>,
    /// [`BookRow::unconfirmed`].
    pub unconfirmed: bool,
}

impl VenueHeld {
    /// Seat this account's venue-held positions, answering whether they differ from
    /// the last set — which is what the driver announces on.
    pub(crate) fn set_positions(&self, account: &str, held: Vec<VenuePosition>) -> bool {
        let mut slots = self.0.write().expect("venue-held lock");
        let slot = slots.entry(account.to_string()).or_default();
        let changed = slot.positions != held;
        slot.positions = held;
        changed
    }

    /// Seat this account's venue-held orders, answering whether they differ from
    /// the last set — which is what the driver announces on.
    pub(crate) fn set_orders(&self, account: &str, orders: Vec<OrderSnapshot>) -> bool {
        let mut held = self.0.write().expect("venue-held lock");
        let slot = held.entry(account.to_string()).or_default();
        let changed = slot.orders != orders;
        slot.orders = orders;
        changed
    }

    /// Seat which of our orders the venue listed and whether it holds each,
    /// answering whether that moved.
    pub(crate) fn set_ours(&self, account: &str, ours: BTreeMap<String, bool>) -> bool {
        let mut held = self.0.write().expect("venue-held lock");
        let slot = held.entry(account.to_string()).or_default();
        let changed = slot.ours != ours;
        slot.ours = ours;
        changed
    }

    /// Seat which of our orders the listing named cancel-pending, answering
    /// whether that moved.
    pub(crate) fn set_cancel_pending(&self, account: &str, pending: BTreeSet<String>) -> bool {
        let mut held = self.0.write().expect("venue-held lock");
        let slot = held.entry(account.to_string()).or_default();
        let changed = slot.cancel_pending != pending;
        slot.cancel_pending = pending;
        changed
    }

    /// Whether the last listing named our `order_id` a cancel the venue is
    /// carrying out.
    pub(crate) fn cancel_pending(&self, account: &str, order_id: &str) -> bool {
        self.with(account, |h| h.cancel_pending.contains(order_id))
    }

    /// Seat our listed groups, answering whether they moved.
    pub(crate) fn set_groups(
        &self,
        account: &str,
        groups: BTreeMap<String, OrderSnapshot>,
    ) -> bool {
        let mut held = self.0.write().expect("venue-held lock");
        let slot = held.entry(account.to_string()).or_default();
        let changed = slot.groups != groups;
        slot.groups = groups;
        changed
    }

    /// Our `order_id` as the last listing named it with its group's members;
    /// `None` when it named none.
    pub(crate) fn group(&self, account: &str, order_id: &str) -> Option<OrderSnapshot> {
        self.with(account, |h| h.groups.get(order_id).cloned())
    }

    /// Seat a pass's position listing at `at` and clear any pause, answering
    /// whether one cleared — what the driver announces on.
    pub(crate) fn seat(
        &self,
        account: &str,
        positions: Vec<InstrumentPosition>,
        at: jiff::Timestamp,
    ) -> bool {
        let mut held = self.0.write().expect("venue-held lock");
        let slot = held.entry(account.to_string()).or_default();
        let net = |id: &str| {
            (positions.iter())
                .find(|p| p.instrument_id == id)
                .map_or(Decimal::ZERO, |p| p.side_quantity)
        };
        let mut ended = Vec::new();
        // A flat pass is one answer; the second in a row, or a reversal
        // after it, is the position's end. Listed as held again, it was not.
        for (id, (then, short)) in std::mem::take(&mut slot.flat) {
            let now = net(&id);
            if now.is_zero() || now.is_sign_negative() != short {
                ended.push((id, then));
            }
        }
        let before: Vec<(String, jiff::Timestamp, bool)> = (slot.seated.iter())
            .flat_map(|(listed, then)| {
                (listed.iter())
                    .filter(|p| !p.side_quantity.is_zero())
                    .map(|p| {
                        (
                            p.instrument_id.clone(),
                            *then,
                            p.side_quantity.is_sign_negative(),
                        )
                    })
            })
            .collect();
        for (id, then, short) in before {
            let after = net(&id);
            if after.is_zero() {
                slot.flat.insert(id, (then, short));
            } else if after.is_sign_negative() != short {
                ended.push((id, then));
            }
        }
        for (id, then) in ended {
            let at = slot.ended.entry(listed_id(&id)).or_insert(then);
            *at = (*at).max(then);
        }
        slot.seated = Some((positions, at));
        slot.seated_pass = slot.begun;
        slot.paused_until.take().is_some()
    }

    /// A pass begun: the next [`Self::seat`] is its listing.
    pub(crate) fn begin(&self, account: &str) {
        let mut held = self.0.write().expect("venue-held lock");
        held.entry(account.to_string()).or_default().begun += 1;
    }

    /// How many passes have begun.
    pub(crate) fn begun(&self, account: &str) -> u64 {
        self.with(account, |h| h.begun)
    }

    /// Whether a pass begun after the first `begun` seated its listing.
    pub(crate) fn seated_after(&self, account: &str, begun: u64) -> bool {
        self.with(account, |h| h.seated_pass > begun)
    }

    /// The last pass that listed `symbol` held on `account` before a pass
    /// listed it reversed, or two listed it flat: the position it listed
    /// ended after it.
    pub(crate) fn ended_after(&self, account: &str, symbol: &str) -> Option<jiff::Timestamp> {
        self.with(account, |h| h.ended.get(symbol).copied())
    }

    /// A pass whose every read answered closes the outage, answering whether
    /// one was open.
    pub(crate) fn recovered(&self, account: &str) -> bool {
        let mut held = self.0.write().expect("venue-held lock");
        held.get_mut(account)
            .is_some_and(|slot| slot.failed.take().is_some())
    }

    /// Seat a failed read at `at`, the outage keeping its start and taking
    /// `why`, answering whether that opened an outage or changed its words —
    /// what the driver announces on.
    pub(crate) fn fail(&self, account: &str, at: jiff::Timestamp, why: String) -> bool {
        let mut held = self.0.write().expect("venue-held lock");
        let slot = held.entry(account.to_string()).or_default();
        let since = slot.failed.as_ref().map_or(at, |(since, _)| *since);
        let news = slot.failed.as_ref().is_none_or(|(_, was)| *was != why);
        slot.failed = Some((since, why));
        news
    }

    /// Seat a rate limit's hold, answering whether it is a new one.
    pub(crate) fn pause(&self, account: &str, until: jiff::Timestamp) -> bool {
        let mut held = self.0.write().expect("venue-held lock");
        let slot = held.entry(account.to_string()).or_default();
        let fresh = slot.paused_until.is_none();
        slot.paused_until = slot.paused_until.max(Some(until));
        fresh
    }

    /// The venue's positions as the last good pass read them; `None` before
    /// the first.
    pub(crate) fn seated(&self, account: &str) -> Option<Vec<InstrumentPosition>> {
        self.with(account, |h| h.seated.as_ref().map(|(p, _)| p.clone()))
    }

    /// When the last good pass read the venue.
    pub(crate) fn as_of(&self, account: &str) -> Option<jiff::Timestamp> {
        self.with(account, |h| h.seated.as_ref().map(|(_, at)| *at))
    }

    /// [`Self::seated`] and [`Self::as_of`] off one read.
    fn listed(&self, account: &str) -> Option<(Vec<InstrumentPosition>, jiff::Timestamp)> {
        self.with(account, |h| h.seated.clone())
    }

    pub(crate) fn paused_until(&self, account: &str) -> Option<jiff::Timestamp> {
        self.with(account, |h| h.paused_until)
    }

    /// Since when, and why, this account's venue reads fail.
    pub(crate) fn refresh_failed(&self, account: &str) -> Option<(jiff::Timestamp, String)> {
        self.with(account, |h| h.failed.clone())
    }

    /// The venue's own word that it holds nothing more of `order_id`, ahead of
    /// the next listing.
    pub(crate) fn release(&self, account: &str, order_id: &str) {
        self.0
            .write()
            .expect("venue-held lock")
            .entry(account.to_string())
            .or_default()
            .ours
            .insert(order_id.to_string(), false);
    }

    /// Whether the last listing held our `order_id`; `None` when it did not
    /// name it (none yet, or the order is newer than it).
    pub(crate) fn holds(&self, account: &str, order_id: &str) -> Option<bool> {
        self.with(account, |h| h.ours.get(order_id).copied())
    }

    pub(crate) fn positions(&self, account: &str) -> Vec<VenuePosition> {
        self.with(account, |h| h.positions.clone())
    }

    pub(crate) fn orders(&self, account: &str) -> Vec<OrderSnapshot> {
        self.with(account, |h| h.orders.clone())
    }

    /// `order_id` is ours now, held as it was listed, ahead of the next listing.
    pub(crate) fn adopted(&self, account: &str, order_id: &str) {
        if let Some(held) = self.0.write().expect("venue-held lock").get_mut(account)
            && let Some(at) = held.orders.iter().position(|o| o.order_id == order_id)
        {
            let order = held.orders.remove(at);
            held.ours.insert(order_id.to_string(), true);
            held.groups.insert(order_id.to_string(), order);
        }
    }

    fn with<T: Default>(&self, account: &str, f: impl FnOnce(&Held) -> T) -> T {
        self.0
            .read()
            .expect("venue-held lock")
            .get(account)
            .map(f)
            .unwrap_or_default()
    }
}

/// A venue's instrument id as a symbol is keyed here: its [`Instrument`]'s id
/// where it spells one, else as sent.
pub(crate) fn listed_id(id: &str) -> String {
    Instrument::of_symbol(id).map_or_else(|| id.to_string(), |i| i.id())
}

/// The venue's money and its clock, as the adapter that asked reports them —
/// `taji_brokerage`'s types, so the engine above names no vendor's.
pub use taji_brokerage::{Margin, Money, VenueClock};

/// The venue's money and clock per account, latest reconcile pass — [`VenueHeld`]'s
/// sibling, and a side table for the same reason: no fold over our journal
/// knows what the venue holds in cash or whether its bell has rung.
///
/// Empty for an arm nobody polls (the sim), which is what `null` on the node is.
#[derive(Default)]
pub(crate) struct MoneyTable(RwLock<BTreeMap<String, Funds>>);

/// The venue's positions at the instant the day's fills were polled: what
/// the fold's window must net to.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FillsAnchor {
    pub since: Since,
    pub asked_utc: i64,
    /// Signed net and the venue's average entry price per listed instrument.
    pub nets: BTreeMap<Instrument, (Decimal, Option<Decimal>)>,
}

/// Where an anchored key's window opens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Since {
    /// Every key at this UTC second.
    At(i64),
    /// Each key at its own day's start at `asked_utc`
    /// ([`crate::quotes::day_start`]: an ET midnight, a coin's 16:00 ET of the previous session's date).
    Day,
}

impl FillsAnchor {
    /// The UTC second `key`'s window opens.
    pub(crate) fn since(&self, key: &Instrument) -> i64 {
        match self.since {
            Since::At(at) => at,
            Since::Day => crate::quotes::day_start(
                key.class(),
                jiff::Timestamp::from_second(self.asked_utc).expect("a Timestamp's second"),
            ),
        }
    }
}

#[derive(Default, Clone)]
struct Funds {
    money: Option<Money>,
    margin: Option<Margin>,
    clock: Option<VenueClock>,
    /// The routes an order may name, read once per bind.
    routes: Option<Vec<taji_brokerage::VenueRoute>>,
    /// The day's fee rows, read at most every ten minutes.
    fees: Option<Vec<taji_brokerage::Fee>>,
    /// The day's executions as the venue reports them, read with the fees.
    fills: Option<Vec<taji_brokerage::VenueFill>>,
    anchor: Option<FillsAnchor>,
    /// `None` until the venue first answers its groups; `Some(None)` where
    /// the kernel holds them, in `store`.
    groups: Option<Option<Vec<taji_brokerage::Membership>>>,
    /// The kernel's groups on the account, read at boot.
    store: Option<crate::groups::Store>,
    /// Set by an edit the venue applied: the next pass asks its groups.
    regrouped: bool,
}

impl MoneyTable {
    /// Seat whatever the venue answered this pass, answering whether it MOVED —
    /// which is what the driver announces on.
    ///
    /// `None` is "the venue did not answer", not "there is none": it keeps the
    /// last value, the rule `list_venue_orders` follows for orders.
    pub(crate) fn set(
        &self,
        account: &str,
        money: Option<Money>,
        margin: Option<Margin>,
        clock: Option<VenueClock>,
    ) -> bool {
        let mut funds = self.0.write().expect("money lock");
        let slot = funds.entry(account.to_string()).or_default();
        // `asof_utc` is excluded on purpose: it moves every pass, and a wake per
        // cadence would refold the journal every five seconds to announce that
        // the venue was asked again.
        let moved = money.as_ref().is_some_and(|m| {
            slot.money.as_ref().is_none_or(|held| {
                (
                    &held.cash,
                    &held.equity,
                    &held.buying_power,
                    &held.regt_buying_power,
                ) != (&m.cash, &m.equity, &m.buying_power, &m.regt_buying_power)
            })
        }) || margin.as_ref().is_some_and(|m| {
            slot.margin.as_ref().is_none_or(|held| {
                *held
                    != Margin {
                        asof_utc: held.asof_utc,
                        ..m.clone()
                    }
            })
        }) || clock.as_ref().is_some_and(|c| {
            slot.clock.as_ref().is_none_or(|held| {
                (held.is_open, &held.next_open, &held.next_close)
                    != (c.is_open, &c.next_open, &c.next_close)
            })
        });
        if let Some(money) = money {
            slot.money = Some(money);
        }
        if let Some(margin) = margin {
            slot.margin = Some(margin);
        }
        if let Some(clock) = clock {
            slot.clock = Some(clock);
        }
        moved
    }

    /// Seat the venue's route list, answering whether it moved.
    pub(crate) fn set_routes(
        &self,
        account: &str,
        routes: Option<Vec<taji_brokerage::VenueRoute>>,
    ) -> bool {
        let mut funds = self.0.write().expect("money lock");
        let slot = funds.entry(account.to_string()).or_default();
        let moved = slot.routes != routes;
        slot.routes = routes;
        moved
    }

    /// Seat the venue's fee rows, answering whether they moved.
    pub(crate) fn set_fees(&self, account: &str, fees: Option<Vec<taji_brokerage::Fee>>) -> bool {
        let mut funds = self.0.write().expect("money lock");
        let slot = funds.entry(account.to_string()).or_default();
        let moved = slot.fees != fees;
        slot.fees = fees;
        moved
    }

    /// Seat the venue's fill rows and the positions they net to, answering
    /// whether either moved.
    pub(crate) fn set_fills(
        &self,
        account: &str,
        fills: Option<Vec<taji_brokerage::VenueFill>>,
        anchor: Option<FillsAnchor>,
    ) -> bool {
        let mut funds = self.0.write().expect("money lock");
        let slot = funds.entry(account.to_string()).or_default();
        let moved = slot.fills != fills || slot.anchor != anchor;
        slot.fills = fills;
        slot.anchor = anchor;
        moved
    }

    /// Seat the venue's answer to its groups, answering whether it moved.
    pub(crate) fn set_groups(
        &self,
        account: &str,
        groups: Option<Vec<taji_brokerage::Membership>>,
    ) -> bool {
        let mut funds = self.0.write().expect("money lock");
        let slot = funds.entry(account.to_string()).or_default();
        let moved = slot.groups.as_ref() != Some(&groups);
        slot.groups = Some(groups);
        moved
    }

    /// Keep `account`'s kernel-held groups in `store`.
    pub(crate) fn keep_groups(&self, account: &str, store: crate::groups::Store) {
        let mut funds = self.0.write().expect("money lock");
        funds.entry(account.to_string()).or_default().store = Some(store);
    }

    /// Settle the kernel's groups on `account` to `held` where the kernel
    /// holds them, answering whether a group moved.
    pub(crate) fn settle_groups(&self, account: &str, held: &BTreeMap<String, Decimal>) -> bool {
        let mut funds = self.0.write().expect("money lock");
        match funds.get_mut(account) {
            Some(Funds {
                groups: Some(None),
                store: Some(store),
                ..
            }) => store.settle(held),
            _ => false,
        }
    }

    /// `edit` on `account`'s groups, checked by the kernel's rules over
    /// `listed`, by their holder: the kernel's are applied and written; the
    /// venue's answer the edit for the venue; before the venue's first answer
    /// it is declined.
    pub(crate) fn regroup(
        &self,
        account: &str,
        edit: &taji_brokerage::GroupEdit,
        listed: &[taji_brokerage::execution::InstrumentPosition],
    ) -> Result<crate::groups::Regrouping, crate::groups::GroupRefusal> {
        use crate::groups::GroupRefusal::Declined;
        use crate::groups::Regrouping::{AtVenue, Kept};
        let mut funds = self.0.write().expect("money lock");
        let slot = funds.entry(account.to_string()).or_default();
        match (&slot.groups, &mut slot.store) {
            (None, _) => Err(Declined(format!(
                "the venue has not yet answered the groups on {account}"
            ))),
            (Some(Some(groups)), _) => crate::groups::at_venue(groups, edit, listed).map(AtVenue),
            (Some(None), Some(store)) => {
                store.regroup(edit, &crate::groups::held(listed)).map(Kept)
            }
            (Some(None), None) => Err(Declined(format!("no groups are kept for {account}"))),
        }
    }

    /// Have the next pass ask `account`'s groups of the venue.
    pub(crate) fn regrouped(&self, account: &str) {
        let mut funds = self.0.write().expect("money lock");
        funds.entry(account.to_string()).or_default().regrouped = true;
    }

    /// Whether an edit the venue applied awaits its groups' ask, cleared.
    pub(crate) fn take_regrouped(&self, account: &str) -> bool {
        let mut funds = self.0.write().expect("money lock");
        funds
            .get_mut(account)
            .is_some_and(|f| std::mem::take(&mut f.regrouped))
    }

    pub(crate) fn anchor(&self, account: &str) -> Option<FillsAnchor> {
        let funds = self.0.read().expect("money lock");
        funds.get(account).and_then(|f| f.anchor.clone())
    }

    pub(crate) fn fills(&self, account: &str) -> Vec<taji_brokerage::VenueFill> {
        let funds = self.0.read().expect("money lock");
        funds
            .get(account)
            .and_then(|f| f.fills.clone())
            .unwrap_or_default()
    }

    pub(crate) fn fees(&self, account: &str) -> Option<Vec<taji_brokerage::Fee>> {
        let funds = self.0.read().expect("money lock");
        funds.get(account).and_then(|f| f.fees.clone())
    }

    pub(crate) fn routes(&self, account: &str) -> Option<Vec<taji_brokerage::VenueRoute>> {
        let funds = self.0.read().expect("money lock");
        funds.get(account).and_then(|f| f.routes.clone())
    }

    pub(crate) fn margin(&self, account: &str) -> Option<Margin> {
        let funds = self.0.read().expect("money lock");
        funds.get(account).and_then(|f| f.margin.clone())
    }

    pub(crate) fn get(&self, account: &str) -> (Option<Money>, Option<VenueClock>) {
        let funds = self.0.read().expect("money lock");
        let slot = funds.get(account).cloned().unwrap_or_default();
        (slot.money, slot.clock)
    }
}

/// What one source stands on in one account.
#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct Facts {
    pub positions: Vec<Position>,
    pub working: Vec<Uuid>,
    /// `(claim_key, owner)` of every other owner.
    pub claims: Vec<(String, String)>,
    pub unowned: Vec<Position>,
    /// The mark after the last of the account's rows read: a feed from it
    /// delivers every later fact, none of these again.
    pub through: Mark,
}

/// Whether `row` caps `underlying` on `account`: under `capped_only`, an
/// underlying rule 5 lets it trade.
pub(crate) fn lists(row: &SourceConfig, account: &str, underlying: &str) -> bool {
    position_limit(
        &row.position_limits,
        &position_limit_key(account, underlying),
    )
    .is_some()
}

/// The query interface the root exposes upward.
pub struct ReadModel {
    reads: Arc<dyn JournalReads>,
    halt: Arc<dyn HaltReads>,
    accounts: Vec<String>,
    views: RwLock<BTreeMap<String, AccountView>>,
    /// Held from the journal read to the insert, so a refold that read before
    /// an append cannot land over one that read after it.
    refolding: tokio::sync::Mutex<()>,
    venue_held: Arc<VenueHeld>,
    money: MoneyTable,
    /// Dollars per 1.0 of price per contract, the venue's own symbol detail,
    /// written by the reconcile driver: every future, and an option off an
    /// adjusted root.
    multipliers: RwLock<BTreeMap<String, Decimal>>,
}

impl ReadModel {
    pub(crate) fn new(
        reads: Arc<dyn JournalReads>,
        halt: Arc<dyn HaltReads>,
        accounts: Vec<String>,
        venue_held: Arc<VenueHeld>,
    ) -> Self {
        Self {
            reads,
            halt,
            accounts,
            views: RwLock::new(BTreeMap::new()),
            refolding: tokio::sync::Mutex::new(()),
            venue_held,
            money: MoneyTable::default(),
            multipliers: RwLock::new(BTreeMap::new()),
        }
    }

    pub fn positions(&self, account: &str) -> Vec<Position> {
        self.with(account, |v| v.positions.clone())
            .unwrap_or_default()
    }

    pub fn open_orders(&self, account: &str) -> Vec<Uuid> {
        self.with(account, |v| v.open_orders.clone())
            .unwrap_or_default()
    }

    pub fn order(&self, account: &str, intent_id: Uuid) -> Option<OrderView> {
        self.with(account, |v| v.orders.get(&intent_id).cloned())
            .flatten()
    }

    /// Whether the venue's last listing leaves room for `order`, not terminal,
    /// to work: one ended `Unknown` does only while it is listed or, never
    /// acked, until a listing is read since. Listed with no ref of ours, that
    /// one is among [`VenueHeld::orders`].
    pub(crate) fn may_work(&self, account: &str, order: &OrderView) -> bool {
        order.lifecycle.state != OrderState::Unknown
            || self.lists(account, order)
            || (order.lifecycle.order_id().is_none()
                && order.stamps.unknown >= self.venue_held.as_of(account))
    }

    /// Whether the venue's last listing names `order` as one it holds.
    pub(crate) fn lists(&self, account: &str, order: &OrderView) -> bool {
        (order.lifecycle.order_id())
            .is_some_and(|id| self.venue_held.holds(account, id) == Some(true))
    }

    pub fn fill_path(&self, account: &str) -> Option<FillPathSummary> {
        self.with(account, |v| v.fill_path.clone())
    }

    /// Every execution on the account, oldest first. Whole rather than
    /// windowed: a paper day is dozens of rows.
    pub fn fills(&self, account: &str) -> Vec<Fill> {
        self.with(account, |v| v.fills.clone()).unwrap_or_default()
    }

    /// The executions of one order of ours, oldest first.
    pub fn order_fills(&self, account: &str, intent_id: Uuid) -> Vec<Fill> {
        self.with(account, |v| {
            v.fills
                .iter()
                .filter(|f| f.id == intent_id)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
    }

    pub fn account(&self, account: &str) -> Option<AccountView> {
        self.with(account, Clone::clone)
    }

    /// The account's view refolded now, so a reader woken by an append sees
    /// that append rather than racing the refold it also triggered.
    pub async fn refolded(&self, account: &str) -> Option<AccountView> {
        if let Err(e) = self.refresh(account).await {
            log::warn!("read model refold failed for {account}: {e}");
        }
        self.account(account)
    }

    /// What the venue holds on this account that this root did not place — the
    /// reconcile pass's out-of-scope set.
    ///
    /// Empty until the first pass completes, and empty on the sim arm, whose
    /// broker holds only what this root put there.
    pub fn venue_positions(&self, account: &str) -> Vec<Position> {
        self.venue_held
            .positions(account)
            .into_iter()
            .map(|p| Position {
                instrument: p.key,
                qty: p.net,
                basis: p.basis,
                mark: p.mark,
            })
            .collect()
    }

    /// The venue's whole position listing as the last good pass read it;
    /// `None` before the first.
    pub fn venue_listing(&self, account: &str) -> Option<Vec<Position>> {
        self.listing(account).map(|(_, listed)| listed)
    }

    /// [`Self::venue_listing`] and the instant the pass that read it began.
    pub(crate) fn listing(&self, account: &str) -> Option<(jiff::Timestamp, Vec<Position>)> {
        let (listed, at) = self.venue_held.listed(account)?;
        let listed = (listed.into_iter())
            .map(|p| Position {
                instrument: Instrument::of_symbol(&p.instrument_id).unwrap_or(Instrument::Equity {
                    symbol: p.instrument_id,
                }),
                qty: p.side_quantity,
                basis: p.avg_entry_price,
                mark: p.current_price,
            })
            .collect();
        Some((at, listed))
    }

    /// When the last good pass that listed the venue began; `None` before the first.
    pub fn listed_at(&self, account: &str) -> Option<jiff::Timestamp> {
        self.venue_held.as_of(account)
    }

    /// The working orders the venue holds on this account that this root did not
    /// place — the driver's listing, less every id an ack of ours names.
    ///
    /// Empty until the first pass completes, and empty on any arm whose venue
    /// holds only what this root put there.
    pub fn venue_orders(&self, account: &str) -> Vec<VenueOrderRow> {
        self.venue_held
            .orders(account)
            .iter()
            .map(VenueOrderRow::of)
            .collect()
    }

    /// Seat a listing of `account` at `at`, as a pass would: a test's venue
    /// read.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_listing(
        &self,
        account: &str,
        positions: Vec<InstrumentPosition>,
        at: jiff::Timestamp,
    ) {
        self.venue_held.seat(account, positions, at);
    }

    /// Seat `account`'s venue-held `(instrument, net, basis, mark)` rows, as a
    /// pass would: a test's venue read.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_held(
        &self,
        account: &str,
        held: Vec<(Instrument, Decimal, Option<Decimal>, Option<Decimal>)>,
    ) {
        let held = (held.into_iter())
            .map(|(key, net, basis, mark)| VenuePosition {
                key,
                net,
                basis,
                mark,
                unconfirmed: false,
            })
            .collect();
        self.venue_held.set_positions(account, held);
    }

    /// Seat the venue's answer to `account`'s groups, as a pass would: `None`
    /// where the kernel holds them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_groups(&self, account: &str, groups: Option<Vec<taji_brokerage::Membership>>) {
        self.money.set_groups(account, groups);
    }

    /// The venue-held set the reconcile driver WRITES. It is held here so the
    /// driver carries one handle rather than two that must stay the same
    /// allocation.
    pub(crate) fn venue_held(&self) -> &VenueHeld {
        &self.venue_held
    }

    /// The venue's money and clock: the reconcile driver writes it, the
    /// `account` node reads it, and both halves are `None` until the first pass
    /// answers — forever, on an arm with no venue to ask.
    pub(crate) fn money(&self) -> &MoneyTable {
        &self.money
    }

    /// The groups on `account`: `None` until the venue first answers; then
    /// the venue's, or the kernel's where the venue holds none.
    pub fn groups(&self, account: &str) -> Option<Vec<taji_brokerage::Membership>> {
        let funds = self.money.0.read().expect("money lock");
        funds.get(account).and_then(|f| match &f.groups {
            Some(None) => Some((f.store.as_ref()).map_or_else(Vec::new, |s| s.groups.clone())),
            answered => answered.clone().flatten(),
        })
    }

    /// `seat`'s gate on `account` beyond its capital: the cash its own
    /// fills moved (qty × price × multiplier against the buyer, less fees)
    /// plus each of `held` `(instrument, qty, mark)` at its mark; no other
    /// source's fill moves it.
    ///
    /// # Errors
    /// The first fill or held instrument whose multiplier neither the venue
    /// nor the table states: its figure would be a guess.
    pub fn seat(
        &self,
        account: &str,
        seat: &str,
        held: &[(Instrument, Decimal, Decimal)],
    ) -> Result<Decimal, String> {
        let stated = self.multipliers.read().expect("multiplier lock").clone();
        let per_point = |key: &Instrument| {
            multiplier(key, &stated).ok_or_else(|| format!("{} has no stated multiplier", key.id()))
        };
        let ours = taji_brokerage::intent::OrderSource::Seat(seat.to_string());
        let cash = self
            .with(account, |view| {
                let mut cash = Decimal::ZERO;
                for f in view.fills.iter().filter(|f| {
                    view.orders
                        .get(&f.id)
                        .is_some_and(|o| o.intent.source == ours)
                }) {
                    let notional = f.qty * f.price * per_point(&f.instrument)?;
                    let fee = f.fee.unwrap_or(Decimal::ZERO);
                    cash += if f.side == Side::Buy {
                        -notional - fee
                    } else {
                        notional - fee
                    };
                }
                Ok::<_, String>(cash)
            })
            .unwrap_or(Ok(Decimal::ZERO))?;
        let mut marked = Decimal::ZERO;
        for (key, qty, mark) in held {
            marked += qty * mark * per_point(key)?;
        }
        Ok(cash + marked)
    }

    /// Seat a contract's multiplier, answering whether it moved.
    pub(crate) fn set_multiplier(&self, contract: &str, value: Decimal) -> bool {
        let mut values = self.multipliers.write().expect("multiplier lock");
        values.insert(contract.to_string(), value) != Some(value)
    }

    /// Dollars per unit of price on `instrument`: its [`multiplier`].
    pub(crate) fn per_point(&self, instrument: &Instrument) -> Option<Decimal> {
        let stated = self.multipliers.read().expect("multiplier lock");
        multiplier(instrument, &stated)
    }

    /// The contracts the account has ordered, filled or holds, the venue's
    /// rows included, whose multiplier is not yet known: a restart forgets
    /// them, and a fill's seat cannot price without one.
    pub(crate) fn unpriced_contracts(&self, account: &str) -> BTreeSet<String> {
        let values = self.multipliers.read().expect("multiplier lock");
        let held = self.venue_held.positions(account);
        self.with(account, |v| {
            v.orders
                .values()
                .map(|o| &o.intent.kind)
                .filter(|k| {
                    matches!(
                        k.class(),
                        taji_brokerage::InstrumentClass::Future
                            | taji_brokerage::InstrumentClass::FutureOption
                    )
                })
                .map(stadium::projection::underlying_key)
                .filter(|c| !values.contains_key(c))
                .chain(
                    v.positions
                        .iter()
                        .map(|p| &p.instrument)
                        .chain(held.iter().map(|h| &h.key))
                        .chain(v.fills.iter().map(|f| &f.instrument))
                        .filter(|key| multiplier(key, &values).is_none())
                        .map(Instrument::id),
                )
                .collect()
        })
        .unwrap_or_default()
    }

    /// Every position on the account: this root's own, then whatever the venue
    /// holds that it did not place. Sorted by symbol.
    pub fn book(&self, account: &str) -> Vec<BookRow> {
        let Some(view) = self.account(account) else {
            return Vec::new();
        };
        let stated = self.multipliers.read().expect("multiplier lock").clone();
        let listed = self.venue_held.seated(account).unwrap_or_default();
        let listed_at = self
            .venue_held
            .as_of(account)
            .map(jiff::Timestamp::as_second);
        let venue_mark = |key: &Instrument| {
            listed
                .iter()
                .find(|p| canonical_id(&p.instrument_id) == key.id())
                .and_then(|p| p.current_price)
        };
        let dated = |mark: Option<Decimal>| {
            let as_of = mark.and(listed_at);
            (as_of, as_of.map(|_| taji_types::LivenessState::Delayed))
        };
        let mut rows: Vec<BookRow> = view
            .positions
            .iter()
            .map(|p| {
                let mark = venue_mark(&p.instrument);
                let (as_of, liveness) = dated(mark);
                BookRow {
                    instrument: p.instrument.clone(),
                    net: p.qty,
                    basis: p.basis,
                    venue_held: false,
                    unconfirmed: false,
                    mark,
                    desk_id: view
                        .owners
                        .get(&p.instrument)
                        .and_then(|owner| taji_brokerage::desk_of_key(owner))
                        .map(str::to_string),
                    owner: view
                        .owners
                        .get(&p.instrument)
                        .cloned()
                        .or_else(|| opener(&view, &p.instrument)),
                    multiplier: multiplier(&p.instrument, &stated),
                    as_of,
                    liveness,
                }
            })
            .collect();
        for held in self.venue_held.positions(account) {
            // Disjoint by the reconciler's own definition — out-of-scope means
            // our ledger holds nothing in it — but the report is as old as the
            // last pass, so a symbol we opened since would otherwise appear
            // twice.
            if rows.iter().any(|r| r.instrument == held.key) {
                continue;
            }
            let (as_of, liveness) = dated(held.mark);
            rows.push(BookRow {
                instrument: held.key.clone(),
                multiplier: multiplier(&held.key, &stated),
                net: held.net,
                basis: held.basis,
                venue_held: true,
                unconfirmed: held.unconfirmed,
                mark: held.mark,
                // Tied to no intent of ours, so no desk holds it.
                desk_id: None,
                owner: None,
                as_of,
                liveness,
            });
        }
        rows.sort_by_key(BookRow::symbol);
        rows
    }

    /// Halt state, read live from the controller rather than from a fold: a
    /// halt is not a journal projection and a stale answer to "may I trade"
    /// is the wrong kind of wrong.
    pub fn halt(&self, scope: &HaltScope) -> HaltView {
        HaltView {
            global: self.halt.halt_of(&HaltScope::Global),
            blocking: self.halt.blocking(scope),
        }
    }

    /// [`HaltReads::halt_reason`].
    pub(crate) fn halt_reason(&self, scope: &HaltScope) -> Option<String> {
        self.halt.halt_reason(scope)
    }

    /// The breaks a reconcile halt on `source` stands on, or `None` while none
    /// holds it: every confirmed break on its `account` that no other source
    /// owns, so an unattributable one, which halts every seat there, is
    /// named too.
    pub fn break_halt(
        &self,
        source: &taji_brokerage::OrderSource,
        account: Option<&str>,
    ) -> Option<Vec<Uuid>> {
        let skey = stadium::projection::source_key(source);
        self.halt.halt_of(&HaltScope::Source(skey.clone()))?;
        let ids = account.and_then(|account| {
            self.with(account, |v| {
                v.breaks
                    .iter()
                    .filter(|b| {
                        b.confirmed
                            && v.owners
                                .iter()
                                .all(|(k, o)| *o == skey || k.id() != canonical_id(&b.instrument))
                    })
                    .map(|b| b.break_id)
                    .collect()
            })
        });
        Some(ids.unwrap_or_default())
    }

    /// Every open break on the account, by instrument.
    pub fn breaks(&self, account: &str) -> Vec<BreakRow> {
        self.with(account, |v| v.breaks.clone()).unwrap_or_default()
    }

    /// The account's journal rows, oldest first.
    ///
    /// The one query that hands back EVENTS rather than a fold, and it stays
    /// read-only like everything else here. A `SeatDecision` row is a fact
    /// to be cited rather than derived state — the fold's contract for it is a
    /// no-op on every store — so there is nothing for a projection to return.
    pub async fn events(&self, account: &str) -> Result<Vec<Event>, JournalError> {
        self.reads.events(account).await
    }

    /// What `source` stands on in `account`, from one read of its rows:
    /// its own positions and working orders (its held exits' included), and,
    /// only on the underlyings `row` caps there, the other owners' claims and
    /// the positions nobody owns. Under `capped_only` those are all rule 5 lets
    /// it trade; a row without it trades others too, and they are not named.
    pub async fn facts(
        &self,
        account: &str,
        source: &OrderSource,
        row: &SourceConfig,
    ) -> Result<Facts, JournalError> {
        let events = self.reads.events(account).await?;
        let fold = Projections::from_events(&events);
        let key = source_key(source);
        let exit = OrderSource::Exit(Box::new(source.clone()));
        let listed = |underlying: &str| lists(row, account, underlying);
        // A claim key names a contract, not its underlying: the intents that
        // took it on this account say which underlying it is on.
        let claimed_on: BTreeMap<String, String> = events
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::IntentReceived { intent } if intent.account == account => {
                    Some(&intent.kind)
                }
                _ => None,
            })
            .flat_map(|kind| {
                claim_keys(kind)
                    .into_iter()
                    .map(|k| (k, underlying_key(kind)))
            })
            .collect();
        Ok(Facts {
            positions: fold.owned_positions(account, &key),
            working: fold
                .open_orders(account)
                .into_iter()
                .filter(|id| {
                    fold.intent_record(id)
                        .is_some_and(|r| r.source == *source || r.source == exit)
                })
                .collect(),
            claims: fold
                .claims(account)
                .into_iter()
                .filter(|(claim, owner)| {
                    *owner != key && claimed_on.get(claim).is_some_and(|u| listed(u))
                })
                .collect(),
            unowned: fold
                .unowned_positions(account)
                .into_iter()
                .filter(|p| listed(&instrument_underlying_key(&p.instrument)))
                .collect(),
            through: Mark::of(&events, events.len()),
        })
    }

    pub(crate) fn with<T>(&self, account: &str, f: impl FnOnce(&AccountView) -> T) -> Option<T> {
        let views = self.views.read().expect("read model lock");
        views.get(account).map(f)
    }

    /// Every read waits until the guard drops: a test's way to stop a task
    /// inside a step, past its last await.
    #[cfg(test)]
    pub(crate) fn hold(&self) -> std::sync::RwLockWriteGuard<'_, BTreeMap<String, AccountView>> {
        self.views.write().expect("read model lock")
    }

    /// No refold lands until the guard drops: a test's way to read the model
    /// while it still lags the journal.
    #[cfg(test)]
    pub(crate) async fn hold_refolds(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.refolding.lock().await
    }

    /// The fold the risk gate reads, refolded from the SAME journal read the
    /// actor performs at submit — not from the cached `AccountView`, so an
    /// advisory verdict is computed over the same evidence the enforced one is.
    pub(crate) async fn projections(&self, account: &str) -> Result<Projections, JournalError> {
        Ok(Projections::from_events(&self.reads.events(account).await?))
    }

    /// Refold every account. Run on boot, and again whenever an append names an
    /// account this model serves.
    pub(crate) async fn refresh_all(&self) -> Result<(), JournalError> {
        for account in &self.accounts {
            self.refresh(account).await?;
        }
        Ok(())
    }

    async fn refresh(&self, account: &str) -> Result<(), JournalError> {
        let _order = self.refolding.lock().await;
        let events = self.reads.events(account).await?;
        let multipliers = self.multipliers.read().expect("multiplier lock").clone();
        let view = fold(
            &events,
            &self.money().fills(account),
            self.money().anchor(account).as_ref(),
            account,
            &multipliers,
        );
        self.views
            .write()
            .expect("read model lock")
            .insert(account.to_string(), view);
        Ok(())
    }

    /// `account`'s position steps folded over `outside` anchored at
    /// `anchor`, apart from the book: nothing is seated.
    pub(crate) async fn steps_over(
        &self,
        account: &str,
        outside: &[taji_brokerage::VenueFill],
        anchor: &FillsAnchor,
    ) -> Result<Vec<Step>, JournalError> {
        let events = self.reads.events(account).await?;
        let multipliers = self.multipliers.read().expect("multiplier lock").clone();
        Ok(fold(&events, outside, Some(anchor), account, &multipliers).steps)
    }

    /// The append-notification loop. Refolds only the accounts an append named,
    /// and refolds everything on a lag (a dropped notification costs a refresh,
    /// never truth).
    pub(crate) async fn run(self: Arc<Self>, mut rx: broadcast::Receiver<JournalAppend>) {
        loop {
            match rx.recv().await {
                Ok(append) => {
                    for account in append.accounts {
                        if self.accounts.iter().any(|a| a == &account)
                            && let Err(e) = self.refresh(&account).await
                        {
                            log::warn!("read model refold failed for {account}: {e}");
                        }
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    if let Err(e) = self.refresh_all().await {
                        log::warn!("read model refold failed after lag: {e}");
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    }
}

/// What the OPEN position cost per instrument, and what each execution REALIZED
/// against the average it met — one walk of the account's `LegFilled` rows in
/// journal order, merged by time with the venue's `outside` fills (a fill
/// before an event of the same second), because the second answer is only
/// knowable at the moment the first is about to move.
///
/// The average is the open position's moving average: a fill in the
/// position's own direction weights into the average, one that reduces it
/// leaves the average alone, one that closes it exactly leaves the key ABSENT
/// rather than zero, and one that flips through zero re-opens the residual at
/// its own price.
///
/// Summing every leg's `filled_qty` and `cost` instead would answer a different
/// question — what the instrument has ever traded at on this account, closed
/// round trips included — and multiplying that by the open quantity is wrong
/// money, not a wrong label.
///
/// Realized is `(price − avg) × closed` for a fill that reduces a long and its
/// negation for one that reduces a short, times the contract's [`multiplier`];
/// a flip through zero realizes the closing part alone and opens the residual
/// at the fill's own price. Every write to the open lot is also a [`Step`].
///
/// The venue's fills reach back only to the anchor's window, so every key
/// with an outside fill is anchored: at its window's open
/// ([`FillsAnchor::since`]) the fold seeds the lot the venue held then,
/// `U = net − q_mid − Σ window fills`, so the fold never holds a quantity the
/// venue did not. An outside fill before its key's window is not folded: the
/// seed holds it.
///
/// That lot's basis is the venue's average when nothing was added since
/// its midnight, else unknown (`None`): closing against it books no number and
/// lands the execution in the unpriced set, adding to it keeps it unknown.
///
/// The venue cannot be short crypto and takes a buy's fee in the asset, so a
/// crypto key never goes short: a sell past the held long closes the long and
/// the excess is fee dust, booking nothing; a negative `U` eats the midnight
/// lot first, then the window's following buys, booking nothing. A journal buy
/// whose fee in kind is stated, or measured by an adoption (`measured`,
/// [`stadium::discrepancy::in_kind_fees`]), executes the units it credited at
/// the price per unit credited ([`credited`]), here and in the window's sum.
///
/// An adoption naming a sighted break sets the key to the sighting's `actual`
/// rather than adding its delta, because that delta was measured against a
/// ledger that never saw the outside fill the walk has already folded. Only
/// kinds whose `actual` is the venue's signed net on the leg qualify
/// (`SignFlipped`, `PositionMissing`, `QuantityShort`, `QuantityExcess`,
/// `CryptoFee`, `UnconfirmedQuantity`, `UnspelledLeg`); an `OrderMissing`
/// break's `actual` is a zero placeholder and keeps the delta rule. A
/// `VenueAdopted` resets the lot's basis to its `venue_avg`, unknown where that
/// is `None`; a `Split` scales it by `ratio_from / ratio_to` and writes no step,
/// so the trade it is in carries on. On an anchored key, an adoption after its
/// window opens changes nothing: the anchor already made the fold the venue's.
#[allow(clippy::type_complexity)] // three maps and the steps, destructured at the one call
fn avg_cost_fold(
    events: &[Event],
    outside: &[taji_brokerage::VenueFill],
    anchor: Option<&FillsAnchor>,
    account: &str,
    intents: &BTreeMap<Uuid, OrderIntent>,
    multipliers: &BTreeMap<String, Decimal>,
    measured: &BTreeMap<String, Decimal>,
) -> (
    BTreeMap<Instrument, Option<Decimal>>,
    BTreeMap<String, Decimal>,
    BTreeSet<String>,
    Vec<Step>,
) {
    let mut lots = Lots::default();
    let signed = |side: Side, mag: Decimal| match side {
        // The positions fold's own sign convention: Buy adds, Sell subtracts.
        Side::Buy => mag,
        Side::Sell => -mag,
    };
    let fee = |stated: &Option<Decimal>, execution_id: &String| {
        stated.or_else(|| measured.get(execution_id).copied())
    };

    let since = |key: &Instrument| anchor.map_or(i64::MIN, |anchor| anchor.since(key));
    let outside: Vec<&taji_brokerage::VenueFill> = (outside.iter())
        .filter(|fill| fill.at >= since(&fill.instrument))
        .collect();
    let anchored: BTreeSet<&Instrument> = match anchor {
        Some(_) => outside.iter().map(|fill| &fill.instrument).collect(),
        None => BTreeSet::new(),
    };
    // Every anchored key's window fills, signed: the venue's own and ours
    // between its midnight and the poll.
    let mut window: BTreeMap<Instrument, Vec<Decimal>> = BTreeMap::new();
    if let Some(anchor) = anchor {
        for fill in &outside {
            window
                .entry(fill.instrument.clone())
                .or_default()
                .push(signed(fill.side, fill.qty.abs()));
        }
        for event in events {
            let ts = event.ts.as_second();
            if event.stream_id != account || ts > anchor.asked_utc {
                continue;
            }
            if let EventKind::LegFilled {
                intent_id,
                instrument_id,
                side,
                price,
                quantity,
                fee_in_kind,
                execution_id,
                ..
            } = &event.kind
                && let Some(key) =
                    leg_instrument(intents.get(intent_id).map(|i| &i.kind), instrument_id)
                && anchored.contains(&key)
                && ts >= anchor.since(&key)
            {
                let (mag, _) = credited(
                    *side,
                    *price,
                    quantity.abs(),
                    fee(fee_in_kind, execution_id),
                );
                window.entry(key).or_default().push(signed(*side, mag));
            }
        }
    }
    let seed = |lots: &mut Lots, key: &Instrument| {
        let Some(anchor) = anchor else {
            return;
        };
        let step = |before: Decimal, after: Decimal| Step {
            instrument: key.clone(),
            at: anchor.since(key),
            execution_id: None,
            price: None,
            before,
            after,
            closed: Decimal::ZERO,
            basis: None,
            multiplier: None,
        };
        let fills = window.get(key).map(Vec::as_slice).unwrap_or_default();
        let (q_mid, held_avg) = lots.open.get(key).copied().unwrap_or((Decimal::ZERO, None));
        let listed = anchor.nets.get(key);
        let (net, venue_avg) = listed.copied().unwrap_or((Decimal::ZERO, None));
        let u = net - q_mid - fills.iter().sum::<Decimal>();
        if u.is_zero() {
            return;
        }
        if matches!(key, Instrument::Crypto { .. }) && u.is_sign_negative() {
            let taken = (-u).min(q_mid.max(Decimal::ZERO));
            let left = q_mid - taken;
            if left.is_zero() {
                lots.open.remove(key);
            } else {
                lots.open.insert(key.clone(), (left, held_avg));
            }
            lots.steps.push(step(q_mid, left));
            let rest = -u - taken;
            if !rest.is_zero() {
                lots.dust.insert(key.clone(), rest);
            }
            return;
        }
        let added = fills.iter().any(|q| {
            !q.is_zero() && !net.is_zero() && q.is_sign_positive() == net.is_sign_positive()
        });
        let basis = if listed.is_some() && !added {
            venue_avg
        } else {
            None
        };
        let qty = q_mid + u;
        if qty.is_zero() {
            lots.open.remove(key);
        } else {
            lots.open.insert(key.clone(), (qty, basis));
        }
        lots.steps.push(step(q_mid, qty));
    };
    // The anchored keys whose window the walk has not reached.
    let mut unseeded: Vec<&Instrument> = anchored.iter().copied().collect();

    // Each break's latest sighted venue net, where its kind states one.
    let mut sighted: BTreeMap<Uuid, Decimal> = BTreeMap::new();
    let mut outside = outside;
    outside.sort_by_key(|fill| fill.at);
    let mut outside = outside.into_iter().peekable();
    for event in events {
        unseeded.retain(|key| {
            let opened = since(key) <= event.ts.as_second();
            if opened {
                seed(&mut lots, key);
            }
            !opened
        });
        while let Some(fill) = outside.next_if(|fill| fill.at <= event.ts.as_second()) {
            lots.execute(
                &fill.instrument,
                fill.side,
                fill.price,
                fill.qty.abs(),
                &fill.execution_id,
                fill.at,
                multipliers,
            );
        }
        if event.stream_id != account {
            continue;
        }
        match &event.kind {
            EventKind::DiscrepancyOpened { discrepancy, .. }
            | EventKind::DiscrepancySighted { discrepancy, .. } => {
                match discrepancy.kind {
                    DiscrepancyKind::SignFlipped
                    | DiscrepancyKind::PositionMissing
                    | DiscrepancyKind::QuantityShort
                    | DiscrepancyKind::QuantityExcess
                    | DiscrepancyKind::CryptoFee
                    | DiscrepancyKind::UnconfirmedQuantity
                    | DiscrepancyKind::UnspelledLeg => {
                        sighted.insert(discrepancy.break_id, discrepancy.actual)
                    }
                    DiscrepancyKind::OrderMissing => sighted.remove(&discrepancy.break_id),
                };
                continue;
            }
            EventKind::PositionAdjusted {
                adjustment_id,
                body,
                ..
            } => {
                let actual = adjustment_id
                    .strip_prefix("adopt:")
                    .or_else(|| adjustment_id.strip_prefix("operator:"))
                    .and_then(|id| id.parse::<Uuid>().ok())
                    .and_then(|id| sighted.get(&id).copied());
                let held = |key: &Instrument| lots.open.get(key).copied().unwrap_or_default();
                let next = match (body, actual) {
                    (AdjustmentBody::LegOffset { instrument, .. }, _)
                    | (AdjustmentBody::VenueAdopted { instrument, .. }, _)
                    | (AdjustmentBody::Split { instrument, .. }, _)
                        if anchored.contains(instrument) && !unseeded.contains(&instrument) =>
                    {
                        None
                    }
                    (
                        AdjustmentBody::Split {
                            instrument,
                            quantity_delta,
                            ratio_from,
                            ratio_to,
                            ..
                        },
                        actual,
                    ) => {
                        let (qty, avg) = held(instrument);
                        let scaled = avg.map(|avg| avg * ratio_from / ratio_to);
                        Some((
                            instrument,
                            (actual.unwrap_or(qty + quantity_delta), scaled),
                            false,
                        ))
                    }
                    (
                        AdjustmentBody::VenueAdopted {
                            instrument,
                            venue_avg,
                            ..
                        },
                        Some(actual),
                    ) => Some((instrument, (actual, *venue_avg), true)),
                    (
                        AdjustmentBody::VenueAdopted {
                            instrument,
                            quantity_delta,
                            venue_avg,
                            ..
                        },
                        None,
                    ) => Some((
                        instrument,
                        (held(instrument).0 + quantity_delta, *venue_avg),
                        true,
                    )),
                    (AdjustmentBody::LegOffset { instrument, .. }, Some(actual)) => {
                        Some((instrument, (actual, held(instrument).1), true))
                    }
                    _ => None,
                };
                if let Some((key, (qty, avg), step)) = next {
                    if step {
                        lots.steps.push(Step {
                            instrument: key.clone(),
                            at: event.ts.as_second(),
                            execution_id: None,
                            price: None,
                            before: held(key).0,
                            after: qty,
                            closed: Decimal::ZERO,
                            basis: None,
                            multiplier: None,
                        });
                    }
                    if qty.is_zero() {
                        lots.open.remove(key);
                    } else {
                        lots.open.insert(key.clone(), (qty, avg));
                    }
                }
                continue;
            }
            _ => {}
        }
        let EventKind::LegFilled {
            intent_id,
            instrument_id,
            side,
            price,
            quantity,
            fee_in_kind,
            execution_id,
            ..
        } = &event.kind
        else {
            continue;
        };
        let Some(key) = leg_instrument(intents.get(intent_id).map(|i| &i.kind), instrument_id)
        else {
            continue;
        };
        let (mag, price) = credited(
            *side,
            *price,
            quantity.abs(),
            fee(fee_in_kind, execution_id),
        );
        lots.execute(
            &key,
            *side,
            price,
            mag,
            execution_id,
            event.ts.as_second(),
            multipliers,
        );
    }
    for key in unseeded {
        seed(&mut lots, key);
    }
    for fill in outside {
        lots.execute(
            &fill.instrument,
            fill.side,
            fill.price,
            fill.qty.abs(),
            &fill.execution_id,
            fill.at,
            multipliers,
        );
    }
    let basis = lots
        .open
        .into_iter()
        .filter(|(_, (qty, _))| !qty.is_zero())
        .map(|(key, (_, avg))| (key, avg))
        .collect();
    (basis, lots.realized, lots.unpriced, lots.steps)
}

/// What a fill credited and its price per unit credited: a buy's in-kind fee comes off the quantity and stays in the cost.
fn credited(
    side: Side,
    price: Decimal,
    quantity: Decimal,
    fee_in_kind: Option<Decimal>,
) -> (Decimal, Decimal) {
    match fee_in_kind {
        Some(fee) if side == Side::Buy => {
            let net = quantity - fee;
            if net > Decimal::ZERO {
                (net, price * quantity / net)
            } else {
                (Decimal::ZERO, price)
            }
        }
        _ => (quantity, price),
    }
}

/// The fold. Three harvested folds over one event slice, plus the per-intent
/// grouping the order-state query needs.
fn fold(
    events: &[Event],
    outside: &[taji_brokerage::VenueFill],
    anchor: Option<&FillsAnchor>,
    account: &str,
    multipliers: &BTreeMap<String, Decimal>,
) -> AccountView {
    let journaled = events;
    let events = &stadium::event::corrected(journaled);
    let projections = Projections::from_events(events);
    let measured = stadium::discrepancy::in_kind_fees(events, account).measured;
    let fill_path = FillPathSummary::from_events(events, account);

    let mut intents: BTreeMap<Uuid, OrderIntent> = BTreeMap::new();
    // When each intent was received and the venue answered it: this walk is
    // where each event's own stamp is in hand.
    let mut received: BTreeMap<Uuid, i64> = BTreeMap::new();
    let mut stamps: BTreeMap<Uuid, Stamps> = BTreeMap::new();
    let mut by_intent: BTreeMap<Uuid, Vec<EventKind>> = BTreeMap::new();
    // The same rows as journaled: the lifecycle applies each correction itself,
    // which tells a bust from a price correction.
    let mut rows_of: BTreeMap<Uuid, Vec<EventKind>> = BTreeMap::new();
    // Each of `by_intent`'s events' own stamp, index for index.
    let mut ats: BTreeMap<Uuid, Vec<i64>> = BTreeMap::new();
    let mut venue_order_ids: BTreeMap<String, Uuid> = BTreeMap::new();
    for (event, row) in events.iter().zip(journaled) {
        if event.stream_id != account {
            continue;
        }
        if let EventKind::IntentReceived { intent } = &event.kind {
            intents.insert(intent.intent_id, intent.clone());
            received.insert(intent.intent_id, event.ts.as_second());
        }
        match &event.kind {
            EventKind::OrderAcked {
                intent_id,
                order_id,
                ..
            } => {
                venue_order_ids.insert(order_id.clone(), *intent_id);
            }
            // A replace mints a NEW venue id under the same intent; the retired
            // one stays in the set because the venue may still list it.
            EventKind::OrderReplaced {
                intent_id,
                old_order_id,
                new_order_id,
                ..
            } => {
                venue_order_ids.insert(old_order_id.clone(), *intent_id);
                venue_order_ids.insert(new_order_id.clone(), *intent_id);
            }
            _ => {}
        }
        let at = event.ts.as_second();
        if let Some(id) = intent_id_of(&event.kind) {
            by_intent.entry(id).or_default().push(event.kind.clone());
            rows_of.entry(id).or_default().push(row.kind.clone());
            ats.entry(id).or_default().push(at);
        }
        match &event.kind {
            EventKind::OrderAcked { intent_id, .. } => {
                stamps
                    .entry(*intent_id)
                    .or_default()
                    .acked
                    .get_or_insert(at);
            }
            EventKind::OrderReplaced { intent_id, .. } => {
                stamps.entry(*intent_id).or_default().replaced.push(at)
            }
            EventKind::OrderTerminated {
                intent_id,
                state: TerminalState::Unknown,
                ..
            } => stamps.entry(*intent_id).or_default().unknown = Some(event.ts),
            _ => {}
        }
    }

    let mut fills = fills(events, account, &intents);
    // The venue's report of an order of ours is the journal's fill again.
    let outside: Vec<taji_brokerage::VenueFill> = outside
        .iter()
        .filter(|fill| {
            !venue_order_ids.contains_key(&fill.order_id)
                && !fills
                    .iter()
                    .any(|ours| ours.order_id.as_ref() == Some(&fill.order_id))
        })
        .cloned()
        .collect();
    let (basis, realized, unpriced, steps) = avg_cost_fold(
        events,
        &outside,
        anchor,
        account,
        &intents,
        multipliers,
        &measured,
    );
    for fill in &mut fills {
        fill.fee_in_kind = fill.fee_in_kind.or_else(|| {
            fill.execution_id
                .as_ref()
                .and_then(|x| measured.get(x).copied())
        });
        fill.realized = fill
            .execution_id
            .as_ref()
            .and_then(|x| realized.get(x))
            .map(|booked| booked.normalize());
    }
    let orders = intents
        .into_iter()
        .map(|(id, intent)| {
            let kinds = by_intent.remove(&id).unwrap_or_default();
            let entry = entry_fills(&rows_of.remove(&id).unwrap_or_default());
            let lifecycle =
                // One POST, one quantity: a group's qty is its entry's (an OCO's its
                // exits'), counted once; the venue-minted legs carry no intent.
                OrderLifecycle::fold(
                    intent.kind.qty(),
                    &leg_ratios(&intent.kind, &entry),
                    &entry,
                    !intent.kind.tranches().is_empty(),
                );
            let (limit_now, stop_now, tp_now, sl_now) = replaced_prices(&kinds);
            let desk_id = intent.source.desk_id().map(str::to_string);
            let why = kinds.iter().find_map(|k| match k {
                EventKind::OrderTerminated { why, .. } => why.clone(),
                _ => None,
            });
            // The event that installed the terminal claim: the first of its
            // state on a venue id no replace had retired, or the gate's refusal.
            let installed = lifecycle
                .terminal_claim
                .filter(|_| lifecycle.is_terminal())
                .and_then(|claim| {
                    let mut retired = BTreeSet::new();
                    kinds.iter().position(|k| {
                        retired.extend(stadium::event::retired(k));
                        match k {
                            EventKind::OrderTerminated {
                                order_id, state, ..
                            } => *state == claim && !retired.contains(order_id.as_str()),
                            EventKind::IntentRejected { .. } => claim == TerminalState::Rejected,
                            _ => false,
                        }
                    })
                });
            let terminal = installed.and_then(|i| match &kinds[i] {
                EventKind::OrderTerminated {
                    state,
                    terminal_source,
                    ..
                } => Some((*state, *terminal_source)),
                _ => None,
            });
            let adopted = (kinds.iter()).any(|k| matches!(k, EventKind::OrderAdopted { .. }));
            let mut dated = stamps.remove(&id).unwrap_or_default();
            dated.ended = installed.and_then(|i| ats.get(&id)?.get(i).copied());
            (
                id,
                OrderView {
                    intent,
                    // Every id in `intents` came from an `IntentReceived`, so
                    // the stamp is there.
                    at_utc: received.get(&id).copied().unwrap_or_default(),
                    lifecycle,
                    limit_now,
                    stop_now,
                    tp_now,
                    sl_now,
                    desk_id,
                    why,
                    terminal,
                    stamps: dated,
                    adopted,
                },
            )
        })
        .collect();

    let mut positions = projections.positions(account);
    for p in &mut positions {
        p.basis = basis.get(&p.instrument).copied().flatten();
    }
    let owners = positions
        .iter()
        .filter_map(|p| {
            projections
                .owner_of_instrument(account, &p.instrument)
                .map(|owner| (p.instrument.clone(), owner.to_string()))
        })
        .collect();

    AccountView {
        positions,
        open_orders: projections.open_orders(account),
        fill_path,
        fills,
        orders,
        owners,
        venue_order_ids,
        breaks: breaks(events, account),
        adjustments: adjustments(events, account),
        realized,
        unpriced,
        steps,
        outside,
    }
}

fn adjustments(events: &[Event], account: &str) -> Vec<Adjustment> {
    let mut sighted: BTreeMap<Uuid, &Discrepancy> = BTreeMap::new();
    let mut out = Vec::new();
    for event in events.iter().filter(|e| e.stream_id == account) {
        match &event.kind {
            // A break opens with `DiscrepancyOpened`; a changed re-sighting supersedes it.
            EventKind::DiscrepancyOpened { discrepancy, .. }
            | EventKind::DiscrepancySighted { discrepancy, .. } => {
                sighted.insert(discrepancy.break_id, discrepancy);
            }
            EventKind::PositionAdjusted {
                adjustment_id,
                body:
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
                    },
                ..
            } => {
                let Some(d) = adjustment_id
                    .strip_prefix("adopt:")
                    .or_else(|| adjustment_id.strip_prefix("operator:"))
                    .and_then(|id| id.parse::<Uuid>().ok())
                    .and_then(|id| sighted.get(&id))
                else {
                    continue;
                };
                out.push(Adjustment {
                    adjustment_id: adjustment_id.clone(),
                    break_id: d.break_id,
                    instrument: instrument.clone(),
                    quantity_delta: *quantity_delta,
                    kind: d.kind,
                    expected: d.expected,
                    actual: d.actual,
                    owner: d.owner.clone(),
                    ts: event.ts,
                });
            }
            _ => {}
        }
    }
    out
}

fn breaks(events: &[Event], account: &str) -> Vec<BreakRow> {
    match stadium::discrepancy::open_breaks(events) {
        Ok(open) => open
            .into_values()
            .map(|b| BreakRow {
                break_id: b.current.break_id,
                instrument: b.current.instrument,
                kind: b.current.kind.into(),
                expected: b.current.expected.to_string(),
                actual: b.current.actual.to_string(),
                opened_at: b.opened_at,
                confirmed: b.confirmed.is_some(),
                sightings: b.sightings,
            })
            .collect(),
        Err(e) => {
            log::warn!("{account}: the breaks do not fold: {e}");
            Vec::new()
        }
    }
}

/// Every `LegFilled` on the account's stream as a [`Fill`], in journal order,
/// keyed under its owning intent's kind as a position keys; one whose id no
/// instrument spells is left out, as the positions fold leaves it.
fn fills(events: &[Event], account: &str, intents: &BTreeMap<Uuid, OrderIntent>) -> Vec<Fill> {
    events
        .iter()
        .filter(|event| event.stream_id == account)
        .filter_map(|event| {
            let EventKind::LegFilled { intent_id, .. } = &event.kind else {
                return None;
            };
            fill_of(intents.get(intent_id).map(|i| &i.kind), event)
        })
        .collect()
}

/// The prices the acked replaces left the venue holding, as
/// `(limit_now, stop_now, tp_now, sl_now)`.
///
/// An `OrderReplaced` names the intent, never which of its orders moved: a
/// bracket's legs are addressed through the parent, so the same row shape
/// answers an entry ask and a leg ask. The ASK says which — the walk is in
/// commit order carrying the `leg` and `tranche` of the latest
/// `ReplaceRequested`, and an ack after a leg ask moves that tranche's leg alone.
#[allow(clippy::type_complexity)] // four prices, destructured at the one call
pub(crate) fn replaced_prices(
    kinds: &[EventKind],
) -> (
    Option<Decimal>,
    Option<Decimal>,
    BTreeMap<u32, Decimal>,
    BTreeMap<u32, Decimal>,
) {
    let (mut limit_now, mut stop_now) = (None, None);
    let (mut tp_now, mut sl_now) = (BTreeMap::new(), BTreeMap::new());
    let mut asked: Option<(Leg, u32)> = None;
    for kind in kinds {
        match kind {
            EventKind::ReplaceRequested { leg, tranche, .. } => {
                asked = leg.map(|leg| (leg, tranche.unwrap_or(0)));
            }
            EventKind::OrderReplaced {
                limit_price,
                stop_price,
                ..
            } => match asked {
                None => {
                    limit_now = *limit_price;
                    stop_now = *stop_price;
                }
                Some((Leg::Take, t)) => {
                    if let Some(px) = limit_price {
                        tp_now.insert(t, *px);
                    }
                }
                Some((Leg::Stop, t)) => {
                    if let Some(px) = stop_price {
                        sl_now.insert(t, *px);
                    }
                }
            },
            _ => {}
        }
    }
    (limit_now, stop_now, tp_now, sl_now)
}

/// The intent an event belongs to, if any.
///
/// EXHAUSTIVE on purpose: a new `EventKind` variant breaks this match at compile
/// time, which is the safety net for a read model that must enumerate the
/// vocabulary rather than sample it.
fn intent_id_of(kind: &EventKind) -> Option<Uuid> {
    match kind {
        EventKind::IntentReceived { intent } => Some(intent.intent_id),
        EventKind::OrderAcked { intent_id, .. }
        | EventKind::LegFilled { intent_id, .. }
        | EventKind::OrderTerminated { intent_id, .. }
        | EventKind::IntentRejected { intent_id, .. }
        | EventKind::CancelRequested { intent_id, .. }
        // A replace is the SAME intent re-ordered at the venue, never a new one,
        // so both rows belong to the intent they name.
        | EventKind::ReplaceRequested { intent_id, .. }
        | EventKind::OrderReplaced { intent_id, .. }
        | EventKind::NativeIdLearned { intent_id, .. }
        | EventKind::OrderAdopted { intent_id, .. }
        | EventKind::FillCorrected { intent_id, .. } => Some(*intent_id),
        EventKind::DiscrepancyOpened { .. }
        | EventKind::DiscrepancySighted { .. }
        | EventKind::DiscrepancyConfirmed { .. }
        | EventKind::DiscrepancyOverdue { .. }
        | EventKind::DiscrepancyResolved { .. }
        | EventKind::PolicyDeclared { .. }
        | EventKind::Halted { .. }
        | EventKind::PositionAdjusted { .. }
        | EventKind::SeatDecision { .. }
        | EventKind::AccountMarked { .. }
        | EventKind::OwnershipDeclared { .. }
        | EventKind::ExerciseRequested { .. }
        | EventKind::ExerciseAnswered { .. } => None,
    }
}

/// The rows an order's lifecycle folds: all of them, less a group's exit
/// fills, which would read as the entry over-filling.
fn entry_fills(kinds: &[EventKind]) -> Vec<EventKind> {
    kinds
        .iter()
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
        .collect()
}

/// A spread's declared ratios, each keyed by the id its fills land under (the one
/// [`canonical_id`] spells as the leg's), else the leg's own id; a fill no leg
/// spells stays out, so the fold reads it `UnknownLeg`. Any other order is one
/// instrument at ratio 1, under whatever id the venue fills it.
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

#[cfg(test)]
mod tests {
    use super::*;

    use stadium::event::EventId;
    use taji_brokerage::EquitySession;
    use taji_brokerage::FillSource;
    use taji_brokerage::intent::{self, Instrument, OrderKind, OrderSource, Side, Tif};

    const ACCOUNT: &str = "alpaca_paper_0000";

    /// A bracket whose entry filled read as the filled
    /// parent with no price; the venue holds its working stop, and the row
    /// reads that stop's state and price.
    #[test]
    fn a_filled_bracket_parent_reads_its_working_leg() {
        let leg = |role, order_id: Option<&str>, state: &str, price: Option<i64>| {
            taji_brokerage::execution::LegState {
                instrument_id: "AMD".into(),
                side: Side::Sell,
                executions: Vec::new(),
                role: Some(role),
                order_id: order_id.map(Into::into),
                state: Some(state.into()),
                tranche: None,
                price: price.map(Decimal::from),
                filled: None,
                limit: None,
            }
        };
        let snapshot = OrderSnapshot {
            order_id: "parent".into(),
            native_id: None,
            ref_id: None,
            state: "filled".into(),
            cancelable: true,
            legs: vec![
                leg(
                    taji_brokerage::execution::LegRole::Entry,
                    None,
                    "filled",
                    None,
                ),
                leg(
                    taji_brokerage::execution::LegRole::Take,
                    Some("take"),
                    "canceled",
                    Some(200),
                ),
                leg(
                    taji_brokerage::execution::LegRole::Stop,
                    Some("stop"),
                    "new",
                    Some(90),
                ),
            ],
            asked: None,
            why: None,
        };
        let row = VenueOrderRow::of(&snapshot);
        assert_eq!(row.state, "new");
        assert!(row.cancelable);
        assert_eq!(
            (row.price, row.exec),
            (Some(Decimal::from(90)), Some(Exec::Stp))
        );
        assert_eq!((row.limit, row.stop), (None, Some(Decimal::from(90))));
    }

    /// A stop limit's row keeps both legs beside the folded stop price.
    #[test]
    fn a_stop_limit_row_carries_both_legs() {
        let snapshot = OrderSnapshot {
            order_id: "sl".into(),
            native_id: None,
            ref_id: None,
            state: "new".into(),
            cancelable: true,
            legs: Vec::new(),
            asked: Some(Asked {
                symbol: "AAPL".into(),
                side: Side::Buy,
                qty: Decimal::from(10),
                limit: Some(Decimal::from(100)),
                stop: Some(Decimal::from(99)),
                tif: None,
                group: Vec::new(),
                algo: None,
                volatility: None,
                effect: None,
                legs: Vec::new(),
                net: None,
                fixed: None,
            }),
            why: None,
        };
        let row = VenueOrderRow::of(&snapshot);
        assert_eq!(
            (row.exec, row.price, row.limit, row.stop),
            (
                Some(Exec::Stp),
                Some(Decimal::from(99)),
                Some(Decimal::from(100)),
                Some(Decimal::from(99))
            )
        );
    }

    /// Journal reads that answer nothing: every test here seeds the fold
    /// directly, so the events seam is never travelled.
    struct NoEvents;

    impl JournalReads for NoEvents {
        fn events<'a>(
            &'a self,
            _account: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    struct NoHalt;

    impl HaltReads for NoHalt {
        fn blocking(&self, _scope: &HaltScope) -> Option<(HaltScope, HaltTaxonomy)> {
            None
        }

        fn halt_of(&self, _scope: &HaltScope) -> Option<HaltRecord> {
            None
        }

        fn halt_reason(&self, _scope: &HaltScope) -> Option<String> {
            None
        }
    }

    fn event(kind: EventKind) -> Event {
        let ts = taji_types::clock::now();
        Event {
            id: EventId(0),
            stream_id: ACCOUNT.to_string(),
            ts,
            committed_at: ts,
            kind,
        }
    }

    /// One equity intent plus one fill on it, at `price` for `qty` shares.
    fn filled(symbol: &str, side: Side, qty: i64, price: i64) -> Vec<Event> {
        filled_on(
            Instrument::Equity {
                symbol: symbol.to_string(),
            },
            side,
            Decimal::new(qty, 0),
            Decimal::new(price, 2),
        )
    }

    /// One intent on `instrument` plus one fill on it.
    fn filled_on(instrument: Instrument, side: Side, qty: Decimal, price: Decimal) -> Vec<Event> {
        let intent_id = taji_types::ids::mint("intent");
        let symbol = instrument.id();
        vec![
            event(EventKind::IntentReceived {
                intent: OrderIntent {
                    hedge_ref: None,
                    intent_id,
                    account: ACCOUNT.to_string(),
                    source: OrderSource::Human,
                    ref_price: price,
                    ref_price_asof: taji_types::clock::now(),
                    kind: OrderKind::Order {
                        instrument,
                        side,
                        qty,
                        entry: Some(intent::Exec::Market),
                        exits: vec![],
                        tif: Tif::Day,
                        session: EquitySession::Regular,
                        notional: None,
                        effect: None,
                        constraints: None,
                        chase: None,
                    },
                },
            }),
            event(EventKind::LegFilled {
                intent_id,
                broker: "sim".to_string(),
                order_id: format!("ord-{intent_id}"),
                instrument_id: symbol,
                side,
                price,
                quantity: qty,
                fee: None,
                fee_in_kind: None,
                execution_id: format!("exec-{intent_id}"),
                fill_source: FillSource::BrokerWire,
                role: None,
                tranche: None,
            }),
        ]
    }

    /// A model over `events`, with `venue` standing in for what the last
    /// reconcile pass reported out of scope.
    fn model(events: &[Event], venue: Vec<VenuePosition>) -> ReadModel {
        let venue_held = Arc::new(VenueHeld::default());
        if !venue.is_empty() {
            venue_held.set_positions(ACCOUNT, venue);
        }
        let model = ReadModel::new(
            Arc::new(NoEvents),
            Arc::new(NoHalt),
            vec![ACCOUNT.to_string()],
            venue_held,
        );
        model.views.write().expect("read model lock").insert(
            ACCOUNT.to_string(),
            fold(events, &[], None, ACCOUNT, &BTreeMap::new()),
        );
        model
    }

    /// A journal whose first read takes its snapshot, says so, then waits to
    /// be released: a refold that read before an append and lands after it.
    #[derive(Default)]
    struct Gated {
        journal: std::sync::Mutex<Vec<Event>>,
        taken: std::sync::atomic::AtomicBool,
        reading: tokio::sync::Notify,
        release: tokio::sync::Notify,
    }

    impl JournalReads for Gated {
        fn events<'a>(
            &'a self,
            _account: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>> {
            let snapshot = self.journal.lock().expect("journal").clone();
            Box::pin(async move {
                if !self.taken.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    self.reading.notify_one();
                    self.release.notified().await;
                }
                Ok(snapshot)
            })
        }
    }

    /// A refold that read the journal before a fill must not land over one that
    /// read it after: the model announces the fill once its own refold is in.
    #[tokio::test]
    async fn a_stale_refold_does_not_land_over_a_fresh_one() {
        let reads = Arc::new(Gated::default());
        let model = Arc::new(ReadModel::new(
            reads.clone(),
            Arc::new(NoHalt),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        ));
        let stale = tokio::spawn({
            let model = model.clone();
            async move { model.refresh(ACCOUNT).await }
        });
        reads.reading.notified().await;
        reads
            .journal
            .lock()
            .expect("journal")
            .extend(filled("AMD", Side::Buy, 100, 1000));
        let fresh = tokio::spawn({
            let model = model.clone();
            async move { model.refresh(ACCOUNT).await }
        });
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        reads.release.notify_one();
        stale.await.expect("joined").expect("stale refold");
        fresh.await.expect("joined").expect("fresh refold");
        let book = model.book(ACCOUNT);
        assert_eq!(book.len(), 1, "{book:?}");
        assert_eq!(book[0].net, Decimal::new(100, 0));
    }

    fn equity(symbol: &str) -> Instrument {
        Instrument::Equity {
            symbol: symbol.to_string(),
        }
    }

    fn held(symbol: &str, net: Decimal) -> VenuePosition {
        VenuePosition {
            key: equity(symbol),
            net,
            basis: None,
            mark: None,
            unconfirmed: false,
        }
    }

    /// `filled`'s shape on a dated future: one lot at `price` points.
    fn filled_future(contract: &str, side: Side, price: i64) -> Vec<Event> {
        let mut events = filled(contract, side, 1, price * 100);
        if let EventKind::IntentReceived { intent } = &mut events[0].kind {
            intent.kind = OrderKind::Order {
                instrument: Instrument::of_symbol(contract).unwrap(),
                side,
                qty: Decimal::ONE,
                entry: Some(intent::Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            };
        }
        events
    }

    /// A future realizes points times the contract's point value, and on a
    /// root the instrument table does not list reads none until the venue has
    /// said what a point is worth.
    #[test]
    fn a_futures_round_trip_realizes_dollars() {
        let mut events = filled_future("XYZZ26", Side::Buy, 25000);
        events.extend(filled_future("XYZZ26", Side::Sell, 25002));
        let priced = BTreeMap::from([("XYZZ26".to_string(), Decimal::TWO)]);

        let view = fold(&events, &[], None, ACCOUNT, &priced);
        assert_eq!(view.fills[1].realized, Some(Decimal::from(4)));
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        assert_eq!(view.fills[1].realized, None);
    }

    /// A seat's equity beyond its capital is the cash its own fills moved and
    /// its position marked, both times the contract's multiplier; a human's
    /// fill on the same contract moves none of it.
    #[test]
    fn a_seat_is_its_own_fills_marked() {
        let mut events = filled_future("NQZ26", Side::Buy, 25_000);
        if let EventKind::IntentReceived { intent } = &mut events[0].kind {
            intent.source = OrderSource::Seat("desk/a/one".into());
        }
        events.extend(filled_future("NQZ26", Side::Buy, 24_000));
        let model = model(&events, Vec::new());
        let nq = Instrument::of_symbol("NQZ26").unwrap();
        assert_eq!(
            model.seat(
                ACCOUNT,
                "desk/a/one",
                &[(nq, Decimal::ONE, Decimal::from(25_010))]
            ),
            Ok(Decimal::from(-25_000 * 20 + 25_010 * 20))
        );
        assert_eq!(model.seat(ACCOUNT, "desk/b/two", &[]), Ok(Decimal::ZERO));
    }

    /// A seat's equity is exact: 3 AAPL bought at 33.33 with a 0.01 fee, held
    /// at a mark of 33.37, is 0.11, not the f64 sum's 0.10999999999998522.
    #[test]
    fn a_seat_is_exact_decimal() {
        let mut events = filled_on(
            Instrument::Equity {
                symbol: "AAPL".into(),
            },
            Side::Buy,
            Decimal::from(3),
            Decimal::new(3333, 2),
        );
        if let EventKind::IntentReceived { intent } = &mut events[0].kind {
            intent.source = OrderSource::Seat("desk/a/one".into());
        }
        if let EventKind::LegFilled { fee, .. } = &mut events[1].kind {
            *fee = Some(Decimal::new(1, 2));
        }
        let model = model(&events, Vec::new());
        let aapl = Instrument::Equity {
            symbol: "AAPL".into(),
        };
        assert_eq!(
            model.seat(
                ACCOUNT,
                "desk/a/one",
                &[(aapl, Decimal::from(3), Decimal::new(3337, 2))]
            ),
            Ok(Decimal::new(11, 2))
        );
    }

    /// A seat never guesses a multiplier: a fill or held position on an
    /// option no one states one for is an error naming it, and once the venue
    /// states it the same call is the ×100 figure.
    #[test]
    fn a_seat_on_an_unstated_multiplier_is_an_error() {
        let adjusted = "GM1261218C00050000";
        let mut events = filled_option(adjusted, Side::Sell, 250);
        if let EventKind::IntentReceived { intent } = &mut events[0].kind {
            intent.source = OrderSource::Seat("desk/a/one".into());
        }
        let model = model(&events, Vec::new());
        let option = Instrument::of_symbol(adjusted).unwrap();
        let held = [(option, -Decimal::ONE, Decimal::new(310, 2))];
        assert_eq!(
            model.seat(ACCOUNT, "desk/a/one", &held),
            Err(format!("{adjusted} has no stated multiplier"))
        );
        assert!(model.set_multiplier(adjusted, Decimal::from(100)));
        assert_eq!(
            model.seat(ACCOUNT, "desk/a/one", &held),
            Ok(Decimal::from(250 - 310))
        );
    }

    /// `filled`'s shape on one option contract, `price` in premium cents.
    fn filled_option(contract: &str, side: Side, price: i64) -> Vec<Event> {
        let mut events = filled(contract, side, 1, price);
        if let EventKind::IntentReceived { intent } = &mut events[0].kind {
            intent.kind = OrderKind::Order {
                instrument: Instrument::Option {
                    root: "AAPL".to_string(),
                    expiry: jiff::civil::date(2026, 12, 18),
                    strike: Decimal::new(200, 0),
                    right: taji_brokerage::intent::OptionRight::Call,
                },
                side,
                qty: Decimal::ONE,
                entry: Some(taji_brokerage::intent::Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: taji_brokerage::EquitySession::Regular,
                notional: None,
                effect: Some(taji_brokerage::intent::PositionIntentEffect::Open),
                constraints: None,
                chase: None,
            };
        }
        events
    }

    /// An option's premium is per share: a standard contract realizes ×100 in
    /// either venue's spelling, an adjusted root (`GM1`) books none until the
    /// venue says its multiplier, and a crypto pair ×1.
    #[test]
    fn an_option_round_trip_realizes_the_contract_multiplier() {
        for contract in ["AAPL261218C00200000", "AAPL 261218C200"] {
            let mut events = filled_option(contract, Side::Buy, 250);
            events.extend(filled_option(contract, Side::Sell, 310));
            let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
            assert_eq!(
                view.fills[1].realized,
                Some(Decimal::from(60)),
                "{contract}"
            );
        }

        let adjusted = "GM1261218C00050000";
        let mut events = filled_option(adjusted, Side::Buy, 250);
        events.extend(filled_option(adjusted, Side::Sell, 310));
        assert_eq!(
            fold(&events, &[], None, ACCOUNT, &BTreeMap::new()).fills[1].realized,
            None
        );
        let stated = BTreeMap::from([(adjusted.to_string(), Decimal::new(114, 0))]);
        let view = fold(&events, &[], None, ACCOUNT, &stated);
        assert_eq!(view.fills[1].realized, Some(Decimal::new(684, 1)));

        let mut events = filled("BTC/USD", Side::Buy, 1, 1000);
        events.extend(filled("BTC/USD", Side::Sell, 1, 1100));
        for e in events.iter_mut().step_by(2) {
            if let EventKind::IntentReceived { intent } = &mut e.kind {
                intent.kind = OrderKind::Order {
                    instrument: Instrument::Crypto {
                        pair: "BTC/USD".to_string(),
                    },
                    side: Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(taji_brokerage::intent::Exec::Market),
                    exits: vec![],
                    tif: Tif::Gtc,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                };
            }
        }
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        assert_eq!(view.fills[1].realized, Some(Decimal::from(1)));
    }

    /// A contract the account only filled, its position closed, is still one
    /// whose multiplier a seat needs: a relaunch asks the venue for it, an
    /// adjusted-root option included.
    #[test]
    fn a_closed_fills_contract_is_unpriced_until_stated() {
        let adjusted = "GM1261218C00050000";
        let mut events = filled_option(adjusted, Side::Buy, 250);
        events.extend(filled_option(adjusted, Side::Sell, 310));
        let model = model(&events, Vec::new());
        assert_eq!(
            model.unpriced_contracts(ACCOUNT),
            BTreeSet::from([adjusted.to_string()])
        );
        model.set_multiplier(adjusted, Decimal::from(100));
        assert!(model.unpriced_contracts(ACCOUNT).is_empty());
    }

    /// Every book row's unrealized is in dollars: an option row ×100, an
    /// unlisted future row its point value once seated and `None` before, ours
    /// or the venue's.
    #[test]
    fn a_book_rows_unrealized_applies_the_contract_multiplier() {
        let future = |contract: &str| Instrument::of_symbol(contract).unwrap();
        let venue = vec![
            VenuePosition {
                key: Instrument::of_symbol("AAPL261218C00210000").unwrap(),
                net: Decimal::TWO,
                basis: Some(Decimal::new(250, 2)),
                mark: Some(Decimal::new(310, 2)),
                unconfirmed: false,
            },
            VenuePosition {
                key: future("XYZZ26"),
                net: -Decimal::ONE,
                basis: Some(Decimal::new(25000, 0)),
                mark: Some(Decimal::new(24990, 0)),
                unconfirmed: false,
            },
        ];
        let model = model(&filled_option("AAPL 261218C200", Side::Buy, 250), venue);
        assert_eq!(
            model.unpriced_contracts(ACCOUNT),
            BTreeSet::from(["XYZZ26".to_string()])
        );

        let mut book = model.book(ACCOUNT);
        book[0].mark = Some(Decimal::new(275, 2));
        assert_eq!(
            book[0].symbol(),
            "AAPL261218C00200000",
            "the canonical spelling"
        );
        assert_eq!(book[0].unrealized(), Some(Decimal::new(25, 0)));
        assert_eq!(book[1].unrealized(), Some(Decimal::new(120, 0)));
        assert_eq!(book[2].unrealized(), None, "no multiplier seated");

        model.set_multiplier("XYZZ26", Decimal::TWO);
        assert_eq!(
            model.book(ACCOUNT)[2].unrealized(),
            Some(Decimal::new(20, 0))
        );
    }

    fn row(net: i64, basis: Option<i64>, mark: Option<i64>, multiplier: i64) -> BookRow {
        BookRow {
            instrument: Instrument::of_symbol("ES").expect("ES"),
            net: Decimal::from(net),
            basis: basis.map(|b| Decimal::new(b, 2)),
            venue_held: false,
            unconfirmed: false,
            mark: mark.map(|m| Decimal::new(m, 2)),
            desk_id: None,
            owner: None,
            multiplier: Some(Decimal::from(multiplier)),
            as_of: None,
            liveness: None,
        }
    }

    /// A short gains as price falls: `pct` and `ticks` carry the held side's sign.
    #[test]
    fn a_book_rows_pct_and_ticks_are_signed_by_its_side() {
        let long = row(2, Some(10_000), Some(10_250), 1);
        assert_eq!(long.pct(), Some(Decimal::new(250, 2)));
        assert_eq!(long.ticks(Decimal::new(25, 2)), Some(Decimal::from(10)));
        let short = row(-2, Some(10_000), Some(10_250), 1);
        assert_eq!(short.pct(), Some(Decimal::new(-250, 2)));
        assert_eq!(short.ticks(Decimal::new(25, 2)), Some(Decimal::from(-10)));
        assert_eq!(
            row(1, Some(30_000), Some(30_100), 1).pct(),
            Some(Decimal::new(33, 2)),
            "to cents"
        );
    }

    #[test]
    fn a_book_row_without_a_basis_or_mark_has_no_pct_or_ticks() {
        for unpriced in [
            row(1, None, Some(100), 1),
            row(1, Some(100), None, 1),
            row(1, Some(0), Some(100), 1),
        ] {
            assert_eq!(unpriced.pct(), None, "{unpriced:?}");
        }
        assert_eq!(row(1, None, Some(100), 1).ticks(Decimal::ONE), None);
        assert_eq!(row(1, Some(100), Some(200), 1).ticks(Decimal::ZERO), None);
    }

    /// Dollars per point: the contract's multiplier times the signed net.
    #[test]
    fn a_book_rows_pnl_per_point_is_net_times_multiplier() {
        assert_eq!(
            row(-3, None, None, 50).pnl_per_point(),
            Some(Decimal::from(-150))
        );
        let unknown = BookRow {
            multiplier: None,
            ..row(1, None, None, 1)
        };
        assert_eq!(unknown.pnl_per_point(), None);
    }

    /// Execution books P&L against the average cost it met, and the average
    /// itself does not move: the two are different folds over the same walk.
    #[test]
    fn a_reducing_fill_books_its_realized() {
        let mut events = filled("AMD", Side::Buy, 100, 1000);
        events.extend(filled("AMD", Side::Sell, 40, 1200));
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());

        assert_eq!(view.fills.len(), 2);
        assert_eq!(view.fills[0].realized, None, "an opening fill books none");
        assert_eq!(view.fills[1].realized, Some(Decimal::from(80)));
        assert_eq!(view.positions[0].basis, Some(Decimal::new(1000, 2)));
    }

    /// A flip closes only the lot it met, and a future closes at its point
    /// value: the parts a closing sentence prices from.
    #[test]
    fn a_close_answers_what_it_closed_and_its_multiplier() {
        let mut events = filled("AMD", Side::Buy, 1, 10000);
        events.extend(filled("AMD", Side::Sell, 3, 11000));
        let es = Instrument::of_symbol("ESZ26").unwrap();
        events.extend(filled_on(
            es.clone(),
            Side::Buy,
            Decimal::ONE,
            Decimal::from(7800),
        ));
        events.extend(filled_on(es, Side::Sell, Decimal::ONE, Decimal::from(7790)));
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        let closed = |i: usize| {
            let step = view
                .steps
                .iter()
                .find(|step| step.execution_id == view.fills[i].execution_id)
                .unwrap();
            (step.closed, step.multiplier)
        };

        assert_eq!(
            closed(0),
            (Decimal::ZERO, None),
            "an opening fill closes nothing"
        );
        assert_eq!(closed(1), (Decimal::ONE, Some(Decimal::ONE)));
        assert_eq!(view.fills[1].realized, Some(Decimal::from(10)));
        assert_eq!(closed(3), (Decimal::ONE, Some(Decimal::from(50))));
        assert_eq!(view.fills[3].realized, Some(Decimal::from(-500)));
    }

    fn stamped(mut events: Vec<Event>, ts: jiff::Timestamp) -> Vec<Event> {
        for e in &mut events {
            e.ts = ts;
        }
        events
    }

    fn outside(
        side: Side,
        qty: i64,
        price: i64,
        at: i64,
        execution_id: &str,
    ) -> taji_brokerage::VenueFill {
        outside_on(
            equity("AMD"),
            side,
            Decimal::new(qty, 0),
            Decimal::new(price, 0),
            at,
            execution_id,
        )
    }

    fn outside_on(
        instrument: Instrument,
        side: Side,
        qty: Decimal,
        price: Decimal,
        at: i64,
        execution_id: &str,
    ) -> taji_brokerage::VenueFill {
        taji_brokerage::VenueFill {
            instrument,
            side,
            qty,
            price,
            at,
            order_id: format!("outside-{execution_id}"),
            execution_id: execution_id.to_string(),
        }
    }

    fn anchor(
        since_utc: i64,
        asked_utc: i64,
        nets: &[(Instrument, Decimal, Option<Decimal>)],
    ) -> FillsAnchor {
        FillsAnchor {
            since: Since::At(since_utc),
            asked_utc,
            nets: nets
                .iter()
                .map(|(key, net, avg)| (key.clone(), (*net, *avg)))
                .collect(),
        }
    }

    fn btc() -> Instrument {
        Instrument::Crypto {
            pair: "BTC/USD".to_string(),
        }
    }

    /// The fold over outside fills alone: basis per key, realized, unpriced.
    #[allow(clippy::type_complexity)] // the fold's tuple, minus its steps
    fn outside_fold(
        fills: &[taji_brokerage::VenueFill],
        anchor: &FillsAnchor,
    ) -> (
        BTreeMap<Instrument, Option<Decimal>>,
        BTreeMap<String, Decimal>,
        BTreeSet<String>,
    ) {
        let (basis, realized, unpriced, _) = avg_cost_fold(
            &[],
            fills,
            Some(anchor),
            ACCOUNT,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        (basis, realized, unpriced)
    }

    fn steps_of(
        events: &[Event],
        fills: &[taji_brokerage::VenueFill],
        anchor: Option<&FillsAnchor>,
    ) -> Vec<Step> {
        avg_cost_fold(
            events,
            fills,
            anchor,
            ACCOUNT,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &stadium::discrepancy::in_kind_fees(events, ACCOUNT).measured,
        )
        .3
    }

    fn step_of<'a>(steps: &'a [Step], execution_id: Option<&str>) -> &'a Step {
        steps
            .iter()
            .find(|s| s.execution_id.as_deref() == execution_id)
            .unwrap_or_else(|| panic!("a step for {execution_id:?} in {steps:?}"))
    }

    /// A buy the dust eats whole moves nothing, and is still a step.
    #[test]
    fn a_dust_only_buy_is_a_step_that_moves_nothing() {
        let t = taji_types::clock::now().as_second();
        let dust = Decimal::new(1, 5);
        let fills = [outside_on(
            btc(),
            Side::Buy,
            dust,
            Decimal::from(100),
            t,
            "x1",
        )];
        let a = anchor(t - 10, t + 10, &[(btc(), Decimal::ZERO, None)]);
        let steps = steps_of(&[], &fills, Some(&a));

        let step = step_of(&steps, Some("x1"));
        assert_eq!((step.before, step.after), (Decimal::ZERO, Decimal::ZERO));
        assert_eq!(step.price, Some(Decimal::from(100)));
        assert_eq!(step.at, t);
    }

    /// The anchor's lot is written at `since_utc` with no fill and no price.
    #[test]
    fn a_seeded_anchored_key_is_a_priceless_step() {
        let t = taji_types::clock::now();
        let since = t.as_second() - 10;
        let events = stamped(
            filled("AAPL", Side::Buy, 10, 10000),
            jiff::Timestamp::from_second(since - 90).unwrap(),
        );
        let fills = [outside_on(
            equity("AAPL"),
            Side::Sell,
            Decimal::from(50),
            Decimal::from(110),
            t.as_second(),
            "x1",
        )];
        let a = anchor(
            since,
            t.as_second() + 10,
            &[(equity("AAPL"), Decimal::from(60), None)],
        );
        let steps = steps_of(&events, &fills, Some(&a));

        let seed = step_of(&steps, None);
        assert_eq!(
            (seed.at, seed.price, seed.before, seed.after),
            (since, None, Decimal::from(10), Decimal::from(110))
        );
        let sold = step_of(&steps, Some("x1"));
        assert_eq!(
            (sold.before, sold.after),
            (Decimal::from(110), Decimal::from(60))
        );
    }

    /// An adoption writes the lot with no fill and no price.
    #[test]
    fn an_adoption_is_a_priceless_step() {
        let events = vec![event(EventKind::PositionAdjusted {
            source: stadium::event::TerminalSource::HumanReported,
            reason: "operator human: bought by hand".to_string(),
            adjustment_id: "operator:b1".to_string(),
            body: AdjustmentBody::VenueAdopted {
                instrument_id: "KO".to_string(),
                instrument: equity("KO"),
                quantity_delta: Decimal::new(5, 0),
                venue_avg: Some(Decimal::new(4210, 2)),
            },
        })];
        let steps = steps_of(&events, &[], None);

        assert_eq!(
            steps,
            vec![Step {
                instrument: equity("KO"),
                at: events[0].ts.as_second(),
                execution_id: None,
                price: None,
                before: Decimal::ZERO,
                after: Decimal::from(5),
                closed: Decimal::ZERO,
                basis: None,
                multiplier: None,
            }]
        );
    }

    /// A crypto sell past the long closes the long alone and leaves it flat.
    #[test]
    fn a_crypto_sell_past_the_long_closes_the_long_alone() {
        let t = taji_types::clock::now().as_second();
        let fills = [
            outside_on(
                btc(),
                Side::Buy,
                Decimal::new(1, 3),
                Decimal::from(100),
                t,
                "x1",
            ),
            outside_on(
                btc(),
                Side::Sell,
                Decimal::new(2, 3),
                Decimal::from(110),
                t + 1,
                "x2",
            ),
        ];
        let steps = steps_of(&[], &fills, None);

        let sold = step_of(&steps, Some("x2"));
        assert_eq!(
            (sold.before, sold.after, sold.closed, sold.basis),
            (
                Decimal::new(1, 3),
                Decimal::ZERO,
                Decimal::new(1, 3),
                Some(Decimal::from(100))
            )
        );
    }

    fn trades_of(view: &AccountView) -> Vec<taji_brokerage::trips::RoundTrip> {
        taji_brokerage::trips::round_trips(
            &view.steps,
            &view.realized,
            &view.unpriced,
            |_| None,
            |_| None,
        )
    }

    /// Two buys and two sells are one trade, and its pnl is the identity
    /// `(exit − entry) × qty × multiplier` on the average cost.
    #[test]
    fn trades_a_scale_in_and_two_partial_closes_are_one_trade() {
        let t = taji_types::clock::now().as_second();
        let fills = [
            outside(Side::Buy, 10, 100, t, "x1"),
            outside(Side::Buy, 10, 110, t + 1, "x2"),
            outside(Side::Sell, 5, 120, t + 2, "x3"),
            outside(Side::Sell, 15, 115, t + 3, "x4"),
        ];
        let view = fold(&[], &fills, None, ACCOUNT, &BTreeMap::new());
        let trades = trades_of(&view);

        assert_eq!(trades.len(), 1, "{trades:?}");
        let trade = &trades[0];
        assert_eq!(trade.id, "x1");
        assert_eq!(trade.fills, ["x1", "x2", "x3", "x4"]);
        assert_eq!(trade.side, "long");
        assert_eq!((trade.opened_at, trade.closed_at), (Some(t), Some(t + 3)));
        let (entry, exit) = (trade.entry_price.unwrap(), trade.exit_price.unwrap());
        assert_eq!(
            (entry, exit, trade.qty),
            (
                Decimal::from(105),
                Decimal::new(11625, 2),
                Decimal::from(20)
            )
        );
        assert_eq!(trade.pnl, Some((exit - entry) * trade.qty));
        assert_eq!(trade.pnl, Some(view.realized["x3"] + view.realized["x4"]));
        assert_eq!(
            trade.return_pct,
            Some(((exit - entry) / entry * Decimal::ONE_HUNDRED).normalize())
        );
    }

    /// A sell through flat closes the long and opens the short on one fill.
    #[test]
    fn trades_a_flip_is_two_trades_sharing_its_fill() {
        let t = taji_types::clock::now().as_second();
        let fills = [
            outside(Side::Buy, 10, 100, t, "x1"),
            outside(Side::Sell, 15, 110, t + 1, "x2"),
            outside(Side::Buy, 5, 100, t + 2, "x3"),
        ];
        let view = fold(&[], &fills, None, ACCOUNT, &BTreeMap::new());
        let trades = trades_of(&view);

        assert_eq!(trades.len(), 2, "{trades:?}");
        let (long, short) = (&trades[0], &trades[1]);
        assert_eq!((long.id.as_str(), long.side.as_str()), ("x1", "long"));
        assert_eq!(long.fills, ["x1", "x2"]);
        assert_eq!(
            (long.qty, long.pnl),
            (Decimal::from(10), Some(Decimal::from(100)))
        );
        assert_eq!(long.closed_at, Some(t + 1));
        assert_eq!((short.id.as_str(), short.side.as_str()), ("x2", "short"));
        assert_eq!(short.fills, ["x2", "x3"]);
        assert_eq!(short.entry_price, Some(Decimal::from(110)));
        assert_eq!(
            (short.qty, short.pnl),
            (Decimal::from(5), Some(Decimal::from(50)))
        );
        let (entry, exit) = (short.entry_price.unwrap(), short.exit_price.unwrap());
        assert_eq!(short.pnl, Some((exit - entry) * short.qty * -Decimal::ONE));
        assert!(
            short.return_pct.unwrap() > Decimal::ZERO,
            "a short that fell won"
        );
    }

    /// Every priced trade's pnl sums to every fill's realized: trades only
    /// group what the fold booked.
    #[test]
    fn trades_sum_to_the_fills_realized() {
        let t = taji_types::clock::now().as_second();
        let es = Instrument::of_symbol("ESZ26").unwrap();
        let fills = [
            outside(Side::Buy, 10, 100, t, "x1"),
            outside(Side::Buy, 5, 130, t + 1, "x2"),
            outside(Side::Sell, 20, 120, t + 2, "x3"),
            outside(Side::Buy, 8, 90, t + 3, "x4"),
            outside_on(
                es.clone(),
                Side::Sell,
                Decimal::from(2),
                Decimal::from(7800),
                t + 4,
                "x5",
            ),
            outside_on(
                es.clone(),
                Side::Buy,
                Decimal::ONE,
                Decimal::from(7790),
                t + 5,
                "x6",
            ),
            outside_on(
                es,
                Side::Buy,
                Decimal::from(3),
                Decimal::from(7810),
                t + 6,
                "x7",
            ),
            outside(Side::Sell, 1, 95, t + 7, "x8"),
        ];
        let view = fold(&[], &fills, None, ACCOUNT, &BTreeMap::new());
        let trades = trades_of(&view);

        assert_eq!(trades.len(), 5, "{trades:?}");
        let by_trades: Decimal = trades.iter().filter_map(|t| t.pnl).sum();
        let by_fills: Decimal = view.realized.values().sum();
        assert_eq!(by_trades, by_fills);
        assert!(!by_fills.is_zero());
    }

    #[test]
    fn taji_fills_book_as_before_without_an_outside_fill() {
        let t = taji_types::clock::now();
        let mut events = Vec::new();
        for (i, (side, qty, price)) in [
            (Side::Buy, 100, 1000),
            (Side::Buy, 100, 1200),
            (Side::Sell, 150, 1400),
            (Side::Sell, 100, 900),
            (Side::Buy, 50, 800),
        ]
        .into_iter()
        .enumerate()
        {
            events.extend(stamped(
                filled("AMD", side, qty, price),
                t + jiff::SignedDuration::from_secs(i as i64),
            ));
        }
        let booked = |view: &AccountView| view.fills.iter().map(|f| f.realized).collect::<Vec<_>>();
        let expected = vec![
            None,
            None,
            Some(Decimal::from(450)),
            Some(Decimal::from(-100)),
            Some(Decimal::from(50)),
        ];

        let alone = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        assert_eq!(booked(&alone), expected);
        assert!(
            alone
                .positions
                .iter()
                .all(|p| p.instrument != equity("AMD"))
        );
        assert!(alone.unpriced.is_empty());

        let msft = [outside_on(
            equity("MSFT"),
            Side::Sell,
            Decimal::ONE,
            Decimal::ONE,
            t.as_second(),
            "m1",
        )];
        let anchored = anchor(
            t.as_second() - 10,
            t.as_second() + 10,
            &[(equity("MSFT"), Decimal::ZERO, None)],
        );
        let beside = fold(&events, &msft, Some(&anchored), ACCOUNT, &BTreeMap::new());
        assert_eq!(booked(&beside), expected);
        assert!(
            beside
                .positions
                .iter()
                .all(|p| p.instrument != equity("AMD"))
        );
    }

    #[test]
    fn a_sell_of_a_lot_the_fold_never_opened_books_nothing_and_counts() {
        let t = taji_types::clock::now().as_second();
        let at = |s: i64| jiff::Timestamp::from_second(t + s).unwrap();
        let fills = [
            outside_on(
                btc(),
                Side::Sell,
                Decimal::new(5, 1),
                Decimal::from(100),
                t + 1,
                "x1",
            ),
            outside_on(
                btc(),
                Side::Sell,
                Decimal::ONE,
                Decimal::from(95),
                t + 3,
                "x3",
            ),
        ];
        let events = stamped(
            filled_on(btc(), Side::Buy, Decimal::ONE, Decimal::from(90)),
            at(2),
        );
        let a = anchor(t - 10, t + 10, &[(btc(), Decimal::ZERO, None)]);
        let view = fold(&events, &fills, Some(&a), ACCOUNT, &BTreeMap::new());

        assert_eq!(view.unpriced, BTreeSet::from(["x1".to_string()]));
        assert_eq!(
            view.realized,
            BTreeMap::from([("x3".to_string(), Decimal::from(5))])
        );
        assert_eq!(view.fills[0].realized, None);
        assert!(
            view.positions
                .iter()
                .filter(|p| p.instrument == btc())
                .all(|p| p.basis.is_none())
        );
    }

    #[test]
    fn the_venues_average_prices_the_midnight_lot_when_nothing_was_added() {
        let t = taji_types::clock::now().as_second();
        let aapl = equity("AAPL");
        let fills = [outside_on(
            aapl.clone(),
            Side::Sell,
            Decimal::from(50),
            Decimal::from(110),
            t,
            "x1",
        )];
        let a = anchor(
            t - 10,
            t + 10,
            &[(aapl.clone(), Decimal::from(50), Some(Decimal::from(100)))],
        );
        let (basis, realized, unpriced) = outside_fold(&fills, &a);

        assert_eq!(
            realized,
            BTreeMap::from([("x1".to_string(), Decimal::from(500))])
        );
        assert_eq!(basis, BTreeMap::from([(aapl, Some(Decimal::from(100)))]));
        assert!(unpriced.is_empty());
    }

    #[test]
    fn an_add_since_midnight_leaves_the_mixed_lot_unpriced() {
        let t = taji_types::clock::now().as_second();
        let aapl = equity("AAPL");
        let fills = [
            outside_on(
                aapl.clone(),
                Side::Buy,
                Decimal::from(50),
                Decimal::from(110),
                t,
                "x1",
            ),
            outside_on(
                aapl.clone(),
                Side::Sell,
                Decimal::from(50),
                Decimal::from(120),
                t + 1,
                "x2",
            ),
        ];
        let a = anchor(
            t - 10,
            t + 10,
            &[(aapl.clone(), Decimal::from(150), Some(Decimal::from(105)))],
        );
        let (basis, realized, unpriced) = outside_fold(&fills, &a);

        assert_eq!(unpriced, BTreeSet::from(["x2".to_string()]));
        assert!(realized.is_empty());
        assert_eq!(basis, BTreeMap::from([(aapl, None)]));
    }

    /// Alpaca took 0.00001 BTC of the buy as its fee, so the venue is flat
    /// after selling what it credited.
    #[test]
    fn crypto_fee_dust_reduces_the_quantity_and_books_nothing() {
        let t = taji_types::clock::now().as_second();
        let fills = [
            outside_on(
                btc(),
                Side::Buy,
                Decimal::new(1, 3),
                Decimal::from(100),
                t,
                "x1",
            ),
            outside_on(
                btc(),
                Side::Sell,
                Decimal::new(99, 5),
                Decimal::from(110),
                t + 1,
                "x2",
            ),
        ];
        let a = anchor(t - 10, t + 10, &[(btc(), Decimal::ZERO, None)]);
        let (basis, realized, unpriced) = outside_fold(&fills, &a);

        assert_eq!(
            realized,
            BTreeMap::from([("x2".to_string(), Decimal::new(99, 4))])
        );
        assert!(unpriced.is_empty());
        assert!(!basis.contains_key(&btc()), "{basis:?}");
    }

    /// The FILL rows carry the gross buys, so `U` comes out 0.000005 short of
    /// the real 0.0005 midnight lot; the first sell's excess is fee dust.
    #[test]
    fn a_crypto_sell_past_the_long_is_dust_not_a_short() {
        let t = taji_types::clock::now().as_second();
        let leg = Decimal::new(9975, 7);
        let fills = [
            (Side::Sell, Decimal::new(5, 4), 90),
            (Side::Buy, Decimal::new(1, 3), 100),
            (Side::Sell, leg, 110),
            (Side::Buy, Decimal::new(1, 3), 120),
            (Side::Sell, leg, 130),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (side, qty, price))| {
            outside_on(
                btc(),
                side,
                qty,
                Decimal::from(price),
                t + i as i64,
                &format!("x{i}"),
            )
        })
        .collect::<Vec<_>>();
        let a = anchor(t - 10, t + 10, &[(btc(), Decimal::ZERO, None)]);
        let (_, realized, unpriced) = outside_fold(&fills, &a);

        let carried = Decimal::new(25, 7);
        let avg = (Decimal::from(100) * carried + Decimal::from(120) * Decimal::new(1, 3))
            / (carried + Decimal::new(1, 3));
        let third = (Decimal::from(130) - avg) * leg;
        assert_eq!(unpriced, BTreeSet::from(["x0".to_string()]));
        assert_eq!(
            realized,
            BTreeMap::from([
                ("x2".to_string(), Decimal::from(10) * leg),
                ("x4".to_string(), third),
            ])
        );
        assert!((third - Decimal::from(10) * leg).abs() < Decimal::new(1, 4));
    }

    #[test]
    fn an_outside_fill_books_realized_against_the_open_it_met() {
        let t = taji_types::clock::now();
        let events = stamped(filled("AMD", Side::Buy, 100, 10000), t);
        let sold = [outside(Side::Sell, 100, 110, t.as_second() + 1, "x1")];
        let view = fold(&events, &sold, None, ACCOUNT, &BTreeMap::new());

        assert_eq!(view.realized["x1"], Decimal::from(1000));
        assert_eq!(view.fills[0].realized, None);
        assert_eq!(view.positions[0].basis, None, "the fold holds nothing open");
    }

    #[test]
    fn an_outside_round_trip_books_without_the_journal() {
        let at = taji_types::clock::now().as_second();
        let trip = [
            outside(Side::Buy, 1, 50, at, "x1"),
            outside(Side::Sell, 1, 60, at + 1, "x2"),
        ];
        let view = fold(&[], &trip, None, ACCOUNT, &BTreeMap::new());
        assert_eq!(view.realized["x2"], Decimal::from(10));

        let alone = [outside(Side::Sell, 1, 60, at, "x2")];
        assert!(
            fold(&[], &alone, None, ACCOUNT, &BTreeMap::new())
                .realized
                .is_empty()
        );
    }

    /// Taji buys, the user sells outside, the break is adopted, Taji buys again:
    /// the adoption leaves the fold at the venue's flat, not a phantom short.
    #[test]
    fn an_adoption_is_the_venues_net_not_a_delta_on_the_fold() {
        adoption_walk(false);
    }

    #[test]
    fn an_adoption_on_an_anchored_key_changes_nothing() {
        adoption_walk(true);
    }

    /// The adoption sequence, with the venue's AMD 100 anchored after the
    /// final buy when `anchored`.
    fn adoption_walk(anchored: bool) {
        use stadium::discrepancy::QuietMark;
        let t = taji_types::clock::now();
        let a = anchor(
            t.as_second() - 10,
            t.as_second() + 14,
            &[(equity("AMD"), Decimal::from(100), None)],
        );
        let a = anchored.then_some(&a);
        let later = |s: i64| t + jiff::SignedDuration::from_secs(s);
        let sold = [outside(Side::Sell, 100, 110, later(1).as_second(), "x1")];
        let delta = Decimal::from(-100);
        for (label, body) in [
            (
                "LegOffset",
                AdjustmentBody::LegOffset {
                    instrument_id: "AMD".to_string(),
                    instrument: equity("AMD"),
                    quantity_delta: delta,
                },
            ),
            (
                "VenueAdopted",
                AdjustmentBody::VenueAdopted {
                    instrument_id: "AMD".to_string(),
                    instrument: equity("AMD"),
                    quantity_delta: delta,
                    venue_avg: None,
                },
            ),
        ] {
            let break_id = taji_types::ids::mint("break");
            let mut events = stamped(filled("AMD", Side::Buy, 100, 10000), t);
            events.extend(stamped(
                vec![
                    event(EventKind::DiscrepancyOpened {
                        discrepancy: Discrepancy {
                            break_id,
                            account: ACCOUNT.to_string(),
                            instrument: "AMD".to_string(),
                            owner: None,
                            kind: DiscrepancyKind::PositionMissing,
                            expected: Decimal::from(100),
                            actual: Decimal::ZERO,
                            structure: vec![],
                        },
                        quiet: QuietMark {
                            last_order_event: 0,
                            venue_cum: Decimal::ZERO,
                            in_flight: Decimal::ZERO,
                        },
                    }),
                    event(EventKind::PositionAdjusted {
                        source: stadium::event::TerminalSource::HumanReported,
                        reason: "adopted".to_string(),
                        adjustment_id: format!("adopt:{break_id}"),
                        body,
                    }),
                ],
                later(12),
            ));
            events.extend(stamped(filled("AMD", Side::Buy, 100, 12000), later(13)));
            let view = fold(&events, &sold, a, ACCOUNT, &BTreeMap::new());

            assert_eq!(view.realized["x1"], Decimal::from(1000), "{label}");
            let amd = view
                .positions
                .iter()
                .find(|p| p.instrument == equity("AMD"));
            assert_eq!(
                amd.and_then(|p| p.basis),
                Some(Decimal::from(120)),
                "{label}"
            );
            assert_eq!(view.fills.last().unwrap().realized, None, "{label}");
        }
    }

    /// A coin buy: gross on the journal, 0.000002 short at the venue.
    fn coin_bought() -> (Decimal, Decimal, Decimal) {
        (
            Decimal::new(5_000_000, 2),
            Decimal::new(1_000_000, 9),
            Decimal::new(998_000, 9),
        )
    }

    /// The venue's `CryptoFee` sighting at `actual`, and its adoption offsetting the fee.
    fn coin_fee_adopted(expected: Decimal, actual: Decimal) -> Vec<Event> {
        use stadium::discrepancy::QuietMark;
        let break_id = taji_types::ids::mint("break");
        vec![
            event(EventKind::DiscrepancyOpened {
                discrepancy: Discrepancy {
                    break_id,
                    account: ACCOUNT.to_string(),
                    instrument: "BTC/USD".to_string(),
                    owner: None,
                    kind: DiscrepancyKind::CryptoFee,
                    expected,
                    actual,
                    structure: vec![],
                },
                quiet: QuietMark {
                    last_order_event: 0,
                    venue_cum: Decimal::ZERO,
                    in_flight: Decimal::ZERO,
                },
            }),
            event(EventKind::PositionAdjusted {
                source: stadium::event::TerminalSource::HumanReported,
                reason: "in-kind crypto fee".to_string(),
                adjustment_id: format!("adopt:{break_id}"),
                body: AdjustmentBody::LegOffset {
                    instrument_id: "BTC/USD".to_string(),
                    instrument: btc(),
                    quantity_delta: actual - expected,
                },
            }),
        ]
    }

    /// C3: the coin bought and sold flat, its fee adopted after the sell or before it.
    fn a_coin_round_trip_closes_net_of_its_fee(adopt_first: bool) {
        let t = taji_types::clock::now();
        let later = |s: i64| t + jiff::SignedDuration::from_secs(s);
        let (paid, gross, net) = coin_bought();
        let exit = Decimal::new(510_000, 1);
        let mut events = stamped(filled_on(btc(), Side::Buy, gross, paid), t);
        let sell = stamped(filled_on(btc(), Side::Sell, net, exit), later(2));
        let adoption = if adopt_first {
            stamped(coin_fee_adopted(gross, net), later(1))
        } else {
            stamped(coin_fee_adopted(gross - net, Decimal::ZERO), later(3))
        };
        events.extend(adoption.clone());
        events.extend(sell);
        events.sort_by_key(|e| e.ts);
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());

        let (buy, sold) = (&view.fills[0], &view.fills[1]);
        assert_eq!(buy.fee_in_kind, Some(gross - net));
        let pnl = exit * net - paid * gross;
        // The credited price is a non-terminating quotient held at 28 significant digits; 12
        // places is above any venue's quantity or price scale.
        let booked = view.realized[sold.execution_id.as_ref().unwrap()];
        assert_eq!(booked.round_dp(12), pnl);
        assert_eq!(sold.realized.map(|r| r.round_dp(12)), Some(pnl));
        assert!(view.unpriced.is_empty(), "{:?}", view.unpriced);
        assert!(
            view.positions.iter().all(|p| p.instrument != btc()),
            "{:?}",
            view.positions
        );
        let trades = trades_of(&view);
        assert_eq!(trades.len(), 1, "{trades:?}");
        assert_eq!(trades[0].pnl.map(|p| p.round_dp(12)), Some(pnl));
        assert_eq!(trades[0].entry_price, Some(paid * gross / net));
        assert_eq!(trades[0].exit_price, Some(exit));
        assert_eq!(trades[0].closed_at, Some(later(2).as_second()));
    }

    #[test]
    fn a_coins_fee_adopted_after_its_sell_closes_the_trip() {
        a_coin_round_trip_closes_net_of_its_fee(false);
    }

    #[test]
    fn a_coins_fee_adopted_before_its_sell_closes_the_trip() {
        a_coin_round_trip_closes_net_of_its_fee(true);
    }

    /// The fee stays in the cost: the units received carry everything paid.
    #[test]
    fn a_coins_basis_is_on_the_units_received() {
        let t = taji_types::clock::now();
        let (paid, gross, net) = coin_bought();
        let mut events = stamped(filled_on(btc(), Side::Buy, gross, paid), t);
        events.extend(stamped(
            coin_fee_adopted(gross, net),
            t + jiff::SignedDuration::from_secs(1),
        ));
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());

        let held = view.positions.iter().find(|p| p.instrument == btc());
        assert_eq!(held.map(|p| p.qty), Some(net));
        assert_eq!(held.and_then(|p| p.basis), Some(paid * gross / net));
    }

    /// The anchor's window counts a measured buy at the units it credited, so the venue's net
    /// leaves nothing over to seed as dust.
    #[test]
    fn an_anchored_coin_key_with_a_measured_buy_seeds_no_dust() {
        let t = taji_types::clock::now();
        let (paid, gross, net) = coin_bought();
        let mut events = stamped(
            filled_on(btc(), Side::Buy, gross, paid),
            t + jiff::SignedDuration::from_secs(1),
        );
        events.extend(stamped(
            coin_fee_adopted(gross, net),
            t + jiff::SignedDuration::from_secs(2),
        ));
        let bought = Decimal::new(1, 3);
        let outside = [outside_on(
            btc(),
            Side::Buy,
            bought,
            Decimal::from(60_000),
            t.as_second(),
            "x1",
        )];
        let a = anchor(
            t.as_second() - 10,
            t.as_second() + 10,
            &[(btc(), bought + net, None)],
        );
        let view = fold(&events, &outside, Some(&a), ACCOUNT, &BTreeMap::new());

        assert!(
            view.steps.iter().all(|s| s.execution_id.is_some()),
            "{:?}",
            view.steps
        );
    }

    #[test]
    fn a_refused_intent_reads_rejected_and_rests_nothing() {
        use stadium::gate::RejectReason;
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::PositionIntentEffect;

        let intent_id = taji_types::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id,
            account: ACCOUNT.to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(2500, 2),
            ref_price_asof: taji_types::clock::now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "PFE".to_string(),
                },
                side: Side::Sell,
                qty: Decimal::ONE,
                entry: Some(intent::Exec::Limit(Decimal::new(2600, 2))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: Some(PositionIntentEffect::Close),
                constraints: None,
                chase: None,
            },
        };
        let events = vec![
            event(EventKind::IntentReceived { intent }),
            event(EventKind::IntentRejected {
                intent_id,
                reason: RejectReason::VenueRefused {
                    broker: "robinhood-agentic".into(),
                    detail: "robinhood-agentic does not send effect".into(),
                },
            }),
        ];
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        let lifecycle = &view.orders[&intent_id].lifecycle;
        assert_eq!(lifecycle.state, OrderState::Rejected);
        assert!(crate::model::line_state(lifecycle).is_none());
        assert!(!view.open_orders.contains(&intent_id));
    }

    /// A 1x2 put ratio filled in full reads `Filled` with no `OverFill`; a third contract on
    /// the ratio-2 leg still reads `OverFill`.
    #[test]
    fn a_ratio_spread_folds_against_its_declared_ratios() {
        use stadium::lifecycle::Anomaly;
        use taji_brokerage::intent::{NetPrice, OptionRight};

        let put = |strike| Instrument::Option {
            root: "SPY".into(),
            expiry: jiff::civil::date(2026, 12, 18),
            strike: Decimal::from(strike),
            right: OptionRight::Put,
        };
        let (a, b) = (put(600), put(590));
        let lifecycle = |b_qty: i64| {
            let intent_id = taji_types::ids::mint("intent");
            let fill = |instrument: &Instrument, side, qty: i64| {
                event(EventKind::LegFilled {
                    intent_id,
                    broker: "sim".into(),
                    order_id: "o1".into(),
                    instrument_id: instrument.id(),
                    side,
                    price: Decimal::ONE,
                    quantity: Decimal::from(qty),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: format!("{}-{qty}", instrument.id()),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                })
            };
            let leg = |instrument: &Instrument, side, ratio| intent::Leg {
                instrument: instrument.clone(),
                side,
                ratio,
                effect: None,
            };
            let events = vec![
                event(EventKind::IntentReceived {
                    intent: OrderIntent {
                        hedge_ref: None,
                        intent_id,
                        account: ACCOUNT.to_string(),
                        source: OrderSource::Human,
                        ref_price: Decimal::ONE,
                        ref_price_asof: taji_types::clock::now(),
                        kind: OrderKind::Spread {
                            legs: vec![leg(&a, Side::Buy, 1), leg(&b, Side::Sell, 2)],
                            qty: Decimal::ONE,
                            net: NetPrice::Even,
                            tif: Tif::Day,
                            session: EquitySession::Regular,
                            constraints: None,
                            chase: None,
                            exits: vec![],
                        },
                    },
                }),
                event(EventKind::OrderAcked {
                    intent_id,
                    broker: "sim".into(),
                    order_id: "o1".into(),
                    native_id: None,
                }),
                fill(&a, Side::Buy, 1),
                fill(&b, Side::Sell, b_qty),
            ];
            fold(&events, &[], None, ACCOUNT, &BTreeMap::new()).orders[&intent_id]
                .lifecycle
                .clone()
        };
        let over_filled = |lc: &OrderLifecycle| {
            lc.anomalies
                .iter()
                .any(|x| matches!(x, Anomaly::OverFill { .. }))
        };

        let full = lifecycle(2);
        assert_eq!(full.state, OrderState::Filled);
        assert!(!over_filled(&full), "{:?}", full.anomalies);

        assert!(over_filled(&lifecycle(3)));
    }

    /// A venue terminal's words ride the order's view, off the terminal row.
    #[test]
    fn a_terminal_carries_the_venues_words_onto_the_view() {
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: ACCOUNT.to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(2500, 2),
            ref_price_asof: taji_types::clock::now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AAPL".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(intent::Exec::Limit(Decimal::new(2400, 2))),
                exits: vec![],
                tif: Tif::Fok,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let intent_id = intent.intent_id;
        let words = "Rejected by System: The time-in-force FOK is invalid";
        let events = vec![
            event(EventKind::IntentReceived { intent }),
            event(EventKind::OrderTerminated {
                intent_id,
                order_id: "7".into(),
                state: stadium::event::TerminalState::Rejected,
                terminal_source: stadium::event::TerminalSource::BrokerWire,
                broker: "ibkr".into(),
                why: Some(words.into()),
            }),
        ];
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        assert_eq!(view.orders[&intent_id].why.as_deref(), Some(words));
    }

    /// A replace leaves the INTENT's price stale — the venue holds the acked
    /// one, and the line that draws off this fold would snap back without it.
    #[test]
    fn a_replaced_order_carries_the_price_the_venue_acked() {
        let intent_id = taji_types::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id,
            account: ACCOUNT.to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(21310, 2),
            ref_price_asof: taji_types::clock::now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AMD".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::new(100, 0),
                entry: Some(intent::Exec::Limit(Decimal::new(20500, 2))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let acked = vec![
            event(EventKind::IntentReceived {
                intent: intent.clone(),
            }),
            event(EventKind::OrderAcked {
                native_id: None,
                intent_id,
                broker: "sim".to_string(),
                order_id: "ord-1".to_string(),
            }),
        ];
        let view = fold(&acked, &[], None, ACCOUNT, &BTreeMap::new());
        let order = &view.orders[&intent_id];
        assert_eq!(order.limit_now, None, "nothing has been replaced");
        assert_eq!(order.stop_now, None);

        let mut replaced = acked;
        replaced.push(event(EventKind::OrderReplaced {
            intent_id,
            old_order_id: "ord-1".to_string(),
            new_order_id: "ord-2".to_string(),
            new_ref: None,
            basis: 0,
            limit_price: Some(Decimal::new(20600, 2)),
            stop_price: None,
            broker: "sim".to_string(),
        }));
        let view = fold(&replaced, &[], None, ACCOUNT, &BTreeMap::new());
        let order = &view.orders[&intent_id];
        assert_eq!(order.limit_now, Some(Decimal::new(20600, 2)));
        assert_eq!(
            order.intent.kind, intent.kind,
            "the intent is what was asked for and is never rewritten"
        );
    }

    /// The Activity log dates each venue event of an order, not only its receipt.
    #[test]
    fn an_order_carries_when_it_was_acked_replaced_and_ended() {
        let intent_id = taji_types::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id,
            account: ACCOUNT.to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(21310, 2),
            ref_price_asof: taji_types::clock::now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AMD".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(intent::Exec::Limit(Decimal::new(20500, 2))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let at = |second: i64, kind: EventKind| Event {
            ts: jiff::Timestamp::from_second(second).unwrap(),
            ..event(kind)
        };
        let events = vec![
            at(100, EventKind::IntentReceived { intent }),
            at(
                101,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id,
                    broker: "sim".to_string(),
                    order_id: "ord-1".to_string(),
                },
            ),
            at(
                105,
                EventKind::OrderReplaced {
                    intent_id,
                    old_order_id: "ord-1".to_string(),
                    new_order_id: "ord-2".to_string(),
                    new_ref: None,
                    basis: 0,
                    limit_price: Some(Decimal::new(20600, 2)),
                    stop_price: None,
                    broker: "sim".to_string(),
                },
            ),
            at(
                109,
                EventKind::OrderTerminated {
                    intent_id,
                    order_id: "ord-2".into(),
                    state: stadium::event::TerminalState::Canceled,
                    terminal_source: stadium::event::TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ),
        ];
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        let order = &view.orders[&intent_id];
        assert_eq!(order.at_utc, 100);
        assert_eq!(
            order.stamps,
            Stamps {
                acked: Some(101),
                replaced: vec![105],
                ended: Some(109),
                unknown: None,
            }
        );

        let terminated = |second: i64, id: &str| {
            at(
                second,
                EventKind::OrderTerminated {
                    intent_id,
                    order_id: id.into(),
                    state: stadium::event::TerminalState::Canceled,
                    terminal_source: stadium::event::TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            )
        };
        // A terminal on the id the replace retired, ahead of the live one's,
        // ends nothing.
        let mut early = events.clone();
        early.insert(3, terminated(107, "ord-1"));
        let view = fold(&early, &[], None, ACCOUNT, &BTreeMap::new());
        assert_eq!(view.orders[&intent_id].stamps.ended, Some(109));

        // A venue that modifies in place keeps its id live: its terminal ends it.
        let mut in_place = events.clone();
        let EventKind::OrderReplaced { new_order_id, .. } = &mut in_place[2].kind else {
            unreachable!()
        };
        *new_order_id = "ord-1".into();
        in_place[3] = terminated(109, "ord-1");
        let view = fold(&in_place, &[], None, ACCOUNT, &BTreeMap::new());
        assert!(view.orders[&intent_id].terminal.is_some());
        assert_eq!(view.orders[&intent_id].stamps.ended, Some(109));

        // The gate's refusal ends the order it refused.
        let EventKind::IntentReceived { intent } = &events[0].kind else {
            unreachable!()
        };
        let refused = vec![
            at(
                200,
                EventKind::IntentReceived {
                    intent: intent.clone(),
                },
            ),
            at(
                201,
                EventKind::IntentRejected {
                    intent_id,
                    reason: stadium::gate::RejectReason::ProjectionUnavailable,
                },
            ),
        ];
        let view = fold(&refused, &[], None, ACCOUNT, &BTreeMap::new());
        assert_eq!(view.orders[&intent_id].stamps.ended, Some(201));
    }

    /// A bracket's legs are addressed THROUGH the parent, so the ack that comes
    /// back names the parent's intent and nothing in it says which price moved.
    /// The ask does: a `Some(Target)` replace moves the take-profit, and the
    /// entry's own line must not snap to it.
    #[test]
    fn a_leg_replace_moves_the_leg_not_the_entry() {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{Instrument, Stop, Tranche};

        let intent_id = taji_types::ids::mint("intent");
        let events = vec![
            event(EventKind::IntentReceived {
                intent: OrderIntent {
                    hedge_ref: None,
                    intent_id,
                    account: ACCOUNT.to_string(),
                    source: OrderSource::Human,
                    ref_price: Decimal::new(20400, 2),
                    ref_price_asof: taji_types::clock::now(),
                    kind: OrderKind::Order {
                        instrument: Instrument::Equity {
                            symbol: "AMD".to_string(),
                        },
                        side: Side::Buy,
                        qty: Decimal::new(33, 0),
                        entry: Some(intent::Exec::Limit(Decimal::new(20400, 2))),
                        exits: vec![Tranche {
                            qty: Decimal::new(33, 0),
                            take: Some(Decimal::new(21000, 2)),
                            stop: Stop {
                                price: Decimal::new(20000, 2),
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
                },
            }),
            event(EventKind::OrderAcked {
                native_id: None,
                intent_id,
                broker: "alpaca".to_string(),
                order_id: "ord-1".to_string(),
            }),
            event(EventKind::ReplaceRequested {
                intent_id,
                order_id: "ord-1".to_string(),
                leg: Some(Leg::Take),
                tranche: None,
                basis: 0,
                limit_price: Some(Decimal::new(21200, 2)),
                stop_price: None,
                broker: "alpaca".to_string(),
                reason: "drag".to_string(),
            }),
            event(EventKind::OrderReplaced {
                intent_id,
                old_order_id: "ord-1-tp".to_string(),
                new_order_id: "ord-2-tp".to_string(),
                new_ref: None,
                basis: 0,
                limit_price: Some(Decimal::new(21200, 2)),
                stop_price: None,
                broker: "alpaca".to_string(),
            }),
        ];

        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        let order = &view.orders[&intent_id];
        assert_eq!(order.limit_now, None, "the ENTRY did not move");
        assert_eq!(order.tp_now, BTreeMap::from([(0, Decimal::new(21200, 2))]));
        assert!(order.sl_now.is_empty());
    }

    /// A closed round trip earlier in the day is not part of what the open
    /// position cost. Measured on Alpaca paper 2026-09-17: a single buy read a
    /// basis averaged with the morning's round trips.
    #[test]
    fn a_closed_round_trip_leaves_the_basis_at_the_reopened_position_s_price() {
        let mut events = filled("AAPL", Side::Buy, 1, 10000);
        events.extend(filled("AAPL", Side::Sell, 1, 10050));
        events.extend(filled("AAPL", Side::Buy, 1, 10100));
        let book = model(&events, Vec::new()).book(ACCOUNT);

        assert_eq!(book.len(), 1, "{book:?}");
        assert_eq!(book[0].net, Decimal::ONE);
        assert_eq!(book[0].basis, Some(Decimal::new(10100, 2)));
    }

    #[test]
    fn a_corrected_fill_books_at_its_corrected_price_and_quantity() {
        let mut events = filled("AMD", Side::Buy, 2, 10000);
        let EventKind::LegFilled {
            intent_id,
            order_id,
            execution_id,
            ..
        } = events[1].kind.clone()
        else {
            unreachable!()
        };
        events.push(event(EventKind::FillCorrected {
            intent_id,
            broker: "sim".to_string(),
            order_id,
            execution_id: "corrected".to_string(),
            replaces: execution_id,
            price: Decimal::new(9900, 2),
            quantity: Decimal::ONE,
            fee: None,
        }));
        let book = model(&events, Vec::new()).book(ACCOUNT);

        assert_eq!(book.len(), 1, "{book:?}");
        assert_eq!(book[0].net, Decimal::ONE);
        assert_eq!(book[0].basis, Some(Decimal::new(9900, 2)));
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        assert_eq!(view.fills.len(), 1);
        assert_eq!(view.fills[0].execution_id.as_deref(), Some("corrected"));
    }

    /// Selling part of a position realizes P&L; it does not re-price what is
    /// still held.
    #[test]
    fn reducing_a_position_leaves_the_basis_untouched() {
        let mut events = filled("AMD", Side::Buy, 2, 10000);
        events.extend(filled("AMD", Side::Sell, 1, 12000));
        let book = model(&events, Vec::new()).book(ACCOUNT);

        assert_eq!(book.len(), 1, "{book:?}");
        assert_eq!(book[0].net, Decimal::ONE);
        assert_eq!(book[0].basis, Some(Decimal::new(10000, 2)));
    }

    /// A sell through flat closes the long and opens a short: the residual is a
    /// NEW position at that fill's price, and the long's 100.00 is gone.
    #[test]
    fn a_fill_through_flat_reopens_the_residual_at_its_own_price() {
        let mut events = filled("AMD", Side::Buy, 1, 10000);
        events.extend(filled("AMD", Side::Sell, 3, 9000));
        let book = model(&events, Vec::new()).book(ACCOUNT);

        assert_eq!(book.len(), 1, "{book:?}");
        assert_eq!(book[0].net, Decimal::new(-2, 0));
        assert_eq!(book[0].basis, Some(Decimal::new(9000, 2)));
    }

    /// Adding weights by QUANTITY, not by row: 100 at 210.00 and 300 at 214.00
    /// is 213.00, never the 212.00 an unweighted mean would give.
    #[test]
    fn adding_to_a_position_weights_the_fill_into_the_basis() {
        let mut events = filled("AMD", Side::Buy, 100, 21000);
        events.extend(filled("AMD", Side::Buy, 300, 21400));
        let book = model(&events, Vec::new()).book(ACCOUNT);

        assert_eq!(book.len(), 1, "{book:?}");
        assert_eq!(book[0].symbol(), "AMD");
        assert_eq!(book[0].net, Decimal::new(400, 0));
        assert_eq!(book[0].basis, Some(Decimal::new(21300, 2)));
        assert!(!book[0].venue_held);
    }

    /// An operator's adopt of a position Taji never saw fill books it at the
    /// venue's basis, and a later fill realizes against that basis.
    #[test]
    fn an_adopted_position_carries_the_venue_basis() {
        let mut events = vec![event(EventKind::PositionAdjusted {
            source: stadium::event::TerminalSource::HumanReported,
            reason: "operator human: bought by hand".to_string(),
            adjustment_id: "operator:b1".to_string(),
            body: AdjustmentBody::VenueAdopted {
                instrument_id: "KO".to_string(),
                instrument: equity("KO"),
                quantity_delta: Decimal::new(5, 0),
                venue_avg: Some(Decimal::new(4210, 2)),
            },
        })];
        let book = model(&events, Vec::new()).book(ACCOUNT);
        assert_eq!(book.len(), 1, "{book:?}");
        assert_eq!(
            (book[0].net, book[0].basis, book[0].venue_held),
            (Decimal::new(5, 0), Some(Decimal::new(4210, 2)), false)
        );

        events.extend(filled("KO", Side::Sell, 5, 4300));
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        assert_eq!(view.fills[0].realized, Some(Decimal::new(45, 1)));
        assert!(view.positions.iter().all(|p| p.instrument != equity("KO")));
    }

    /// 5 PFE held at 99.80 before Taji, Taji bought 2 at 100.50 and
    /// the venue lists 7 at 100.20. The human policy's adopt of the excess books
    /// the 7 at the venue's average, so selling 7 at 100.80 realizes +4.20 (the
    /// venue's), not the +2.10 of Taji's own 100.50.
    #[test]
    fn a_policy_adopt_of_shares_held_before_taji_takes_the_venues_basis() {
        let mut events = pfe_adopted(Some(Decimal::new(10020, 2)));
        let book = model(&events, Vec::new()).book(ACCOUNT);
        assert_eq!(
            (book[0].net, book[0].basis),
            (Decimal::from(7), Some(Decimal::new(10020, 2)))
        );

        events.extend(filled("PFE", Side::Sell, 7, 10080));
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        assert_eq!(view.fills[1].realized, Some(Decimal::new(420, 2)));
    }

    /// The same adopt from a venue that states no average: the 7 are booked at
    /// no basis, never Taji's own 100.50, and the close realizes no number.
    #[test]
    fn a_policy_adopt_with_no_venue_average_books_no_basis() {
        let mut events = pfe_adopted(None);
        let book = model(&events, Vec::new()).book(ACCOUNT);
        assert_eq!((book[0].net, book[0].basis), (Decimal::from(7), None));

        events.extend(filled("PFE", Side::Sell, 7, 10080));
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        assert_eq!(view.fills[1].realized, None);
        let sold = view.fills[1].execution_id.clone().unwrap();
        assert!(view.unpriced.contains(&sold), "{:?}", view.unpriced);
    }

    /// A LegOffset adopt of `actual` shares of ETH over `before` (a lot of 10 at
    /// 100.50, or none), as the book prices it.
    fn leg_offset_adopted(before: Option<Decimal>, actual: i64, delta: i64) -> Vec<Event> {
        use stadium::discrepancy::QuietMark;
        let break_id = taji_types::ids::mint("break");
        let mut events = before
            .map(|_| filled("ETH", Side::Buy, 10, 10050))
            .unwrap_or_default();
        events.push(event(EventKind::DiscrepancySighted {
            discrepancy: Discrepancy {
                break_id,
                account: ACCOUNT.to_string(),
                instrument: "ETH".to_string(),
                owner: None,
                kind: DiscrepancyKind::CryptoFee,
                expected: before.unwrap_or_default(),
                actual: Decimal::from(actual),
                structure: vec![],
            },
            quiet: QuietMark {
                last_order_event: 0,
                venue_cum: Decimal::ZERO,
                in_flight: Decimal::ZERO,
            },
            n: 1,
        }));
        events.push(event(EventKind::PositionAdjusted {
            source: stadium::event::TerminalSource::HumanReported,
            reason: "adopted".to_string(),
            adjustment_id: format!("adopt:{break_id}"),
            body: AdjustmentBody::LegOffset {
                instrument_id: "ETH".to_string(),
                instrument: equity("ETH"),
                quantity_delta: Decimal::from(delta),
            },
        }));
        events
    }

    /// A LegOffset over a lot with no known average keeps the average unknown:
    /// a 0 basis would price a false unrealized and realized.
    #[test]
    fn a_leg_offset_over_no_lot_keeps_the_basis_null() {
        let events = leg_offset_adopted(None, 5, 5);
        let book = model(&events, Vec::new()).book(ACCOUNT);
        assert_eq!((book[0].net, book[0].basis), (Decimal::from(5), None));
    }

    #[test]
    fn a_leg_offset_over_a_known_average_keeps_it() {
        let events = leg_offset_adopted(Some(Decimal::from(10)), 7, -3);
        let book = model(&events, Vec::new()).book(ACCOUNT);
        assert_eq!(
            (book[0].net, book[0].basis),
            (Decimal::from(7), Some(Decimal::new(10050, 2)))
        );
    }

    /// 100 AMD at 100, a 1-for-10 reverse split adopted as its ratio, then the
    /// 10 sold at 1,000: the basis scales to 1,000, the sale books nothing,
    /// and the trade closes with that P&L rather than broken.
    #[test]
    fn a_split_scales_the_basis_and_keeps_the_trade() {
        use stadium::discrepancy::QuietMark;
        let break_id = taji_types::ids::mint("break");
        let mut events = filled("AMD", Side::Buy, 100, 10_000);
        events.push(event(EventKind::DiscrepancySighted {
            discrepancy: Discrepancy {
                break_id,
                account: ACCOUNT.to_string(),
                instrument: "AMD".to_string(),
                owner: None,
                kind: DiscrepancyKind::QuantityShort,
                expected: Decimal::ONE_HUNDRED,
                actual: Decimal::TEN,
                structure: vec![],
            },
            quiet: QuietMark {
                last_order_event: 0,
                venue_cum: Decimal::ZERO,
                in_flight: Decimal::ZERO,
            },
            n: 1,
        }));
        events.push(event(EventKind::PositionAdjusted {
            source: stadium::event::TerminalSource::HumanReported,
            reason: "adopted".to_string(),
            adjustment_id: format!("adopt:{break_id}"),
            body: AdjustmentBody::Split {
                instrument_id: "AMD".to_string(),
                instrument: equity("AMD"),
                quantity_delta: Decimal::from(-90),
                ratio_from: Decimal::TEN,
                ratio_to: Decimal::ONE,
            },
        }));
        let book = model(&events, Vec::new()).book(ACCOUNT);
        assert_eq!(
            (book[0].net, book[0].basis),
            (Decimal::TEN, Some(Decimal::from(1_000)))
        );

        events.extend(filled("AMD", Side::Sell, 10, 100_000));
        let view = fold(&events, &[], None, ACCOUNT, &BTreeMap::new());
        let trades = trades_of(&view);
        assert_eq!(trades.len(), 1, "{trades:?}");
        assert_eq!(trades[0].pnl, Some(Decimal::ZERO), "{trades:?}");
        assert!(trades[0].closed_at.is_some(), "{trades:?}");
    }

    /// Taji's buy of 2 PFE at 100.50 on a venue listing 7 at `avg`, run through
    /// the reconcile's two passes under the human policy: the first opens the
    /// excess, the second adopts and resolves it.
    fn pfe_adopted(avg: Option<Decimal>) -> Vec<Event> {
        use stadium::discrepancy::{self, QuietMark};
        let mut events = vec![event(EventKind::PolicyDeclared {
            source: stadium::projection::source_key(&OrderSource::Human),
            policy: discrepancy::HUMAN_POLICY,
        })];
        events.extend(filled("PFE", Side::Buy, 2, 10050));
        let listed = [InstrumentPosition {
            instrument_id: "PFE".to_string(),
            side_quantity: Decimal::from(7),
            avg_entry_price: avg,
            current_price: None,
        }];
        let excess = (
            Discrepancy {
                break_id: Uuid::nil(),
                account: ACCOUNT.to_string(),
                instrument: "PFE".to_string(),
                owner: None,
                kind: DiscrepancyKind::QuantityExcess,
                expected: Decimal::from(2),
                actual: Decimal::from(7),
                structure: vec![],
            },
            QuietMark {
                last_order_event: 0,
                venue_cum: Decimal::ZERO,
                in_flight: Decimal::ZERO,
            },
        );
        let t0 = taji_types::clock::now();
        for now in [t0, t0 + jiff::SignedDuration::from_secs(5)] {
            let t = discrepancy::transitions(
                ACCOUNT,
                &discrepancy::open_breaks(&events).unwrap(),
                std::slice::from_ref(&excess),
                now,
                &discrepancy::declared_policies(&events),
                &stadium::reconcile::adoptable_keys(&events, ACCOUNT),
                &listed,
                &BTreeMap::new(),
            );
            events.extend(stamped(
                (discrepancy::to_events(ACCOUNT, now, &t, "alpaca", &BTreeSet::new()).into_iter())
                    .map(|row| event(row.kind))
                    .collect(),
                now,
            ));
        }
        assert!(discrepancy::open_breaks(&events).unwrap().is_empty());
        events
    }

    /// A sell reads the same way a buy does — the net is signed and a position
    /// opened from flat carries its own fill's price.
    #[test]
    fn a_short_is_signed_and_carries_the_same_basis_rule() {
        let events = filled("SMCI", Side::Sell, 200, 4150);
        let book = model(&events, Vec::new()).book(ACCOUNT);

        assert_eq!(book.len(), 1, "{book:?}");
        assert_eq!(book[0].net, Decimal::new(-200, 0));
        assert_eq!(book[0].basis, Some(Decimal::new(4150, 2)));
    }

    /// No pass has reported, so nothing is claimed. The sim arm never leaves
    /// this state: its broker holds only what this root put there.
    #[test]
    fn venue_positions_is_empty_until_a_pass_reports_one() {
        assert!(model(&[], Vec::new()).venue_positions(ACCOUNT).is_empty());
    }

    /// The book adopts what the venue holds. No row of ours explains
    /// it, so its basis and mark are the venue's own figures.
    #[test]
    fn a_venue_held_position_joins_the_book_marked_not_ours() {
        let events = filled("AMD", Side::Buy, 100, 21000);
        let venue = vec![VenuePosition {
            basis: Some(Decimal::new(38705, 2)),
            mark: Some(Decimal::new(390435, 3)),
            ..held("NVDA", Decimal::new(50, 0))
        }];
        let model = model(&events, venue);

        assert_eq!(model.venue_positions(ACCOUNT).len(), 1);
        let book = model.book(ACCOUNT);
        assert_eq!(
            book.iter().map(BookRow::symbol).collect::<Vec<_>>(),
            ["AMD", "NVDA"],
            "sorted by symbol: {book:?}"
        );
        assert!(!book[0].venue_held);
        assert!(book[1].venue_held);
        assert_eq!(book[1].net, Decimal::new(50, 0));
        assert_eq!(book[1].basis, Some(Decimal::new(38705, 2)));
        assert_eq!(book[1].mark, Some(Decimal::new(390435, 3)));
        assert_eq!(book[1].unrealized(), Some(Decimal::new(169250, 3)));
    }

    /// A row of ours is marked at the venue's current price off the last pass,
    /// dated at that pass and `delayed`; never at its fill.
    #[test]
    fn a_row_of_ours_marks_at_the_venues_price_dated_at_its_pass() {
        let events = filled("AMD", Side::Buy, 100, 21000);
        let model = model(&events, Vec::new());
        let at = jiff::Timestamp::from_second(1_790_000_000).unwrap();
        model.venue_held().seat(
            ACCOUNT,
            vec![InstrumentPosition {
                instrument_id: "AMD".to_string(),
                side_quantity: Decimal::from(100),
                avg_entry_price: Some(Decimal::new(21000, 2)),
                current_price: Some(Decimal::new(21250, 2)),
            }],
            at,
        );

        let row = model.book(ACCOUNT).remove(0);
        assert_eq!(row.mark, Some(Decimal::new(21250, 2)));
        assert_eq!(row.as_of, Some(at.as_second()));
        assert_eq!(row.liveness, Some(taji_types::LivenessState::Delayed));
        assert_eq!(row.unrealized(), Some(Decimal::new(250, 0)));
    }

    /// The report is as old as the last pass, so a symbol we have opened since
    /// must not appear twice.
    #[test]
    fn a_symbol_we_now_hold_is_not_repeated_from_a_stale_report() {
        let events = filled("AMD", Side::Buy, 100, 21000);
        let venue = vec![held("AMD", Decimal::new(100, 0))];
        let book = model(&events, venue).book(ACCOUNT);

        assert_eq!(book.len(), 1, "{book:?}");
        assert!(!book[0].venue_held);
    }

    /// An account this model does not serve has no book, rather than an
    /// invented empty one that reads as flat.
    #[test]
    fn an_unserved_account_has_no_book() {
        assert!(model(&[], Vec::new()).book("SOMEONE-ELSE").is_empty());
    }

    fn money(buying_power: &str, asof_utc: i64) -> Money {
        Money {
            cash: Some("1000.00".to_string()),
            equity: "2500.00".to_string(),
            buying_power: Some(buying_power.to_string()),
            regt_buying_power: Some("5000.00".to_string()),
            options_buying_power: None,
            non_marginable_buying_power: None,
            maintenance_margin: None,
            options_level: None,
            shorting_enabled: None,
            asof_utc,
        }
    }

    /// The driver polls every five seconds and a wake refolds the journal, so
    /// only a figure that MOVED is news — and the poll's own timestamp is not a
    /// figure.
    #[test]
    fn money_that_did_not_move_does_not_wake() {
        let table = MoneyTable::default();
        let clock = VenueClock {
            is_open: false,
            next_open: "2026-09-10T09:30:00-04:00".to_string(),
            next_close: "2026-09-10T16:00:00-04:00".to_string(),
            asof_utc: 1_788_465_400,
        };

        assert!(table.set(
            ACCOUNT,
            Some(money("4000.00", 1)),
            None,
            Some(clock.clone())
        ));
        assert!(!table.set(
            ACCOUNT,
            Some(money("4000.00", 1)),
            None,
            Some(clock.clone())
        ));
        assert!(
            !table.set(
                ACCOUNT,
                Some(money("4000.00", 99)),
                None,
                Some(VenueClock {
                    asof_utc: 99,
                    ..clock.clone()
                })
            ),
            "a later poll of the same figures is not news"
        );
        assert!(table.set(ACCOUNT, Some(money("3800.00", 100)), None, None));

        // A venue that would not answer has not said the money is gone.
        assert!(!table.set(ACCOUNT, None, None, None));
        let (held, held_clock) = table.get(ACCOUNT);
        assert_eq!(
            held.expect("the last answer").buying_power.as_deref(),
            Some("3800.00")
        );
        assert!(!held_clock.expect("the last clock").is_open);
        assert_eq!(table.get("SOMEONE-ELSE"), (None, None));
    }

    #[test]
    fn a_failed_read_opens_one_outage_and_a_good_pass_closes_it() {
        let held = VenueHeld::default();
        let first = jiff::Timestamp::from_second(100).unwrap();
        let later = jiff::Timestamp::from_second(160).unwrap();
        assert_eq!(held.refresh_failed(ACCOUNT), None);
        assert!(held.fail(ACCOUNT, first, "timed out".into()));
        assert!(!held.fail(ACCOUNT, later, "timed out".into()), "one outage");
        assert!(
            held.fail(ACCOUNT, later, "refused".into()),
            "new words are news"
        );
        assert_eq!(
            held.refresh_failed(ACCOUNT),
            Some((first, "refused".to_string())),
            "since the outage opened, why the latest read failed"
        );
        held.seat(ACCOUNT, Vec::new(), later);
        assert!(held.refresh_failed(ACCOUNT).is_some(), "a listing alone");
        assert!(held.recovered(ACCOUNT), "a good pass is news");
        assert_eq!(held.refresh_failed(ACCOUNT), None);
        assert!(!held.recovered(ACCOUNT));
    }

    #[test]
    fn an_unspelled_leg_renders_as_its_break_kind() {
        use stadium::discrepancy::{Discrepancy, DiscrepancyKind, QuietMark};
        let events = [event(EventKind::DiscrepancyOpened {
            discrepancy: Discrepancy {
                break_id: taji_types::ids::mint("break"),
                account: ACCOUNT.to_string(),
                instrument: "opt-uuid-1".to_string(),
                owner: None,
                kind: DiscrepancyKind::UnspelledLeg,
                expected: Decimal::ZERO,
                actual: Decimal::ONE,
                structure: Vec::new(),
            },
            quiet: QuietMark {
                last_order_event: 0,
                venue_cum: Decimal::ZERO,
                in_flight: Decimal::ZERO,
            },
        })];
        let rows = breaks(&events, ACCOUNT);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(
            (rows[0].instrument.as_str(), rows[0].kind),
            ("opt-uuid-1", BreakKind::UnspelledLeg)
        );
    }

    const SIM: &str = "taji_sim";

    /// Journal reads answering one fixed stream.
    struct Stream(Vec<Event>);

    impl JournalReads for Stream {
        fn events<'a>(
            &'a self,
            _account: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<Event>, JournalError>> + Send + 'a>> {
            let events = self.0.clone();
            Box::pin(async move { Ok(events) })
        }
    }

    fn seat(name: &str) -> OrderSource {
        OrderSource::Seat(name.to_string())
    }

    fn spxw_call(strike: i64) -> Instrument {
        Instrument::Option {
            root: "SPXW".to_string(),
            expiry: jiff::civil::date(2026, 12, 18),
            strike: Decimal::new(strike, 0),
            right: taji_brokerage::intent::OptionRight::Call,
        }
    }

    /// `events` as `source`'s on the sim account.
    fn on_sim(source: &OrderSource, mut events: Vec<Event>) -> Vec<Event> {
        for e in &mut events {
            e.stream_id = SIM.to_string();
            if let EventKind::IntentReceived { intent } = &mut e.kind {
                intent.account = SIM.to_string();
                intent.source = source.clone();
            }
        }
        events
    }

    /// `source` bought `qty` of `instrument` on the sim account.
    fn bought(source: &OrderSource, instrument: Instrument, qty: i64) -> Vec<Event> {
        on_sim(
            source,
            filled_on(instrument, Side::Buy, Decimal::from(qty), Decimal::ONE),
        )
    }

    /// `source`'s acked order on `instrument` with no fill, and its id.
    fn resting(source: &OrderSource, instrument: Instrument) -> (Uuid, Vec<Event>) {
        let mut events = filled_on(instrument, Side::Buy, Decimal::ONE, Decimal::ONE);
        events.truncate(1);
        let EventKind::IntentReceived { intent } = &events[0].kind else {
            panic!("filled_on opens with its intent");
        };
        let intent_id = intent.intent_id;
        events.push(event(EventKind::OrderAcked {
            intent_id,
            broker: "sim".to_string(),
            order_id: format!("ord-{intent_id}"),
            native_id: None,
        }));
        (intent_id, on_sim(source, events))
    }

    /// `source`'s acked SPXW 6000/6100 call spread with no fill: a claim on
    /// each contract.
    fn spread_rests(source: &OrderSource) -> Vec<Event> {
        let (_, mut events) = resting(source, spxw_call(6000));
        if let EventKind::IntentReceived { intent } = &mut events[0].kind {
            let leg = |strike, side| intent::Leg {
                instrument: spxw_call(strike),
                side,
                ratio: 1,
                effect: None,
            };
            intent.kind = OrderKind::Spread {
                legs: vec![leg(6000, Side::Buy), leg(6100, Side::Sell)],
                qty: Decimal::ONE,
                net: taji_brokerage::intent::NetPrice::Even,
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            };
        }
        events
    }

    /// A row capped on each of `listed` on the sim account, refusing any other.
    fn listing(listed: &[&str]) -> SourceConfig {
        let limits: BTreeMap<String, &str> = listed
            .iter()
            .map(|u| (stadium::gate::position_limit_key(SIM, u), "10"))
            .collect();
        serde_json::from_value(serde_json::json!({
            "kill": false,
            "max_intents_per_minute": 30,
            "notional_cap": "1000",
            "allow": [],
            "position_limits": limits,
            "capped_only": true,
            "max_contracts": "10",
            "max_future_contracts": "10",
            "max_ref_price_age_ms": 5000,
        }))
        .expect("a source row")
    }

    async fn facts_of(events: &[Event], source: &OrderSource, listed: &[&str]) -> Facts {
        let model = ReadModel::new(
            Arc::new(Stream(events.to_vec())),
            Arc::new(NoHalt),
            vec![SIM.to_string()],
            Arc::new(VenueHeld::default()),
        );
        model
            .facts(SIM, source, &listing(listed))
            .await
            .expect("facts")
    }

    fn held_by(positions: &[Position]) -> Vec<(String, Decimal)> {
        let mut held: Vec<_> = positions
            .iter()
            .map(|p| (p.instrument.id(), p.qty))
            .collect();
        held.sort();
        held
    }

    /// Two seats on one account: each is answered its own positions and
    /// working orders alone, as of every row read.
    #[tokio::test]
    async fn facts_split_two_sources_on_one_account() {
        let (a, b) = (seat("desk/a"), seat("desk/b"));
        let mut events = bought(&a, equity("AMD"), 3);
        events.extend(bought(&b, equity("MSFT"), 2));
        let (a_rests, rest) = resting(&a, equity("NVDA"));
        events.extend(rest);
        let (b_rests, rest) = resting(&b, equity("TSLA"));
        events.extend(rest);

        let ours = facts_of(&events, &a, &["AMD", "NVDA"]).await;
        assert_eq!(
            held_by(&ours.positions),
            [("AMD".to_string(), Decimal::from(3))]
        );
        assert_eq!(ours.working, [a_rests]);
        assert_eq!(ours.through, Mark::of(&events, events.len()));

        let theirs = facts_of(&events, &b, &["MSFT", "TSLA"]).await;
        assert_eq!(
            held_by(&theirs.positions),
            [("MSFT".to_string(), Decimal::from(2))]
        );
        assert_eq!(theirs.working, [b_rests]);
    }

    /// On its listed underlyings a source is told another seat's claims, a
    /// spread's contracts by their underlying and a future in either year
    /// spelling, and the positions nobody owns, an option by its underlying;
    /// never its own claim.
    #[tokio::test]
    async fn facts_name_another_owners_claim_and_an_unowned_position() {
        let (a, b) = (seat("desk/a"), seat("desk/b"));
        let es = Instrument::of_symbol("ESZ26").expect("a future");
        let mut events = bought(&a, equity("SPY"), 1);
        events.extend(spread_rests(&b));
        events.extend(bought(&b, es, 1));
        events.extend(bought(&OrderSource::Human, equity("QQQ"), 5));
        events.extend(bought(&OrderSource::Human, spxw_call(5900), 2));

        let facts = facts_of(&events, &a, &["SPY", "SPX", "ESZ6", "QQQ"]).await;
        let theirs = |claim: &str| (claim.to_string(), "seat:desk/b".to_string());
        assert_eq!(
            facts.claims,
            [
                theirs("ESZ26"),
                theirs("SPXW:2026-12-18:C:6000"),
                theirs("SPXW:2026-12-18:C:6100"),
            ]
        );
        assert_eq!(
            held_by(&facts.unowned),
            [
                ("QQQ".to_string(), Decimal::from(5)),
                (spxw_call(5900).id(), Decimal::from(2)),
            ]
        );
    }

    /// Another seat's claims and the positions nobody owns are named only
    /// where the source could trade: off its list, none.
    #[tokio::test]
    async fn facts_name_no_claim_or_unowned_position_outside_the_sources_list() {
        let (a, b) = (seat("desk/a"), seat("desk/b"));
        let mut events = bought(&b, equity("AMD"), 1);
        events.extend(spread_rests(&b));
        events.extend(bought(&OrderSource::Human, equity("MSFT"), 4));
        events.extend(bought(&OrderSource::Human, spxw_call(5900), 2));

        let off = facts_of(&events, &a, &["NVDA"]).await;
        assert_eq!(off.claims, []);
        assert_eq!(off.unowned, []);

        let on = facts_of(&events, &a, &["AMD", "SPX", "MSFT"]).await;
        assert_eq!(on.claims.len(), 3, "{:?}", on.claims);
        assert_eq!(on.unowned.len(), 2, "{:?}", on.unowned);
    }

    /// An exit Taji holds for a seat works for that seat: it is the owner's
    /// working order, and no other source's.
    #[tokio::test]
    async fn an_exits_working_order_is_its_owners() {
        let (a, b) = (seat("desk/a"), seat("desk/b"));
        let mut events = bought(&a, equity("AMD"), 3);
        let (exit, rest) = resting(&OrderSource::Exit(Box::new(a.clone())), equity("AMD"));
        events.extend(rest);
        let (_, rest) = resting(
            &OrderSource::Exit(Box::new(OrderSource::Human)),
            equity("AMD"),
        );
        events.extend(rest);

        assert_eq!(facts_of(&events, &a, &["AMD"]).await.working, [exit]);
        assert!(facts_of(&events, &b, &["AMD"]).await.working.is_empty());
    }
}
