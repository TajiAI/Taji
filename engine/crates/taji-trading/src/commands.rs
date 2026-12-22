//! Block 7: everything a ticket would call, as `OrderSource::Human` or --
//! for an order the agent proposed and the human approved -- `OrderSource::Agent`;
//! and a seat host's three rows, as `OrderSource::Seat`: its order, its
//! discrepancy table and its decision.
//!
//! The commands live on [`TradingRoot`] because the root is the only thing that
//! holds a `StadiumHandle`, and none of them widens what leaves it: a command
//! takes a composed intent or a plain description and gives back an id and a
//! verdict. No broker handle, no credential and no journal writer is nameable
//! through any signature here.
//!
//! The order of operations a ticket runs is compose -> [`TradingRoot::evaluate`]
//! -> place, and it is three calls rather than one on purpose: the verdict a
//! ticket SHOWS and the verdict the actor ENFORCES then concern the same
//! [`HumanIntent`] value, not two intents that merely look alike.

use rust_decimal::Decimal;
use stadium::actor::{CancelOutcome, Filed, ReplaceOutcome, StadiumHandle, SubmitOutcome};
use stadium::discrepancy::DiscrepancyPolicy;
use stadium::event::{EventKind, NewEvent};
use stadium::gate::{RateState, RejectReason};
use stadium::journal::Journal;
use stadium::projection::source_key;
use taji_brokerage::InstrumentClass;
use taji_brokerage::amend::ReplaceRequest;
use taji_brokerage::capabilities::{Holder, Tri};
use taji_brokerage::intent::{
    ChaseEnd, Exec, HedgeRef, Instrument, IntentError, NetPrice, OrderIntent, OrderKind,
    OrderSource, Side,
};
use taji_brokerage::order::Leg;
use uuid::Uuid;

use crate::clearance::Clearance;
use crate::error::{TradingError, core};
use crate::root::TradingRoot;

/// Everything a ticket supplies for one order. `intent_id` and
/// `OrderSource::Human` are absent by design: they are minted by
/// [`HumanOrder::compose`], so a ticket cannot submit as another source or
/// re-use an id.
#[derive(Debug, Clone)]
pub struct HumanOrder {
    pub account: String,
    pub kind: OrderKind,
    /// The price the human saw.
    pub ref_price: Decimal,
    /// When they saw it.
    pub ref_price_asof: jiff::Timestamp,
    /// The underlying's price a hedged option is gated at; a seat's, filled
    /// by [`TradingRoot::stamp`].
    pub hedge_ref: Option<HedgeRef>,
}

/// Everything a seat supplies for one order: no price, which the kernel
/// stamps ([`TradingRoot::stamp`]). It names its seat and the id it derived
/// at [`TradingRoot::place_seat`], where the actor's gate binds it to that
/// seat's `SeatGate` row: its accounts and classes, caps and halts. The seat
/// screens its own instruments and hours before it places.
#[derive(Debug, Clone)]
pub struct SeatOrder {
    pub account: String,
    pub kind: OrderKind,
}

impl HumanOrder {
    pub fn compose(self) -> HumanIntent {
        self.compose_with(OrderSource::Human, taji_types::ids::mint("intent"))
    }

    pub(crate) fn compose_with(self, source: OrderSource, intent_id: Uuid) -> HumanIntent {
        HumanIntent(OrderIntent {
            intent_id,
            account: self.account,
            source,
            ref_price: self.ref_price,
            ref_price_asof: self.ref_price_asof,
            kind: self.kind,
            hedge_ref: self.hedge_ref,
        })
    }
}

/// The ONE `OrderSource::Agent` payload this crate mints.
///
/// Fixed rather than per-session, and that is the whole design: `source_key`
/// turns the payload into the gate's source key, so a per-session payload is a
/// key no boot could allowlist, no bucket could meter and no halt could name.
/// Which session proposed the trade is provenance the app keeps beside the
/// proposal; it is not a routing identity.
pub const AGENT_SOURCE: &str = "taji-agent";

/// The same order, submitted for an agent-authored proposal the human approved.
///
/// The wrapped [`HumanOrder`] is deliberate rather than a duplicated field set:
/// the approved order IS a ticket's order. The human's click is the approval, so
/// it passes the gate as the human's does. All this type changes is the source the
/// journal folds, which is what lets a reader tell an approved proposal from an
/// order the human composed themselves.
#[derive(Debug, Clone)]
pub struct AgentOrder {
    pub order: HumanOrder,
}

impl AgentOrder {
    pub fn compose(self) -> HumanIntent {
        self.order.compose_with(
            OrderSource::Agent(AGENT_SOURCE.to_string()),
            taji_types::ids::mint("intent"),
        )
    }
}

/// A composed intent, `OrderSource::Human` or `OrderSource::Agent`.
///
/// The field is private and [`HumanOrder::compose`] / [`AgentOrder::compose`]
/// are the only constructors, so the source and the id are this crate's to mint.
/// Every command below takes one of these rather than a bare `OrderIntent`.
#[derive(Debug, Clone)]
pub struct HumanIntent(OrderIntent);

impl HumanIntent {
    pub fn intent(&self) -> &OrderIntent {
        &self.0
    }

    pub fn intent_id(&self) -> Uuid {
        self.0.intent_id
    }

    fn parts(self) -> (OrderSource, Uuid, HumanOrder) {
        let i = self.0;
        let order = HumanOrder {
            account: i.account,
            kind: i.kind,
            ref_price: i.ref_price,
            ref_price_asof: i.ref_price_asof,
            hedge_ref: i.hedge_ref,
        };
        (i.source, i.intent_id, order)
    }
}

/// What a place command answers with. The id is carried beside the outcome
/// because `SubmitOutcome::Rejected` does not name one, and a ticket needs the
/// id on every arm to query or cancel.
#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct Placed {
    pub intent_id: Uuid,
    pub outcome: SubmitOutcome,
    /// Taji holds it until its `activate` rule passes; nothing was sent.
    pub held: bool,
}

/// A place's error by phase: whether the submit to the account's actor began.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PlaceError {
    /// Refused before the submit: nothing left for the venue.
    #[error(transparent)]
    Unsent(TradingError),
    /// The submit's own error: the venue may hold the order.
    #[error(transparent)]
    Submit(TradingError),
}

impl From<PlaceError> for TradingError {
    fn from(err: PlaceError) -> Self {
        match err {
            PlaceError::Unsent(err) | PlaceError::Submit(err) => err,
        }
    }
}

/// The advisory render of the risk gate's verdict.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Allowed,
    Refused(RejectReason),
}

impl TradingRoot {
    /// Place, waiting on the record: `StadiumHandle::submit` replies once a
    /// refresh pass has journaled the order's terminal, or after 12 s. The
    /// command for any shape that fills promptly — a market order, or a
    /// marketable limit.
    pub async fn place_market(&self, intent: HumanIntent) -> Result<Placed, TradingError> {
        let cleared = self.cleared(&intent)?;
        Ok(self
            .place_tracked(intent, Track::Terminal, &cleared)
            .await?)
    }

    /// Place a RESTING order of any shape — a limit, a stop, or a bracket whose
    /// entry rests: `StadiumHandle::submit_working` replies at the journaled
    /// `OrderAcked`: an order that will sit on the book has no terminal to
    /// wait for, which is what makes this the command [`TradingRoot::cancel_as`]
    /// has something to cancel.
    pub async fn place_working(&self, intent: HumanIntent) -> Result<Placed, TradingError> {
        let cleared = self.cleared(&intent)?;
        Ok(self.place_tracked(intent, Track::Ack, &cleared).await?)
    }

    fn cleared(&self, intent: &HumanIntent) -> Result<Clearance, TradingError> {
        let OrderIntent {
            intent_id,
            account,
            kind,
            ..
        } = intent.intent();
        (self.exits().clearances()).new_order(account, *intent_id, kind)
    }

    /// [`Self::place_market`] or [`Self::place_working`] by `track`, under the
    /// sender's own clearance, its error told by whether the submit began.
    pub(crate) async fn place_tracked(
        &self,
        intent: HumanIntent,
        track: Track,
        cleared: &Clearance,
    ) -> Result<Placed, PlaceError> {
        let (source, intent_id, order) = intent.parts();
        self.place_phased(source, intent_id, order, track, cleared)
            .await
    }

    /// Cancel a working order as `source`.
    ///
    /// `StadiumHandle::cancel_and_resolve`'s reply is the synchronization
    /// barrier: every non-`Unresolved` `Ok` implies the terminal (and its fills)
    /// is journaled before the caller sees it. There is deliberately no poll
    /// loop beside it — one would be a second, weaker answer to a question this
    /// call has already answered.
    ///
    /// # Errors
    /// `Refused` for an `OrderSource::Seat`, which cancels through the
    /// strategy door ([`crate::strategy::Door::cancel`]).
    pub async fn cancel_as(
        &self,
        source: &OrderSource,
        account: &str,
        intent_id: Uuid,
        reason: &str,
    ) -> Result<CancelOutcome, TradingError> {
        unseated(source)?;
        self.cancel_by(source, account, intent_id, reason).await
    }

    /// [`Self::cancel_as`] as `seat`, on its own intents alone: the
    /// strategy door's cancel, and a hold's.
    pub(crate) async fn cancel_seat(
        &self,
        seat: &str,
        account: &str,
        intent_id: Uuid,
        reason: &str,
    ) -> Result<CancelOutcome, TradingError> {
        let source = OrderSource::Seat(seat.to_string());
        self.cancel_by(&source, account, intent_id, reason).await
    }

    async fn cancel_by(
        &self,
        source: &OrderSource,
        account: &str,
        intent_id: Uuid,
        reason: &str,
    ) -> Result<CancelOutcome, TradingError> {
        if let Some(released) = self.exits().release_activation(source, account, intent_id) {
            return released.map(|()| CancelOutcome::Canceled);
        }
        self.owned_by(source, account, intent_id).await?;
        self.chases().end(intent_id, "cancelled");
        self.exits().end_spread(intent_id, "cancelled");
        self.account_handle(account)?
            .cancel_and_resolve(intent_id, reason)
            .await
            .map_err(core)
    }

    /// Re-price one working order at the venue as `source`: the SAME intent
    /// re-ordered, no second one minted. `at` `None` moves the order's entry;
    /// `Some((t, leg))` that leg of tranche `t`, addressed through the parent
    /// because no intent names a child.
    ///
    /// `StadiumHandle::replace_and_resolve`'s reply is the barrier the cancel's
    /// is: every non-`Unresolved` `Ok` implies the row that states it is
    /// journaled before the caller sees it.
    ///
    /// # Errors
    /// `Refused` for an `OrderSource::Seat`, which reprices through the
    /// strategy door ([`crate::strategy::Door::reprice`]).
    pub async fn replace_as(
        &self,
        source: &OrderSource,
        account: &str,
        intent_id: Uuid,
        at: Option<(usize, Leg)>,
        price: Decimal,
        reason: &str,
    ) -> Result<ReplaceOutcome, TradingError> {
        unseated(source)?;
        let (_, req) = self.replaced(source, account, intent_id, at, price).await?;
        if at.is_none() {
            self.chases().end(intent_id, "repriced");
        }
        (self.account_handle(account)?)
            .replace_and_resolve(intent_id, req, reason)
            .await
            .map_err(core)
    }

    /// [`Self::replace_as`] as `seat`, on its own intents alone: the
    /// strategy door's reprice. Its reprice of its entry or net is held to
    /// the price it was stamped at (`within_stamp`), and the actor holds its
    /// widening replace to its row ([`StadiumHandle::replace_as_seat`]).
    pub(crate) async fn replace_seat(
        &self,
        seat: &str,
        account: &str,
        intent_id: Uuid,
        at: Option<(usize, Leg)>,
        price: Decimal,
        reason: &str,
    ) -> Result<ReplaceOutcome, TradingError> {
        let source = OrderSource::Seat(seat.to_string());
        let (intent, req) = self
            .replaced(&source, account, intent_id, at, price)
            .await?;
        if at.is_none() {
            let per_point = self.read_model().per_point(intent.kind.instrument());
            within_stamp(&intent, price, per_point)?;
            self.chases().end(intent_id, "repriced");
        }
        (self.account_handle(account)?)
            .replace_as_seat(seat, intent_id, req, reason)
            .await
            .map_err(core)
    }

    /// `intent_id`'s order on `account` and the request moving it to
    /// `price`, refused for one Taji holds or `source` does not own.
    async fn replaced(
        &self,
        source: &OrderSource,
        account: &str,
        intent_id: Uuid,
        at: Option<(usize, Leg)>,
        price: Decimal,
    ) -> Result<(OrderIntent, ReplaceRequest), TradingError> {
        if self.exits().holds_activation(account, intent_id) {
            return Err(TradingError::Config(
                "held by Taji; cancel and place again".into(),
            ));
        }
        let intent = (self.owned_by(source, account, intent_id).await?).ok_or_else(|| {
            TradingError::Config(format!("{intent_id} is not an order on {account}"))
        })?;
        let mut req = replace_request(&intent.kind, at, price)?;
        req.source = Some(source.clone());
        Ok((intent, req))
    }

    /// A seat's order: `order` as `OrderSource::Seat(seat)` under
    /// the id its seat derived, stamped by [`Self::stamp`], answered at the
    /// journaled ack as [`Self::place_working`] is. An id this seat already
    /// journaled on the account keeps its journaled stamp, read off the
    /// journal and not the read model, which may not have folded it yet, so
    /// a quote outage never turns a replay into a refusal.
    ///
    /// # Errors
    /// A journal that cannot be read; the stamp's refusal, before anything is
    /// journaled; else [`Self::place_as`]'s.
    pub(crate) async fn place_seat(
        &self,
        seat: &str,
        intent_id: Uuid,
        order: SeatOrder,
    ) -> Result<Placed, TradingError> {
        let source = OrderSource::Seat(seat.to_string());
        let filed = self.account_handle(&order.account)?.filed(intent_id);
        let journaled = match filed.await.map_err(core)? {
            Some(Filed::Received(i)) if i.source == source => Some(i),
            _ => None,
        };
        let cleared = match &journaled {
            Some(_) => Clearance::exempt(),
            None => {
                (self.exits().clearances()).new_order(&order.account, intent_id, &order.kind)?
            }
        };
        let (ref_price, ref_price_asof, hedge_ref) = match journaled {
            Some(i) => (i.ref_price, i.ref_price_asof, i.hedge_ref),
            None => self.stamp(&order.account, &order.kind).await?,
        };
        let order = HumanOrder {
            account: order.account,
            kind: order.kind,
            ref_price,
            ref_price_asof,
            hedge_ref,
        };
        self.place_as(source, intent_id, order, Track::Ack, &cleared)
            .await
    }

    /// The price a source's `kind` on `account` is capped on, when it was
    /// read, and a hedged option's underlying reference: at least the worst
    /// price the order can reach without passing the gate again. A single
    /// instrument's is the sided reference off a trusted book (the account's
    /// own venue's; on sim the hub's feed the sim fills on), raised to every
    /// price it states and its chase's cap, in rule 4's units for its class;
    /// an open option spread's its max loss at its chase's cap per share, read
    /// off nothing; an all-close option spread's its own net or cap.
    ///
    /// # Errors
    /// `Refused` for an order nothing prices; nothing reaches the actor.
    pub(crate) async fn stamp(
        &self,
        account: &str,
        kind: &OrderKind,
    ) -> Result<(Decimal, jiff::Timestamp, Option<HedgeRef>), TradingError> {
        let pin = stamp_pin(self.arm(account), account)?;
        if let Some((_, reason)) = taji_brokerage::intent::untradable_reason(kind) {
            return Err(TradingError::Refused(reason));
        }
        if let OrderKind::Spread { chase, .. } = kind {
            // Only a spread walks past its cap; any other kind rests there.
            if chase.as_ref().is_some_and(|c| c.then == ChaseEnd::Cross) {
                return Err(TradingError::Refused(
                    "a source's spread chase ends at its cap".into(),
                ));
            }
            if matches!(
                kind.class(),
                InstrumentClass::Future | InstrumentClass::FutureOption
            ) {
                return Err(TradingError::Refused(
                    "a source's future spread has no stamp rule yet".into(),
                ));
            }
        }
        self.priced(account, kind).await?;
        let (price, at, hedge) = match kind {
            OrderKind::Spread { .. } => (spread_stamp(kind)?, self.now(), None),
            OrderKind::Order { instrument, .. } => {
                let hub = &**self.hub();
                let book = crate::model::stamp_book(hub, &instrument.id(), pin).await?;
                let per_point = self.read_model().per_point(instrument);
                let hedge = match instrument {
                    Instrument::Option { root, .. } if kind.hedged() => {
                        let underlying = taji_brokerage::chain::underlying_of(root);
                        let under = crate::model::stamp_book(hub, underlying, pin).await?;
                        Some(HedgeRef {
                            price: under.last.map_or(under.ask, |last| last.max(under.ask)),
                            asof: under.at,
                        })
                    }
                    _ => None,
                };
                (single_stamp(kind, &book, per_point)?, book.at, hedge)
            }
        };
        if price <= Decimal::ZERO {
            return Err(TradingError::Refused(format!(
                "no price for {}",
                kind.instrument().id()
            )));
        }
        Ok((price, at, hedge))
    }

    /// Journal the discrepancy table seat `seat` declared on
    /// `account`, at the root's clock; refused unless it is seated there.
    pub(crate) async fn declare_policy(
        &self,
        seat: &str,
        account: &str,
        policy: DiscrepancyPolicy,
    ) -> Result<(), TradingError> {
        let source = OrderSource::Seat(seat.to_string());
        self.seated_on(&source, account)?;
        let row = EventKind::PolicyDeclared {
            source: source_key(&source),
            policy,
        };
        self.append_seat_row(account, self.now(), row).await
    }

    /// Journal a seat's decision at `at`, before any intent of it is sent;
    /// refused unless it is seated on `account`.
    pub(crate) async fn journal_decision(
        &self,
        seat: &str,
        account: &str,
        at: jiff::Timestamp,
        decision_id: String,
        decision: String,
        detail: serde_json::Value,
    ) -> Result<(), TradingError> {
        let source = OrderSource::Seat(seat.to_string());
        self.seated_on(&source, account)?;
        let row = EventKind::SeatDecision {
            source,
            decision_id,
            decision,
            detail,
        };
        self.append_seat_row(account, at, row).await
    }

    /// `Refused` unless the gate holds a row for `source` admitting `account`
    /// for some class: the row a placement of it is gated on (rules 1 and 2).
    fn seated_on(&self, source: &OrderSource, account: &str) -> Result<(), TradingError> {
        let seated = self.advisory_gate().row(source).is_some_and(|row| {
            InstrumentClass::ALL
                .into_iter()
                .any(|class| row.admits(account, class))
        });
        if seated {
            Ok(())
        } else {
            Err(TradingError::Refused(format!(
                "{} has no gate on {account}",
                source_key(source)
            )))
        }
    }

    async fn append_seat_row(
        &self,
        account: &str,
        at: jiff::Timestamp,
        kind: EventKind,
    ) -> Result<(), TradingError> {
        self.journal()
            .append_money(&[NewEvent::new(account.to_string(), at, kind)])
            .await
            .map_err(core)
            .map(drop)
    }

    /// `intent_id`'s intent on `account`, if any: a seat acts on its own
    /// intents alone; every other source on any. Read off the view refolded
    /// now, which holds an order placed an instant before.
    async fn owned_by(
        &self,
        source: &OrderSource,
        account: &str,
        intent_id: Uuid,
    ) -> Result<Option<OrderIntent>, TradingError> {
        let intent = (self.read_model().refolded(account).await)
            .and_then(|view| view.orders.get(&intent_id).map(|o| o.intent.clone()));
        match source {
            OrderSource::Seat(id) if intent.as_ref().map(|i| &i.source) != Some(source) => {
                Err(TradingError::Config(format!("{intent_id} is not {id}'s")))
            }
            _ => Ok(intent),
        }
    }

    /// Render the gate's verdict on `intent` WITHOUT submitting it.
    ///
    /// Advisory and enforced cannot disagree by construction: this calls
    /// `stadium::gate::RiskGate::evaluate` — the same pure function the actor
    /// calls — on a gate built from the same `GateConfig` the actors hold
    /// ([`Self::set_rows`] swaps it after theirs), over projections refolded
    /// from the same journal read the actor performs.
    ///
    /// Two things it deliberately does not answer, named so a caller reads it
    /// correctly rather than assuming a wider guarantee:
    ///
    /// - The admission HALT check sits ABOVE the gate in the actor, so a halted
    ///   account refuses an intent this renders `Allowed`.
    ///   [`crate::ReadModel::halt`] is the query for that.
    /// - Rule 3's token bucket is owned by the actor task and is not readable
    ///   from here, so this spends from a FRESH one. An advisory render cannot
    ///   know how many tokens the enforcing bucket has left.
    pub async fn evaluate(&self, intent: &HumanIntent) -> Result<Verdict, TradingError> {
        let proj = self
            .read_model()
            .projections(&intent.0.account)
            .await
            .map_err(core)?;
        let mut rate = RateState::default();
        Ok(
            match self
                .advisory_gate()
                .evaluate(&intent.0, self.now(), Some(&proj), &mut rate)
            {
                Ok(()) => Verdict::Allowed,
                Err(reason) => Verdict::Refused(reason),
            },
        )
    }

    /// Place `order` as `source` under `intent_id`: the one path every
    /// source's order takes to its account's actor. A human's and an agent's
    /// arrive composed ([`HumanOrder::compose`]); a seat's carries the id
    /// its seat derived, on the account its gate row fixes, never routed. An
    /// [`taji_brokerage::intent::untradable`] one is refused before any venue
    /// call. An `activate` rule Taji holds ([`Holder::Taji`]: one the
    /// account's venue does not hold, or one naming a `judge`) is held by
    /// [`crate::exits::Exits`] once its live price is read short of it, not
    /// sent; a seat's is refused until the seat path holds one. `cleared` is
    /// the sender's leave to go beside a close ([`crate::clearance`]).
    pub(crate) async fn place_as(
        &self,
        source: OrderSource,
        intent_id: Uuid,
        order: HumanOrder,
        track: Track,
        cleared: &Clearance,
    ) -> Result<Placed, TradingError> {
        Ok(self
            .place_phased(source, intent_id, order, track, cleared)
            .await?)
    }

    /// [`Self::place_as`], its error told by whether the submit began.
    pub(crate) async fn place_phased(
        &self,
        source: OrderSource,
        intent_id: Uuid,
        order: HumanOrder,
        track: Track,
        _cleared: &Clearance,
    ) -> Result<Placed, PlaceError> {
        use PlaceError::Unsent;
        if let Some((_, reason)) = taji_brokerage::intent::untradable_reason(&order.kind) {
            return Err(Unsent(TradingError::Refused(reason)));
        }
        self.priced(&order.account, &order.kind)
            .await
            .map_err(Unsent)?;
        self.chaseable(&order.account, &order.kind)
            .map_err(Unsent)?;
        let handle = self.account_handle(&order.account).map_err(Unsent)?.clone();
        let held = self.holder(&order.account, &order.kind) == Ok(Holder::Taji);
        if held && matches!(source, OrderSource::Seat(_)) {
            return Err(Unsent(TradingError::Unsupported(format!(
                "{} does not hold activate for a seat",
                order.account
            ))));
        }
        let intent = OrderIntent {
            intent_id,
            account: order.account,
            source,
            ref_price: order.ref_price,
            ref_price_asof: order.ref_price_asof,
            kind: order.kind,
            hedge_ref: order.hedge_ref,
        };
        if held {
            self.exits().activate(intent, track).await.map_err(Unsent)?;
            return Ok(Placed {
                intent_id,
                outcome: SubmitOutcome::Accepted { intent_id },
                held: true,
            });
        }
        let (account, kind, source) = (
            intent.account.clone(),
            intent.kind.clone(),
            intent.source.clone(),
        );
        // A held activation a cancel released after it passed sends nothing.
        if !self.exits().sends(intent_id) {
            return Err(Unsent(TradingError::Refused(format!(
                "{intent_id} was cancelled before it was sent"
            ))));
        }
        // Supervised before the submit, so no read meets an order whose exits
        // look unsupervised; undone only on an answer that no order exists (an
        // error may rest one reconcile adopts), and nothing sent where a leg
        // streams no live quotes to judge them on.
        let registered = (self.exits())
            .supervise(&account, intent_id, source, &kind)
            .map_err(Unsent)?;
        let outcome = match track {
            Track::Terminal => handle.submit(intent).await,
            Track::Ack => handle.submit_working(intent).await,
        };
        let refused = matches!(
            outcome,
            Ok(SubmitOutcome::Rejected(_) | SubmitOutcome::WireRejected { .. })
                | Err(stadium::StadiumError::NeverSent)
        );
        if registered && refused {
            self.exits().unsupervise(intent_id);
        }
        let accepted = matches!(outcome, Ok(SubmitOutcome::Accepted { .. }));
        let outcome = outcome.map_err(|e| PlaceError::Submit(core(e)))?;
        if accepted {
            self.chases().start(
                handle,
                self.read_model().clone(),
                self.exits().clone(),
                account,
                intent_id,
                kind,
            );
        }
        Ok(Placed {
            intent_id,
            outcome,
            held: false,
        })
    }

    /// A chase on a venue that declares it replaces no order of the class is
    /// refused at the door, never silently dropped; `Unverified` is chased, and
    /// its first refusal ends it.
    ///
    /// # Errors
    /// `ChaseUnsupported` naming the account and the class.
    pub(crate) fn chaseable(&self, account: &str, kind: &OrderKind) -> Result<(), TradingError> {
        let class = kind.class();
        if kind.chase().is_some()
            && self
                .declared(account)
                .is_some_and(|d| d.replaces_class(class) == Tri::No)
        {
            return Err(TradingError::Intent(IntentError::ChaseUnsupported {
                handle: account.to_string(),
                class,
            }));
        }
        Ok(())
    }

    fn account_handle(&self, account: &str) -> Result<&StadiumHandle, TradingError> {
        self.handle(account)
            .ok_or_else(|| TradingError::UnknownAccount(account.to_string()))
    }
}

/// What ONE reprice asks the venue to move, from the order's own shape.
///
/// The shape decides which price moves; nothing else here may. `at` `None`
/// moves the addressed order itself — a plain equity limit or stop, or a
/// bracket's or OTO's entry — and `Some((t, leg))` that leg of tranche `t`,
/// addressed through the parent because no intent names a child: a bracket's
/// or OTO's exits, or an OCO's take-profit and stop. An OTO holds no take.
/// `Refused` for a seat: it acts through the strategy door alone.
fn unseated(source: &OrderSource) -> Result<(), TradingError> {
    match source {
        OrderSource::Seat(_) => Err(TradingError::Refused(
            "a seat acts through the strategy door".into(),
        )),
        _ => Ok(()),
    }
}

pub(crate) fn replace_request(
    kind: &OrderKind,
    at: Option<(usize, Leg)>,
    price: Decimal,
) -> Result<ReplaceRequest, TradingError> {
    // A spread's `price` is in its own words; the venue takes it signed as
    // its net quote is, a credit negative.
    if let (OrderKind::Spread { net, .. }, None) = (kind, at) {
        let signed = match net {
            NetPrice::Credit(_) => -price,
            _ => price,
        };
        return ReplaceRequest::new(None, Some(signed), None)
            .map_err(|err| TradingError::Config(err.to_string()));
    }
    let tranches = kind.tranches();
    let class = kind.class();
    // An entry reprices on an equity or future with at most one tranche, and on
    // an option or future option with none; a crypto entry never.
    let entry = match class {
        InstrumentClass::Equity | InstrumentClass::Future => tranches.len() <= 1,
        InstrumentClass::Option | InstrumentClass::FutureOption => tranches.is_empty(),
        _ => false,
    };
    let (limit_price, stop_price) = match (kind.entry(), at) {
        (Some(exec), None) if entry => match (class, exec) {
            (_, Exec::Limit(_)) => (Some(price), None),
            (_, Exec::Stop(_)) => (None, Some(price)),
            (
                InstrumentClass::Equity | InstrumentClass::Future | InstrumentClass::FutureOption,
                Exec::Mit(_),
            ) => (None, Some(price)),
            // A touched limit's limit and a trail-limit's stop, an equity's alone.
            (InstrumentClass::Equity, Exec::Lit { .. }) => (Some(price), None),
            (InstrumentClass::Equity, Exec::TrailingStopLimit { .. }) => (None, Some(price)),
            _ => {
                return Err(TradingError::Config(
                    "not a limit or stop to reprice".into(),
                ));
            }
        },
        (_, Some((t, Leg::Take))) if tranches.get(t).is_some_and(|t| t.take.is_some()) => {
            (Some(price), None)
        }
        (_, Some((t, Leg::Stop))) if t < tranches.len() => (None, Some(price)),
        (_, at) => {
            return Err(TradingError::Config(match at {
                None => "not an order to reprice".to_string(),
                Some((t, leg)) => format!("not a bracket holding a {leg:?} leg at tranche {t}"),
            }));
        }
    };
    let mut req = ReplaceRequest::new(at.map(|(_, leg)| leg), limit_price, stop_price)
        .map_err(|err| TradingError::Config(err.to_string()))?;
    // A member of a fanned-out composite is named; a single group is the group.
    req.tranche = at.filter(|_| tranches.len() > 1).map(|(t, _)| t as u32);
    Ok(req)
}

/// The provider a source's order on `account` is stamped off: its venue's,
/// or `None` on sim, whose fills read the hub's own feed.
///
/// # Errors
/// `UnknownAccount` with no arm; `Refused` on a venue serving Taji no quotes.
pub(crate) fn stamp_pin(
    arm: Option<crate::config::Arm>,
    account: &str,
) -> Result<Option<taji_brokerage::ProviderId>, TradingError> {
    match arm {
        None => Err(TradingError::UnknownAccount(account.to_string())),
        Some(crate::config::Arm::Sim) => Ok(None),
        Some(crate::config::Arm::Venue { venue, .. }) => crate::venues::provider(venue)
            .map(Some)
            .ok_or_else(|| {
                TradingError::Refused(format!(
                    "{account}: {venue} serves Taji no quotes, so no source's order there can be priced"
                ))
            }),
    }
}

/// An option spread's stamp, per share, read off nothing: an open one's max
/// loss at the worse of its net and its chase's cap; an all-close one's own
/// net or cap.
///
/// # Errors
/// `Refused` for a shape the gate cannot bound, or an even close.
pub(crate) fn spread_stamp(kind: &OrderKind) -> Result<Decimal, TradingError> {
    use stadium::gate::{defined_risk_max_loss, multiplier_of};
    let refused = |reason: RejectReason| TradingError::Refused(reason.to_string());
    let OrderKind::Spread { net, chase, .. } = kind else {
        return Err(TradingError::Refused(
            "an order is stamped off its book".into(),
        ));
    };
    let cap = chase.as_ref().map(|c| c.cap);
    if stadium::projection::is_all_close(kind) {
        return match net {
            NetPrice::Credit(px) | NetPrice::Debit(px) => Ok(cap.map_or(*px, |cap| cap.max(*px))),
            NetPrice::Even => {
                cap.ok_or_else(|| TradingError::Refused("an even close states no price".into()))
            }
        };
    }
    // A credit ladder's max loss grows as it concedes credit: the worst is
    // at its cap, in the variant `chase_start` reads it.
    let mut worst = kind.clone();
    if let (OrderKind::Spread { net, .. }, Some(cap)) = (&mut worst, cap) {
        *net = match net {
            NetPrice::Credit(_) => NetPrice::Credit(cap),
            NetPrice::Debit(_) | NetPrice::Even => NetPrice::Debit(cap),
        };
    }
    let loss = defined_risk_max_loss(kind)
        .map_err(refused)?
        .max(defined_risk_max_loss(&worst).map_err(refused)?);
    let multiplier = multiplier_of(kind.instrument()).map_err(refused)?;
    (loss.checked_div(multiplier))
        .filter(|per_share| per_share.checked_mul(multiplier) == Some(loss))
        .ok_or_else(|| {
            TradingError::Refused(format!(
                "a max loss of {loss} is no exact price per share at {multiplier}"
            ))
        })
}

/// Whether `price`, a seat's new price for `intent`'s entry or net in the
/// order's own words, is within the price the order was stamped at: an open
/// option spread's max loss at it within its stamped max loss, a future's
/// unbounded by price (rule 4 counts its contracts), any other at most its
/// stamp, a future option's in dollars per contract at `per_point`.
///
/// # Errors
/// `Refused` naming the stamp: to pass it a seat places a new order.
pub(crate) fn within_stamp(
    intent: &OrderIntent,
    price: Decimal,
    per_point: Option<Decimal>,
) -> Result<(), TradingError> {
    use stadium::gate::{defined_risk_max_loss, multiplier_of};
    let refused = |reason: RejectReason| TradingError::Refused(reason.to_string());
    let stamp = intent.ref_price;
    let past = || {
        TradingError::Refused(format!(
            "{price} is past {stamp}, the price {} was capped at; place a new order",
            intent.intent_id
        ))
    };
    let kind = &intent.kind;
    let within = match kind {
        OrderKind::Spread { .. } if kind.class() == InstrumentClass::Future => true,
        OrderKind::Spread { .. } if !stadium::projection::is_all_close(kind) => {
            let mut moved = kind.clone();
            if let OrderKind::Spread { net, .. } = &mut moved {
                *net = match net {
                    NetPrice::Credit(_) => NetPrice::Credit(price),
                    NetPrice::Debit(_) | NetPrice::Even => NetPrice::Debit(price),
                };
            }
            let multiplier = multiplier_of(kind.instrument()).map_err(refused)?;
            let loss = defined_risk_max_loss(&moved).map_err(refused)?;
            stamp.checked_mul(multiplier).is_some_and(|cap| loss <= cap)
        }
        OrderKind::Order {
            instrument: Instrument::Future { .. },
            ..
        } => true,
        OrderKind::Order {
            instrument: Instrument::FutureOption { contract },
            ..
        } => {
            let per_point = per_point.ok_or_else(|| {
                TradingError::Refused(format!(
                    "{contract}: the venue has not stated its point value"
                ))
            })?;
            price.checked_mul(per_point).is_some_and(|px| px <= stamp)
        }
        _ => price <= stamp,
    };
    if within { Ok(()) } else { Err(past()) }
}

/// A single instrument's stamp off `book`: a buy's larger of the ask and the
/// last, a sell's of the bid and the last, raised to every price the order
/// states and its chase's cap; a future option's in dollars per contract,
/// times `per_point`.
///
/// # Errors
/// `Refused` for a future option with no point value.
pub(crate) fn single_stamp(
    kind: &OrderKind,
    book: &crate::model::Book,
    per_point: Option<Decimal>,
) -> Result<Decimal, TradingError> {
    let OrderKind::Order {
        instrument,
        side,
        entry,
        exits,
        chase,
        ..
    } = kind
    else {
        return Err(TradingError::Refused(
            "a spread is stamped off its own terms".into(),
        ));
    };
    // It triggers a trail off wherever the market goes, so no price of now bounds its fill.
    if matches!(
        entry,
        Some(Exec::TrailingStop(_) | Exec::TrailingStopLimit { .. })
    ) {
        return Err(TradingError::Refused(
            "a source's trailing entry has no stamp rule yet".into(),
        ));
    }
    let quoted = match side {
        Side::Buy => book.ask,
        Side::Sell => book.bid,
    };
    let stated = (entry.iter().filter_map(stadium::gate::stated_price))
        .chain(
            (exits.iter())
                .flat_map(|t| [t.take, Some(t.stop.price), t.stop.limit])
                .flatten(),
        )
        .chain(chase.as_ref().map(|c| c.cap));
    let price = (book.last.into_iter())
        .chain(stated)
        .fold(quoted, Decimal::max);
    match instrument {
        Instrument::FutureOption { contract } => per_point
            .and_then(|per_point| price.checked_mul(per_point))
            .ok_or_else(|| {
                TradingError::Refused(format!(
                    "{contract}: the venue has not stated its point value"
                ))
            }),
        _ => Ok(price),
    }
}

/// How far a place tracks before replying — `StadiumHandle`'s two submit doors,
/// named at the one site that chooses between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Track {
    Terminal,
    Ack,
}

#[cfg(test)]
mod tests {
    use stadium::halt::{HaltController, HaltScope, HaltTaxonomy};
    use taji_brokerage::intent::{Instrument, Side, Tif};

    use super::*;
    use taji_brokerage::EquitySession;

    fn order() -> HumanOrder {
        HumanOrder {
            hedge_ref: None,
            account: "alpaca_paper_0000".to_string(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AMD".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::new(400, 0),
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
            ref_price: Decimal::new(21240, 2),
            ref_price_asof: taji_types::clock::now(),
        }
    }

    /// A seat's order is its own the moment the journal holds it, before the
    /// refold that append woke has run: on this one thread it has not.
    #[tokio::test]
    async fn a_seats_order_is_its_own_before_the_read_model_refolds() {
        use crate::root::tests::{ACCOUNT, breakout, rows_root};
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let seat = OrderSource::Seat("desk/breakout".into());
        let id = taji_types::ids::mint("intent");
        let intent = HumanOrder {
            account: ACCOUNT.to_string(),
            ..order()
        }
        .compose_with(seat.clone(), id)
        .0;
        let row = NewEvent::new(
            ACCOUNT,
            taji_types::clock::now(),
            EventKind::IntentReceived { intent },
        );
        root.seed(&[row])
            .await
            .expect("the journal takes the intent");
        let owned = root.owned_by(&seat, ACCOUNT, id).await;
        assert!(owned.is_ok(), "{owned:?}");
    }

    /// A seat acts on its own intents alone: the human's resting limit
    /// is refused to it, and still cancels as the human's.
    #[tokio::test]
    async fn a_seat_may_not_cancel_a_human_order() {
        let dir = tempfile::tempdir().unwrap();
        let account = order().account;
        // The sim rests an equity order only where the hub streams one live.
        let root = TradingRoot::boot(&crate::config::TradingConfig {
            carry: Some(crate::config::Carry::hub(crate::hub::Hub::quiet(
                tokio::runtime::Handle::current(),
            ))),
            state_dir: dir.path().to_path_buf(),
            vault: None,
            egress: taji_brokerage::egress::Egress::new(),
            accounts: vec![crate::config::AccountConfig {
                account: account.clone(),
                arm: crate::config::Arm::Sim,
                hash: String::new(),
                tail: String::new(),
            }],
            reconcile_cadence: std::time::Duration::from_secs(3600),
            seat_gates: Vec::new(),
            signed_holds: Vec::new(),
        })
        .await
        .expect("the sim arm boots");
        let mut resting = order();
        if let OrderKind::Order { entry, .. } = &mut resting.kind {
            *entry = Some(Exec::Limit(Decimal::new(100, 0)));
        }
        let placed = root
            .place_working(resting.compose())
            .await
            .expect("the actor answers");
        assert!(
            matches!(placed.outcome, SubmitOutcome::Accepted { .. }),
            "{placed:?}"
        );
        let id = placed.intent_id;

        match root
            .cancel_seat("desk/breakout", &account, id, "seat")
            .await
        {
            Err(TradingError::Config(why)) => {
                assert_eq!(why, format!("{id} is not desk/breakout's"))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            root.cancel_as(&OrderSource::Human, &account, id, "cancel")
                .await
                .expect("the human cancels"),
            CancelOutcome::Canceled
        );
    }

    /// A continuous future is refused `continuous` by `place_as` itself,
    /// whoever calls it: a human's resting limit and an exit's market never
    /// reach the actor or the sim.
    #[tokio::test]
    async fn an_order_on_a_continuous_future_is_refused_at_the_place() {
        let dir = tempfile::tempdir().unwrap();
        let account = order().account;
        let root = TradingRoot::boot(&crate::config::TradingConfig {
            carry: Some(crate::config::Carry::hub(crate::hub::Hub::quiet(
                tokio::runtime::Handle::current(),
            ))),
            state_dir: dir.path().to_path_buf(),
            vault: None,
            egress: taji_brokerage::egress::Egress::new(),
            accounts: vec![crate::config::AccountConfig {
                account: account.clone(),
                arm: crate::config::Arm::Sim,
                hash: String::new(),
                tail: String::new(),
            }],
            reconcile_cadence: std::time::Duration::from_secs(3600),
            seat_gates: Vec::new(),
            signed_holds: Vec::new(),
        })
        .await
        .expect("the sim arm boots");
        let on_es = |entry: Exec| {
            let mut es = order();
            if let OrderKind::Order {
                instrument,
                entry: e,
                ..
            } = &mut es.kind
            {
                *instrument = Instrument::Equity {
                    symbol: "@ES".into(),
                };
                *e = Some(entry);
            }
            es
        };
        let refused =
            "refused: @ES is a continuous future, not a contract; name a dated one (ESZ26)";
        let resting = root
            .place_working(on_es(Exec::Limit(Decimal::new(5_000, 0))).compose())
            .await;
        assert_eq!(resting.expect_err("refused").to_string(), refused);
        let exit = OrderSource::Exit(Box::new(OrderSource::Human));
        let closing = root
            .place_as(
                exit,
                taji_types::ids::mint("intent"),
                on_es(Exec::Market),
                Track::Terminal,
                &Clearance::exempt(),
            )
            .await;
        assert_eq!(closing.expect_err("refused").to_string(), refused);
        let intents = stadium::journal::Journal::events_since(&**root.journal(), &account, None)
            .await
            .expect("the journal reads")
            .into_iter()
            .filter(|e| matches!(e.kind, stadium::event::EventKind::IntentReceived { .. }))
            .count();
        assert_eq!(intents, 0, "nothing reached the actor");
    }

    const UNSEATED: &str = "sim_unseated";
    const SEATED: &str = "sim_seated";

    /// Two sim accounts, `desk/breakout` seated on [`SEATED`] alone.
    async fn seated_root(dir: &std::path::Path) -> std::sync::Arc<TradingRoot> {
        booted(dir, None).await
    }

    /// `desk/breakout`'s row on [`SEATED`]: one AMD share under $1,000.
    fn seated_row() -> crate::config::SeatGate {
        use stadium::gate::{SourceConfig, allow_entry, position_limit_key};
        crate::config::SeatGate {
            source: OrderSource::Seat("desk/breakout".into()),
            account: SEATED.to_string(),
            gate: SourceConfig {
                kill: false,
                expires: None,
                max_intents_per_minute: 30,
                notional_cap: Decimal::new(1_000, 0),
                allow: vec![allow_entry(SEATED, InstrumentClass::Equity)],
                position_limits: [(position_limit_key(SEATED, "AMD"), Decimal::ONE)].into(),
                max_contracts: Decimal::ONE,
                max_future_contracts: Decimal::ONE,
                max_ref_price_age_ms: 5_000,
                capped_only: true,
                hours: None,
            },
        }
    }

    /// [`seated_root`] with `down`, when named, on a venue that does not bind.
    async fn booted(dir: &std::path::Path, down: Option<&str>) -> std::sync::Arc<TradingRoot> {
        booted_with(dir, down, seated_row()).await
    }

    /// [`booted`] with `row` in force.
    async fn booted_with(
        dir: &std::path::Path,
        down: Option<&str>,
        row: crate::config::SeatGate,
    ) -> std::sync::Arc<TradingRoot> {
        let sim = |account: &str| crate::config::AccountConfig {
            account: account.to_string(),
            arm: if down == Some(account) {
                crate::config::Arm::Venue {
                    venue: crate::venues::standin::first(),
                    env: crate::config::Env::Paper,
                }
            } else {
                crate::config::Arm::Sim
            },
            hash: String::new(),
            tail: String::new(),
        };
        TradingRoot::boot(&crate::config::TradingConfig {
            carry: Some(crate::config::Carry::hub(crate::hub::Hub::quiet(
                tokio::runtime::Handle::current(),
            ))),
            state_dir: dir.to_path_buf(),
            vault: None,
            egress: taji_brokerage::egress::Egress::new(),
            accounts: vec![sim(UNSEATED), sim(SEATED)],
            reconcile_cadence: std::time::Duration::from_secs(3600),
            seat_gates: vec![row],
            signed_holds: Vec::new(),
        })
        .await
        .expect("the sim arms boot")
    }

    /// The kinds of `account`'s rows that `desk/breakout` wrote.
    async fn orb_rows(root: &TradingRoot, account: &str) -> Vec<&'static str> {
        use stadium::event::EventKind;
        let breakout = OrderSource::Seat("desk/breakout".into());
        root.read_model()
            .events(account)
            .await
            .expect("the journal reads")
            .iter()
            .filter(|e| match &e.kind {
                EventKind::PolicyDeclared { source, .. } => *source == source_key(&breakout),
                EventKind::SeatDecision { source, .. } => *source == breakout,
                _ => false,
            })
            .map(|e| e.kind.discriminant())
            .collect()
    }

    /// A seat declares a discrepancy table only where it is seated: on
    /// an account its row does not admit, refused and not journaled.
    #[tokio::test]
    async fn a_policy_from_a_seat_with_no_gate_on_the_account_is_refused_unjournaled() {
        let dir = tempfile::tempdir().unwrap();
        let root = seated_root(dir.path()).await;
        let policy = stadium::discrepancy::HUMAN_POLICY;
        match root.declare_policy("desk/breakout", UNSEATED, policy).await {
            Err(TradingError::Refused(why)) => {
                assert_eq!(why, format!("seat:desk/breakout has no gate on {UNSEATED}"))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(orb_rows(&root, UNSEATED).await, Vec::<&str>::new());
        root.declare_policy("desk/breakout", SEATED, policy)
            .await
            .expect("seated, it journals");
        assert_eq!(orb_rows(&root, SEATED).await, ["PolicyDeclared"]);
    }

    /// A seat's decision journals only where it is seated: on an account
    /// its row does not admit, refused and not journaled.
    #[tokio::test]
    async fn a_decision_from_a_seat_with_no_gate_on_the_account_is_refused_unjournaled() {
        let dir = tempfile::tempdir().unwrap();
        let root = seated_root(dir.path()).await;
        let decide = |account: &'static str| {
            root.journal_decision(
                "desk/breakout",
                account,
                root.now(),
                format!("{account}/desk/breakout/1"),
                "acted".into(),
                serde_json::json!({}),
            )
        };
        match decide(UNSEATED).await {
            Err(TradingError::Refused(why)) => {
                assert_eq!(why, format!("seat:desk/breakout has no gate on {UNSEATED}"))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(orb_rows(&root, UNSEATED).await, Vec::<&str>::new());
        decide(SEATED).await.expect("seated, it journals");
        assert_eq!(orb_rows(&root, SEATED).await, ["SeatDecision"]);
    }

    /// One AMD at 100 on `account`: it rests, and a seat's row admits it.
    fn resting_on(account: &str) -> HumanOrder {
        let mut resting = order();
        resting.account = account.to_string();
        if let OrderKind::Order { entry, qty, .. } = &mut resting.kind {
            *entry = Some(Exec::Limit(Decimal::new(100, 0)));
            *qty = Decimal::ONE;
        }
        resting
    }

    /// [`resting_on`] as a seat places it, AMD quoted 99 to 100 at `root`'s
    /// now: stamped at 100.
    fn seat_on(root: &TradingRoot, account: &str) -> SeatOrder {
        quote(
            root,
            "AMD",
            (Decimal::new(99, 0), Decimal::ONE_HUNDRED),
            None,
        );
        SeatOrder {
            account: account.to_string(),
            kind: resting_on(account).kind,
        }
    }

    /// `symbol` quoted `book` and `last` on `root`'s hub at its now.
    fn quote(root: &TradingRoot, symbol: &str, book: (Decimal, Decimal), last: Option<Decimal>) {
        crate::hub::fake::quote_at(root.hub(), symbol, book, last, root.now());
    }

    /// The lines of `account`'s journal file under `dir` that name `id`.
    fn lines_naming(dir: &std::path::Path, account: &str, id: Uuid) -> usize {
        let path = dir.join("journal").join(format!("{account}.jsonl"));
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains(&id.to_string()))
            .count()
    }

    /// The accounts whose journal holds an `IntentReceived` for `id`.
    async fn holders(root: &TradingRoot, id: Uuid) -> Vec<&'static str> {
        let mut held = Vec::new();
        for account in [SEATED, UNSEATED] {
            let events = Journal::events_since(&**root.journal(), account, None)
                .await
                .expect("the journal reads");
            if events.iter().any(
                |e| matches!(&e.kind, EventKind::IntentReceived { intent } if intent.intent_id == id),
            ) {
                held.push(account);
            }
        }
        held
    }

    /// Which door sends an id already placed on one account to another.
    #[derive(Clone, Copy)]
    enum Door {
        Working,
        Market,
        Seat,
    }

    /// A person's resting order on `first`, then its id sent to `second`
    /// through `door`: refused there before any line is written, and a
    /// restart still finds it on `first` alone, whichever account sorts first.
    async fn one_id_on_two_accounts(door: Door, first: &'static str, second: &'static str) {
        let dir = tempfile::tempdir().unwrap();
        let root = seated_root(dir.path()).await;
        let placed = root
            .place_working(resting_on(first).compose())
            .await
            .expect("the actor answers");
        assert!(
            matches!(placed.outcome, SubmitOutcome::Accepted { .. }),
            "{placed:?}"
        );
        let id = placed.intent_id;
        let again = resting_on(second);
        let sent = match door {
            Door::Working => {
                root.place_working(again.compose_with(OrderSource::Human, id))
                    .await
            }
            Door::Market => {
                root.place_market(again.compose_with(OrderSource::Human, id))
                    .await
            }
            Door::Seat => {
                root.place_seat("desk/breakout", id, seat_on(&root, second))
                    .await
            }
        };
        assert!(
            matches!(&sent, Ok(Placed { outcome: SubmitOutcome::Rejected(RejectReason::IntentIdOnAnotherAccount { intent_id, account }), .. })
                if *intent_id == id && account == first),
            "{sent:?}"
        );
        assert_eq!(lines_naming(dir.path(), second, id), 0);
        assert_eq!(holders(&root, id).await, [first]);

        root.quiesce().await;
        drop(root);
        let reopened = seated_root(dir.path()).await;
        assert_eq!(holders(&reopened, id).await, [first]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_persons_working_order_under_another_accounts_id_is_refused_unwritten() {
        // SEATED sorts first: the order the probe moved a row in.
        one_id_on_two_accounts(Door::Working, UNSEATED, SEATED).await;
        one_id_on_two_accounts(Door::Working, SEATED, UNSEATED).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_persons_market_place_under_another_accounts_id_is_refused_unwritten() {
        one_id_on_two_accounts(Door::Market, UNSEATED, SEATED).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_seats_order_under_another_accounts_id_is_refused_unwritten() {
        one_id_on_two_accounts(Door::Seat, UNSEATED, SEATED).await;
    }

    /// The wire's and the tree's door claims an id first, and a claim reads
    /// only bound accounts. An id whose account did not bind (its journal is
    /// refused past the intent's line) passes the claim and is still refused
    /// on the account it is sent to, with nothing written there.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_claimed_place_under_an_unbound_accounts_id_is_refused_unwritten() {
        let dir = tempfile::tempdir().unwrap();
        let held = resting_on(UNSEATED).compose();
        let id = held.intent_id();
        let line = serde_json::json!({
            "stream_id": UNSEATED,
            "ts": taji_types::clock::now(),
            "kind": EventKind::IntentReceived { intent: held.intent().clone() },
        });
        std::fs::create_dir_all(dir.path().join("journal")).unwrap();
        std::fs::write(
            dir.path().join("journal").join(format!("{UNSEATED}.jsonl")),
            format!("{line}\ngarbage\n"),
        )
        .unwrap();
        let root = seated_root(dir.path()).await;
        assert!(root.handle(UNSEATED).is_none(), "its journal is refused");

        let again = resting_on(SEATED);
        let legs = crate::order_legs(&again.kind);
        let claim = root
            .claim(id, &OrderSource::Human, Some(SEATED), Some(&legs))
            .await
            .expect("no bound account holds it");
        let sent = root
            .place_working(again.compose_with(OrderSource::Human, id))
            .await;
        drop(claim);
        assert!(
            matches!(&sent, Ok(Placed { outcome: SubmitOutcome::Rejected(RejectReason::IntentIdOnAnotherAccount { intent_id, account }), .. })
                if *intent_id == id && account == UNSEATED),
            "{sent:?}"
        );
        assert_eq!(lines_naming(dir.path(), SEATED, id), 0);
    }

    /// A close of the symbol out on its side refuses an order at every door, a
    /// strategy's own too, and nothing reaches the account.
    #[tokio::test(flavor = "multi_thread")]
    async fn no_door_sends_beside_a_close() {
        let dir = tempfile::tempdir().unwrap();
        let root = seated_root(dir.path()).await;
        let close = (root.exits().clearances()).close(SEATED, "AMD", Side::Buy);
        for door in [Door::Working, Door::Market, Door::Seat] {
            let id = taji_types::ids::mint("intent");
            let order = resting_on(SEATED).compose_with(OrderSource::Human, id);
            let sent = match door {
                Door::Working => root.place_working(order).await,
                Door::Market => root.place_market(order).await,
                Door::Seat => (root.place_seat("desk/breakout", id, seat_on(&root, SEATED))).await,
            };
            let refused = sent.expect_err("a close is out").to_string();
            assert!(
                refused.contains("a close of AMD is in flight; nothing sent"),
                "{refused}"
            );
            assert_eq!(lines_naming(dir.path(), SEATED, id), 0);
        }
        drop(close);
        let id = taji_types::ids::mint("intent");
        (root.place_seat("desk/breakout", id, seat_on(&root, SEATED)))
            .await
            .expect("it goes after");
    }

    /// A held seat's order under an id a person's order holds on another
    /// account is refused for the id before the hold's refusal row is
    /// written, so no line on the seat's account names it; its order under an
    /// id of its own is still refused for the hold.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_held_seats_order_under_another_accounts_id_is_refused_unwritten() {
        let dir = tempfile::tempdir().unwrap();
        let root = seated_root(dir.path()).await;
        let placed = root
            .place_working(resting_on(UNSEATED).compose())
            .await
            .expect("the actor answers");
        let id = placed.intent_id;
        (root.hold("desk/breakout", stadium::halt::Holder::Person, "stop"))
            .await
            .expect("held");

        let sent = root
            .place_seat("desk/breakout", id, seat_on(&root, SEATED))
            .await;

        assert!(
            matches!(&sent, Ok(Placed { outcome: SubmitOutcome::Rejected(RejectReason::IntentIdOnAnotherAccount { intent_id, account }), .. })
                if *intent_id == id && account == UNSEATED),
            "{sent:?}"
        );
        assert_eq!(lines_naming(dir.path(), SEATED, id), 0);
        assert_eq!(holders(&root, id).await, [UNSEATED]);
        let own = root
            .place_seat(
                "desk/breakout",
                taji_types::ids::mint("intent"),
                seat_on(&root, SEATED),
            )
            .await;
        assert!(
            matches!(
                &own,
                Ok(Placed {
                    outcome: SubmitOutcome::Rejected(RejectReason::Halted {
                        taxonomy: stadium::halt::HaltTaxonomy::Requested,
                        ..
                    }),
                    ..
                })
            ),
            "{own:?}"
        );
    }

    /// A seat's order under an id a person's order holds on another account,
    /// past its notional cap as well, is refused for the id before any row
    /// names it: no refusal row on the seat's account makes a retry of the id
    /// answer that account.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_id_another_account_holds_is_refused_before_any_refusal_row() {
        let dir = tempfile::tempdir().unwrap();
        let root = seated_root(dir.path()).await;
        let placed = root
            .place_working(resting_on(UNSEATED).compose())
            .await
            .expect("the actor answers");
        assert!(
            matches!(placed.outcome, SubmitOutcome::Accepted { .. }),
            "{placed:?}"
        );
        let id = placed.intent_id;
        let mut over_cap = seat_on(&root, SEATED);
        if let OrderKind::Order { qty, .. } = &mut over_cap.kind {
            *qty = Decimal::new(50, 0);
        }

        let sent = root.place_seat("desk/breakout", id, over_cap).await;

        assert!(
            matches!(&sent, Ok(Placed { outcome: SubmitOutcome::Rejected(RejectReason::IntentIdOnAnotherAccount { intent_id, account }), .. })
                if *intent_id == id && account == UNSEATED),
            "{sent:?}"
        );
        assert_eq!(lines_naming(dir.path(), SEATED, id), 0);
        let known = root.claim(id, &OrderSource::Human, None, None).await;
        assert_eq!(
            known.map(drop),
            Err(crate::root::Known::Placed {
                account: UNSEATED.to_string()
            })
        );
    }

    /// An id whose order rests on an account that did not bind this boot (its
    /// venue is down) is refused on another account with nothing written
    /// there, so the boot with both bound binds both.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_id_an_unbound_accounts_journal_holds_is_refused_unwritten() {
        let dir = tempfile::tempdir().unwrap();
        let root = seated_root(dir.path()).await;
        let placed = root
            .place_working(resting_on(UNSEATED).compose())
            .await
            .expect("the actor answers");
        let id = placed.intent_id;
        root.quiesce().await;
        drop(root);

        let down = booted(dir.path(), Some(UNSEATED)).await;
        assert!(down.handle(UNSEATED).is_none(), "its venue is down");
        let again = resting_on(SEATED);
        let legs = crate::order_legs(&again.kind);
        let claim = down
            .claim(id, &OrderSource::Human, Some(SEATED), Some(&legs))
            .await;
        let sent = down
            .place_working(again.compose_with(OrderSource::Human, id))
            .await;
        drop(claim);
        assert_eq!(lines_naming(dir.path(), SEATED, id), 0);
        assert!(
            matches!(&sent, Ok(Placed { outcome: SubmitOutcome::Rejected(RejectReason::IntentIdOnAnotherAccount { intent_id, account }), .. })
                if *intent_id == id && account == UNSEATED),
            "{sent:?}"
        );
        down.quiesce().await;
        drop(down);

        let both = seated_root(dir.path()).await;
        assert!(both.unbound().is_empty(), "{:?}", both.unbound());
        assert_eq!(holders(&both, id).await, [UNSEATED]);
    }

    fn d(units: i64, scale: u32) -> Decimal {
        Decimal::new(units, scale)
    }

    /// `desk/breakout`'s row on [`SEATED`]: AMD and SPY, shares and options,
    /// ten of each, under `cap` dollars.
    fn stamped_row(cap: i64) -> crate::config::SeatGate {
        use stadium::gate::{allow_entry, position_limit_key};
        let mut row = seated_row();
        row.gate.notional_cap = Decimal::new(cap, 0);
        row.gate.allow = [InstrumentClass::Equity, InstrumentClass::Option]
            .map(|class| allow_entry(SEATED, class))
            .to_vec();
        row.gate.position_limits = ["AMD", "SPY"]
            .map(|listed| (position_limit_key(SEATED, listed), Decimal::TEN))
            .into();
        row.gate.max_contracts = Decimal::TEN;
        row.gate.max_future_contracts = Decimal::TEN;
        // Past any wait a loaded run makes between a quote and the gate.
        row.gate.max_ref_price_age_ms = 60_000;
        row
    }

    /// `qty` AMD to `side` at `entry` on [`SEATED`].
    fn amd(side: Side, entry: Exec, qty: i64) -> SeatOrder {
        let mut kind = order().kind;
        if let OrderKind::Order {
            side: s,
            entry: e,
            qty: q,
            ..
        } = &mut kind
        {
            (*s, *e, *q) = (side, Some(entry), Decimal::new(qty, 0));
        }
        SeatOrder {
            account: SEATED.to_string(),
            kind,
        }
    }

    /// `desk/breakout` places `order` under a new id: the actor's answer.
    async fn stamped(root: &TradingRoot, order: SeatOrder) -> SubmitOutcome {
        (root.place_seat("desk/breakout", taji_types::ids::mint("intent"), order))
            .await
            .expect("the actor answers")
            .outcome
    }

    /// [`SEATED`]'s journal rows.
    async fn rows_on_seated(root: &TradingRoot) -> usize {
        Journal::events_since(&**root.journal(), SEATED, None)
            .await
            .expect("the journal reads")
            .len()
    }

    /// The refusal `desk/breakout`'s `order` meets before the actor: no row
    /// is journaled.
    async fn unsent(root: &TradingRoot, kind: OrderKind) -> String {
        let before = rows_on_seated(root).await;
        let order = SeatOrder {
            account: SEATED.to_string(),
            kind,
        };
        let why = match root
            .place_seat("desk/breakout", taji_types::ids::mint("intent"), order)
            .await
        {
            Err(TradingError::Refused(why)) => why,
            other => panic!("{other:?}"),
        };
        assert_eq!(rows_on_seated(root).await, before, "nothing journaled");
        why
    }

    /// The notional `outcome` refused over its cap.
    fn over_cap(outcome: &SubmitOutcome) -> Decimal {
        match outcome {
            SubmitOutcome::Rejected(RejectReason::NotionalCap { notional, .. }) => *notional,
            other => panic!("{other:?}"),
        }
    }

    fn spy(strike: i64, right: taji_brokerage::intent::OptionRight) -> Instrument {
        Instrument::Option {
            root: "SPY".into(),
            expiry: jiff::civil::date(2027, 1, 15),
            strike: Decimal::new(strike, 0),
            right,
        }
    }

    fn chase(
        cap: Decimal,
        then: taji_brokerage::intent::ChaseEnd,
    ) -> taji_brokerage::intent::Chase {
        taji_brokerage::intent::Chase {
            every_secs: 1,
            step: d(5, 2),
            cap,
            then,
        }
    }

    /// `qty` SPY 500/495 put verticals at `net`, sold to open, or, with
    /// `close`, bought back.
    fn vertical(
        qty: i64,
        net: NetPrice,
        close: bool,
        chase: Option<taji_brokerage::intent::Chase>,
    ) -> OrderKind {
        use taji_brokerage::intent::{Leg as SpreadLeg, OptionRight, PositionIntentEffect};
        let (short, long, effect) = match close {
            false => (Side::Sell, Side::Buy, PositionIntentEffect::Open),
            true => (Side::Buy, Side::Sell, PositionIntentEffect::Close),
        };
        let leg = |strike, side| SpreadLeg {
            instrument: spy(strike, OptionRight::Put),
            side,
            ratio: 1,
            effect: Some(effect),
        };
        OrderKind::Spread {
            legs: vec![leg(500, short), leg(495, long)],
            qty: Decimal::new(qty, 0),
            net,
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase,
            exits: vec![],
        }
    }

    /// A sim stamps off the hub's own feed; a venue off its own provider; a
    /// venue serving Taji no quotes stamps nothing.
    #[test]
    fn a_stamp_is_pinned_to_the_accounts_own_venue() {
        use crate::config::{Arm, Env};
        assert!(matches!(stamp_pin(Some(Arm::Sim), "sim"), Ok(None)));
        // Registered first, as the alpaca plugin's admission does at boot: a
        // test process of its own has registered nothing else.
        let provider = taji_alpaca::provider();
        let alpaca = Arm::Venue {
            venue: taji_alpaca::venue(),
            env: Env::Paper,
        };
        assert_eq!(stamp_pin(Some(alpaca), "paper").ok(), Some(Some(provider)));
        let tradovate = Arm::Venue {
            venue: taji_tradovate::venue(),
            env: Env::Paper,
        };
        match stamp_pin(Some(tradovate), "futures") {
            Err(TradingError::Refused(why)) => assert_eq!(
                why,
                format!(
                    "futures: {} serves Taji no quotes, so no source's order there can be priced",
                    taji_tradovate::venue()
                )
            ),
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            stamp_pin(None, "gone"),
            Err(TradingError::UnknownAccount(account)) if account == "gone"
        ));
    }

    /// A 5-wide put credit vertical at 1.00 loses at most 4.00 a share; a
    /// chase that may concede its credit to 0.80, 4.20.
    #[test]
    fn an_open_vertical_is_stamped_at_its_max_loss_at_its_chase_cap() {
        let credit = NetPrice::Credit(Decimal::ONE);
        assert_eq!(
            spread_stamp(&vertical(1, credit.clone(), false, None)).ok(),
            Some(d(400, 2))
        );
        let chased = vertical(1, credit, false, Some(chase(d(80, 2), Default::default())));
        assert_eq!(spread_stamp(&chased).ok(), Some(d(420, 2)));
    }

    /// A future option's stamp is its quote times its point value, dollars
    /// per contract; with no point value it is refused. An equity's is never
    /// multiplied.
    #[test]
    fn a_future_option_is_capped_in_dollars_per_contract() {
        let book = crate::model::Book {
            bid: d(11, 0),
            ask: d(12, 0),
            last: None,
            at: taji_types::clock::now(),
            provider: taji_tradestation::provider(),
        };
        let mut fop = amd(Side::Buy, Exec::Limit(d(10, 0)), 1).kind;
        if let OrderKind::Order { instrument, .. } = &mut fop {
            *instrument = Instrument::FutureOption {
                contract: "NQZ26 C30750".into(),
            };
        }
        assert_eq!(
            single_stamp(&fop, &book, Some(d(20, 0))).ok(),
            Some(d(240, 0))
        );
        assert!(matches!(
            single_stamp(&fop, &book, None),
            Err(TradingError::Refused(_))
        ));
        let shares = amd(Side::Buy, Exec::Limit(d(10, 0)), 1).kind;
        assert_eq!(
            single_stamp(&shares, &book, Some(d(20, 0))).ok(),
            Some(d(12, 0))
        );
    }

    /// A trailing entry triggers wherever the market takes it, so today's ask
    /// caps nothing: a source's is refused, the amount form and the limit form.
    #[test]
    fn a_sources_trailing_entry_has_no_stamp() {
        use taji_brokerage::intent::Trail;
        let book = crate::model::Book {
            bid: d(99, 0),
            ask: d(100, 0),
            last: None,
            at: taji_types::clock::now(),
            provider: taji_alpaca::provider(),
        };
        let trail = Trail::Amount(d(50, 0));
        for entry in [
            Exec::TrailingStop(trail),
            Exec::TrailingStopLimit {
                trail,
                limit_offset: Decimal::ONE,
            },
        ] {
            let why = single_stamp(&amd(Side::Buy, entry, 100).kind, &book, None);
            assert!(
                matches!(&why, Err(TradingError::Refused(why)) if why == "a source's trailing entry has no stamp rule yet"),
                "{why:?}"
            );
        }
    }

    /// A sell is stamped off the bid, a buy off the ask, each raised to a
    /// last printed past it and to every price its exits state.
    #[test]
    fn a_single_stamp_is_its_side_of_the_book_raised_to_the_last_and_its_exits() {
        use taji_brokerage::intent::{OcaMode, Stop, Tranche};
        let book = |last| crate::model::Book {
            bid: d(11, 0),
            ask: d(12, 0),
            last,
            at: taji_types::clock::now(),
            provider: taji_alpaca::provider(),
        };
        let stamp = |kind: &OrderKind, last| single_stamp(kind, &book(last), None).ok();
        let market = |side| amd(side, Exec::Market, 1).kind;
        assert_eq!(stamp(&market(Side::Sell), None), Some(d(11, 0)));
        assert_eq!(stamp(&market(Side::Buy), Some(d(13, 0))), Some(d(13, 0)));
        let exiting = |side, take, stop, limit| {
            let mut kind = amd(side, Exec::Limit(d(10, 0)), 1).kind;
            if let OrderKind::Order { exits, .. } = &mut kind {
                *exits = vec![Tranche {
                    qty: Decimal::ONE,
                    take,
                    stop: Stop {
                        price: stop,
                        limit,
                        adjust: None,
                    },
                    oca: OcaMode::default(),
                }];
            }
            kind
        };
        let take = exiting(Side::Buy, Some(d(14, 0)), d(9, 0), None);
        assert_eq!(stamp(&take, None), Some(d(14, 0)));
        let stop_limit = exiting(Side::Buy, None, d(9, 0), Some(d(15, 0)));
        assert_eq!(stamp(&stop_limit, None), Some(d(15, 0)));
        let short_stop = exiting(Side::Sell, None, d(16, 0), None);
        assert_eq!(stamp(&short_stop, None), Some(d(16, 0)));
    }

    /// A market buy is stamped at the ask it fills at, above the last.
    #[tokio::test]
    async fn a_market_buy_is_stamped_at_the_ask() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        quote(&root, "AMD", (d(99, 0), d(10_050, 2)), Some(d(10_025, 2)));
        let outcome = stamped(&root, amd(Side::Buy, Exec::Market, 20)).await;
        assert_eq!(over_cap(&outcome), d(2_010, 0));
    }

    /// A buy limit below the ask is capped at the ask: ten at 100 would pass
    /// a $1,000 cap, at the 100.50 ask they do not.
    #[tokio::test]
    async fn a_buy_limit_below_the_ask_is_capped_at_the_ask() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        quote(&root, "AMD", (d(99, 0), d(10_050, 2)), None);
        let outcome = stamped(&root, amd(Side::Buy, Exec::Limit(d(100, 0)), 10)).await;
        assert_eq!(over_cap(&outcome), d(1_005, 0));
    }

    /// A buy limit above the ask is capped at its limit, the worst it fills at.
    #[tokio::test]
    async fn a_limit_above_the_ask_is_capped_at_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        quote(&root, "AMD", (d(99, 0), d(10_050, 2)), None);
        let outcome = stamped(&root, amd(Side::Buy, Exec::Limit(d(101, 0)), 10)).await;
        assert_eq!(over_cap(&outcome), d(1_010, 0));
    }

    /// A buy chase is stamped at its cap, the price it may walk to.
    #[tokio::test]
    async fn a_buy_chase_is_stamped_at_its_cap() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        quote(&root, "AMD", (d(99, 0), Decimal::ONE_HUNDRED), None);
        let mut chased = amd(Side::Buy, Exec::Limit(d(100, 0)), 10);
        if let OrderKind::Order { chase: c, .. } = &mut chased.kind {
            *c = Some(chase(d(10_080, 2), Default::default()));
        }
        let outcome = stamped(&root, chased).await;
        assert_eq!(over_cap(&outcome), d(1_008, 0));
    }

    /// An open put credit vertical is capped at its max loss, $400 a spread,
    /// stamped 4.00 a share: two pass a $1,000 cap, three do not.
    #[tokio::test]
    async fn an_open_spread_is_capped_at_its_max_loss() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let order = |qty| SeatOrder {
            account: SEATED.to_string(),
            kind: vertical(qty, NetPrice::Credit(Decimal::ONE), false, None),
        };
        let two = stamped(&root, order(2)).await;
        assert!(matches!(two, SubmitOutcome::Accepted { .. }), "{two:?}");
        let three = stamped(&root, order(3)).await;
        assert_eq!(
            three,
            SubmitOutcome::Rejected(RejectReason::DefinedRiskCap {
                max_loss_per_contract: d(400, 0),
                exposure: d(1_200, 0),
                cap: d(1_000, 0),
            })
        );
    }

    /// An all-close spread is stamped at its own net, or its chase's cap.
    #[tokio::test]
    async fn an_all_close_spread_is_stamped_at_its_own_net() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let order = |chase| SeatOrder {
            account: SEATED.to_string(),
            kind: vertical(10, NetPrice::Debit(d(150, 2)), true, chase),
        };
        assert_eq!(over_cap(&stamped(&root, order(None)).await), d(1_500, 0));
        let chased = Some(chase(d(160, 2), Default::default()));
        assert_eq!(over_cap(&stamped(&root, order(chased)).await), d(1_600, 0));
    }

    /// A spread chase that ends crossing walks past its cap: refused unsent.
    #[tokio::test]
    async fn a_seat_spread_chase_then_cross_is_refused_unsent() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let crossing = Some(chase(d(80, 2), taji_brokerage::intent::ChaseEnd::Cross));
        let kind = vertical(1, NetPrice::Credit(Decimal::ONE), false, crossing);
        assert_eq!(
            unsent(&root, kind).await,
            "a source's spread chase ends at its cap"
        );
    }

    /// A future spread has no stamp rule: refused unsent.
    #[tokio::test]
    async fn a_future_spread_seat_order_is_refused_unsent() {
        use taji_brokerage::intent::Leg as SpreadLeg;
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let es = |year, month, side| SpreadLeg {
            instrument: Instrument::Future {
                root: "ES".into(),
                year,
                month,
            },
            side,
            ratio: 1,
            effect: None,
        };
        let calendar = OrderKind::Spread {
            legs: vec![es(2026, 12, Side::Sell), es(2027, 3, Side::Buy)],
            qty: Decimal::ONE,
            net: NetPrice::Debit(d(5, 0)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        assert_eq!(
            unsent(&root, calendar).await,
            "a source's future spread has no stamp rule yet"
        );
    }

    /// An order nothing quotes is refused before the actor, no row written.
    #[tokio::test]
    async fn an_unpriced_seat_order_is_refused_unsent() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        quote(&root, "QQQ", (d(99, 0), Decimal::ONE_HUNDRED), None);
        let why = unsent(&root, amd(Side::Buy, Exec::Limit(d(100, 0)), 1).kind).await;
        assert!(why.starts_with("no price for AMD"), "{why}");
    }

    /// A hedged option is gated at its premium and its hedge at delta one,
    /// the underlying's reference the larger of its ask and its last: one
    /// call at 2.00 is $200, its hedge 100 shares at 500.50.
    #[tokio::test]
    async fn a_hedged_option_is_gated_at_the_underlyings_reference() {
        use taji_brokerage::intent::{Constraints, OptionRight, PositionIntentEffect};
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let call = spy(500, OptionRight::Call);
        quote(&root, &call.id(), (d(190, 2), d(200, 2)), None);
        quote(&root, "SPY", (d(499, 0), d(500, 0)), Some(d(50_050, 2)));
        let mut hedged = amd(Side::Buy, Exec::Limit(d(200, 2)), 1);
        if let OrderKind::Order {
            instrument,
            effect,
            constraints,
            ..
        } = &mut hedged.kind
        {
            *instrument = call;
            *effect = Some(PositionIntentEffect::Open);
            *constraints = Some(Constraints {
                delta_hedge: true,
                ..Constraints::default()
            });
        }
        let outcome = stamped(&root, hedged).await;
        assert_eq!(over_cap(&outcome), d(50_250, 0));
    }

    /// A sim order is stamped off the hub's feed the sim fills on, at the
    /// book's own second.
    #[tokio::test]
    async fn a_sim_order_is_stamped_off_the_hubs_feed() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let at = root.now();
        crate::hub::fake::quote_at(root.hub(), "AMD", (d(99, 0), d(10_050, 2)), None, at);
        let id = taji_types::ids::mint("intent");
        let placed = root
            .place_seat(
                "desk/breakout",
                id,
                amd(Side::Buy, Exec::Limit(d(100, 0)), 1),
            )
            .await
            .expect("the actor answers");
        assert_eq!(placed.outcome, SubmitOutcome::Accepted { intent_id: id });
        let stamp = Journal::events_since(&**root.journal(), SEATED, None)
            .await
            .expect("the journal reads")
            .into_iter()
            .find_map(|e| match e.kind {
                EventKind::IntentReceived { intent } if intent.intent_id == id => {
                    Some((intent.ref_price, intent.ref_price_asof))
                }
                _ => None,
            });
        let second = jiff::Timestamp::from_second(at.as_second()).unwrap();
        assert_eq!(stamp, Some((d(10_050, 2), second)));
    }

    /// A seat that sends its id again keeps the stamp journaled with it: a
    /// book now crossed, which refuses a new order, never refuses the replay.
    #[tokio::test]
    async fn a_resubmitted_seat_intent_reuses_its_journaled_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        quote(&root, "AMD", (d(99, 0), Decimal::ONE_HUNDRED), None);
        let resting = || amd(Side::Buy, Exec::Limit(d(100, 0)), 1);
        let id = taji_types::ids::mint("intent");
        let first =
            (root.place_seat("desk/breakout", id, resting()).await).expect("the actor answers");
        assert_eq!(first.outcome, SubmitOutcome::Accepted { intent_id: id });
        quote(&root, "AMD", (d(101, 0), Decimal::ONE_HUNDRED), None);
        let why = unsent(&root, resting().kind).await;
        assert_eq!(why, "no price for AMD: its book is crossed");
        let again =
            (root.place_seat("desk/breakout", id, resting()).await).expect("the replay answers");
        assert_eq!(again.outcome, SubmitOutcome::Accepted { intent_id: id });
    }

    /// A seat that sends its id again before the read model has folded its
    /// first send still keeps the stamp journaled with it: a crossed book
    /// never refuses a replay the journal already holds.
    #[tokio::test]
    async fn a_resubmit_the_read_model_has_not_folded_reuses_its_journaled_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        quote(&root, "AMD", (d(99, 0), Decimal::ONE_HUNDRED), None);
        let resting = || amd(Side::Buy, Exec::Limit(d(100, 0)), 1);
        let id = taji_types::ids::mint("intent");
        let unfolded = root.read_model().hold_refolds().await;
        let first =
            (root.place_seat("desk/breakout", id, resting()).await).expect("the actor answers");
        assert_eq!(first.outcome, SubmitOutcome::Accepted { intent_id: id });
        assert!(
            root.read_model().order(SEATED, id).is_none(),
            "the read model has not folded the first send"
        );
        quote(&root, "AMD", (d(101, 0), Decimal::ONE_HUNDRED), None);
        let again =
            (root.place_seat("desk/breakout", id, resting()).await).expect("the replay answers");
        assert_eq!(again.outcome, SubmitOutcome::Accepted { intent_id: id });
        drop(unfolded);
    }

    /// A book older than the row's `max_ref_price_age_ms` stamps an order the
    /// gate refuses stale.
    #[tokio::test]
    async fn a_stamp_dated_past_the_rows_age_is_refused_stale() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let old = root.now() - jiff::SignedDuration::from_secs(120);
        crate::hub::fake::quote_at(
            root.hub(),
            "AMD",
            (d(99, 0), Decimal::ONE_HUNDRED),
            None,
            old,
        );
        let outcome = stamped(&root, amd(Side::Buy, Exec::Limit(d(100, 0)), 1)).await;
        assert!(
            matches!(
                outcome,
                SubmitOutcome::Rejected(RejectReason::StaleRefPrice {
                    max_age_ms: 60_000,
                    ..
                })
            ),
            "{outcome:?}"
        );
    }

    /// `desk/breakout`'s one AMD bought at a 99 limit under the 100 ask, so
    /// stamped at 100, resting on [`SEATED`] and folded: its id.
    async fn seat_rests_at_99(root: &TradingRoot) -> Uuid {
        quote(root, "AMD", (d(98, 0), Decimal::ONE_HUNDRED), None);
        let id = taji_types::ids::mint("intent");
        let placed = (root.place_seat(
            "desk/breakout",
            id,
            amd(Side::Buy, Exec::Limit(d(99, 0)), 1),
        ))
        .await
        .expect("the actor answers");
        assert_eq!(placed.outcome, SubmitOutcome::Accepted { intent_id: id });
        taji_types::testing::until_async("the order folded", || {
            root.read_model().order(SEATED, id).is_some()
        })
        .await;
        id
    }

    /// `source`'s reprice of `id`'s limit on [`SEATED`] to `price`: a seat's
    /// through its door, as [`stamped_row`] armed.
    async fn repriced(
        root: &std::sync::Arc<TradingRoot>,
        source: &OrderSource,
        id: Uuid,
        price: Decimal,
    ) -> Result<ReplaceOutcome, TradingError> {
        use crate::strategy::{Armed, Declared, Side};
        let OrderSource::Seat(seat) = source else {
            return (root.replace_as(source, SEATED, id, None, price, "reprice")).await;
        };
        let row = Armed {
            seat: seat.clone(),
            account: SEATED.into(),
            side: Side::Sim,
            orders: Declared {
                classes: [InstrumentClass::Equity].into(),
                kinds: [taji_brokerage::intent::OrderWord::Limit].into(),
                reprice: true,
            },
            gate: stamped_row(1_000).gate,
            reads: Vec::new(),
        };
        root.door(&row).reprice(id, None, price).await
    }

    fn breakout() -> OrderSource {
        OrderSource::Seat("desk/breakout".into())
    }

    /// A seat's own reprice may not pass the price its order was capped at:
    /// to buy higher it places a new order, which is stamped again.
    #[tokio::test]
    async fn a_seats_reprice_past_its_stamp_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let id = seat_rests_at_99(&root).await;
        match repriced(&root, &breakout(), id, d(10_001, 2)).await {
            Err(TradingError::Refused(why)) => assert_eq!(
                why,
                format!("100.01 is past 100, the price {id} was capped at; place a new order")
            ),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_seats_reprice_inside_its_stamp_passes() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let id = seat_rests_at_99(&root).await;
        let out = repriced(&root, &breakout(), id, Decimal::ONE_HUNDRED).await;
        assert!(
            matches!(out, Ok(ReplaceOutcome::Replaced { .. })),
            "{out:?}"
        );
    }

    /// A cap lowered under a resting order since it was placed binds the
    /// seat's reprice that raises its buy, though the price is inside its stamp.
    #[tokio::test]
    async fn a_seats_widening_reprice_past_its_notional_cap_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let id = seat_rests_at_99(&root).await;
        root.set_rows(vec![stamped_row(50)])
            .await
            .expect("rows set");
        let out = repriced(&root, &breakout(), id, Decimal::ONE_HUNDRED).await;
        assert!(
            matches!(&out, Ok(ReplaceOutcome::NotReplaced { reason })
                if reason.contains("over the 50 cap")),
            "{out:?}"
        );
        let lowered = repriced(&root, &breakout(), id, d(98, 0)).await;
        assert!(
            matches!(lowered, Ok(ReplaceOutcome::Replaced { .. })),
            "a lower buy narrows what it risks: {lowered:?}"
        );
    }

    /// A person's reprice of a seat's order is held to neither the seat's
    /// stamp nor its row.
    #[tokio::test]
    async fn a_persons_replace_is_ungated_as_before() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let id = seat_rests_at_99(&root).await;
        root.set_rows(vec![stamped_row(50)])
            .await
            .expect("rows set");
        let out = repriced(&root, &OrderSource::Human, id, d(10_050, 2)).await;
        assert!(
            matches!(out, Ok(ReplaceOutcome::Replaced { .. })),
            "{out:?}"
        );
    }

    /// A seat acts through the strategy door alone: `cancel_as` and
    /// `replace_as` refuse it and ask nothing, and a person's cancel of its
    /// order stands.
    #[tokio::test]
    async fn cancel_as_and_replace_as_refuse_a_seat_source() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_with(dir.path(), None, stamped_row(1_000)).await;
        let id = seat_rests_at_99(&root).await;
        let door = "refused: a seat acts through the strategy door";
        let cancel = root.cancel_as(&breakout(), SEATED, id, "cancel").await;
        assert_eq!(cancel.expect_err("refused").to_string(), door);
        let replace = (root.replace_as(&breakout(), SEATED, id, None, d(98, 0), "reprice")).await;
        assert_eq!(replace.expect_err("refused").to_string(), door);
        let asked = Journal::events_since(&**root.journal(), SEATED, None)
            .await
            .expect("the journal reads")
            .into_iter()
            .filter(|e| match &e.kind {
                EventKind::CancelRequested { intent_id, .. }
                | EventKind::ReplaceRequested { intent_id, .. } => *intent_id == id,
                _ => false,
            })
            .count();
        assert_eq!(asked, 0);
        let cancelled = root
            .cancel_as(&OrderSource::Human, SEATED, id, "cancel")
            .await;
        assert_eq!(
            cancelled.expect("a person cancels"),
            CancelOutcome::Canceled
        );
    }

    /// `door`'s resting order on [`SEATED`], Taji stopped, `scope` halted in
    /// its halt dir, and the order sent again under its id after the restart:
    /// the replay's `Accepted`, with no refusal row under the id of an order
    /// that rests. A new id through the door is refused and journaled.
    async fn replayed_after_a_halted_restart(door: Door, scope: HaltScope) {
        let dir = tempfile::tempdir().unwrap();
        let send = |root: std::sync::Arc<TradingRoot>, id: Uuid| async move {
            match door {
                Door::Working => {
                    root.place_working(resting_on(SEATED).compose_with(OrderSource::Human, id))
                        .await
                }
                Door::Market => unreachable!("a market order does not rest"),
                Door::Seat => {
                    root.place_seat("desk/breakout", id, seat_on(&root, SEATED))
                        .await
                }
            }
        };
        let refusals = |root: std::sync::Arc<TradingRoot>, id: Uuid| async move {
            Journal::events_since(&**root.journal(), SEATED, None)
                .await
                .expect("the journal reads")
                .iter()
                .filter(|e| matches!(&e.kind, EventKind::IntentRejected { intent_id, .. } if *intent_id == id))
                .count()
        };
        let root = seated_root(dir.path()).await;
        let id = taji_types::ids::mint("intent");
        let placed = send(root.clone(), id).await.expect("the actor answers");
        assert_eq!(placed.outcome, SubmitOutcome::Accepted { intent_id: id });
        root.quiesce().await;
        drop(root);
        let taxonomy = HaltTaxonomy::SettlementOverdue;
        HaltController::new(
            std::sync::Arc::new(stadium::journal::mem::MemJournal::new()),
            dir.path().join("halt"),
            stadium::clock::Clock::Wall,
        )
        .halt(scope.clone(), taxonomy, "latched")
        .await;

        let reopened = seated_root(dir.path()).await;
        let again = send(reopened.clone(), id).await;
        assert!(
            matches!(&again, Ok(Placed { outcome: SubmitOutcome::Accepted { intent_id }, .. }) if *intent_id == id),
            "{again:?}"
        );
        assert_eq!(refusals(reopened.clone(), id).await, 0);

        let fresh = taji_types::ids::mint("intent");
        let refused = send(reopened.clone(), fresh)
            .await
            .expect("the actor answers");
        assert_eq!(
            refused.outcome,
            SubmitOutcome::Rejected(RejectReason::Halted { scope, taxonomy })
        );
        assert_eq!(refusals(reopened, fresh).await, 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_persons_resting_order_sent_again_after_a_halted_restart_replays() {
        replayed_after_a_halted_restart(Door::Working, HaltScope::Global).await;
        let human = HaltScope::Source(source_key(&OrderSource::Human));
        replayed_after_a_halted_restart(Door::Working, human).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_seats_resting_order_sent_again_after_a_halted_restart_replays() {
        replayed_after_a_halted_restart(Door::Seat, HaltScope::Global).await;
        let seat = HaltScope::Source(source_key(&OrderSource::Seat("desk/breakout".into())));
        replayed_after_a_halted_restart(Door::Seat, seat).await;
    }

    #[test]
    fn an_agent_order_composes_agent_sourced_and_changes_nothing_else() {
        let human = order().compose();
        let agent = AgentOrder { order: order() }.compose();

        assert_eq!(human.intent().source, OrderSource::Human);
        assert_eq!(
            agent.intent().source,
            OrderSource::Agent(AGENT_SOURCE.to_string())
        );
        assert_eq!(agent.intent().account, human.intent().account);
        assert_eq!(agent.intent().kind, human.intent().kind);
        assert_ne!(
            agent.intent_id(),
            human.intent_id(),
            "ids are minted per compose"
        );
    }

    #[test]
    fn a_future_group_reprices_its_entry_and_legs() {
        use taji_brokerage::intent::{OcaMode, Stop, Trail, Tranche};
        let px = Decimal::new(21_000, 0);
        let stop = Stop {
            price: px,
            limit: None,
            adjust: None,
        };
        let pair = Tranche {
            qty: Decimal::ONE,
            take: Some(px),
            stop: stop.clone(),
            oca: OcaMode::default(),
        };
        let bracket = |entry| OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(entry),
            exits: vec![pair.clone()],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let oto = OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Stop(px)),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: None,
                stop: stop.clone(),
                oca: OcaMode::default(),
            }],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let oco = OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: None,
            exits: vec![pair.clone()],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let single = |exec| OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(exec),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let moved = |kind: &OrderKind, leg: Option<Leg>| {
            replace_request(kind, leg.map(|l| (0, l)), px)
                .map(|r| (r.limit_price.is_some(), r.stop_price.is_some()))
        };
        let (limit, stop_only) = ((true, false), (false, true));
        assert_eq!(moved(&bracket(Exec::Limit(px)), None).ok(), Some(limit));
        assert!(moved(&bracket(Exec::Market), None).is_err());
        assert_eq!(moved(&oto, None).ok(), Some(stop_only));
        for kind in [&bracket(Exec::Market), &oco] {
            assert_eq!(moved(kind, Some(Leg::Take)).ok(), Some(limit));
        }
        for kind in [&bracket(Exec::Market), &oto, &oco] {
            assert_eq!(moved(kind, Some(Leg::Stop)).ok(), Some(stop_only));
        }
        assert_eq!(moved(&single(Exec::Mit(px)), None).ok(), Some(stop_only));
        let trail = Exec::TrailingStopLimit {
            trail: Trail::Amount(Decimal::ONE),
            limit_offset: Decimal::ONE,
        };
        assert!(moved(&single(trail), None).is_err());
    }

    /// An option bracket's legs reprice like an equity's; its entry and a
    /// crypto entry do not.
    #[test]
    fn an_option_bracket_reprices_its_legs_and_a_crypto_entry_does_not() {
        use taji_brokerage::intent::{OcaMode, OptionRight, Stop, Tranche};
        let px = Decimal::new(3, 0);
        let order = |instrument, exits| OrderKind::Order {
            instrument,
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px)),
            exits,
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let call = Instrument::Option {
            root: "AAPL".into(),
            expiry: jiff::civil::date(2026, 10, 16),
            strike: Decimal::new(190, 0),
            right: OptionRight::Call,
        };
        let bracket = order(
            call.clone(),
            vec![Tranche {
                qty: Decimal::ONE,
                take: Some(px),
                stop: Stop {
                    price: Decimal::ONE,
                    limit: None,
                    adjust: None,
                },
                oca: OcaMode::default(),
            }],
        );
        let refused = |kind: &OrderKind, leg: Option<Leg>| match replace_request(
            kind,
            leg.map(|l| (0, l)),
            px,
        ) {
            Err(TradingError::Config(why)) => why,
            other => panic!("{other:?}"),
        };
        for (leg, shape) in [(Leg::Take, (true, false)), (Leg::Stop, (false, true))] {
            let req = replace_request(&bracket, Some((0, leg)), px).expect("a leg request");
            assert_eq!(
                (req.leg, req.limit_price.is_some(), req.stop_price.is_some()),
                (Some(leg), shape.0, shape.1)
            );
        }
        assert_eq!(refused(&bracket, None), "not an order to reprice");
        let crypto = Instrument::Crypto {
            pair: "BTC/USD".into(),
        };
        assert_eq!(
            refused(&order(crypto, vec![]), None),
            "not an order to reprice"
        );
        assert!(replace_request(&order(call, vec![]), None, px).is_ok());
    }
}
