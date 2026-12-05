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
use stadium::actor::{CancelOutcome, ReplaceOutcome, StadiumHandle, SubmitOutcome};
use stadium::discrepancy::DiscrepancyPolicy;
use stadium::event::{EventKind, NewEvent};
use stadium::gate::{RateState, RejectReason};
use stadium::journal::Journal;
use stadium::projection::source_key;
use taji_brokerage::InstrumentClass;
use taji_brokerage::amend::ReplaceRequest;
use taji_brokerage::capabilities::{Holder, Tri};
use taji_brokerage::intent::{
    Exec, HedgeRef, IntentError, NetPrice, OrderIntent, OrderKind, OrderSource,
};
use taji_brokerage::order::Leg;
use uuid::Uuid;

use crate::error::{TradingError, core};
use crate::root::TradingRoot;

/// Everything a ticket supplies for one order. `intent_id` and
/// `OrderSource::Human` are absent by design: they are minted by
/// [`HumanOrder::compose`], so a ticket cannot submit as another source or
/// re-use an id. A seat's order names its seat and the id it derived at
/// [`TradingRoot::place_seat`], where the actor's gate binds it to that
/// seat's `SeatGate` row: its accounts and classes, caps and halts. The
/// seat screens its own instruments and hours before it places.
#[derive(Debug, Clone)]
pub struct HumanOrder {
    pub account: String,
    pub kind: OrderKind,
    /// The price the human saw.
    pub ref_price: Decimal,
    /// When they saw it.
    pub ref_price_asof: jiff::Timestamp,
    /// The underlying's price a hedged option is gated at; a seat's alone.
    pub hedge_ref: Option<HedgeRef>,
}

impl HumanOrder {
    pub fn compose(self) -> HumanIntent {
        self.compose_with(OrderSource::Human)
    }

    fn compose_with(self, source: OrderSource) -> HumanIntent {
        HumanIntent(OrderIntent {
            intent_id: Uuid::now_v7(),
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
        self.order
            .compose_with(OrderSource::Agent(AGENT_SOURCE.to_string()))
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

    /// The same intent under `id`, minted by a caller that answered with it
    /// before the place.
    pub(crate) fn with_id(mut self, id: Uuid) -> Self {
        self.0.intent_id = id;
        self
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
#[derive(Debug, Clone, PartialEq)]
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
        Ok(self.place_tracked(intent, Track::Terminal).await?)
    }

    /// Place a RESTING order of any shape — a limit, a stop, or a bracket whose
    /// entry rests: `StadiumHandle::submit_working` replies at the journaled
    /// `OrderAcked`: an order that will sit on the book has no terminal to
    /// wait for, which is what makes this the command [`TradingRoot::cancel_as`]
    /// has something to cancel.
    pub async fn place_working(&self, intent: HumanIntent) -> Result<Placed, TradingError> {
        Ok(self.place_tracked(intent, Track::Ack).await?)
    }

    /// [`Self::place_market`] or [`Self::place_working`] by `track`, its
    /// error told by whether the submit began.
    pub(crate) async fn place_tracked(
        &self,
        intent: HumanIntent,
        track: Track,
    ) -> Result<Placed, PlaceError> {
        let (source, intent_id, order) = intent.parts();
        self.place_phased(source, intent_id, order, track).await
    }

    /// Cancel a working order as `source`.
    ///
    /// `StadiumHandle::cancel_and_resolve`'s reply is the synchronization
    /// barrier: every non-`Unresolved` `Ok` implies the terminal (and its fills)
    /// is journaled before the caller sees it. There is deliberately no poll
    /// loop beside it — one would be a second, weaker answer to a question this
    /// call has already answered.
    pub async fn cancel_as(
        &self,
        source: &OrderSource,
        account: &str,
        intent_id: Uuid,
        reason: &str,
    ) -> Result<CancelOutcome, TradingError> {
        if let Some(released) = self.exits().release_activation(source, account, intent_id) {
            return released.map(|()| CancelOutcome::Canceled);
        }
        self.owned_by(source, account, intent_id)?;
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
    pub async fn replace_as(
        &self,
        source: &OrderSource,
        account: &str,
        intent_id: Uuid,
        at: Option<(usize, Leg)>,
        price: Decimal,
        reason: &str,
    ) -> Result<ReplaceOutcome, TradingError> {
        if self.exits().holds_activation(account, intent_id) {
            return Err(TradingError::Config(
                "held by Taji; cancel and place again".into(),
            ));
        }
        self.owned_by(source, account, intent_id)?;
        let kind = self
            .read_model()
            .account(account)
            .and_then(|view| view.orders.get(&intent_id).map(|o| o.intent.kind.clone()))
            .ok_or_else(|| {
                TradingError::Config(format!("{intent_id} is not an order on {account}"))
            })?;
        let req = replace_request(&kind, at, price)?;
        if at.is_none() {
            self.chases().end(intent_id, "repriced");
        }
        self.account_handle(account)?
            .replace_and_resolve(intent_id, req, reason)
            .await
            .map_err(core)
    }

    /// A seat's order: `order` as `OrderSource::Seat(seat)` under
    /// the id its seat derived, answered at the journaled ack as
    /// [`Self::place_working`] is.
    pub async fn place_seat(
        &self,
        seat: &str,
        intent_id: Uuid,
        order: HumanOrder,
    ) -> Result<Placed, TradingError> {
        self.place_as(
            OrderSource::Seat(seat.to_string()),
            intent_id,
            order,
            Track::Ack,
        )
        .await
    }

    /// Journal the discrepancy table seat `seat` declared on
    /// `account`, at the root's clock; refused unless it is seated there.
    pub async fn declare_policy(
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
    pub async fn journal_decision(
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

    /// A seat acts on its own intents alone; every other source on any.
    fn owned_by(
        &self,
        source: &OrderSource,
        account: &str,
        intent_id: Uuid,
    ) -> Result<(), TradingError> {
        let OrderSource::Seat(id) = source else {
            return Ok(());
        };
        let owner = self
            .read_model()
            .account(account)
            .and_then(|view| view.orders.get(&intent_id).map(|o| o.intent.source.clone()));
        if owner.as_ref() == Some(source) {
            Ok(())
        } else {
            Err(TradingError::Config(format!("{intent_id} is not {id}'s")))
        }
    }

    /// Render the gate's verdict on `intent` WITHOUT submitting it.
    ///
    /// Advisory and enforced cannot disagree by construction: this calls
    /// `stadium::gate::RiskGate::evaluate` — the same pure function the actor
    /// calls — on a gate built from the same `GateConfig` the actors were
    /// spawned with, over projections refolded from the same journal read the
    /// actor performs.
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
    /// sent; a seat's is refused until the seat path holds one.
    pub(crate) async fn place_as(
        &self,
        source: OrderSource,
        intent_id: Uuid,
        order: HumanOrder,
        track: Track,
    ) -> Result<Placed, TradingError> {
        Ok(self.place_phased(source, intent_id, order, track).await?)
    }

    /// [`Self::place_as`], its error told by whether the submit began.
    pub(crate) async fn place_phased(
        &self,
        source: OrderSource,
        intent_id: Uuid,
        order: HumanOrder,
        track: Track,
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
            ref_price_asof: jiff::Timestamp::now(),
        }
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

        let seat = OrderSource::Seat("desk/breakout".into());
        match root.cancel_as(&seat, &account, id, "seat").await {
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
            .place_as(exit, Uuid::now_v7(), on_es(Exec::Market), Track::Terminal)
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
        use stadium::gate::{SourceConfig, allow_entry};
        let sim = |account: &str| crate::config::AccountConfig {
            account: account.to_string(),
            arm: crate::config::Arm::Sim,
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
            seat_gates: vec![crate::config::SeatGate {
                source: OrderSource::Seat("desk/breakout".into()),
                account: SEATED.to_string(),
                gate: SourceConfig {
                    kill: false,
                    max_intents_per_minute: 30,
                    notional_cap: Decimal::new(1_000, 0),
                    allow: vec![allow_entry(SEATED, InstrumentClass::Equity)],
                    position_limits: Default::default(),
                    max_contracts: Decimal::ONE,
                    max_future_contracts: Decimal::ONE,
                    max_ref_price_age_ms: 5_000,
                    capped_only: false,
                    hours: None,
                },
            }],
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
