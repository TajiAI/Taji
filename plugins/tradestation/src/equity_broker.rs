//! `TsEquityBroker` -- equity orders, single-leg options and the equity and
//! future groups on TradeStation, as `taji_plugin::vendor::brokerage::ExecutionOps`.
//!
//! # Scope
//!
//! One `POST /v3/orderexecution/orders` carries a plain order, a single-leg
//! option, or an entry with its `OSOs` (a bracket's exits are `BRK`, an OTO's
//! stop `NORMAL`); `POST /v3/orderexecution/ordergroups` carries the
//! held-position exit pair as `BRK`. Every body is [`order_body`]'s, and `preview_order` sends the same
//! body to `orderconfirm`/`ordergroupconfirm`. [`ts_equity_capabilities`]
//! declares every shape it builds; `plugins/tradestation/README.md` names the
//! order id of each one SIM took.
//!
//! # One submit, a read-back on a lost equity ack
//!
//! [`crate::futures_broker::TsFuturesBroker`] carries a two-budget
//! placement-uncertainty machine. None of that is reproduced here: this adapter
//! sends the one `POST` and answers from its body's `OrderID`s; Stadium's
//! refresh pass reads the order after. A transport failure after an equity
//! order's bytes left reads the orders back and adopts the one that matches
//! (`readback`), else answers `AckedUnconfirmed`; a group's or an option's is
//! `AckedUnconfirmed` outright. Every other outcome is an `Err`.
//!
//! # A MultiBracket is one bracket per tranche
//!
//! The venue holds one `OSO BRK` per entry, so an equity `Order` with N tranches
//! posts N brackets (member `i` its tranche's qty and exits) and acks one parent,
//! [`fan_out`]'s id over the members' entry ids. No row names its composite (the
//! venue echoes no ref), so the members list apart, each its own bracket, and
//! Stadium folds them into the parent its journal names.
//!
//! A group the venue refuses any member of is not a placement: a bracket whose
//! target was refused still rests its entry and stop (measured, `100000047`), so
//! the members it did accept are cancelled and the call fails. Once the entry has
//! executed they are its protection instead: they are left in place and named.
//!
//! The wire types, the state normalization, the paging and the position decode
//! are all [`crate::orders`]' -- shared with the other two brokers, not copied.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use rust_decimal::Decimal;
use serde_json::{Map, Value, json};
use taji_plugin::vendor::brokerage::intent::{
    Constraints, GoodTill, Instrument, Leg as SpreadLeg, NetPrice, OptionRight,
    PositionIntentEffect, Stop, Trail,
};
use taji_plugin::vendor::brokerage::order::Leg;
use taji_plugin::vendor::brokerage::queue::Kind;
use taji_plugin::vendor::brokerage::{
    Asked, AssetCapability, BrokerageError, CapabilityMatrix, ConstraintWord, DirectionScope, Exec,
    ExecutionOps, GroupLink, InstrumentClass, InstrumentPosition, LegRole, LegState, NativeBracket,
    OrderCoverage, OrderIntent, OrderKind, OrderPreview, OrderSnapshot, OrderWord,
    ProtectionCapability, ProtectionMatrix, ProtectiveScope, Regroup, ReplaceAck, ReplaceRequest,
    RestingProtective, SessionSet, Side, StructureScope, Tif, TifWord, Tri,
};

use crate::auth::TokenStore;
use crate::error::TsError;
use crate::futures_broker::{
    CANCEL_OP_BUDGET, ORDER_CLIENT_TIMEOUT, PLACE_PHASE_BUDGET, clamp_since_to_vendor_cap,
    historical_since_param, map_err, map_place_err, map_unsent_err, with_budget,
};
use crate::http::{Env, TsClient};
use crate::orders::{self, RouteEcho, TsOrder};
use crate::ratelimit::RateLimits;
use taji_plugin::vendor::brokerage::EquitySession;
use taji_plugin::vendor::brokerage::execution::fan_out;

/// The word the map key and the venue's `broker_id()` both spell. Not
/// `tradestation_equity`: one venue binds one arm in taji, and the arm's key is
/// the venue's own word.
const BROKER_ID: &str = "tradestation";

/// Where a body posts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Endpoint {
    Order,
    Group,
}

impl Endpoint {
    fn place(self) -> &'static str {
        match self {
            Endpoint::Order => "orderexecution/orders",
            Endpoint::Group => "orderexecution/ordergroups",
        }
    }

    fn confirm(self) -> &'static str {
        match self {
            Endpoint::Order => "orderexecution/orderconfirm",
            Endpoint::Group => "orderexecution/ordergroupconfirm",
        }
    }
}

/// The equity adapter, scoped at construction to ONE account under two names:
/// the venue's own `AccountID`, which is the only word the URLs and the order
/// bodies accept, and the name the caller addresses its calls with, which
/// [`Self::check_account`] refuses any other of rather than silently
/// substituting one. They are the same string at venues whose id the caller
/// uses directly; on TradeStation the sign-in returns the id and the caller
/// names its own account label.
pub struct TsEquityBroker {
    client: TsClient,
    venue_account: String,
    account: String,
    placed: orders::Placed,
    history: orders::HistoryHeld,
    skip_warned: orders::SkipWarned,
    /// [`PLACE_PHASE_BUDGET`] but in a test that crosses it.
    place_phase_budget: std::time::Duration,
    /// [`CANCEL_OP_BUDGET`] but in a test that crosses it.
    cancel_budget: std::time::Duration,
}

impl TsEquityBroker {
    /// Builds the adapter and its order client (`taji_plugin::vendor::brokerage::http::order_client`):
    /// no redirects, which are unreadable off a client a caller hands in.
    ///
    /// `venue_account` is the venue's own `AccountID`: every
    /// `brokerage/accounts/{}/…` URL and every order body's `AccountID` carry it.
    /// `account` is the name callers pass on each [`ExecutionOps`] call and the
    /// only one [`Self::check_account`] accepts.
    ///
    /// # Errors
    /// Only if `reqwest`'s builder itself fails (TLS backend init).
    pub fn new(
        caller: impl Into<String>,
        env: Env,
        tokens: TokenStore,
        limits: Arc<RateLimits>,
        venue_account: impl Into<String>,
        account: impl Into<String>,
    ) -> Result<Self, TsError> {
        let http =
            taji_plugin::vendor::brokerage::http::order_client(ORDER_CLIENT_TIMEOUT).build()?;
        Ok(Self {
            client: TsClient::with_http_and_env(caller, env, http, tokens, limits),
            venue_account: venue_account.into(),
            account: account.into(),
            placed: orders::Placed::default(),
            history: orders::HistoryHeld::default(),
            skip_warned: orders::SkipWarned::default(),
            place_phase_budget: PLACE_PHASE_BUDGET,
            cancel_budget: CANCEL_OP_BUDGET,
        })
    }

    /// The host this adapter's requests are pinned to.
    #[must_use]
    pub fn env(&self) -> Env {
        self.client.env()
    }

    /// [`TsClient::warm`] on this adapter's order client.
    pub async fn warm(&self) {
        self.client.warm().await;
    }

    #[cfg(test)]
    pub(crate) fn with_test_base(mut self, base: impl Into<String>) -> Self {
        self.client = self.client.with_test_base(base);
        self
    }

    fn order_url(&self, order_id: &str) -> String {
        self.client
            .v3_url(&format!("orderexecution/orders/{order_id}"))
    }

    /// `pageSize` arms the `NextToken` truncation guard; it tunes nothing. See
    /// [`orders::ORDER_PAGE_SIZE`].
    fn open_orders_url(&self) -> String {
        format!(
            "{}?pageSize={}",
            self.client
                .v3_url(&format!("brokerage/accounts/{}/orders", self.venue_account)),
            orders::ORDER_PAGE_SIZE
        )
    }

    /// `None` when the window lies inside today, which `/orders` already covers
    /// in full and which `/historicalorders` refuses outright.
    fn historical_orders_url(
        &self,
        since: jiff::Timestamp,
        now: jiff::Timestamp,
    ) -> Option<String> {
        historical_since_param(since, now).map(|p| {
            format!(
                "{}?since={p}&pageSize={}",
                self.client.v3_url(&format!(
                    "brokerage/accounts/{}/historicalorders",
                    self.venue_account
                )),
                orders::ORDER_PAGE_SIZE
            )
        })
    }

    fn positions_url(&self) -> String {
        self.client.v3_url(&format!(
            "brokerage/accounts/{}/positions",
            self.venue_account
        ))
    }

    fn check_account(&self, account: &str) -> Result<(), BrokerageError> {
        if account != self.account {
            return Err(BrokerageError::Provider(format!(
                "TsEquityBroker is scoped to account {:?} at construction; refusing a call for \
                 {account:?} rather than silently querying a different account",
                self.account
            )));
        }
        Ok(())
    }

    /// Both order lists, erring if either half fails: an order placed moments
    /// ago can already be closed, so the open half alone would report a filled
    /// order as invisible. Each half follows the vendor's `NextToken` cursor to
    /// exhaustion ([`orders::collect_pages`]) rather than reporting page one as
    /// the whole answer.
    async fn fetch_open_and_historical(
        &self,
        since: jiff::Timestamp,
    ) -> Result<Vec<TsOrder>, BrokerageError> {
        let mut all = orders::collect_pages(&self.open_orders_url(), |u| async move {
            self.client.get_json(&u).await
        })
        .await
        .map_err(map_err)?;
        let now = taji_plugin::clock::now();
        let held = self.history.remembered(since, now, &all);
        if let Some(url) = self.historical_orders_url(since, now) {
            let hist =
                match held {
                    Some(rows) => rows,
                    None => {
                        let rows = orders::collect_pages(&url, |u| async move {
                            self.client.get_json(&u).await
                        })
                        .await
                        .map_err(map_err)?;
                        self.history.remember(since, now, &rows, &all);
                        rows
                    }
                };
            all.extend(hist);
        }
        all.sort_by(|a, b| a.order_id.cmp(&b.order_id));
        all.dedup_by(|a, b| a.order_id == b.order_id);
        Ok(all)
    }

    /// One row -> the neutral snapshot. `purpose` decides what a terminal
    /// PARTIAL fill becomes -- refused on the placement/tracking path, reported
    /// on the reconcile read path ([`orders::normalize_state_for_reconcile`]).
    fn snapshot_from_order(
        &self,
        order: &TsOrder,
        purpose: orders::SnapshotPurpose,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let state = orders::normalize_state_for(order, purpose).map_err(map_err)?;
        let legs = orders::build_legs(order, orders::ExecutionSynthesis::for_state(&state))
            .map_err(map_err)?;
        let terminal = orders::is_terminal_status(&order.status).ok_or_else(|| {
            BrokerageError::Provider(format!(
                "order {} carries Status {:?}, which normalize_state accepted but STATUS_TABLE \
                 does not contain -- refusing to guess whether it is cancelable",
                order.order_id, order.status
            ))
        })?;
        Ok(OrderSnapshot {
            order_id: order.order_id.clone(),
            native_id: Some(order.order_id.clone()),
            // The venue echoes no caller-supplied ref anywhere on a status row
            // (measured) -- see `expected_ref` below for what this costs.
            ref_id: None,
            asked: asked_of(order, &legs)?,
            state,
            cancelable: !terminal,
            legs,
            why: None,
        })
    }

    fn row_url(&self, order_id: &str) -> String {
        self.client.v3_url(&format!(
            "brokerage/accounts/{}/orders/{order_id}",
            self.venue_account
        ))
    }

    /// `order_id`'s row, read as `kind`: [`Kind::Write`] inside an order
    /// write ([`TsClient::get_json_as`]).
    async fn locate(&self, kind: Kind, order_id: &str) -> Result<TsOrder, BrokerageError> {
        let resp = self
            .client
            .get_json_as(kind, &self.row_url(order_id))
            .await
            .map_err(map_err)?;
        orders::parse_orders_by_id(&resp)
            .map_err(map_err)?
            .into_iter()
            .find(|o| o.order_id == order_id)
            .ok_or_else(|| {
                BrokerageError::NotFound(format!(
                    "order {order_id} is not on account {}",
                    self.venue_account
                ))
            })
    }

    async fn place_impl(&self, intent: &OrderIntent) -> Result<OrderSnapshot, BrokerageError> {
        intent
            .validate()
            .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
        if intent.kind.class() == InstrumentClass::Future && intent.kind.tranches().is_empty() {
            return Err(BrokerageError::Unsupported(
                "TsFuturesBroker places a future".to_string(),
            ));
        }
        if intent.kind.class() == InstrumentClass::Equity
            && intent.kind.word() == OrderWord::MultiBracket
        {
            return self.fan_out(intent).await;
        }
        let confirm = orders::order_confirm_id(*intent.intent_id.as_bytes());
        self.place_one(intent, &confirm).await
    }

    /// One bracket per tranche, every body built before the first POST. A member
    /// refused after another rested undoes those ([`Self::undo`]), and answers
    /// unconfirmed, since the venue acted. Member `i` keys `OrderConfirmID` on the intent id with
    /// `i` added to its last byte: the venue caps the key at 22 characters, so
    /// `expected_ref`'s own cannot take a suffix.
    async fn fan_out(&self, intent: &OrderIntent) -> Result<OrderSnapshot, BrokerageError> {
        let mut members = Vec::new();
        for (i, tranche) in intent.kind.tranches().iter().enumerate() {
            let mut member = intent.clone();
            if let OrderKind::Order { qty, exits, .. } = &mut member.kind {
                *qty = tranche.qty;
                *exits = vec![tranche.clone()];
            }
            order_body(
                &self.venue_account,
                &member,
                None,
                taji_plugin::clock::now(),
            )?;
            let mut key = *intent.intent_id.as_bytes();
            key[15] = key[15].wrapping_add(i as u8);
            members.push((member, orders::order_confirm_id(key)));
        }
        let mut placed: Vec<OrderSnapshot> = Vec::with_capacity(members.len());
        for (member, confirm) in &members {
            match self.place_one(member, confirm).await {
                Ok(ack) => placed.push(ack),
                Err(e) if placed.is_empty() => return Err(e),
                Err(e) => {
                    let mut undone = Vec::with_capacity(placed.len());
                    for ack in &placed {
                        undone.push(self.undo(&[&ack.order_id], true).await);
                    }
                    return Err(BrokerageError::AckedUnconfirmed(format!(
                        "member {n} refused ({e}) after {n} rested; {}, \
                         reconcile reads the parent",
                        undone.join("; "),
                        n = placed.len()
                    )));
                }
            }
        }
        let ids: Vec<String> = placed.iter().map(|a| a.order_id.clone()).collect();
        Ok(fan_out::fan_in(fan_out::parent_id(&ids), None, placed))
    }

    async fn status_one(&self, order_id: &str) -> Result<OrderSnapshot, BrokerageError> {
        let order = self.locate(Kind::Read, order_id).await?;
        let mut snap =
            self.snapshot_from_order(&order, orders::SnapshotPurpose::PlacementOrTracking)?;
        // Only a done parent's children can have executed; a working one
        // is cancelable on its own.
        if orders::is_terminal_status(&order.status) == Some(true) {
            let mut children = Vec::new();
            for child in order
                .conditional_orders
                .iter()
                .filter(|c| c.relationship == "OSO")
            {
                children.push(self.locate(Kind::Read, &child.order_id).await?);
            }
            for child in &children {
                let tranche = tranche_of(child, children.iter());
                self.fold_child(&order, &mut snap, child, tranche)?;
            }
        }
        Ok(snap)
    }

    async fn place_one(
        &self,
        intent: &OrderIntent,
        confirm: &str,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let (endpoint, body) = order_body(
            &self.venue_account,
            intent,
            Some(confirm),
            taji_plugin::clock::now(),
        )?;
        // The token first, so its failure is known to precede the send.
        tokio::time::timeout(self.place_phase_budget, self.client.token())
            .await
            .unwrap_or_else(|_| Err(TsError::Auth("the sign-in did not answer".into())))
            .map_err(map_unsent_err)?;
        let t_pre = taji_plugin::clock::now();
        // Stadium stops waiting on a venue call at `VENUE_CALL_WAIT`, so the POST gets
        // one place phase and the read-back after it the same.
        let posted = tokio::time::timeout(
            self.place_phase_budget,
            self.client
                .post_json(&self.client.v3_url(endpoint.place()), &body),
        )
        .await
        .unwrap_or_else(|_| {
            Err(TsError::Lost(format!(
                "no answer in {} s",
                self.place_phase_budget.as_secs()
            )))
        });
        let resp = match posted {
            Ok(resp) => resp,
            // The bytes left and no answer came: the order may rest. Read it
            // back, never re-POST.
            Err(TsError::Transport(t))
                if !t.is_connect()
                    && intent.kind.class() == InstrumentClass::Equity
                    && intent.kind.tranches().is_empty() =>
            {
                return self.readback(&body, t_pre, &t.to_string()).await;
            }
            Err(TsError::Lost(why))
                if intent.kind.class() == InstrumentClass::Equity
                    && intent.kind.tranches().is_empty() =>
            {
                return self.readback(&body, t_pre, &why).await;
            }
            Err(e) => return Err(map_place_err(e)),
        };
        // A 2xx is not an acceptance: the venue refuses inside a 200 body, per
        // member of a group, and names every member it took (measured:
        // `100000047`-`35`), so one it leaves out may not rest.
        let members = orders::placement_members(&resp);
        let mut refused: Vec<String> = members.iter().filter_map(|m| m.1.clone()).collect();
        let accepted: Vec<&str> = members
            .iter()
            .filter(|m| m.1.is_none())
            .filter_map(|m| m.0)
            .collect();
        for id in &accepted {
            self.placed.add(id);
        }
        let posted = posted_members(endpoint, &body);
        let unnamed = posted > 1 && !members.is_empty() && members.len() < posted;
        if unnamed {
            refused.push(format!(
                "the venue named {} of the {posted} members it was sent",
                members.len()
            ));
        }
        if !refused.is_empty() {
            let mut reason = refused.join("; ");
            // A member taken may fill before its cancel lands, and one the
            // answer left out may rest.
            let partial = !accepted.is_empty() || unnamed;
            match endpoint {
                Endpoint::Order if !accepted.is_empty() => {
                    let undone = self.undo(&accepted, !unnamed).await;
                    reason.push_str(&format!("; {undone}; reconcile will settle it"));
                }
                // An exit pair has no entry of its own: the member taken goes.
                Endpoint::Order | Endpoint::Group => {
                    for id in accepted {
                        reason.push_str(&format!("; {}", self.withdraw(id).await));
                    }
                }
            }
            // `OrderRejected` tells stadium no order exists.
            return Err(if partial {
                BrokerageError::AckedUnconfirmed(reason)
            } else {
                BrokerageError::OrderRejected(reason)
            });
        }
        if accepted.is_empty() {
            return Err(BrokerageError::AckedUnconfirmed(format!(
                "the vendor returned 2xx with no OrderID at Orders[].OrderID -- the order WAS \
                 accepted and this adapter cannot name it; reconcile will settle it. Raw \
                 response: {resp}"
            )));
        }
        let ids = accepted.join(", ");
        let sent = route_of(&intent.kind);
        match orders::route_echo(&resp, &sent) {
            RouteEcho::Matches => {}
            RouteEcho::Mismatch { location, got } => {
                return Err(BrokerageError::AckedUnconfirmed(format!(
                    "placement response echoed Route {got:?} at {location}, expected {:?} -- Route \
                     values are silently coerced server-side, so an echo that is not what was sent \
                     means this crate no longer knows where the order routed. The POST returned \
                     2xx: OrderID {ids} is LIVE at the venue; reconcile will settle it.",
                    sent
                )));
            }
            // Measured absent on every SIM placement answer (2026-09-23): the
            // id is in hand, so refusing here would only cost a live order's
            // identity.
            RouteEcho::Absent => log::debug!(
                "tradestation placement carried no Route echo; proceeding with OrderID {ids}"
            ),
        }
        // The answer is the POST's: a bracket's parent, which the venue lists
        // LAST (measured), else a pair's lowest id, the row a listing folds the
        // pair into ([`folds_into`]). The refresh pass reads the order's state.
        let head = match endpoint {
            Endpoint::Order => accepted[accepted.len() - 1],
            Endpoint::Group => accepted
                .iter()
                .copied()
                .min_by_key(|id| id_key(id))
                .unwrap_or(accepted[0]),
        };
        Ok(OrderSnapshot {
            order_id: head.to_string(),
            native_id: Some(head.to_string()),
            ref_id: None,
            state: orders::normalize_state("ACK", Decimal::ZERO).map_err(map_err)?,
            cancelable: true,
            legs: Vec::new(),
            asked: None,
            why: None,
        })
    }

    /// Undoes one entry and its exits, given the members of it the venue named.
    /// The entry is the last of them (measured) or, where that is an exit, the
    /// parent it names; with `whole` false the answer left a member out, so an
    /// unread last one may be an exit and is not presumed the entry.
    ///
    /// The entry is cancelled first, and its exits only once it reads done with
    /// nothing executed: after a fill they are the position's protection, and an
    /// entry whose cancel is still to land takes them with it (measured,
    /// `100000049`). Answers what was cancelled and what is left in place.
    async fn undo(&self, members: &[&str], whole: bool) -> String {
        let last = members.last().copied().unwrap_or_default();
        let mut entry = last.to_string();
        let mut row = self.locate(Kind::Write, last).await;
        if let Some(parent) = row.as_ref().ok().and_then(parent_of).map(str::to_string) {
            row = self.locate(Kind::Write, &parent).await;
            entry = parent;
        }
        let cancel = match &row {
            Ok(order) => unexecuted(order) && !is_done(order),
            Err(_) => whole || entry != last,
        };
        let mut refusal = String::new();
        if cancel {
            if let Err(e) = self.client.delete_json(&self.order_url(&entry)).await {
                refusal = format!(", not cancelled ({e})");
            }
            row = self.locate(Kind::Write, &entry).await;
        }
        let mut exits: Vec<String> = row
            .iter()
            .flat_map(|order| &order.conditional_orders)
            .filter(|c| c.relationship == "OSO")
            .map(|c| c.order_id.clone())
            .collect();
        for id in members.iter().filter(|id| **id != entry) {
            if !exits.iter().any(|known| known == id) {
                exits.push(id.to_string());
            }
        }
        let mut working = Vec::with_capacity(exits.len());
        for id in exits {
            // One that can't be read is not presumed done.
            if !(self.locate(Kind::Write, &id).await).is_ok_and(|order| is_done(&order)) {
                working.push(id);
            }
        }
        let state = match &row {
            Ok(order) if unexecuted(order) && is_done(order) => {
                let mut undone = format!("entry {entry} ended unfilled (Status {})", order.status);
                for id in &working {
                    undone.push_str(&format!("; {}", self.withdraw(id).await));
                }
                return undone;
            }
            Ok(order) if unexecuted(order) && refusal.is_empty() => {
                format!("entry {entry} cancel sent (Status {})", order.status)
            }
            Ok(order) if unexecuted(order) => {
                format!("entry {entry} still working{refusal}")
            }
            Ok(order) => match orders::order_exec_qty(order) {
                Ok(qty) => format!(
                    "entry {entry} executed {qty} (Status {}{})",
                    order.status,
                    if is_done(order) {
                        ""
                    } else {
                        ", still working"
                    }
                ),
                Err(e) => format!("entry {entry} unreadable ({e})"),
            },
            Err(e) => format!("entry {entry} unread ({e}){refusal}"),
        };
        if !working.is_empty() {
            format!("{state}, its exits {} left in place", working.join(", "))
        } else if row.is_err() {
            format!("{state}, its exits unread")
        } else {
            format!("{state}, with no exit working")
        }
    }

    /// Cancels accepted member `id`, in words: its venue status where the cancel
    /// is refused.
    async fn withdraw(&self, id: &str) -> String {
        let Err(e) = self.client.delete_json(&self.order_url(id)).await else {
            return format!("accepted member {id} cancelled");
        };
        let status = match self.locate(Kind::Write, id).await {
            Ok(order) => format!("venue Status {}", order.status),
            Err(e) => format!("unlocatable ({e})"),
        };
        format!("accepted member {id} NOT cancelled ({e}), {status}, reconcile will settle it")
    }

    /// After an equity POST whose answer never arrived: the one order opened
    /// since [`orders::readback_floor`]`(t_pre)` that
    /// [`orders::Placed::may_adopt`] allows, matching the
    /// body's symbol, action, quantity and prices ([`orders::matches_readback`]);
    /// none or several is `AckedUnconfirmed`.
    async fn readback(
        &self,
        body: &Value,
        t_pre: jiff::Timestamp,
        cause: &str,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let field = |key: &str| body.get(key).and_then(Value::as_str);
        let (symbol, action, quantity) = (
            field("Symbol").unwrap_or_default(),
            field("TradeAction").unwrap_or_default(),
            field("Quantity").unwrap_or_default(),
        );
        let floor = orders::readback_floor(t_pre);
        let rows = tokio::time::timeout(self.place_phase_budget, async {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            self.fetch_open_and_historical(floor).await
        })
        .await
        .unwrap_or_else(|_| {
            Err(BrokerageError::Network(format!(
                "no answer in {} s",
                self.place_phase_budget.as_secs()
            )))
        })
        .map_err(|e| {
            BrokerageError::AckedUnconfirmed(format!(
                "place_order: {cause}, AND the read-back's own GET also failed ({e}) -- cannot \
                 determine whether the order landed; reconcile will settle it"
            ))
        })?;
        let mut candidates = Vec::new();
        for order in rows {
            if self.placed.may_adopt(&order)
                && orders::matches_readback(
                    &order,
                    symbol,
                    action,
                    quantity,
                    field("LimitPrice"),
                    field("StopPrice"),
                    floor,
                )
                .map_err(map_err)?
            {
                candidates.push(order);
            }
        }
        match orders::resolve_readback(&candidates) {
            orders::ReadbackOutcome::One(order) => {
                self.placed.add(&order.order_id);
                self.snapshot_from_order(order, orders::SnapshotPurpose::PlacementOrTracking)
            }
            orders::ReadbackOutcome::NoMatch => Err(BrokerageError::AckedUnconfirmed(format!(
                "place_order: {cause}; the read-back found ZERO orders matching (Symbol={symbol}, \
                 TradeAction={action}, Quantity={quantity}) opened at or after {floor} -- zero is \
                 NOT proof the order did not land; reconcile will settle it before retrying"
            ))),
            orders::ReadbackOutcome::Ambiguous(ids) => {
                Err(BrokerageError::AckedUnconfirmed(format!(
                    "place_order: {cause}; the read-back found {} candidate orders matching \
                     (Symbol={symbol}, TradeAction={action}, Quantity={quantity}): {ids:?} -- \
                     cannot disambiguate which (if any) is this placement",
                    ids.len()
                )))
            }
        }
    }

    async fn preview_impl(&self, intent: &OrderIntent) -> Result<OrderPreview, BrokerageError> {
        intent
            .validate()
            .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
        // No `OrderConfirmID`: the preview must not spend the key the placement
        // sends.
        let (endpoint, body) =
            order_body(&self.venue_account, intent, None, taji_plugin::clock::now())?;
        let raw = self
            .client
            .post_json(&self.client.v3_url(endpoint.confirm()), &body)
            .await
            .map_err(map_err)?;
        // `Confirmations[0]` is the entry on one order's body; an OCO pair has
        // no one order to estimate, so it answers `raw` alone.
        let first = (endpoint == Endpoint::Order)
            .then(|| raw.get("Confirmations")?.as_array()?.first())
            .flatten();
        let decimal = |key: &str| -> Option<Decimal> { first?.get(key)?.as_str()?.parse().ok() };
        Ok(OrderPreview {
            estimated_price: decimal("EstimatedPrice"),
            estimated_cost: decimal("EstimatedCost"),
            commission: decimal("EstimatedCommission"),
            warnings: Vec::new(),
            raw,
        })
    }

    async fn orders_impl(
        &self,
        account: &str,
        since: jiff::Timestamp,
    ) -> Result<Vec<OrderSnapshot>, BrokerageError> {
        self.check_account(account)?;
        let (effective_since, _) = clamp_since_to_vendor_cap(since, taji_plugin::clock::now());
        let all = self.fetch_open_and_historical(effective_since).await?;
        self.snapshots(all, since)
    }

    /// `rows` opened at or after `since` as snapshots, each group child folded
    /// into its parent. [`crate::futures_broker::TsFuturesBroker`] hands its
    /// group rows here.
    pub(crate) fn snapshots(
        &self,
        all: Vec<TsOrder>,
        since: jiff::Timestamp,
    ) -> Result<Vec<OrderSnapshot>, BrokerageError> {
        let mut out = Vec::with_capacity(all.len());
        let mut skipped = orders::SkipLedger::new();
        // A group's children are the venue's rows, not orders stadium placed:
        // listed beside their head, they fold into its snapshot instead.
        let ids: std::collections::BTreeSet<String> =
            all.iter().map(|o| o.order_id.clone()).collect();
        let (children, all): (Vec<TsOrder>, Vec<TsOrder>) =
            all.into_iter().partition(|o| folds_into(o, &ids).is_some());
        // The caller's `since`, not the clamped one: the clamp narrows what the
        // VENDOR will return, and re-filtering on it would additionally hide
        // open orders, which `/orders` returns regardless of age.
        for order in &all {
            if orders::parse_opened_at(order).map_err(map_err)? < since {
                continue;
            }
            match self.snapshot_from_order(order, orders::SnapshotPurpose::ReconcileView) {
                Ok(snapshot) => out.push(snapshot),
                // A terminal row holding nothing that this endpoint will not
                // describe must not brick every boot forever; everything else
                // still refuses. One impl of that rule, three callers:
                // `orders::row_holds_nothing`.
                Err(e) => {
                    if !orders::row_holds_nothing(order) {
                        return Err(e);
                    }
                    skipped.record(order, &e.to_string());
                }
            }
        }
        self.skip_warned.warn(&skipped);
        for child in &children {
            let Some(head) = folds_into(child, &ids) else {
                continue;
            };
            if let (Some(parent), Some(row)) = (
                out.iter_mut().find(|s| s.order_id == head),
                all.iter().find(|o| o.order_id == head),
            ) {
                let mates = children
                    .iter()
                    .filter(|c| folds_into(c, &ids) == Some(head));
                self.fold_child(row, parent, child, tranche_of(child, mates))?;
            }
        }
        Ok(out)
    }

    /// One group member into its parent's snapshot as a named leg: its role,
    /// its own id and state, its price and limit, its executions (ids stay the child's);
    /// the group rests while the child does. `tranche` is the child's pair
    /// ([`tranche_of`]); the head's own legs are tranche 0, as a placed
    /// bracket's entry is.
    fn fold_child(
        &self,
        row: &TsOrder,
        parent: &mut OrderSnapshot,
        child: &TsOrder,
        tranche: u32,
    ) -> Result<(), BrokerageError> {
        parent.cancelable |= orders::is_terminal_status(&child.status) == Some(false);
        // An `OSP` child's parent is the entry; a pair's head is an exit itself.
        let own = if parent_of(child) == Some(row.order_id.as_str()) {
            Some(LegRole::Entry)
        } else {
            role_of(row)
        };
        let (own_price, own_limit) = member_prices(row)?;
        for leg in parent.legs.iter_mut().filter(|l| l.order_id.is_none()) {
            leg.role = own;
            leg.price = own_price;
            leg.limit = own_limit;
            leg.tranche = Some(0);
        }
        match self.snapshot_from_order(child, orders::SnapshotPurpose::ReconcileView) {
            Ok(snap) => {
                let (price, limit) = member_prices(child)?;
                parent
                    .legs
                    .extend(snap.legs.into_iter().map(|leg| LegState {
                        role: role_of(child),
                        order_id: Some(child.order_id.clone()),
                        state: Some(snap.state.clone()),
                        price,
                        limit,
                        tranche: Some(tranche),
                        ..leg
                    }));
            }
            Err(e) if !orders::row_holds_nothing(child) => return Err(e),
            Err(_) => {}
        }
        Ok(())
    }

    /// Cancels `order_id` and every OCO/BRK sibling still working: cancelling
    /// one OCO member leaves the other working (measured, `100000053`/`421`),
    /// while an OSO parent's children go with it (measured, `100000049`). One the
    /// venue is done with (a filled entry, a pair's member already cancelled)
    /// has only those links left to cancel, its `OSO` children among them.
    /// Every one is tried ([`fan_out::cancelled`]).
    async fn cancel_impl(&self, order_id: &str) -> Result<(), BrokerageError> {
        let mut answers = Vec::new();
        for member in fan_out::members(order_id).unwrap_or_else(|| vec![order_id]) {
            if let Err(e) = self.cancel_group(member, &mut answers).await {
                answers.push(Err(e));
            }
        }
        fan_out::cancelled(answers)
    }

    async fn delete(&self, order_id: &str) -> Result<(), BrokerageError> {
        let sent = self.client.delete_json(&self.order_url(order_id)).await;
        sent.map(drop).map_err(map_err)
    }

    /// Each DELETE's answer goes in `answers`; an `Err` is a row unread.
    async fn cancel_group(
        &self,
        order_id: &str,
        answers: &mut Vec<Result<(), BrokerageError>>,
    ) -> Result<(), BrokerageError> {
        let row = self.locate(Kind::Write, order_id).await?;
        let done = is_done(&row);
        if !done {
            answers.push(self.delete(order_id).await);
        }
        for link in row
            .conditional_orders
            .iter()
            .filter(|c| match c.relationship.as_str() {
                "OCO" | "BRK" => true,
                "OSO" => done,
                _ => false,
            })
        {
            match self.locate(Kind::Write, &link.order_id).await {
                Ok(linked) if orders::is_terminal_status(&linked.status) == Some(false) => {
                    answers.push(self.delete(&linked.order_id).await);
                }
                Ok(_) => {}
                Err(e) => answers.push(Err(e)),
            }
        }
        Ok(())
    }

    /// The id of `order_id`'s group member that is `leg`: the target is the
    /// `Limit` member, the stop the `Stop*` one. A bracket parent's members are
    /// its `OSO` children; an OCO or BRK member's are itself and its sibling.
    async fn group_leg(&self, order_id: &str, leg: Leg) -> Result<String, BrokerageError> {
        let row = self.locate(Kind::Write, order_id).await?;
        let paired = row
            .conditional_orders
            .iter()
            .any(|c| matches!(c.relationship.as_str(), "OCO" | "BRK"));
        let mut members = Vec::new();
        for c in row
            .conditional_orders
            .iter()
            .filter(|c| c.relationship != "OSP")
        {
            members.push(self.locate(Kind::Write, &c.order_id).await?);
        }
        if paired {
            members.push(row);
        }
        let hits: Vec<&TsOrder> = members
            .iter()
            .filter(|m| match (leg, m.order_type.as_deref()) {
                (Leg::Take, Some("Limit")) => true,
                (Leg::Stop, Some(t)) => t.starts_with("Stop"),
                _ => false,
            })
            .collect();
        match hits.as_slice() {
            [one] => Ok(one.order_id.clone()),
            _ => Err(BrokerageError::NotFound(format!(
                "order {order_id} has {} {leg:?} members in its group, not one",
                hits.len()
            ))),
        }
    }

    async fn replace_impl(
        &self,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Result<ReplaceAck, BrokerageError> {
        // A fan-out reprices one member's leg; no single PUT moves every entry.
        let order_id = match fan_out::members(order_id) {
            Some(members) => req
                .tranche
                .filter(|_| req.leg.is_some())
                .and_then(|i| members.get(i as usize).copied())
                .ok_or_else(|| unsent("a multi_bracket reprice without its tranche's leg"))?,
            None => order_id,
        };
        let target = match req.leg {
            None => order_id.to_string(),
            Some(leg) => self.group_leg(order_id, leg).await?,
        };
        let mut body = Map::new();
        if let Some(px) = req.limit_price {
            body.insert("LimitPrice".into(), json!(price(px)));
        }
        if let Some(px) = req.stop_price {
            body.insert("StopPrice".into(), json!(price(px)));
        }
        let resp = self
            .client
            .put_json(&self.order_url(&target), &Value::Object(body))
            .await
            .map_err(map_err)?;
        // The whole justification for replace over cancel-and-place is that the
        // id is preserved (measured), so an id that comes back
        // different means this crate no longer knows which order is live.
        match orders::find_order_id(&resp) {
            Some(echoed) if echoed == target => {}
            Some(echoed) => {
                return Err(BrokerageError::Provider(format!(
                    "ReplaceOrder for {target} echoed a DIFFERENT OrderID ({echoed}); the PUT \
                     returned 2xx, so an order may exist under EITHER id; reconcile will settle it. Raw response: {resp}"
                )));
            }
            None => {
                return Err(BrokerageError::Provider(format!(
                    "ReplaceOrder for {target} returned 2xx with no locatable OrderID -- cannot \
                     confirm the replace targeted the order this crate expected. Raw response: \
                     {resp}"
                )));
            }
        }
        let after = self.locate(Kind::Write, &target).await?;
        Ok(ReplaceAck {
            replaced_order_id: target.clone(),
            new_order_id: target,
            new_ref: None,
            state: orders::normalize_order_state(&after).map_err(map_err)?,
        })
    }
}

/// Whether the venue is done with `order`; a status it can't place is not done.
fn is_done(order: &TsOrder) -> bool {
    orders::is_terminal_status(&order.status) == Some(true)
}

/// Whether `order` reads as having executed nothing: a row that contradicts
/// itself (`FLL` with no quantity) does not.
fn unexecuted(order: &TsOrder) -> bool {
    orders::order_exec_qty(order).is_ok_and(|qty| qty.is_zero())
        && orders::normalize_order_state(order).is_ok()
}

/// How many orders `body` posts: an entry and its `OSOs`' children, or a
/// group's `Orders`.
fn posted_members(endpoint: Endpoint, body: &Value) -> usize {
    let count = |orders: &Value| orders.as_array().map_or(0, Vec::len);
    match endpoint {
        Endpoint::Order => {
            1 + body["OSOs"]
                .as_array()
                .map_or(0, |osos| osos.iter().map(|oso| count(&oso["Orders"])).sum())
        }
        Endpoint::Group => count(&body["Orders"]),
    }
}

fn price(px: Decimal) -> String {
    px.normalize().to_string()
}

/// The unsent refusal, in this venue's words.
fn unsent(shape: &str) -> BrokerageError {
    BrokerageError::unsent(BROKER_ID, shape)
}

/// `TimeInForceRequest` for `tif`. `extended` takes the `+` durations (DYP,
/// GCP, GDP), which the venue holds for a limit alone (measured: a stop on GCP
/// is refused, `100000059`).
pub(crate) fn time_in_force(tif: Tif, extended: bool) -> Result<Value, BrokerageError> {
    let duration = match (tif, extended) {
        (Tif::Day, false) => "DAY",
        (Tif::Day, true) => "DYP",
        (Tif::Gtc, false) => "GTC",
        (Tif::Gtc, true) => "GCP",
        (Tif::Gtd(_), false) => "GTD",
        (Tif::Gtd(_), true) => "GDP",
        (Tif::Ioc, false) => "IOC",
        (Tif::Fok, false) => "FOK",
        (Tif::Ioc | Tif::Fok, true) => {
            return Err(unsent(&format!("extended tif {}", tif.word())));
        }
        (
            Tif::Dtc
            | Tif::Gtx
            | Tif::Minutes
            | Tif::EndOfWeek
            | Tif::EndOfMonth
            | Tif::NextEndOfMonth,
            _,
        ) => {
            return Err(unsent(&format!("tif {}", tif.word())));
        }
    };
    Ok(match tif {
        // The full instant is required and only its date is read (`Expiration`).
        Tif::Gtd(GoodTill::Date(date)) => {
            json!({"Duration": duration, "Expiration": format!("{date}T00:00:00Z")})
        }
        Tif::Gtd(GoodTill::At(_)) => return Err(unsent("tif gtd at an instant")),
        _ => json!({"Duration": duration}),
    })
}

/// An exec's `OrderType`, prices and duration, on every class. The auctions
/// are a duration on this venue (`OPG`, `CLO`), so they take `Day` alone (the
/// `Tif` rule: auction participation is a shape, never a duration). A trailing
/// stop is `StopMarket` plus `AdvancedOptions.TrailingStop`.
fn exec_fields(
    exec: &Exec,
    tif: Tif,
    extended: bool,
) -> Result<Map<String, Value>, BrokerageError> {
    let mut f = Map::new();
    let auction = match exec {
        Exec::Moc | Exec::Loc(_) => Some("CLO"),
        Exec::Moo | Exec::Loo(_) => Some("OPG"),
        Exec::Market
        | Exec::Limit(_)
        | Exec::Stop(_)
        | Exec::StopLimit { .. }
        | Exec::TrailingStop(_) => None,
        Exec::TrailingStopLimit { .. }
        | Exec::Mit(_)
        | Exec::Lit { .. }
        | Exec::Mtl
        | Exec::Auction(_)
        | Exec::Vol { .. } => return Err(unsent(exec.order_word().wire())),
    };
    let (order_type, limit, stop) = match exec {
        Exec::Market | Exec::Moc | Exec::Moo => ("Market", None, None),
        Exec::Limit(px) | Exec::Loo(px) | Exec::Loc(px) => ("Limit", Some(*px), None),
        Exec::Stop(px) => ("StopMarket", None, Some(*px)),
        Exec::StopLimit { stop, limit } => ("StopLimit", Some(*limit), Some(*stop)),
        Exec::TrailingStop(trail) => {
            f.insert(
                "AdvancedOptions".into(),
                json!({"TrailingStop": trail_offset(*trail)?}),
            );
            ("StopMarket", None, None)
        }
        Exec::TrailingStopLimit { .. }
        | Exec::Mit(_)
        | Exec::Lit { .. }
        | Exec::Mtl
        | Exec::Auction(_)
        | Exec::Vol { .. } => return Err(unsent(exec.order_word().wire())),
    };
    f.insert("OrderType".into(), json!(order_type));
    if let Some(px) = limit {
        f.insert("LimitPrice".into(), json!(price(px)));
    }
    if let Some(px) = stop {
        f.insert("StopPrice".into(), json!(price(px)));
    }
    let tif = match auction {
        Some(duration) if tif == Tif::Day && !extended => json!({"Duration": duration}),
        Some(_) => {
            return Err(unsent(&format!(
                "{} with tif {}{}",
                exec.order_word().wire(),
                tif.word(),
                if extended { " extended" } else { "" }
            )));
        }
        None => time_in_force(tif, extended)?,
    };
    f.insert("TimeInForce".into(), tif);
    Ok(f)
}

/// `AdvancedOptions.TrailingStop`: an amount or a percent; no tick trail.
pub(crate) fn trail_offset(trail: Trail) -> Result<Value, BrokerageError> {
    Ok(match trail {
        Trail::Amount(a) => json!({"Amount": price(a)}),
        Trail::Percent(p) => json!({"Percent": price(p)}),
        Trail::Ticks(_) => return Err(unsent("a trail in ticks")),
    })
}

/// `Constraints` into `AdvancedOptions`, beside a trailing stop's. A route
/// alone adds none: it rides `Route`.
fn constrain(
    f: &mut Map<String, Value>,
    c: &Constraints,
    now: jiff::Timestamp,
) -> Result<(), BrokerageError> {
    let Value::Object(fields) = orders::advanced_options(c, now)? else {
        return Ok(());
    };
    if fields.is_empty() {
        return Ok(());
    }
    f.entry("AdvancedOptions")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .expect("AdvancedOptions is built as an object")
        .extend(fields);
    Ok(())
}

/// The `Route` an order of `kind` sends: its constraints' route, else the
/// default.
fn route_of(kind: &OrderKind) -> String {
    kind.constraints()
        .and_then(|c| c.route.clone())
        .unwrap_or_else(|| orders::ROUTE.to_string())
}

/// An equity `TradeAction`: `Open` on a sell is `SELLSHORT`, `Close` on a buy
/// `BUYTOCOVER`.
fn equity_action(side: Side, effect: Option<PositionIntentEffect>) -> &'static str {
    match (side, effect) {
        (Side::Buy, Some(PositionIntentEffect::Close)) => "BUYTOCOVER",
        (Side::Sell, Some(PositionIntentEffect::Open)) => "SELLSHORT",
        (side, _) => orders::trade_action(side),
    }
}

/// The two exits of a pair or an OTO, on the side that closes an entry of
/// `entry` (a buy exits by `SELL`, a sell by `BUYTOCOVER`).
fn exit_action(entry: Side) -> &'static str {
    match entry {
        Side::Buy => "SELL",
        Side::Sell => "BUYTOCOVER",
    }
}

fn flip(side: Side) -> Side {
    match side {
        Side::Buy => Side::Sell,
        Side::Sell => Side::Buy,
    }
}

/// An equity's venue symbol ([`crate::spell`]).
fn equity_symbol(symbol: &str) -> Result<String, BrokerageError> {
    let equity = taji_plugin::vendor::brokerage::Subject::Instrument(Instrument::Equity {
        symbol: symbol.to_string(),
    });
    crate::spell(&equity).map_err(|e| BrokerageError::OrderRejected(e.to_string()))
}

/// A dated future's venue symbol (`ESZ26`).
fn future_symbol(future: &Instrument) -> Result<String, BrokerageError> {
    crate::occ::spell(future).map_err(|e| BrokerageError::OrderRejected(e.to_string()))
}

/// One contract's venue symbol.
fn option_symbol(option: &Instrument) -> Result<String, BrokerageError> {
    match option {
        Instrument::Option { .. } => {
            crate::occ::spell(option).map_err(|e| BrokerageError::OrderRejected(e.to_string()))
        }
        other => Err(unsent(&format!("{} as an option", other.id()))),
    }
}

fn target_fields(take_profit: Decimal, tif: Tif) -> Result<Map<String, Value>, BrokerageError> {
    exec_fields(&Exec::Limit(take_profit), tif, false)
}

fn stop_fields(stop: &Stop, tif: Tif) -> Result<Map<String, Value>, BrokerageError> {
    let exec = match stop.limit {
        Some(limit) => Exec::StopLimit {
            stop: stop.price,
            limit,
        },
        None => Exec::Stop(stop.price),
    };
    exec_fields(&exec, tif, false)
}

/// The body `intent` posts, and where. `confirm` is the `OrderConfirmID` the
/// first order carries; a preview sends none. `now` is what an `activate_at` is
/// read against ([`orders::advanced_options`]).
fn order_body(
    account: &str,
    intent: &OrderIntent,
    confirm: Option<&str>,
    now: jiff::Timestamp,
) -> Result<(Endpoint, Value), BrokerageError> {
    let route = route_of(&intent.kind);
    let order = |symbol: &str,
                 qty: Decimal,
                 action: &str,
                 mut f: Map<String, Value>|
     -> Result<Value, BrokerageError> {
        f.insert("AccountID".into(), json!(account));
        f.insert("Symbol".into(), json!(symbol));
        f.insert(
            "Quantity".into(),
            json!(
                orders::whole_contract_quantity(qty)
                    .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?
            ),
        );
        f.insert("TradeAction".into(), json!(action));
        f.insert("Route".into(), json!(route));
        Ok(Value::Object(f))
    };
    let entry = |word: OrderWord| -> Result<(), BrokerageError> {
        match word {
            OrderWord::Market | OrderWord::Limit => Ok(()),
            other => Err(unsent(&format!("{} entry", other.wire()))),
        }
    };
    // A future group's exits take DAY or GTC, as an equity group's do.
    let group_tif = |tif: Tif| -> Result<(), BrokerageError> {
        match tif {
            Tif::Day | Tif::Gtc => Ok(()),
            other => Err(unsent(&format!("future group tif {}", other.word()))),
        }
    };
    if let Some(t) = intent.kind.tranches().iter().find(|t| !t.oca.is_cancel()) {
        return Err(unsent(&format!("oca {}", t.oca.wire())));
    }
    let class = intent.kind.class();
    let (endpoint, mut body) = match &intent.kind {
        OrderKind::Spread { .. } if class == InstrumentClass::Option => {
            return Err(BrokerageError::Unsupported(
                "TsOptionsBroker places a multi-leg option".to_string(),
            ));
        }
        OrderKind::Spread { .. } => return Err(unsent("future_spread")),
        OrderKind::Order { exits, .. } if exits.len() > 1 => {
            return Err(unsent(OrderWord::MultiBracket.wire()));
        }
        OrderKind::Order {
            instrument,
            side,
            qty,
            entry: exec,
            exits,
            tif,
            session,
            ..
        } if !exits.is_empty() => {
            let exit = &exits[0];
            // `Route` is the one constraint a group's body carries.
            let unwritten: Vec<&str> = (intent.kind.words().into_iter())
                .filter(|word| *word != ConstraintWord::Route)
                .map(ConstraintWord::wire)
                .collect();
            if !unwritten.is_empty() {
                return Err(unsent(&format!(
                    "{} with {}",
                    intent.kind.word().wire(),
                    unwritten.join(", ")
                )));
            }
            // A group's three `TradeAction`s: the entry's, its exits', and an
            // OCO's (whose `side` closes the held position). A future has no
            // SELLSHORT or BUYTOCOVER.
            let (symbol, open, close, held) = match instrument {
                Instrument::Equity { symbol } => {
                    // Exits take DAY/GTC only (`exec_fields`), which the venue
                    // refuses after 16:00 and, for a stop, on GCP.
                    if !session.is_regular() {
                        return Err(unsent(&format!("extended {}", intent.kind.word().wire())));
                    }
                    (
                        equity_symbol(symbol)?,
                        equity_action(*side, Some(PositionIntentEffect::Open)),
                        exit_action(*side),
                        equity_action(*side, Some(PositionIntentEffect::Close)),
                    )
                }
                Instrument::Future { .. } => {
                    group_tif(*tif)?;
                    (
                        future_symbol(instrument)?,
                        orders::trade_action(*side),
                        orders::trade_action(flip(*side)),
                        orders::trade_action(*side),
                    )
                }
                // Regular session only.
                Instrument::Option { .. } => (
                    option_symbol(instrument)?,
                    orders::option_trade_action(*side, true),
                    orders::option_trade_action(flip(*side), false),
                    orders::option_trade_action(*side, false),
                ),
                // SIM refused one on the futures path, 2026-09-24.
                Instrument::FutureOption { .. } => return Err(unsent("future_option")),
                Instrument::Crypto { .. } | Instrument::Forex { .. } | Instrument::Index { .. } => {
                    return Err(unsent(class.wire()));
                }
            };
            match (exec, exit.take) {
                (Some(exec), take) => {
                    entry(exec.order_word())?;
                    let (kind, exits) = match take {
                        Some(take) => (
                            "BRK",
                            vec![target_fields(take, *tif)?, stop_fields(&exit.stop, *tif)?],
                        ),
                        None => ("NORMAL", vec![stop_fields(&exit.stop, *tif)?]),
                    };
                    let exits = exits
                        .into_iter()
                        .map(|f| order(&symbol, *qty, close, f))
                        .collect::<Result<Vec<_>, _>>()?;
                    let mut body = order(&symbol, *qty, open, exec_fields(exec, *tif, false)?)?;
                    body["OSOs"] = json!([{"Type": kind, "Orders": exits}]);
                    (Endpoint::Order, body)
                }
                (None, Some(take)) => {
                    let legs = [
                        order(&symbol, *qty, held, target_fields(take, *tif)?)?,
                        order(&symbol, *qty, held, stop_fields(&exit.stop, *tif)?)?,
                    ];
                    // BRK decrements the sibling on a partial fill; OCO does not.
                    (Endpoint::Group, json!({"Type": "BRK", "Orders": legs}))
                }
                (None, None) => return Err(unsent("an OCO without a take")),
            }
        }
        OrderKind::Order { entry: None, .. } => return Err(unsent("an order with no entry")),
        OrderKind::Order {
            instrument: Instrument::Equity { symbol },
            side,
            qty,
            entry: Some(exec),
            tif,
            session,
            notional,
            effect,
            constraints,
            ..
        } => {
            if notional.is_some() {
                return Err(unsent("notional"));
            }
            if *session == EquitySession::H24 {
                return Err(unsent(&format!("equity session {}", session.wire())));
            }
            let mut f = exec_fields(exec, *tif, !session.is_regular())?;
            if let Some(c) = constraints.as_ref().filter(|c| c.is_set()) {
                constrain(&mut f, c, now)?;
            }
            (
                Endpoint::Order,
                order(
                    &equity_symbol(symbol)?,
                    *qty,
                    equity_action(*side, *effect),
                    f,
                )?,
            )
        }
        OrderKind::Order {
            instrument: instrument @ Instrument::Option { .. },
            side,
            qty,
            entry: Some(exec),
            tif,
            session,
            constraints,
            ..
        } => {
            if !session.is_regular() {
                return Err(unsent(&format!("option session {}", session.wire())));
            }
            let action = orders::option_trade_action(
                *side,
                intent.kind.option_effect() == PositionIntentEffect::Open,
            );
            let mut f = exec_fields(exec, *tif, false)?;
            if let Some(c) = constraints.as_ref().filter(|c| c.is_set()) {
                constrain(&mut f, c, now)?;
            }
            (
                Endpoint::Order,
                order(&option_symbol(instrument)?, *qty, action, f)?,
            )
        }
        // Preview only: `TsFuturesBroker` places.
        OrderKind::Order {
            instrument: instrument @ Instrument::Future { .. },
            side,
            qty,
            entry: Some(exec),
            tif,
            constraints,
            ..
        } => {
            let contract = &future_symbol(instrument)?;
            let mut f = exec_fields(exec, *tif, false)?;
            if let Some(c) = constraints.as_ref().filter(|c| c.is_set()) {
                // As `TsFuturesBroker` refuses it: "Valid for Equities and Options".
                if c.all_or_none {
                    return Err(unsent("all_or_none on a future"));
                }
                if c.route.is_some() {
                    return Err(unsent("route on a future: the venue lists none"));
                }
                if let Some(word) = c.equity_only() {
                    return Err(unsent(&format!("{word} on a future: equities only")));
                }
                constrain(&mut f, c, now)?;
            }
            (
                Endpoint::Order,
                order(contract, *qty, orders::trade_action(*side), f)?,
            )
        }
        OrderKind::Order {
            instrument: Instrument::FutureOption { .. },
            ..
        } => return Err(unsent("future_option")),
        OrderKind::Order {
            instrument:
                Instrument::Crypto { .. } | Instrument::Forex { .. } | Instrument::Index { .. },
            ..
        } => return Err(unsent(class.wire())),
    };
    if let Some(id) = confirm {
        let first = match endpoint {
            Endpoint::Order => &mut body,
            Endpoint::Group => &mut body["Orders"][0],
        };
        first["OrderConfirmID"] = json!(id);
    }
    Ok((endpoint, body))
}

/// What the venue was ASKED for, off the status row. `None` when the row names
/// no leg -- a row with no instrument states no ask, and a guess here draws a
/// wrong order on the book. `tif` stays `None`: [`TsOrder`] decodes no
/// `Duration`.
fn asked_of(order: &TsOrder, legs: &[LegState]) -> Result<Option<Asked>, BrokerageError> {
    let (Some(row), Some(leg)) = (order.legs.first(), legs.first()) else {
        return Ok(None);
    };
    let limit = order
        .limit_price
        .as_deref()
        .map(|p| decimal_of(order, "LimitPrice", p))
        .transpose()?;
    let stop = order
        .stop_price
        .as_deref()
        .map(|p| decimal_of(order, "StopPrice", p))
        .transpose()?;
    let mut asked = Asked {
        symbol: leg.instrument_id.clone(),
        side: leg.side,
        qty: decimal_of(order, "QuantityOrdered", &row.quantity_ordered)?,
        limit,
        stop,
        tif: None,
        group: order
            .conditional_orders
            .iter()
            .map(|c| GroupLink {
                relationship: c.relationship.clone(),
                order_id: c.order_id.clone(),
            })
            .collect(),
        algo: None,
        volatility: None,
        // A multi-leg row states each leg's own effect in `legs`.
        effect: match order.legs.as_slice() {
            [row] if option_of(&leg.instrument_id).is_some() => effect_of(row),
            _ => None,
        },
        legs: Vec::new(),
        net: None,
        fixed: None,
    };
    if let Some((spread, combos)) = spread_of(order, legs) {
        let net = limit.map(NetPrice::of_signed);
        asked.symbol = spread[0].instrument.underlying().to_string();
        asked.side = match net {
            Some(NetPrice::Credit(_)) => Side::Sell,
            _ => Side::Buy,
        };
        asked.qty = combos;
        asked.limit = None;
        asked.legs = spread;
        asked.net = net;
    }
    Ok(Some(asked))
}

fn decimal_of(order: &TsOrder, field: &str, raw: &str) -> Result<Decimal, BrokerageError> {
    raw.parse().map_err(|e| {
        BrokerageError::Provider(format!(
            "order {} {field} {raw:?} is not a Decimal: {e}",
            order.order_id
        ))
    })
}

/// A group member's resting price, its stop else its limit (`None` for a market
/// member), and its limit when it has a stop too.
fn member_prices(order: &TsOrder) -> Result<(Option<Decimal>, Option<Decimal>), BrokerageError> {
    let stop = (order.stop_price.as_deref())
        .map(|p| decimal_of(order, "StopPrice", p))
        .transpose()?;
    let limit = (order.limit_price.as_deref())
        .map(|p| decimal_of(order, "LimitPrice", p))
        .transpose()?;
    Ok((stop.or(limit), stop.and(limit)))
}

/// A multi-leg option row's legs and its combos, where every leg is an option
/// symbol of whole-number quantities and the row has no stop. `None` leaves the
/// row's legs unstated, which a reader refuses rather than reads as its first
/// leg.
fn spread_of(order: &TsOrder, legs: &[LegState]) -> Option<(Vec<SpreadLeg>, Decimal)> {
    if order.legs.len() < 2 || order.stop_price.is_some() {
        return None;
    }
    let sizes: Vec<u64> = order
        .legs
        .iter()
        .map(|l| l.quantity_ordered.parse::<u64>().ok().filter(|q| *q > 0))
        .collect::<Option<_>>()?;
    let combos = sizes.iter().copied().reduce(gcd)?;
    let spread = legs
        .iter()
        .zip(&sizes)
        .zip(&order.legs)
        .map(|((leg, size), row)| {
            Some(SpreadLeg {
                instrument: option_of(&leg.instrument_id)?,
                side: leg.side,
                ratio: u32::try_from(size / combos).ok()?,
                effect: effect_of(row),
            })
        })
        .collect::<Option<_>>()?;
    Some((spread, Decimal::from(combos)))
}

/// A leg row's `OpenOrClose` as the listing spells it, `Open` or `Close`.
fn effect_of(row: &orders::TsOrderLeg) -> Option<PositionIntentEffect> {
    match row.open_or_close.as_deref()? {
        "Open" => Some(PositionIntentEffect::Open),
        "Close" => Some(PositionIntentEffect::Close),
        _ => None,
    }
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// An option as TradeStation spells it, `SPXW 261120P5650`; the inverse of
/// [`crate::occ::spell`].
fn option_of(symbol: &str) -> Option<Instrument> {
    let (root, tail) = symbol.split_once(' ')?;
    let (expiry, strike) = (tail.get(..6)?, tail.get(7..)?);
    let right = match tail.get(6..7)? {
        "C" => OptionRight::Call,
        "P" => OptionRight::Put,
        _ => return None,
    };
    let part = |at: std::ops::Range<usize>| expiry.get(at)?.parse::<i16>().ok();
    let expiry =
        jiff::civil::Date::new(2000 + part(0..2)?, part(2..4)? as i8, part(4..6)? as i8).ok()?;
    Some(Instrument::Option {
        root: root.to_string(),
        expiry,
        strike: strike.parse().ok()?,
        right,
    })
}

/// What this adapter sends: each shape built to the v3 OpenAPI order body
/// and unit-tested against it; which of them SIM has taken is
/// `tradestation.md ## Orders`. Free-standing so the coverage map can read it
/// without a credential (declared, never probed).
pub fn ts_equity_capabilities() -> CapabilityMatrix {
    CapabilityMatrix {
        equity: AssetCapability {
            trade: true,
            data: true,
            multi_leg: false,
            index_underlyings: false,
            orders: OrderCoverage {
                kinds: vec![
                    OrderWord::Market,
                    OrderWord::Limit,
                    OrderWord::Stop,
                    OrderWord::StopLimit,
                    OrderWord::TrailingStop,
                    // `Duration` OPG and CLO.
                    OrderWord::Moc,
                    OrderWord::Moo,
                    OrderWord::Loo,
                    OrderWord::Loc,
                    OrderWord::Bracket,
                    // One bracket per tranche, acked as one parent.
                    OrderWord::MultiBracket,
                    OrderWord::Oto,
                    // `ordergroups` `Type: BRK`.
                    OrderWord::Oco,
                ],
                tifs: vec![
                    TifWord::Day,
                    TifWord::Gtc,
                    TifWord::Gtd,
                    TifWord::Ioc,
                    TifWord::Fok,
                ],
                sessions: SessionSet {
                    extended: true,
                    ..SessionSet::regular_only()
                },
                short: Tri::Yes,
                // `Route` and every `AdvancedOptions` field `Constraints` has.
                constraints: orders::CONSTRAINTS.to_vec(),
                ..OrderCoverage::default()
            },
        },
        option: AssetCapability {
            trade: true,
            data: false,
            multi_leg: false,
            index_underlyings: false,
            orders: OrderCoverage {
                kinds: vec![
                    OrderWord::Market,
                    OrderWord::Limit,
                    OrderWord::Stop,
                    OrderWord::StopLimit,
                    OrderWord::TrailingStop,
                    OrderWord::Bracket,
                    OrderWord::Oto,
                    OrderWord::Oco,
                ],
                tifs: vec![
                    TifWord::Day,
                    TifWord::Gtc,
                    TifWord::Gtd,
                    TifWord::Ioc,
                    TifWord::Fok,
                ],
                sessions: SessionSet::regular_only(),
                // `SELLTOOPEN`.
                short: Tri::Yes,
                // `Route` and `AdvancedOptions.AllOrNone`.
                constraints: vec![ConstraintWord::AllOrNone, ConstraintWord::Route],
                ..OrderCoverage::default()
            },
        },
        ..CapabilityMatrix::default()
    }
}

/// The group parent a child row names, by its `OSP` link.
fn parent_of(order: &TsOrder) -> Option<&str> {
    order
        .conditional_orders
        .iter()
        .find(|c| c.relationship == "OSP")
        .map(|c| c.order_id.as_str())
}

/// A group member's part by its type: the `Limit` is the take, a `Stop*` the stop.
fn role_of(order: &TsOrder) -> Option<LegRole> {
    match order.order_type.as_deref() {
        Some("Limit") => Some(LegRole::Take),
        Some(t) if t.starts_with("Stop") => Some(LegRole::Stop),
        _ => None,
    }
}

/// Venue order ids in the venue's own order: numeric, compared as numbers.
fn id_key(id: &str) -> (usize, &str) {
    (id.len(), id)
}

/// The listed row `order` folds into: its `OSP` parent, else its lowest `BRK`
/// or `OCO` sibling below it, so a pair lists once, as its lowest id — the row
/// a placement answers with.
fn folds_into<'a>(
    order: &'a TsOrder,
    listed: &std::collections::BTreeSet<String>,
) -> Option<&'a str> {
    if let Some(parent) = parent_of(order).filter(|p| listed.contains(*p)) {
        return Some(parent);
    }
    order
        .conditional_orders
        .iter()
        .filter(|c| matches!(c.relationship.as_str(), "BRK" | "OCO"))
        .map(|c| c.order_id.as_str())
        .filter(|id| listed.contains(*id) && id_key(id) < id_key(&order.order_id))
        .min_by_key(|id| id_key(id))
}

/// The lowest id of `order`'s `BRK`/`OCO` pair, itself included: one key per pair.
fn pair_key(order: &TsOrder) -> &str {
    order
        .conditional_orders
        .iter()
        .filter(|c| matches!(c.relationship.as_str(), "BRK" | "OCO"))
        .map(|c| c.order_id.as_str())
        .chain(std::iter::once(order.order_id.as_str()))
        .min_by_key(|id| id_key(id))
        .expect("the order's own id")
}

/// `child`'s tranche: its pair's rank, by lowest id, among `mates`' pairs, the
/// children folded into one head. A bracket's exits are tranche 0; an entry
/// with several pairs numbers them.
fn tranche_of<'a>(child: &TsOrder, mates: impl Iterator<Item = &'a TsOrder>) -> u32 {
    let mut keys: Vec<&str> = mates.map(pair_key).collect();
    keys.sort_by_key(|id| id_key(id));
    keys.dedup();
    let key = pair_key(child);
    keys.iter().position(|k| *k == key).unwrap_or(0) as u32
}

/// What this adapter rests: a bracket as one `OSO BRK` group on an entry
/// (measured, `100000052`), whose exits the venue links `BRK`, and a standalone
/// stop (a GTC stop rested, `100000060`). Depth 1 is the floor: one pair per
/// entry is all that was placed. The regular-only session set is a labeled
/// floor, not a measurement.
pub fn ts_equity_protection() -> ProtectionMatrix {
    ProtectionMatrix {
        equity: ProtectionCapability {
            native_bracket: NativeBracket::BracketNative,
            bracket_depth: Some(1),
            oco: true,
            resting_protective: RestingProtective::Scoped(ProtectiveScope {
                direction: DirectionScope::Any,
                structure: StructureScope::Any,
                sessions: SessionSet::regular_only(),
                entry_window: None,
            }),
            duplicate_protective_ok: Tri::Unverified,
        },
        ..ProtectionMatrix::default()
    }
}

impl ExecutionOps for TsEquityBroker {
    fn broker_id(&self) -> &'static str {
        BROKER_ID
    }

    fn capabilities(&self) -> CapabilityMatrix {
        ts_equity_capabilities()
    }

    fn protection(&self) -> ProtectionMatrix {
        ts_equity_protection()
    }

    /// The ONE ref this adapter stakes: the `OrderConfirmID` it sends, which is
    /// a pure function of the intent ([`orders::order_confirm_id`]).
    ///
    /// The venue echoes it on no status row this crate has ever measured, so
    /// `OrderSnapshot::ref_id` is `None` and reconcile Phase A cannot adopt on
    /// it; stadium's forgery guard compares only when BOTH sides are `Some`, so
    /// staking it costs nothing and names the dedupe key that is genuinely on
    /// the wire.
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        Some(orders::order_confirm_id(*intent.intent_id.as_bytes()))
    }

    fn place_order(
        &self,
        _token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        let intent = intent.clone();
        // A fan-out is several POSTs and cancels in a row, so the whole call is
        // bounded, not each request.
        Box::pin(async move {
            let budget = self.place_phase_budget * 2;
            tokio::time::timeout(budget, self.place_impl(&intent))
                .await
                .unwrap_or_else(|_| {
                    Err(BrokerageError::AckedUnconfirmed(format!(
                        "tradestation place_order did not finish in {} s; reconcile will settle it",
                        budget.as_secs()
                    )))
                })
        })
    }

    fn order_status(
        &self,
        _token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        let order_id = order_id.to_string();
        Box::pin(async move {
            let Some(members) = fan_out::members(&order_id) else {
                return self.status_one(&order_id).await;
            };
            let mut read = Vec::with_capacity(members.len());
            for member in &members {
                read.push(self.status_one(member).await?);
            }
            Ok(fan_out::fan_in(order_id, None, read))
        })
    }

    fn orders_since(
        &self,
        _token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        let account = account.to_string();
        Box::pin(async move { self.orders_impl(&account, since).await })
    }

    fn positions(
        &self,
        _token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        let account = account.to_string();
        Box::pin(async move {
            self.check_account(&account)?;
            let body = self
                .client
                .get_json(&self.positions_url())
                .await
                .map_err(map_err)?;
            orders::parse_positions(&body).map_err(map_err)
        })
    }

    fn cancel_order(
        &self,
        _token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let order_id = order_id.to_string();
        Box::pin(async move {
            with_budget(
                self.cancel_budget,
                "cancel_order",
                self.cancel_impl(&order_id),
            )
            .await
        })
    }

    /// Measured on a resting stop-limit: `PUT` of `StopPrice`, `LimitPrice` or
    /// `Quantity` keeps the `OrderID`, and on a futures bracket's
    /// child, before and after the fill (SIM, 2026-11-04). Options take the one
    /// endpoint uniformly (unmeasured).
    fn supports_replace(&self, class: InstrumentClass) -> Tri {
        match class {
            InstrumentClass::Equity | InstrumentClass::Option => Tri::Yes,
            _ => Tri::Unverified,
        }
    }

    fn replace_order(
        &self,
        _token: &str,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ReplaceAck, BrokerageError>> + Send + '_>> {
        let order_id = order_id.to_string();
        let req = req.clone();
        Box::pin(async move {
            with_budget(
                self.cancel_budget,
                "replace_order",
                self.replace_impl(&order_id, &req),
            )
            .await
        })
    }

    /// `orderconfirm`/`ordergroupconfirm` on the placement's own body: the
    /// venue's `EstimatedPrice`, `EstimatedCost` and `EstimatedCommission`, with
    /// `SummaryMessage` and the rest in `raw`.
    fn preview_order(
        &self,
        _token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderPreview, BrokerageError>> + Send + '_>> {
        let intent = intent.clone();
        Box::pin(async move { self.preview_impl(&intent).await })
    }

    /// The account's custom position groups, which `TsVenueReads::groups` reads.
    fn regroup(
        &self,
        _token: &str,
        req: &Regroup,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<String>, BrokerageError>> + Send + '_>> {
        let req = req.clone();
        Box::pin(async move {
            self.check_account(&req.account)?;
            crate::groups::regroup(&self.client, &self.venue_account, &req.edit)
                .await
                .map_err(map_err)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use taji_plugin::vendor::brokerage::OrderSource;
    use taji_plugin::vendor::brokerage::intent::{
        Instrument, Join, OcaMode, OptionRight, Predicate, PriceRule, Stop, Tranche,
    };
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use taji_plugin::vendor::brokerage::EquitySession;

    /// A regroup for another account is refused before any request.
    #[tokio::test]
    async fn a_regroup_for_another_account_sends_nothing() {
        let server = MockServer::start().await;
        let req = Regroup {
            account: "another".into(),
            edit: taji_plugin::vendor::brokerage::GroupEdit::Merge { ids: vec![] },
        };
        assert!(broker_at(&server).regroup("t", &req).await.is_err());
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    /// A vol order is IB's word; TradeStation refuses it by name.
    #[test]
    fn a_vol_exec_is_unsent() {
        let err = exec_fields(
            &taji_plugin::vendor::brokerage::intent::Exec::Vol {
                volatility: Decimal::new(25, 2),
                per: taji_plugin::vendor::brokerage::VolPer::Annual,
                continuous: false,
                reference: taji_plugin::vendor::brokerage::VolReference::NbboAverage,
                stock_range: None,
                hedge: None,
            },
            Tif::Day,
            false,
        )
        .unwrap_err();
        assert_eq!(err.to_string(), unsent("vol").to_string());
    }

    /// The id the venue's sign-in returns: the only word its URLs accept.
    const VENUE_ACCOUNT: &str = "SIM1234567M";
    /// The account row's id, Taji's own name for the same account, which is
    /// what every call carries.
    const LABEL: &str = "019a1f3c-0000-7000-8000-000000000002";

    fn seeded_tokens() -> TokenStore {
        let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(std::time::Duration::from_secs(1200));
        tokens
    }

    fn broker() -> TsEquityBroker {
        TsEquityBroker::new(
            "taji-test",
            Env::Sim,
            seeded_tokens(),
            Arc::new(RateLimits::new()),
            VENUE_ACCOUNT,
            LABEL,
        )
        .expect("the client builds")
    }

    fn broker_at(server: &MockServer) -> TsEquityBroker {
        broker().with_test_base(server.uri())
    }

    fn intent(kind: OrderKind) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: LABEL.to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::from(13),
            ref_price_asof: "2026-09-12T14:29:55Z".parse().unwrap(),
            kind,
        }
    }

    fn equity(side: Side, exec: Exec, tif: Tif) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "F".to_string(),
            },
            side,
            qty: Decimal::ONE,
            entry: Some(exec),
            exits: vec![],
            tif,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    /// A sign-in refused before the POST leaves placed nothing.
    #[tokio::test]
    async fn a_place_whose_token_fetch_is_refused_is_not_sent() {
        let server = MockServer::start().await;
        let signin = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "error": "invalid_grant", "error_description": "Unknown or invalid refresh token."
            })))
            .mount(&signin)
            .await;
        let tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new())
            .with_signin_base(signin.uri())
            .with_retry_budget(std::time::Duration::ZERO);
        let broker = TsEquityBroker::new(
            "taji-test",
            Env::Sim,
            tokens,
            Arc::new(RateLimits::new()),
            VENUE_ACCOUNT,
            LABEL,
        )
        .expect("the client builds")
        .with_test_base(server.uri());
        let err = broker
            .place_order("tok", &equity_intent(Side::Buy, Exec::Limit(px("4"))))
            .await
            .unwrap_err();
        assert!(server.received_requests().await.unwrap().is_empty());
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
    }

    fn equity_intent(side: Side, exec: Exec) -> OrderIntent {
        intent(equity(side, exec, Tif::Day))
    }

    fn px(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn pair() -> Tranche {
        Tranche {
            qty: Decimal::ONE,
            take: Some(px("20")),
            stop: Stop {
                price: px("4"),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        }
    }

    /// One working F order, in the shape `/orders/{id}` returns.
    fn row(order_id: &str, order_type: &str, links: &[(&str, &str)]) -> Value {
        json!({
            "AccountID": VENUE_ACCOUNT,
            "Legs": [{"BuyOrSell": "Buy", "ExecQuantity": "0", "QuantityOrdered": "1", "Symbol": "F"}],
            "LimitPrice": "5",
            "OpenedDateTime": "2026-09-23T04:36:02Z",
            "OrderID": order_id,
            "OrderType": order_type,
            "Status": "DON",
            "ConditionalOrders": links
                .iter()
                .map(|(rel, id)| json!({"Relationship": rel, "OrderID": id}))
                .collect::<Vec<_>>(),
        })
    }

    async fn mount_row(server: &MockServer, order: Value) {
        let id = order["OrderID"].as_str().expect("the row names an id");
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/accounts/{VENUE_ACCOUNT}/orders/{id}"
            )))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"Errors": [], "Orders": [order]})),
            )
            .mount(server)
            .await;
    }

    /// A spread closed `OUT` (`UROut`) with nothing filled reads cancelled:
    /// the SPXW put vertical measured on SIM 2026-10-08, legs spelled
    /// `SPXW 261008P7705` and `LimitPrice` signed.
    #[tokio::test]
    async fn a_spread_closed_out_reads_cancelled() {
        let server = MockServer::start().await;
        let leg = |symbol: &str, side: &str| {
            json!({"AssetType": "STOCKOPTION", "BuyOrSell": side, "ExecQuantity": "0",
                "OpenOrClose": "Open", "QuantityOrdered": "1", "QuantityRemaining": "1",
                "Symbol": symbol, "Underlying": "SPXW", "OptionType": "PUT",
                "ExpirationDate": "2026-10-08T00:00:00Z"})
        };
        mount_row(
            &server,
            json!({"AccountID": VENUE_ACCOUNT, "OrderID": "1100000001", "OrderType": "Limit",
                "LimitPrice": "-1.5", "Status": "OUT", "StatusDescription": "UROut",
                "OpenedDateTime": "2026-10-08T18:45:40Z", "ClosedDateTime": "2026-10-08T18:46:27Z",
                "Duration": "DAY",
                "Legs": [leg("SPXW 261008P7705", "Sell"), leg("SPXW 261008P7700", "Buy")]}),
        )
        .await;
        let snap = broker_at(&server)
            .order_status("token", "1100000001")
            .await
            .expect("the row reads");
        assert_eq!(snap.state, "cancelled");
        assert!(!snap.cancelable);
    }

    #[tokio::test]
    async fn place_does_not_follow_a_redirect() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(307).insert_header("Location", "/elsewhere"))
            .mount(&server)
            .await;
        let err = broker_at(&server)
            .place_order("token", &equity_intent(Side::Buy, Exec::Market))
            .await
            .unwrap_err();
        let reqs = server.received_requests().await.unwrap();
        let posts = reqs.iter().filter(|r| r.method.as_str() == "POST").count();
        assert_eq!(posts, 1, "{reqs:?}");
        assert!(format!("{err:?}").contains("307"), "{err:?}");
    }

    /// A placement's transport fault is `NotSent` only when the connection
    /// never opened; a timeout after the bytes left may have placed it.
    #[tokio::test]
    async fn a_placement_transport_fault_is_not_sent_only_before_the_connection() {
        let err = broker()
            .with_test_base(taji_brokerage::egress::harness::REFUSED)
            .place_order("token", &equity_intent(Side::Buy, Exec::Market))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");

        // Never accepted: the kernel completes the handshake and holds the
        // request, and no answer comes.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let timeout = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(200))
            .build()
            .unwrap()
            .post(format!("http://{}/", silent.local_addr().unwrap()))
            .body("{}")
            .send()
            .await
            .unwrap_err();
        assert!(timeout.is_timeout() && !timeout.is_connect(), "{timeout:?}");
        let err = map_place_err(TsError::Transport(timeout));
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
    }

    /// A base in front of `server` that reads each POST and closes it
    /// unanswered (a lost ack), and passes every other connection through.
    async fn dropping_posts(server: &MockServer) -> String {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let upstream = *server.address();
        tokio::spawn(async move {
            while let Ok((mut tcp, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut head = [0u8; 4];
                    while tcp.peek(&mut head).await.is_ok_and(|n| (1..4).contains(&n)) {}
                    if &head == b"POST" {
                        let mut sink = vec![0u8; 1 << 16];
                        let drain =
                            async { while tcp.read(&mut sink).await.is_ok_and(|n| n > 0) {} };
                        let _ = tokio::time::timeout(std::time::Duration::from_millis(200), drain)
                            .await;
                        return;
                    }
                    if let Ok(mut up) = tokio::net::TcpStream::connect(upstream).await {
                        let _ = tokio::io::copy_bidirectional(&mut tcp, &mut up).await;
                    }
                });
            }
        });
        base
    }

    /// A working F buy limit at `limit`, opened now.
    fn opened_now(order_id: &str, limit: &str) -> Value {
        let mut r = row(order_id, "Limit", &[]);
        r["Status"] = json!("ACK");
        r["LimitPrice"] = json!(limit);
        r["OpenedDateTime"] = json!(
            jiff::Timestamp::from_second(taji_plugin::clock::now().as_second())
                .unwrap()
                .to_string()
        );
        r
    }

    /// A lost ack on a limit buy of F at 5, read back off `rows` listed.
    async fn lost_ack(rows: Value) -> Result<OrderSnapshot, BrokerageError> {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/accounts/{VENUE_ACCOUNT}/orders"
            )))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"Errors": [], "Orders": rows})),
            )
            .expect(1)
            .mount(&server)
            .await;
        broker()
            .with_test_base(dropping_posts(&server).await)
            .place_order("token", &equity_intent(Side::Buy, Exec::Limit(px("5"))))
            .await
    }

    /// The POST's connection closes unanswered: the one working F buy at 5
    /// is adopted, a rejected twin and a 6 neighbour are not.
    #[tokio::test]
    async fn a_transport_error_after_the_post_reads_the_order_back() {
        let mut rejected = opened_now("100", "5");
        rejected["Status"] = json!("REJ");
        let placed = lost_ack(json!([
            rejected,
            opened_now("101", "6"),
            opened_now("102", "5")
        ]))
        .await
        .unwrap();
        assert_eq!(placed.order_id, "102");
    }

    /// Two like orders a moment apart, the second's answer lost: the first's id
    /// is the first's, so the second is unconfirmed.
    #[tokio::test]
    async fn a_read_back_never_adopts_another_placements_order() {
        let server = MockServer::start().await;
        mount_post(
            &server,
            "/v3/orderexecution/orders",
            json!({"Orders": [{"OrderID": "102"}]}),
        )
        .await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"Errors": [], "Orders": [opened_now("102", "5")]})),
            )
            .mount(&server)
            .await;
        let order = || equity_intent(Side::Buy, Exec::Limit(px("5")));
        let broker = broker_at(&server);
        let first = broker.place_order("token", &order()).await.unwrap();
        assert_eq!(first.order_id, "102");
        let broker = broker.with_test_base(dropping_posts(&server).await);
        let err = broker.place_order("token", &order()).await.unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains("ZERO orders matching")),
            "{err:?}"
        );
    }

    /// The venue refuses a PUT and a DELETE inside a 200 too.
    #[tokio::test]
    async fn a_change_refused_inside_a_200_is_refused() {
        let server = MockServer::start().await;
        mount_row(&server, row("100", "Limit", &[])).await;
        for verb in ["PUT", "DELETE"] {
            Mock::given(method(verb))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "Error": "FAILED", "Message": "Order is not open.", "OrderID": "100"
                })))
                .mount(&server)
                .await;
        }
        let broker = broker_at(&server);
        let reprice = ReplaceRequest::new(None, Some(px("4.9")), None).unwrap();
        let replaced = broker.replace_order("token", "100", &reprice).await;
        let cancelled = broker.cancel_order("token", "100").await;
        for err in [replaced.unwrap_err(), cancelled.unwrap_err()] {
            assert!(
                matches!(&err, BrokerageError::Refused { body, .. } if body.contains("not open")),
                "{err:?}"
            );
        }
    }

    /// A group's cancel tries every member: a refused one leaves the rest
    /// cancelled, and a rate limit after one landed is no "nothing cancelled".
    #[tokio::test]
    async fn a_groups_cancel_reaches_every_member_past_an_error() {
        for (first, second) in [(400, 200), (200, 429)] {
            let server = MockServer::start().await;
            for (id, status) in [("972300003", first), ("980000013", second)] {
                mount_row(&server, row(id, "Limit", &[])).await;
                Mock::given(method("DELETE"))
                    .and(path(format!("/v3/orderexecution/orders/{id}")))
                    .respond_with(
                        ResponseTemplate::new(status)
                            .set_body_json(json!({"Error": "No", "Message": "no"})),
                    )
                    .mount(&server)
                    .await;
            }
            let err = broker_at(&server)
                .cancel_order("token", "fan:972300003,980000013")
                .await
                .unwrap_err();
            let deleted = sent(&server, wiremock::http::Method::DELETE).await;
            assert_eq!(deleted.len(), 2, "{first} {second}");
            assert!(
                !matches!(err, BrokerageError::RateLimited { .. }),
                "{err:?}"
            );
        }
    }

    #[tokio::test]
    async fn place_order_read_back_with_no_candidate_is_acked_unconfirmed() {
        let err = lost_ack(json!([opened_now("101", "6")])).await.unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains("ZERO orders matching")),
            "{err:?}"
        );
    }

    /// A broker over `server` whose place phases and cancel end at 100 ms.
    fn hurried(server: &MockServer) -> TsEquityBroker {
        let mut broker = broker_at(server);
        broker.place_phase_budget = std::time::Duration::from_millis(100);
        broker.cancel_budget = std::time::Duration::from_millis(100);
        broker
    }

    #[tokio::test]
    async fn a_place_the_venue_never_answers_is_acked_unconfirmed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(60)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"Errors": [], "Orders": []})),
            )
            .mount(&server)
            .await;
        let err = hurried(&server)
            .place_order("token", &equity_intent(Side::Buy, Exec::Limit(px("5"))))
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn a_cancel_the_venue_never_answers_ends_at_its_budget() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(60)))
            .mount(&server)
            .await;
        let err = hurried(&server)
            .cancel_order("token", "100")
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::Network(why) if why.contains("cancel_order exceeded")),
            "{err:?}"
        );
    }

    /// A fan-out places a bracket per tranche: the second POST unanswered and the cancel of
    /// the first unanswered too is several requests, and the whole call ends at its budget.
    #[tokio::test]
    async fn a_fan_out_the_venue_stops_answering_ends_at_its_budget() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Orders": [
                {"OrderID": "972300001"}, {"OrderID": "972300002"}, {"OrderID": "972300003"}
            ]})))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        for verb in ["POST", "GET"] {
            Mock::given(method(verb))
                .respond_with(
                    ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(60)),
                )
                .mount(&server)
                .await;
        }
        let tranche = |take: &str, stop: &str| Tranche {
            qty: Decimal::ONE,
            take: Some(px(take)),
            stop: Stop {
                price: px(stop),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        let multibracket = intent(OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Buy,
            qty: Decimal::TWO,
            entry: Some(Exec::Limit(px("5"))),
            exits: vec![tranche("20", "4"), tranche("21", "3")],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        let err = hurried(&server)
            .place_order("token", &multibracket)
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
    }

    async fn mount_post(server: &MockServer, at: &str, answer: Value) {
        Mock::given(method("POST"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .mount(server)
            .await;
    }

    async fn sent(server: &MockServer, verb: wiremock::http::Method) -> Vec<(String, Value)> {
        server
            .received_requests()
            .await
            .expect("the mock records")
            .into_iter()
            .filter(|r| r.method == verb)
            .map(|r| {
                (
                    r.url.path().to_string(),
                    serde_json::from_slice(&r.body).unwrap_or(Value::Null),
                )
            })
            .collect()
    }

    /// The instant every built body reads as now.
    fn noon() -> jiff::Timestamp {
        "2026-09-23T12:00:00Z".parse().unwrap()
    }

    fn body_of(kind: OrderKind) -> (Endpoint, Value) {
        order_body(VENUE_ACCOUNT, &intent(kind), None, noon()).expect("a body")
    }

    #[test]
    fn the_broker_id_is_the_venue_word_the_arm_binds_under() {
        assert_eq!(broker().broker_id(), crate::venue().broker_id());
    }

    /// Each exec's `OrderType`, prices and duration, as the SIM rows echoed
    /// them (`tradestation.md ## Orders`).
    #[test]
    fn each_equity_exec_becomes_the_measured_order_fields() {
        let trail = Exec::TrailingStop(Trail::Amount(px("10")));
        for (exec, tif, want) in [
            (
                Exec::Market,
                Tif::Day,
                json!({"OrderType": "Market", "TimeInForce": {"Duration": "DAY"}}),
            ),
            (
                Exec::Limit(px("5")),
                Tif::Gtc,
                json!({"OrderType": "Limit", "LimitPrice": "5", "TimeInForce": {"Duration": "GTC"}}),
            ),
            (
                Exec::Stop(px("30")),
                Tif::Gtc,
                json!({"OrderType": "StopMarket", "StopPrice": "30", "TimeInForce": {"Duration": "GTC"}}),
            ),
            (
                Exec::StopLimit {
                    stop: px("30"),
                    limit: px("30.50"),
                },
                Tif::Gtc,
                json!({"OrderType": "StopLimit", "StopPrice": "30", "LimitPrice": "30.5", "TimeInForce": {"Duration": "GTC"}}),
            ),
            (
                trail,
                Tif::Gtc,
                json!({"OrderType": "StopMarket", "AdvancedOptions": {"TrailingStop": {"Amount": "10"}}, "TimeInForce": {"Duration": "GTC"}}),
            ),
            (
                Exec::TrailingStop(Trail::Percent(px("50"))),
                Tif::Day,
                json!({"OrderType": "StopMarket", "AdvancedOptions": {"TrailingStop": {"Percent": "50"}}, "TimeInForce": {"Duration": "DAY"}}),
            ),
            (
                Exec::Moc,
                Tif::Day,
                json!({"OrderType": "Market", "TimeInForce": {"Duration": "CLO"}}),
            ),
            (
                Exec::Moo,
                Tif::Day,
                json!({"OrderType": "Market", "TimeInForce": {"Duration": "OPG"}}),
            ),
            (
                Exec::Loo(px("5")),
                Tif::Day,
                json!({"OrderType": "Limit", "LimitPrice": "5", "TimeInForce": {"Duration": "OPG"}}),
            ),
            (
                Exec::Loc(px("5")),
                Tif::Day,
                json!({"OrderType": "Limit", "LimitPrice": "5", "TimeInForce": {"Duration": "CLO"}}),
            ),
            (
                Exec::Limit(px("5")),
                Tif::Gtd(GoodTill::Date(jiff::civil::date(2026, 10, 30))),
                json!({"OrderType": "Limit", "LimitPrice": "5", "TimeInForce": {"Duration": "GTD", "Expiration": "2026-10-30T00:00:00Z"}}),
            ),
            (
                Exec::Limit(px("5")),
                Tif::Ioc,
                json!({"OrderType": "Limit", "LimitPrice": "5", "TimeInForce": {"Duration": "IOC"}}),
            ),
            (
                Exec::Limit(px("5")),
                Tif::Fok,
                json!({"OrderType": "Limit", "LimitPrice": "5", "TimeInForce": {"Duration": "FOK"}}),
            ),
        ] {
            let (endpoint, mut body) = body_of(equity(Side::Buy, exec.clone(), tif));
            assert_eq!(endpoint, Endpoint::Order);
            for key in ["AccountID", "Symbol", "Quantity", "TradeAction", "Route"] {
                body.as_object_mut().unwrap().remove(key).expect(key);
            }
            assert_eq!(body, want, "{exec:?} {tif:?}");
        }
    }

    #[test]
    fn extended_hours_takes_the_plus_durations() {
        for (tif, duration) in [
            (Tif::Day, "DYP"),
            (Tif::Gtc, "GCP"),
            (
                Tif::Gtd(GoodTill::Date(jiff::civil::date(2026, 10, 30))),
                "GDP",
            ),
        ] {
            let mut kind = equity(Side::Buy, Exec::Limit(px("5")), tif);
            if let OrderKind::Order { session, .. } = &mut kind {
                *session = EquitySession::Extended;
            }
            assert_eq!(body_of(kind).1["TimeInForce"]["Duration"], duration);
        }
    }

    #[test]
    fn effect_spells_the_short_and_the_cover() {
        for (side, effect, action) in [
            (Side::Sell, Some(PositionIntentEffect::Open), "SELLSHORT"),
            (Side::Buy, Some(PositionIntentEffect::Close), "BUYTOCOVER"),
            (Side::Buy, Some(PositionIntentEffect::Open), "BUY"),
            (Side::Sell, Some(PositionIntentEffect::Close), "SELL"),
            (Side::Sell, None, "SELL"),
        ] {
            let mut kind = equity(side, Exec::Limit(px("40")), Tif::Gtc);
            if let OrderKind::Order { effect: e, .. } = &mut kind {
                *e = effect;
            }
            assert_eq!(
                body_of(kind).1["TradeAction"],
                action,
                "{side:?} {effect:?}"
            );
        }
    }

    #[test]
    fn constraints_become_advanced_options() {
        let mut kind = equity(Side::Buy, Exec::Limit(px("5")), Tif::Gtc);
        if let OrderKind::Order { constraints, .. } = &mut kind {
            *constraints = Some(Constraints {
                all_or_none: true,
                activate: vec![taji_plugin::vendor::brokerage::intent::Rule::Price(
                    PriceRule {
                        symbol: "SPY".into(),
                        predicate: Predicate::Gt,
                        price: px("2000"),
                        join: Join::And,
                        trigger: None,
                        judge: None,
                    },
                )],
                activate_at: Some("2026-09-23T19:00:00Z".parse().unwrap()),
                ..Constraints::default()
            });
        }
        assert_eq!(
            body_of(kind).1["AdvancedOptions"],
            json!({
                "AllOrNone": true,
                "MarketActivationRules": [{
                    "RuleType": "Price", "Symbol": "SPY", "Predicate": "Gt",
                    "TriggerKey": "STT", "Price": "2000", "LogicOperator": "And"
                }],
                "TimeActivationRules": [{"TimeUtc": "2026-09-23T19:00:00Z"}]
            })
        );
    }

    /// A group's body carries its `Route` and no `AdvancedOptions` of the
    /// constraints, so every other word is refused, on every class and shape.
    #[test]
    fn a_group_refuses_every_constraint_but_a_route() {
        let group = |instrument: &Instrument, entry: Option<Exec>, take, c: Constraints| {
            intent(OrderKind::Order {
                instrument: instrument.clone(),
                side: Side::Buy,
                qty: Decimal::ONE,
                entry,
                exits: vec![Tranche { take, ..pair() }],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: Some(c),
                chase: None,
            })
        };
        let limit = || Some(Exec::Limit(px("5")));
        let rule = json!([{"symbol": "SPY", "predicate": "Lt", "price": "500"}]);
        let words = [
            ("all_or_none", json!({"all_or_none": true})),
            ("activate", json!({"activate": rule})),
            (
                "activate_at",
                json!({"activate_at": "2026-09-23T19:00:00Z"}),
            ),
            ("show_only", json!({"show_only": "1"})),
            ("non_display", json!({"non_display": true})),
            ("peg", json!({"peg": "mid"})),
            (
                "discretionary_price",
                json!({"discretionary_price": "0.05"}),
            ),
        ];
        for instrument in [
            Instrument::Equity { symbol: "F".into() },
            Instrument::Option {
                root: "F".into(),
                expiry: jiff::civil::date(2026, 12, 18),
                strike: px("20"),
                right: OptionRight::Call,
            },
            Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
        ] {
            for (shape, entry, take) in [
                ("bracket", limit(), Some(px("20"))),
                ("oto", limit(), None),
                ("oco", None, Some(px("20"))),
            ] {
                for (word, c) in &words {
                    let c: Constraints = serde_json::from_value(c.clone()).unwrap();
                    let kind = group(&instrument, entry.clone(), take, c);
                    match order_body(VENUE_ACCOUNT, &kind, None, noon()) {
                        Err(BrokerageError::Unsupported(why)) => assert_eq!(
                            why,
                            format!("tradestation does not send {shape} with {word}")
                        ),
                        other => panic!("{instrument:?} {shape} with {word}: {other:?}"),
                    }
                }
            }
        }
        let routed = Constraints {
            route: Some("ARCX".into()),
            ..Constraints::default()
        };
        let equity = Instrument::Equity { symbol: "F".into() };
        let kind = group(&equity, limit(), Some(px("20")), routed);
        let (_, body) = order_body(VENUE_ACCOUNT, &kind, None, noon()).unwrap();
        assert_eq!(body["Route"], "ARCX");
        assert_eq!(body["OSOs"][0]["Orders"][1]["Route"], "ARCX");
    }

    /// A stop that would move once a price trades is no plain stop.
    #[test]
    fn a_group_refuses_an_adjusting_stop() {
        let mut kind = equity(Side::Buy, Exec::Limit(px("5")), Tif::Gtc);
        if let OrderKind::Order { exits, .. } = &mut kind {
            let mut exit = pair();
            exit.stop.adjust = Some(
                serde_json::from_value(json!({"at": "6", "to": {"Stop": "5"}})).expect("an adjust"),
            );
            *exits = vec![exit];
        }
        let err = order_body(VENUE_ACCOUNT, &intent(kind), None, noon()).unwrap_err();
        assert!(err.to_string().contains("bracket with adjust"), "{err}");
    }

    #[test]
    fn a_single_leg_option_is_the_vendor_symbol_and_an_option_action() {
        let (_, body) = body_of(OrderKind::Order {
            instrument: Instrument::Option {
                root: "F".into(),
                expiry: jiff::civil::date(2026, 12, 18),
                strike: px("20"),
                right: OptionRight::Call,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px("0.01"))),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: Some(PositionIntentEffect::Open),
            constraints: None,
            chase: None,
        });
        assert_eq!(body["Symbol"], "F 261218C20");
        assert_eq!(body["TradeAction"], "BUYTOOPEN");
        assert_eq!(body["LimitPrice"], "0.01");
        // A Robinhood `SPX` monthly chain row is the AM-settled series, not
        // `SPXW`: the underlying named is the root sent.
        for (underlying, symbol) in [("SPX", "SPX 261016C6000"), ("SPXW", "SPXW 261016C6000")] {
            let (_, body) = body_of(OrderKind::Order {
                instrument: Instrument::Option {
                    root: underlying.into(),
                    expiry: jiff::civil::date(2026, 10, 16),
                    strike: px("6000"),
                    right: OptionRight::Call,
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(px("1"))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: Some(PositionIntentEffect::Open),
                constraints: None,
                chase: None,
            });
            assert_eq!(body["Symbol"], symbol);
        }
        for (exec, order_type) in [
            (Exec::Market, "Market"),
            (Exec::Stop(px("5")), "StopMarket"),
        ] {
            let (_, body) = body_of(OrderKind::Order {
                instrument: Instrument::Option {
                    root: "F".into(),
                    expiry: jiff::civil::date(2026, 12, 18),
                    strike: px("20"),
                    right: OptionRight::Call,
                },
                side: Side::Sell,
                qty: Decimal::ONE,
                entry: Some(exec),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: Some(PositionIntentEffect::Open),
                constraints: None,
                chase: None,
            });
            assert_eq!(body["OrderType"], order_type);
            assert_eq!(body["TradeAction"], "SELLTOOPEN");
            assert_eq!(body["TimeInForce"]["Duration"], "DAY");
        }
    }

    /// An option group is the equity group's body on the contract's symbol,
    /// with option actions: a long's exits `SELLTOCLOSE`.
    #[test]
    fn the_option_groups_and_trailing_stop_are_the_equity_bodies() {
        let spy = |side, entry, exits, effect| OrderKind::Order {
            instrument: Instrument::Option {
                root: "SPY".into(),
                expiry: jiff::civil::date(2026, 12, 18),
                strike: px("700"),
                right: OptionRight::Call,
            },
            side,
            qty: Decimal::ONE,
            entry,
            exits,
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: Some(effect),
            constraints: None,
            chase: None,
        };
        let (endpoint, bracket) = body_of(spy(
            Side::Buy,
            Some(Exec::Limit(px("1.5"))),
            vec![pair()],
            PositionIntentEffect::Open,
        ));
        assert!(matches!(endpoint, Endpoint::Order));
        assert_eq!(bracket["Symbol"], "SPY 261218C700");
        assert_eq!(bracket["TradeAction"], "BUYTOOPEN");
        assert_eq!(bracket["LimitPrice"], "1.5");
        assert_eq!(bracket["OSOs"][0]["Type"], "BRK");
        let exits: Vec<_> = bracket["OSOs"][0]["Orders"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                (
                    o["Symbol"].clone(),
                    o["TradeAction"].clone(),
                    o["OrderType"].clone(),
                )
            })
            .collect();
        assert_eq!(
            exits,
            [
                (
                    json!("SPY 261218C700"),
                    json!("SELLTOCLOSE"),
                    json!("Limit")
                ),
                (
                    json!("SPY 261218C700"),
                    json!("SELLTOCLOSE"),
                    json!("StopMarket")
                ),
            ]
        );
        let (_, oto) = body_of(spy(
            Side::Buy,
            Some(Exec::Market),
            vec![Tranche {
                take: None,
                ..pair()
            }],
            PositionIntentEffect::Open,
        ));
        assert_eq!(oto["OrderType"], "Market");
        assert_eq!(oto["OSOs"][0]["Type"], "NORMAL");
        assert_eq!(oto["OSOs"][0]["Orders"][0]["TradeAction"], "SELLTOCLOSE");
        assert_eq!(oto["OSOs"][0]["Orders"][0]["StopPrice"], "4");
        let (endpoint, oco) = body_of(spy(
            Side::Sell,
            None,
            vec![pair()],
            PositionIntentEffect::Close,
        ));
        assert!(matches!(endpoint, Endpoint::Group));
        assert_eq!(oco["Type"], "BRK");
        for order in oco["Orders"].as_array().unwrap() {
            assert_eq!(order["Symbol"], "SPY 261218C700");
            assert_eq!(order["TradeAction"], "SELLTOCLOSE");
        }
        let (_, trail) = body_of(spy(
            Side::Sell,
            Some(Exec::TrailingStop(Trail::Amount(px("0.10")))),
            vec![],
            PositionIntentEffect::Close,
        ));
        assert_eq!(trail["OrderType"], "StopMarket");
        assert_eq!(trail["TradeAction"], "SELLTOCLOSE");
        assert_eq!(
            trail["AdvancedOptions"],
            json!({"TrailingStop": {"Amount": "0.1"}})
        );
        assert!(trail.get("StopPrice").is_none());
    }

    /// TradeStation's `BRK` has one reduction of its own; any other `oca` is
    /// refused by name.
    #[test]
    fn a_reduce_oca_is_unsent() {
        let mut oco = OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: None,
            exits: vec![Tranche {
                qty: Decimal::ONE,
                oca: taji_plugin::vendor::brokerage::OcaMode::ReduceNonBlock,
                ..pair()
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let err = order_body(VENUE_ACCOUNT, &intent(oco.clone()), None, noon()).unwrap_err();
        assert!(err.to_string().contains("oca reduce_non_block"), "{err}");
        if let OrderKind::Order { exits, .. } = &mut oco {
            exits[0].oca = taji_plugin::vendor::brokerage::OcaMode::CancelWithBlock;
        }
        assert!(order_body(VENUE_ACCOUNT, &intent(oco), None, noon()).is_ok());
    }

    /// The bracket and OTO bodies SIM accepted (`100000052`, `100000064`) and
    /// the held-position pair, grouped `BRK`.
    #[test]
    fn the_groups_are_the_measured_osos_and_ordergroups_bodies() {
        let (endpoint, body) = body_of(OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px("5"))),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                oca: Default::default(),
                ..pair()
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        assert_eq!(endpoint, Endpoint::Order);
        assert_eq!(body["TradeAction"], "BUY");
        assert_eq!(body["OSOs"][0]["Type"], "BRK");
        let exits = body["OSOs"][0]["Orders"].as_array().unwrap();
        assert_eq!(exits[0]["OrderType"], "Limit");
        assert_eq!(exits[0]["LimitPrice"], "20");
        assert_eq!(exits[1]["OrderType"], "StopMarket");
        assert_eq!(exits[1]["StopPrice"], "4");
        assert!(exits.iter().all(|e| e["TradeAction"] == "SELL"));

        let (_, oto) = body_of(OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px("5"))),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: None,
                stop: pair().stop,
                oca: OcaMode::default(),
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        assert_eq!(oto["OSOs"][0]["Type"], "NORMAL");
        assert_eq!(oto["OSOs"][0]["Orders"].as_array().unwrap().len(), 1);

        let (endpoint, oco) = body_of(OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: None,
            exits: vec![Tranche {
                qty: Decimal::ONE,
                oca: Default::default(),
                ..pair()
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        assert_eq!(endpoint, Endpoint::Group);
        assert_eq!(oco["Type"], "BRK");
        assert_eq!(oco["Orders"].as_array().unwrap().len(), 2);
    }

    /// A future's groups are the equity groups' bodies on BUY/SELL, and its
    /// trailing stop is `StopMarket` plus `AdvancedOptions.TrailingStop`.
    #[test]
    fn the_future_groups_and_trailing_stop_are_the_equity_bodies() {
        let (endpoint, bracket) = body_of(OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px("30000"))),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                oca: OcaMode::default(),
                ..pair()
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        assert_eq!(endpoint, Endpoint::Order);
        assert_eq!(bracket["Symbol"], "MNQZ26");
        assert_eq!(bracket["TradeAction"], "SELL");
        assert_eq!(bracket["LimitPrice"], "30000");
        assert_eq!(bracket["TimeInForce"], json!({"Duration": "GTC"}));
        assert_eq!(bracket["OSOs"][0]["Type"], "BRK");
        let exits = bracket["OSOs"][0]["Orders"].as_array().unwrap();
        assert_eq!(exits[0]["OrderType"], "Limit");
        assert_eq!(exits[1]["OrderType"], "StopMarket");
        assert!(exits.iter().all(|e| e["TradeAction"] == "BUY"));

        let (_, oto) = body_of(OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: None,
                stop: pair().stop,
                oca: OcaMode::default(),
            }],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        assert_eq!(oto["TradeAction"], "BUY");
        assert_eq!(oto["OSOs"][0]["Type"], "NORMAL");
        assert_eq!(oto["OSOs"][0]["Orders"][0]["TradeAction"], "SELL");

        let (endpoint, oco) = body_of(OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: None,
            exits: vec![Tranche {
                qty: Decimal::ONE,
                oca: OcaMode::default(),
                ..pair()
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        assert_eq!(endpoint, Endpoint::Group);
        assert_eq!(oco["Type"], "BRK");
        let legs = oco["Orders"].as_array().unwrap();
        assert_eq!(legs.len(), 2);
        assert!(legs.iter().all(|l| l["TradeAction"] == "SELL"));

        let (_, trailing) = body_of(OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: Some(Exec::TrailingStop(Trail::Amount(px("2000")))),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        assert_eq!(trailing["OrderType"], "StopMarket");
        assert_eq!(
            trailing["AdvancedOptions"],
            json!({"TrailingStop": {"Amount": "2000"}})
        );
        assert!(trailing.get("StopPrice").is_none());

        for (entry, tif) in [(Exec::Stop(px("1")), Tif::Gtc), (Exec::Market, Tif::Ioc)] {
            let refused = order_body(
                VENUE_ACCOUNT,
                &intent(OrderKind::Order {
                    instrument: Instrument::Future {
                        root: "MNQ".into(),
                        year: 2026,
                        month: 12,
                    },
                    side: Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(entry),
                    exits: vec![Tranche {
                        qty: Decimal::ONE,
                        oca: OcaMode::default(),
                        ..pair()
                    }],
                    tif,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                }),
                None,
                noon(),
            );
            assert!(
                matches!(refused, Err(BrokerageError::Unsupported(_))),
                "{refused:?}"
            );
        }
    }

    /// The placement key rides on the first order alone, and the preview sends
    /// none.
    #[test]
    fn the_confirm_id_rides_on_the_first_order_only() {
        let kind = OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: None,
            exits: vec![Tranche {
                qty: Decimal::ONE,
                oca: Default::default(),
                ..pair()
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let (_, body) =
            order_body(VENUE_ACCOUNT, &intent(kind.clone()), Some("key"), noon()).unwrap();
        assert_eq!(body["Orders"][0]["OrderConfirmID"], "key");
        assert!(body["Orders"][1].get("OrderConfirmID").is_none());
        assert!(!body_of(kind).1.to_string().contains("OrderConfirmID"));
    }

    #[tokio::test]
    async fn refuses_unsent_shapes_before_any_network_call() {
        let server = MockServer::start().await;
        let b = broker_at(&server);
        let mut dollars = equity(Side::Buy, Exec::Market, Tif::Day);
        let mut ioc_extended = equity(Side::Buy, Exec::Limit(px("5")), Tif::Ioc);
        let mut h24 = equity(Side::Buy, Exec::Limit(px("5")), Tif::Day);
        if let (
            OrderKind::Order { qty, notional, .. },
            OrderKind::Order { session, .. },
            OrderKind::Order { session: night, .. },
        ) = (&mut dollars, &mut ioc_extended, &mut h24)
        {
            *qty = Decimal::ZERO;
            *notional = Some(Decimal::TEN);
            *session = EquitySession::Extended;
            *night = EquitySession::H24;
        }
        for (kind, shape) in [
            (dollars, "notional"),
            (ioc_extended, "extended tif ioc"),
            (h24, "equity session 24h"),
            (equity(Side::Buy, Exec::Limit(px("5")), Tif::Dtc), "tif dtc"),
            (equity(Side::Buy, Exec::Limit(px("5")), Tif::Gtx), "tif gtx"),
            (
                equity(
                    Side::Buy,
                    Exec::Limit(px("5")),
                    Tif::Gtd(GoodTill::At("2026-10-30T18:30:00Z".parse().unwrap())),
                ),
                "tif gtd at an instant",
            ),
            (
                equity(
                    Side::Sell,
                    Exec::TrailingStopLimit {
                        trail: Trail::Percent(px("5")),
                        limit_offset: px("1"),
                    },
                    Tif::Day,
                ),
                "trailing_stop_limit",
            ),
            (equity(Side::Buy, Exec::Mit(px("5")), Tif::Day), "mit"),
            (
                equity(
                    Side::Buy,
                    Exec::Lit {
                        trigger: px("5"),
                        limit: px("6"),
                    },
                    Tif::Day,
                ),
                "lit",
            ),
            (equity(Side::Buy, Exec::Mtl, Tif::Day), "mtl"),
            (
                equity(Side::Buy, Exec::Auction(px("5")), Tif::Day),
                "auction",
            ),
            (equity(Side::Sell, Exec::Moc, Tif::Gtc), "moc with tif gtc"),
        ] {
            match b.place_order("token", &intent(kind.clone())).await {
                Err(BrokerageError::Unsupported(words)) => {
                    assert_eq!(words, format!("tradestation does not send {shape}"));
                }
                other => panic!("{kind:?} -> {other:?}"),
            }
        }
        // A stop entry under exits is a bracket this adapter does not send.
        let mut stop_bracket = equity(Side::Buy, Exec::Stop(px("10")), Tif::Gtc);
        if let OrderKind::Order { exits, .. } = &mut stop_bracket {
            *exits = vec![pair()];
        }
        let err = b
            .place_order("token", &intent(stop_bracket))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::Unsupported(why) if why == "tradestation does not send stop entry"),
            "{err}"
        );
        assert!(sent(&server, wiremock::http::Method::POST).await.is_empty());
    }

    /// The preview refuses what the futures placement refuses.
    #[test]
    fn a_future_preview_refuses_all_or_none() {
        let kind = OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Stop(px("40000"))),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(Constraints {
                all_or_none: true,
                ..Constraints::default()
            }),
            chase: None,
        };
        match order_body(VENUE_ACCOUNT, &intent(kind), None, noon()) {
            Err(BrokerageError::Unsupported(words)) => {
                assert_eq!(words, "tradestation does not send all_or_none on a future");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_future_option_is_refused() {
        let kind = OrderKind::Order {
            instrument: Instrument::FutureOption {
                contract: "NQZ26 C30750".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px("10"))),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        match order_body(VENUE_ACCOUNT, &intent(kind), None, noon()) {
            Err(BrokerageError::Unsupported(words)) => {
                assert_eq!(words, "tradestation does not send future_option");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_future_preview_refuses_book_only() {
        let kind = OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px("40000"))),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: Some(Constraints {
                book_only: true,
                ..Constraints::default()
            }),
            chase: None,
        };
        match order_body(VENUE_ACCOUNT, &intent(kind), None, noon()) {
            Err(BrokerageError::Unsupported(words)) => assert_eq!(
                words,
                "tradestation does not send book_only on a future: equities only"
            ),
            other => panic!("{other:?}"),
        }
    }

    /// The ref this adapter stakes is a pure function of the intent, and it is
    /// the SAME string the placement body carries.
    #[tokio::test]
    async fn expected_ref_is_the_order_confirm_id_that_goes_on_the_wire() {
        let server = MockServer::start().await;
        mount_post(
            &server,
            "/v3/orderexecution/orders",
            json!({"Orders": [{"OrderID": "111"}]}),
        )
        .await;
        let b = broker_at(&server);
        let intent = equity_intent(Side::Buy, Exec::Limit(px("5")));
        let staked = b.expected_ref(&intent).expect("this adapter stakes one");
        b.place_order("token", &intent).await.expect("the ack");
        assert_eq!(
            sent(&server, wiremock::http::Method::POST).await[0].1["OrderConfirmID"],
            staked
        );
    }

    /// The answer is the POST's: nothing is read back.
    #[tokio::test]
    async fn a_place_replies_on_the_post() {
        let server = MockServer::start().await;
        mount_post(&server, "/v3/orderexecution/orders", json!({"Orders": [{"Message": "Sent order: Buy 1 F @ 5.00 Limit", "OrderID": "100000046"}]})).await;
        let snap = broker_at(&server)
            .place_order("token", &equity_intent(Side::Buy, Exec::Limit(px("5"))))
            .await
            .expect("the ack");
        assert_eq!(snap.order_id, "100000046");
        assert_eq!(snap.native_id.as_deref(), Some("100000046"));
        assert!(snap.cancelable, "an acked order is working");
        assert!(
            sent(&server, wiremock::http::Method::GET).await.is_empty(),
            "no confirming GET"
        );
    }

    /// A named route is sent as `Route` and its echo is checked against it:
    /// the default echoed back is the hard error.
    #[tokio::test]
    async fn a_named_route_is_sent_and_its_echo_must_match() {
        let routed = || {
            let mut kind = equity(Side::Buy, Exec::Limit(px("5")), Tif::Day);
            if let OrderKind::Order { constraints, .. } = &mut kind {
                *constraints = Some(Constraints {
                    route: Some("ARCX".into()),
                    ..Constraints::default()
                });
            }
            intent(kind)
        };
        let (_, body) = body_of(routed().kind);
        assert_eq!(body["Route"], "ARCX");
        assert!(body.get("AdvancedOptions").is_none(), "{body}");

        let server = MockServer::start().await;
        mount_post(
            &server,
            "/v3/orderexecution/orders",
            json!({"Orders": [{"OrderID": "100000046", "Routing": "ARCX"}]}),
        )
        .await;
        let snap = broker_at(&server).place_order("token", &routed()).await;
        assert_eq!(snap.expect("the echo matches").order_id, "100000046");

        let server = MockServer::start().await;
        mount_post(
            &server,
            "/v3/orderexecution/orders",
            json!({"Orders": [{"OrderID": "100000046", "Routing": "Intelligent"}]}),
        )
        .await;
        let err = broker_at(&server)
            .place_order("token", &routed())
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("reconcile will settle it"),
            "{err}"
        );
    }

    /// A 200 that REFUSES is a rejection, not an ack -- and nothing is read
    /// back, because no order exists to read.
    #[tokio::test]
    async fn a_refusal_inside_a_two_hundred_is_a_rejection() {
        let server = MockServer::start().await;
        mount_post(&server, "/v3/orderexecution/orders", json!({"Orders": [{"Error": "FAILED", "Message": "Order failed. Reason: No Day orders after 4:00PM Eastern", "OrderID": "100000045"}]})).await;
        let err = broker_at(&server)
            .place_order("token", &equity_intent(Side::Buy, Exec::Market))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::OrderRejected(_)), "{err:?}");
    }

    /// The vendor's documented 200 also carries refusals in a top-level
    /// `Errors[]` beside `Orders[]` (OpenAPI `OrderResponses`).
    #[tokio::test]
    async fn a_refusal_in_the_documented_errors_array_is_a_rejection() {
        let server = MockServer::start().await;
        mount_post(&server, "/v3/orderexecution/orders", json!({"Orders": [], "Errors": [{"Error": "FAILED", "Message": "Order failed. Reason: Type = LMT has invalid Price greater than absolute maximum", "OrderID": "1234567"}]})).await;
        let err = broker_at(&server)
            .place_order("token", &equity_intent(Side::Buy, Exec::Limit(px("5"))))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::OrderRejected(_)), "{err:?}");
        assert!(err.to_string().contains("absolute maximum"), "{err}");
    }

    /// A place's 429 naming its resource may follow a landed order:
    /// unconfirmed, sent once, never `RateLimited`.
    #[tokio::test]
    async fn a_throttled_place_naming_its_resource_is_unconfirmed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(429)
                    .set_body_json(json!({"Error": "TooManyRequests"}))
                    .append_header("x-ratelimit-resource", "orderexecution")
                    .append_header("x-ratelimit-reset", "30"),
            )
            .expect(1)
            .mount(&server)
            .await;
        let err = broker_at(&server)
            .place_order("token", &equity_intent(Side::Buy, Exec::Limit(px("5"))))
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
    }

    /// A 408 is the venue, or a proxy before it, not answering in time: the
    /// order may rest.
    #[tokio::test]
    async fn a_place_that_timed_out_at_the_venue_is_unconfirmed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(408).set_body_json(json!({"Error": "RequestTimeout"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let err = broker_at(&server)
            .place_order("token", &equity_intent(Side::Buy, Exec::Limit(px("5"))))
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
    }

    /// The measured partial refusal: SIM refused a bracket's target and rested
    /// its entry and stop (`100000047`-`35`). The entry is cancelled and, once
    /// it reads done unfilled, the stop; the place is unconfirmed.
    #[tokio::test]
    async fn a_group_with_a_refused_member_cancels_the_members_it_accepted() {
        let server = MockServer::start().await;
        mount_post(&server, "/v3/orderexecution/orders", json!({"Orders": [
            {"Error": "FAILED", "Message": "Order failed. Reason: Order price is less than the minimum extra-marketable price", "OrderID": "100000047"},
            {"Message": "Sent order: Sell 1 F @ 4.00 Stop Market", "OrderID": "100000048"},
            {"Message": "Sent order: Buy 1 F @ 5.00 Limit", "OrderID": "100000049"}
        ]})).await;
        let [entry, _, stop] = bracket_rows("100000049", "100000047", "100000048");
        mount_row_first(&server, entry.clone(), 1).await;
        mount_row(&server, done(entry, "OUT", "Buy", "5")).await;
        mount_row(&server, stop).await;
        let refused = done(row("100000047", "Limit", &[]), "REJ", "Sell", "20");
        mount_row(&server, refused).await;
        mount_deletes(&server).await;
        let err = broker_at(&server)
            .place_order(
                "token",
                &intent(OrderKind::Order {
                    instrument: Instrument::Equity { symbol: "F".into() },
                    side: Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(Exec::Limit(px("5"))),
                    exits: vec![Tranche {
                        qty: Decimal::ONE,
                        oca: Default::default(),
                        ..pair()
                    }],
                    tif: Tif::Gtc,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                }),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
        assert_eq!(deleted(&server).await, ["100000049", "100000048"]);
    }

    #[test]
    fn an_extended_bracket_is_refused_before_the_wire() {
        let bracket = OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px("5"))),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                oca: Default::default(),
                ..pair()
            }],
            tif: Tif::Day,
            session: EquitySession::Extended,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let oto = OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px("5"))),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: None,
                stop: pair().stop,
                oca: OcaMode::default(),
            }],
            tif: Tif::Day,
            session: EquitySession::Extended,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        for (kind, word) in [(bracket, "extended bracket"), (oto, "extended oto")] {
            match order_body(VENUE_ACCOUNT, &intent(kind), None, noon()) {
                Err(BrokerageError::Unsupported(w)) => assert!(w.contains(word), "{w}"),
                other => panic!("{word}: {other:?}"),
            }
        }
    }

    /// Walk 11: the entry (`100000058`) filled while its two DAY exits were
    /// refused after 16:00, so its cancel answered `Not an open order.`
    #[tokio::test]
    async fn an_accepted_member_that_will_not_cancel_is_not_a_rejection() {
        let server = MockServer::start().await;
        mount_post(&server, "/v3/orderexecution/orders", json!({"Orders": [
            {"Error": "FAILED", "Message": "Order failed. Reason: No Day orders after 4:00PM Eastern", "OrderID": "100000056"},
            {"Error": "FAILED", "Message": "Order failed. Reason: No Day orders after 4:00PM Eastern", "OrderID": "100000057"},
            {"Message": "Sent order: Buy 5 KO @ Market", "OrderID": "100000058"}
        ]})).await;
        let entry = row("100000058", "Market", &[]);
        mount_row_first(&server, entry.clone(), 1).await;
        mount_row(&server, done(entry, "FLL", "Buy", "5")).await;
        Mock::given(method("DELETE"))
            .and(path("/v3/orderexecution/orders/100000058"))
            .respond_with(
                ResponseTemplate::new(400).set_body_json(json!({"Message": "Not an open order."})),
            )
            .mount(&server)
            .await;
        let err = broker_at(&server)
            .place_order(
                "token",
                &intent(OrderKind::Order {
                    instrument: Instrument::Equity { symbol: "F".into() },
                    side: Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(Exec::Market),
                    exits: vec![Tranche {
                        qty: Decimal::ONE,
                        oca: Default::default(),
                        ..pair()
                    }],
                    tif: Tif::Day,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                }),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
        let text = err.to_string();
        for word in [
            "100000058",
            "executed 1 (Status FLL)",
            "no exit working",
            "reconcile will settle it",
        ] {
            assert!(text.contains(word), "{word}: {text}");
        }
    }

    /// The venue lists a bracket's parent LAST; the snapshot is the parent.
    #[tokio::test]
    async fn a_bracket_answers_with_its_parent() {
        let server = MockServer::start().await;
        mount_post(
            &server,
            "/v3/orderexecution/orders",
            json!({"Orders": [
                {"OrderID": "100000050"}, {"OrderID": "100000051"}, {"OrderID": "100000052"}
            ]}),
        )
        .await;
        let snap = broker_at(&server)
            .place_order(
                "token",
                &intent(OrderKind::Order {
                    instrument: Instrument::Equity { symbol: "F".into() },
                    side: Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(Exec::Limit(px("5"))),
                    exits: vec![Tranche {
                        qty: Decimal::ONE,
                        oca: Default::default(),
                        ..pair()
                    }],
                    tif: Tif::Gtc,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                }),
            )
            .await
            .expect("the ack");
        assert_eq!(snap.order_id, "100000052");
        assert!(sent(&server, wiremock::http::Method::GET).await.is_empty());
    }

    /// A pair answers with its lower id whatever order the venue acks it in:
    /// the row a listing folds the pair into.
    #[tokio::test]
    async fn a_pair_answers_with_its_lower_id() {
        let server = MockServer::start().await;
        mount_post(
            &server,
            "/v3/orderexecution/ordergroups",
            json!({"Orders": [{"OrderID": "100000054"}, {"OrderID": "100000053"}]}),
        )
        .await;
        let snap = broker_at(&server)
            .place_order(
                "token",
                &intent(OrderKind::Order {
                    instrument: Instrument::Equity { symbol: "F".into() },
                    side: Side::Sell,
                    qty: Decimal::ONE,
                    entry: None,
                    exits: vec![Tranche {
                        qty: Decimal::ONE,
                        oca: Default::default(),
                        ..pair()
                    }],
                    tif: Tif::Gtc,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                }),
            )
            .await
            .expect("the ack");
        assert_eq!(snap.order_id, "100000053");
        assert!(sent(&server, wiremock::http::Method::GET).await.is_empty());
    }

    /// `row` at `status`, having executed its one share at `px` as `side`.
    fn done(mut order: Value, status: &str, side: &str, px: &str) -> Value {
        order["Status"] = json!(status);
        order["ClosedDateTime"] = json!("2026-09-23T15:00:00Z");
        if status == "FLL" {
            order["Legs"] = json!([{"BuyOrSell": side, "ExecQuantity": "1",
                "ExecutionPrice": px, "QuantityOrdered": "1", "Symbol": "F"}]);
        }
        order
    }

    /// A filled bracket whose target filled: the entry and the target's
    /// execution on ONE snapshot, the parent's, and neither child listed.
    #[tokio::test]
    async fn a_bracket_lists_as_its_parent_carrying_its_childrens_fills() {
        let server = MockServer::start().await;
        let parent = done(
            row(
                "100000052",
                "Limit",
                &[("OSO", "100000051"), ("OSO", "100000050")],
            ),
            "FLL",
            "Buy",
            "5",
        );
        let target = done(
            row(
                "100000050",
                "Limit",
                &[("OSP", "100000052"), ("BRK", "100000051")],
            ),
            "FLL",
            "Sell",
            "20",
        );
        let stop = done(
            row(
                "100000051",
                "StopMarket",
                &[("OSP", "100000052"), ("BRK", "100000050")],
            ),
            "OUT",
            "Sell",
            "",
        );
        for list in ["orders", "historicalorders"] {
            let orders = if list == "orders" {
                json!([target, stop, parent])
            } else {
                json!([])
            };
            Mock::given(method("GET"))
                .and(path(format!(
                    "/v3/brokerage/accounts/{VENUE_ACCOUNT}/{list}"
                )))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"Errors": [], "Orders": orders})),
                )
                .mount(&server)
                .await;
        }
        let listed = broker_at(&server)
            .orders_since("token", LABEL, "2026-09-23T00:00:00Z".parse().unwrap())
            .await
            .expect("the list");
        let [snap] = listed.as_slice() else {
            panic!("one snapshot, got {listed:?}")
        };
        assert_eq!(snap.order_id, "100000052");
        assert!(!snap.cancelable, "no child rests");
        let fills: Vec<(Side, Option<&str>)> = snap
            .legs
            .iter()
            .flat_map(|l| {
                l.executions
                    .iter()
                    .map(move |e| (l.side, e.execution_id.as_deref()))
            })
            .collect();
        assert_eq!(
            fills,
            [
                (Side::Buy, Some("100000052:0")),
                (Side::Sell, Some("100000050:0"))
            ]
        );
    }

    /// The listing of `rows` as the working orders of the account.
    async fn listed(rows: Vec<Value>) -> Vec<OrderSnapshot> {
        let server = MockServer::start().await;
        for (list, orders) in [("orders", json!(rows)), ("historicalorders", json!([]))] {
            Mock::given(method("GET"))
                .and(path(format!(
                    "/v3/brokerage/accounts/{VENUE_ACCOUNT}/{list}"
                )))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"Errors": [], "Orders": orders})),
                )
                .mount(&server)
                .await;
        }
        broker_at(&server)
            .orders_since("token", LABEL, "2026-09-23T00:00:00Z".parse().unwrap())
            .await
            .expect("the list")
    }

    /// A working bracket, `parent` over the exits `take` and `stop`, each at
    /// its price (a stop in `StopPrice`).
    fn working_bracket(parent: &str, take: (&str, &str), stop: (&str, &str)) -> [Value; 3] {
        let mut rows = bracket_rows(parent, take.0, stop.0);
        for (row, side) in rows.iter_mut().zip(["Buy", "Sell", "Sell"]) {
            row["Status"] = json!("ACK");
            row["Legs"][0]["BuyOrSell"] = json!(side);
        }
        rows[1]["LimitPrice"] = json!(take.1);
        rows[2].as_object_mut().unwrap().remove("LimitPrice");
        rows[2]["StopPrice"] = json!(stop.1);
        rows
    }

    /// A listed group's members carry the price they rest at and their pair's
    /// tranche; the entry, which is no pair's, is tranche 0.
    #[tokio::test]
    async fn a_listed_bracket_states_each_members_price_and_tranche() {
        let listed =
            listed(working_bracket("100000052", ("100000050", "20"), ("100000051", "4")).to_vec())
                .await;
        let [snap] = listed.as_slice() else {
            panic!("one snapshot, got {listed:?}")
        };
        let legs: Vec<_> = snap
            .legs
            .iter()
            .map(|l| (l.role, l.order_id.as_deref(), l.price, l.tranche))
            .collect();
        let px = |s: &str| Some(s.parse::<Decimal>().unwrap());
        assert_eq!(
            legs,
            [
                (Some(LegRole::Entry), None, px("5"), Some(0)),
                (Some(LegRole::Take), Some("100000050"), px("20"), Some(0)),
                (Some(LegRole::Stop), Some("100000051"), px("4"), Some(0)),
            ]
        );
    }

    /// A listed stop-limit member carries its limit beside its stop `price`; a
    /// plain stop and a limit member carry none.
    #[tokio::test]
    async fn a_listed_stop_limit_member_states_its_limit() {
        let mut rows = working_bracket("100000052", ("100000050", "20"), ("100000051", "4"));
        let plain = listed(rows.to_vec()).await;
        assert!(plain[0].legs.iter().all(|l| l.limit.is_none()));

        rows[2]["OrderType"] = json!("StopLimit");
        rows[2]["LimitPrice"] = json!("3.5");
        let listed = listed(rows.to_vec()).await;
        let at: Vec<_> = listed[0].legs.iter().map(|l| (l.price, l.limit)).collect();
        let px = |s: &str| Some(s.parse::<Decimal>().unwrap());
        assert_eq!(
            at,
            [(px("5"), None), (px("20"), None), (px("4"), px("3.5"))]
        );
    }

    /// An entry with two exit pairs numbers them by their lowest id, whatever
    /// order the venue lists them in.
    #[tokio::test]
    async fn an_entry_with_two_pairs_numbers_them() {
        let mut rows = vec![
            row(
                "100000060",
                "Limit",
                &[
                    ("OSO", "100000061"),
                    ("OSO", "100000062"),
                    ("OSO", "100000063"),
                    ("OSO", "100000064"),
                ],
            ),
            row(
                "100000061",
                "Limit",
                &[("OSP", "100000060"), ("BRK", "100000062")],
            ),
            row(
                "100000062",
                "StopMarket",
                &[("OSP", "100000060"), ("BRK", "100000061")],
            ),
            row(
                "100000063",
                "Limit",
                &[("OSP", "100000060"), ("BRK", "100000064")],
            ),
            row(
                "100000064",
                "StopMarket",
                &[("OSP", "100000060"), ("BRK", "100000063")],
            ),
        ];
        for (row, side) in rows.iter_mut().zip(["Buy", "Sell", "Sell", "Sell", "Sell"]) {
            row["Status"] = json!("ACK");
            row["Legs"][0]["BuyOrSell"] = json!(side);
        }
        rows.reverse();
        let listed = listed(rows).await;
        let [snap] = listed.as_slice() else {
            panic!("one snapshot, got {listed:?}")
        };
        let mut legs: Vec<_> = snap
            .legs
            .iter()
            .map(|l| (l.order_id.as_deref().unwrap_or("100000060"), l.tranche))
            .collect();
        legs.sort();
        assert_eq!(
            legs,
            [
                ("100000060", Some(0)),
                ("100000061", Some(0)),
                ("100000062", Some(0)),
                ("100000063", Some(1)),
                ("100000064", Some(1)),
            ]
        );
    }

    /// An OCO listed with no entry: its lower id is the head, a take and a
    /// stop in one pair.
    #[tokio::test]
    async fn a_listed_oco_is_one_pair() {
        let mut take = row("100000071", "Limit", &[("OCO", "100000072")]);
        let mut stop = row("100000072", "StopMarket", &[("OCO", "100000071")]);
        for row in [&mut take, &mut stop] {
            row["Status"] = json!("ACK");
            row["Legs"][0]["BuyOrSell"] = json!("Sell");
        }
        take["LimitPrice"] = json!("20");
        stop.as_object_mut().unwrap().remove("LimitPrice");
        stop["StopPrice"] = json!("4");
        let listed = listed(vec![stop, take]).await;
        let [snap] = listed.as_slice() else {
            panic!("one snapshot, got {listed:?}")
        };
        let legs: Vec<_> = snap
            .legs
            .iter()
            .map(|l| (l.role, l.price.map(|p| p.to_string()), l.tranche))
            .collect();
        assert_eq!(
            legs,
            [
                (Some(LegRole::Take), Some("20".into()), Some(0)),
                (Some(LegRole::Stop), Some("4".into()), Some(0)),
            ]
        );
    }

    fn spread_row(legs: &[(&str, &str, &str)], limit: &str) -> Value {
        let leg = |(symbol, side, qty): &(&str, &str, &str)| {
            json!({"AssetType": "STOCKOPTION", "BuyOrSell": side, "ExecQuantity": "0",
                "OpenOrClose": "Open", "QuantityOrdered": qty, "QuantityRemaining": qty,
                "Symbol": symbol, "Underlying": "SPXW", "OptionType": "PUT",
                "ExpirationDate": "2026-10-08T00:00:00Z"})
        };
        json!({"AccountID": VENUE_ACCOUNT, "OrderID": "1100000002", "OrderType": "Limit",
            "LimitPrice": limit, "Status": "ACK", "OpenedDateTime": "2026-10-08T18:45:40Z",
            "Duration": "DAY", "Legs": legs.iter().map(leg).collect::<Vec<_>>()})
    }

    /// A working vertical states its legs and its signed net, so a reader does
    /// not take it for its first leg: two combos of a credit.
    #[tokio::test]
    async fn a_listed_spread_states_its_legs_and_net() {
        let listed = listed(vec![spread_row(
            &[
                ("SPXW 261008P7705", "Sell", "2"),
                ("SPXW 261008P7700", "Buy", "2"),
            ],
            "-1.5",
        )])
        .await;
        let asked = listed[0].asked.clone().expect("the ask");
        assert_eq!(asked.symbol, "SPX");
        assert_eq!(asked.side, Side::Sell);
        assert_eq!(asked.qty, Decimal::TWO);
        assert_eq!((asked.limit, asked.stop), (None, None));
        assert_eq!(asked.net, Some(NetPrice::Credit("1.5".parse().unwrap())));
        let legs: Vec<_> = asked
            .legs
            .iter()
            .map(|l| (l.instrument.id(), l.side, l.ratio, l.effect))
            .collect();
        assert_eq!(
            legs,
            [
                (
                    "SPXW261008P07705000".to_string(),
                    Side::Sell,
                    1,
                    Some(PositionIntentEffect::Open)
                ),
                (
                    "SPXW261008P07700000".to_string(),
                    Side::Buy,
                    1,
                    Some(PositionIntentEffect::Open)
                ),
            ]
        );
        assert_eq!(asked.effect, None);
    }

    /// A one-leg option row's `OpenOrClose` is its asked effect; an equity row's
    /// is none, and a word it does not know reads as none.
    #[tokio::test]
    async fn a_listed_option_rows_open_or_close_is_its_asked_effect() {
        let effect = |symbol: &str, word: &str| {
            let mut row = spread_row(&[(symbol, "Sell", "1")], "1.5");
            row["Legs"][0]["OpenOrClose"] = json!(word);
            async move {
                listed(vec![row]).await[0]
                    .asked
                    .clone()
                    .expect("the ask")
                    .effect
            }
        };
        assert_eq!(
            effect("SPXW 261008P7705", "Open").await,
            Some(PositionIntentEffect::Open)
        );
        assert_eq!(
            effect("SPXW 261008P7705", "Close").await,
            Some(PositionIntentEffect::Close)
        );
        assert_eq!(effect("SPXW 261008P7705", "").await, None);
        assert_eq!(effect("SPY", "Open").await, None);
    }

    /// A debit's side is Buy, and a 1:2 ratio is one combo of ratios 1 and 2.
    #[tokio::test]
    async fn a_listed_debit_ratio_spread_is_one_combo() {
        let listed = listed(vec![spread_row(
            &[
                ("SPXW 261008P7705", "Buy", "1"),
                ("SPXW 261008P7700", "Sell", "2"),
            ],
            "0.5",
        )])
        .await;
        let asked = listed[0].asked.clone().expect("the ask");
        assert_eq!((asked.side, asked.qty), (Side::Buy, Decimal::ONE));
        assert_eq!(asked.net, Some(NetPrice::Debit("0.5".parse().unwrap())));
        assert_eq!(
            asked.legs.iter().map(|l| l.ratio).collect::<Vec<_>>(),
            [1, 2]
        );
    }

    /// A multi-leg row the adapter cannot spell (a stop on it, or a leg that is
    /// no option symbol) states no legs: a reader refuses it, never reads its
    /// first leg.
    #[tokio::test]
    async fn an_undescribable_multi_leg_row_states_no_legs() {
        let mut stopped = spread_row(
            &[
                ("SPXW 261008P7705", "Sell", "1"),
                ("SPXW 261008P7700", "Buy", "1"),
            ],
            "-1.5",
        );
        stopped["StopPrice"] = json!("-1");
        let odd = spread_row(
            &[("SPXW 261008P7705", "Sell", "1"), ("SPY", "Buy", "1")],
            "-1.5",
        );
        for row in [stopped, odd] {
            let listed = listed(vec![row]).await;
            let asked = listed[0].asked.clone().expect("the ask");
            assert!(asked.legs.is_empty() && asked.net.is_none(), "{asked:?}");
        }
    }

    /// Two `UNIX_EPOCH` listings on one broker; the hits on `/orders` and
    /// `/historicalorders`.
    async fn listing_hits(historical: Value) -> (usize, usize) {
        let server = MockServer::start().await;
        let today = done(row("1000000001", "Limit", &[]), "FLL", "Buy", "5");
        for (list, orders) in [("orders", json!([today])), ("historicalorders", historical)] {
            Mock::given(method("GET"))
                .and(path(format!(
                    "/v3/brokerage/accounts/{VENUE_ACCOUNT}/{list}"
                )))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"Errors": [], "Orders": orders})),
                )
                .mount(&server)
                .await;
        }
        let b = broker_at(&server);
        let first = b
            .orders_since("token", LABEL, jiff::Timestamp::UNIX_EPOCH)
            .await
            .expect("the first list");
        let second = b
            .orders_since("token", LABEL, jiff::Timestamp::UNIX_EPOCH)
            .await
            .expect("the second list");
        assert_eq!(first, second);
        let requests = server.received_requests().await.expect("the mock records");
        let hits = |list: &str| {
            requests
                .iter()
                .filter(|r| r.url.path().ends_with(&format!("/{list}")))
                .count()
        };
        (hits("orders"), hits("historicalorders"))
    }

    #[tokio::test]
    async fn a_second_listing_on_the_same_day_reads_orders_alone() {
        let closed = done(row("900000001", "Limit", &[]), "FLL", "Buy", "5");
        assert_eq!(listing_hits(json!([closed])).await, (2, 1));
    }

    #[tokio::test]
    async fn a_working_historical_order_is_read_every_listing() {
        let closed = done(row("900000001", "Limit", &[]), "FLL", "Buy", "5");
        let mut working = row("900000002", "Limit", &[]);
        working["Status"] = json!("OPN");
        assert_eq!(listing_hits(json!([closed, working])).await, (2, 2));
    }

    /// A row that leaves `/orders` now lives only in `/historicalorders` (the
    /// evening trade-date roll), so the held history is re-read, whatever the
    /// day: the next listing still names it.
    #[tokio::test]
    async fn a_row_leaving_orders_rereads_the_held_history() {
        let server = MockServer::start().await;
        let closed = done(row("900000001", "Limit", &[]), "FLL", "Buy", "5");
        let today = done(row("1000000001", "Limit", &[]), "FLL", "Buy", "5");
        let answers = [
            ("orders", json!([today]), json!([])),
            ("historicalorders", json!([closed]), json!([closed, today])),
        ];
        for (list, first, then) in answers {
            let at = format!("/v3/brokerage/accounts/{VENUE_ACCOUNT}/{list}");
            for (orders, priority) in [(first, 1), (then, 2)] {
                let mock = Mock::given(method("GET"))
                    .and(path(at.clone()))
                    .respond_with(
                        ResponseTemplate::new(200)
                            .set_body_json(json!({"Errors": [], "Orders": orders})),
                    );
                let mock = if priority == 1 {
                    mock.up_to_n_times(1)
                } else {
                    mock
                };
                mock.with_priority(priority).mount(&server).await;
            }
        }
        let b = broker_at(&server);
        for pass in ["before the roll", "after it"] {
            let listed = b
                .orders_since("token", LABEL, jiff::Timestamp::UNIX_EPOCH)
                .await
                .expect("the list");
            let ids: Vec<&str> = listed.iter().map(|s| s.order_id.as_str()).collect();
            assert_eq!(ids, ["1000000001", "900000001"], "{pass}");
        }
    }

    /// Every member of a bracket is a named leg of its parent: the listing's
    /// stop-filled group carries the entry, the canceled target and the filled
    /// stop; a filled parent's status read names its working children.
    #[tokio::test]
    async fn a_brackets_parent_names_its_entry_take_and_stop() {
        let server = MockServer::start().await;
        let links = |parent: &str| {
            [
                row(
                    parent,
                    "Limit",
                    &[("OSO", "100000051"), ("OSO", "100000050")],
                ),
                row(
                    "100000050",
                    "Limit",
                    &[("OSP", parent), ("BRK", "100000051")],
                ),
                row(
                    "100000051",
                    "StopMarket",
                    &[("OSP", parent), ("BRK", "100000050")],
                ),
            ]
        };
        let [parent, target, stop] = links("100000052");
        let orders = json!([
            done(target, "OUT", "Sell", ""),
            done(stop, "FLL", "Sell", "4"),
            done(parent, "FLL", "Buy", "5")
        ]);
        for (list, orders) in [("orders", orders), ("historicalorders", json!([]))] {
            Mock::given(method("GET"))
                .and(path(format!(
                    "/v3/brokerage/accounts/{VENUE_ACCOUNT}/{list}"
                )))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"Errors": [], "Orders": orders})),
                )
                .mount(&server)
                .await;
        }
        let listed = broker_at(&server)
            .orders_since("token", LABEL, "2026-09-23T00:00:00Z".parse().unwrap())
            .await
            .expect("the list");
        let [snap] = listed.as_slice() else {
            panic!("one snapshot, got {listed:?}")
        };
        let [entry, take, stop] = snap.legs.as_slice() else {
            panic!("the entry and both children: {:?}", snap.legs)
        };
        assert_eq!(
            (
                entry.role,
                entry.order_id.as_deref(),
                entry.state.as_deref()
            ),
            (Some(LegRole::Entry), None, None)
        );
        assert_eq!(entry.executions.len(), 1);
        assert_eq!(
            (take.role, take.order_id.as_deref(), take.state.as_deref()),
            (Some(LegRole::Take), Some("100000050"), Some("cancelled"))
        );
        assert!(take.executions.is_empty());
        assert_eq!(
            (stop.role, stop.order_id.as_deref(), stop.state.as_deref()),
            (Some(LegRole::Stop), Some("100000051"), Some("filled"))
        );
        let [ex] = stop.executions.as_slice() else {
            panic!("one execution: {:?}", stop.executions)
        };
        assert_eq!(ex.execution_id.as_deref(), Some("100000051:0"));
        assert_eq!((ex.price, ex.quantity), (px("4"), Decimal::ONE));

        let server = MockServer::start().await;
        let [parent, target, stop] = links("100000061");
        for order in [done(parent, "FLL", "Buy", "5"), target, stop] {
            mount_row(&server, order).await;
        }
        let snap = broker_at(&server)
            .order_status("token", "100000061")
            .await
            .expect("the status");
        let member = |id: &str| snap.legs.iter().find(|l| l.order_id.as_deref() == Some(id));
        assert_eq!(snap.legs.len(), 3, "{:?}", snap.legs);
        assert_eq!(member("100000050").unwrap().role, Some(LegRole::Take));
        let stop = member("100000051").unwrap();
        assert_eq!(
            (stop.role, stop.state.as_deref()),
            (Some(LegRole::Stop), Some("don"))
        );
        assert_eq!(orders::is_terminal_status("DON"), Some(false));
    }

    /// A filled parent has nothing of its own to cancel: its resting `OSO`
    /// children are, and a done one is left alone.
    #[tokio::test]
    async fn cancel_of_a_filled_parent_cancels_its_resting_children() {
        let server = MockServer::start().await;
        mount_row(
            &server,
            done(
                row(
                    "100000052",
                    "Limit",
                    &[("OSO", "100000051"), ("OSO", "100000050")],
                ),
                "FLL",
                "Buy",
                "5",
            ),
        )
        .await;
        mount_row(
            &server,
            done(
                row(
                    "100000050",
                    "Limit",
                    &[("OSP", "100000052"), ("BRK", "100000051")],
                ),
                "FLL",
                "Sell",
                "20",
            ),
        )
        .await;
        mount_row(
            &server,
            row(
                "100000051",
                "StopMarket",
                &[("OSP", "100000052"), ("BRK", "100000050")],
            ),
        )
        .await;
        Mock::given(method("DELETE"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"Message": "Cancel request sent"})),
            )
            .mount(&server)
            .await;
        broker_at(&server)
            .cancel_order("token", "100000052")
            .await
            .expect("the cancel");
        let deleted: Vec<String> = sent(&server, wiremock::http::Method::DELETE)
            .await
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        assert_eq!(deleted, ["/v3/orderexecution/orders/100000051"]);
    }

    /// Cancelling one OCO member leaves the other working at the venue, so the
    /// adapter cancels the sibling itself.
    #[tokio::test]
    async fn cancel_takes_a_working_oco_sibling_with_it() {
        let server = MockServer::start().await;
        mount_row(&server, row("100000053", "Limit", &[("OCO", "100000054")])).await;
        mount_row(
            &server,
            row("100000054", "StopMarket", &[("OCO", "100000053")]),
        )
        .await;
        Mock::given(method("DELETE"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"Message": "Cancel request sent"})),
            )
            .mount(&server)
            .await;
        broker_at(&server)
            .cancel_order("token", "100000053")
            .await
            .expect("the cancel");
        let deleted: Vec<String> = sent(&server, wiremock::http::Method::DELETE)
            .await
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        assert_eq!(
            deleted,
            [
                "/v3/orderexecution/orders/100000053",
                "/v3/orderexecution/orders/100000054"
            ]
        );
    }

    /// A pair's member already done, by a cancel that failed halfway or one made
    /// in the vendor's own app, still leaves the other to cancel.
    #[tokio::test]
    async fn cancel_of_a_done_oco_member_takes_its_working_sibling() {
        for link in ["OCO", "BRK"] {
            let server = MockServer::start().await;
            mount_row(
                &server,
                done(
                    row("100000053", "Limit", &[(link, "100000054")]),
                    "OUT",
                    "Sell",
                    "20",
                ),
            )
            .await;
            mount_row(
                &server,
                row("100000054", "StopMarket", &[(link, "100000053")]),
            )
            .await;
            mount_deletes(&server).await;
            broker_at(&server)
                .cancel_order("token", "100000053")
                .await
                .expect("the cancel");
            assert_eq!(deleted(&server).await, ["100000054"], "{link}");
        }
    }

    /// A stop move is a `PUT StopPrice`; `leg: Stop` on a bracket parent
    /// addresses its stop child.
    #[tokio::test]
    async fn replace_moves_the_stop_of_the_addressed_leg() {
        let server = MockServer::start().await;
        mount_row(
            &server,
            row(
                "100000052",
                "Limit",
                &[("OSO", "100000051"), ("OSO", "100000050")],
            ),
        )
        .await;
        mount_row(
            &server,
            row(
                "100000050",
                "Limit",
                &[("OSP", "100000052"), ("BRK", "100000051")],
            ),
        )
        .await;
        mount_row(
            &server,
            row(
                "100000051",
                "StopMarket",
                &[("OSP", "100000052"), ("BRK", "100000050")],
            ),
        )
        .await;
        Mock::given(method("PUT"))
            .and(path("/v3/orderexecution/orders/100000051"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"Message": "Cancel/Replace order sent.", "OrderID": "100000051"}),
            ))
            .mount(&server)
            .await;
        let ack = broker_at(&server)
            .replace_order(
                "token",
                "100000052",
                &ReplaceRequest::new(
                    Some(taji_plugin::vendor::brokerage::order::Leg::Stop),
                    None,
                    Some(px("3.5")),
                )
                .unwrap(),
            )
            .await
            .expect("the replace");
        assert_eq!(ack.replaced_order_id, "100000051");
        assert_eq!(
            sent(&server, wiremock::http::Method::PUT).await[0].1,
            json!({"StopPrice": "3.5"})
        );
    }

    /// A cancel's and a replace's own reads charge as writes, so an account
    /// read budget the reconcile passes spent refuses neither: otherwise
    /// `cancel_all` cancels nothing, every DELETE unsent.
    #[tokio::test]
    async fn a_spent_read_budget_refuses_no_cancel_or_replace() {
        let server = MockServer::start().await;
        mount_row(&server, row("100000053", "Limit", &[])).await;
        Mock::given(method("DELETE"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"Message": "Cancel request sent"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"Message": "Cancel/Replace order sent.", "OrderID": "100000053"}),
            ))
            .mount(&server)
            .await;
        let limits = Arc::new(RateLimits::new());
        let mut spent = reqwest::header::HeaderMap::new();
        for (k, v) in [
            ("x-ratelimit-resource", "sim-get-orders"),
            ("x-ratelimit-limit", "320"),
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-period", "300"),
            ("x-ratelimit-reset", "300"),
        ] {
            spent.insert(k, reqwest::header::HeaderValue::from_static(v));
        }
        limits.reply(Env::Sim, "orders-by-id", 200, &spent);
        let broker = TsEquityBroker::new(
            "taji-test",
            Env::Sim,
            seeded_tokens(),
            limits,
            VENUE_ACCOUNT,
            LABEL,
        )
        .expect("the client builds")
        .with_test_base(server.uri());
        broker
            .cancel_order("token", "100000053")
            .await
            .expect("the cancel");
        assert_eq!(
            sent(&server, wiremock::http::Method::DELETE).await[0].0,
            "/v3/orderexecution/orders/100000053"
        );
        let ack = broker
            .replace_order(
                "token",
                "100000053",
                &ReplaceRequest::new(None, Some(px("4.5")), None).unwrap(),
            )
            .await
            .expect("the replace");
        assert_eq!(ack.replaced_order_id, "100000053");
    }

    /// The three rows of a working bracket: entry `parent`, take, stop.
    fn bracket_rows(parent: &str, take: &str, stop: &str) -> [Value; 3] {
        [
            row(parent, "Limit", &[("OSO", take), ("OSO", stop)]),
            row(take, "Limit", &[("OSP", parent), ("BRK", stop)]),
            row(stop, "StopMarket", &[("OSP", parent), ("BRK", take)]),
        ]
    }

    /// A member refused after another rested rolls the rested one back; a
    /// cancel the venue refuses is named, never reported as done.
    #[tokio::test]
    async fn a_rollback_names_the_member_it_could_not_cancel() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Orders": [
                {"OrderID": "972300001"}, {"OrderID": "972300002"}, {"OrderID": "972300003"}
            ]})))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(400).set_body_json(json!({"Message": "Insufficient funds"})),
            )
            .mount(&server)
            .await;
        let mut working = row("972300003", "Limit", &[]);
        working["Status"] = json!("ACK");
        mount_row(&server, working).await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(500).set_body_json(json!({"Message": "boom"})))
            .mount(&server)
            .await;
        let tranche = |take: &str, stop: &str| Tranche {
            qty: Decimal::ONE,
            take: Some(px(take)),
            stop: Stop {
                price: px(stop),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        let multibracket = intent(OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Buy,
            qty: Decimal::TWO,
            entry: Some(Exec::Limit(px("5"))),
            exits: vec![tranche("20", "4"), tranche("21", "3")],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        let err = broker_at(&server)
            .place_order("token", &multibracket)
            .await
            .expect_err("the second member is refused");
        let BrokerageError::AckedUnconfirmed(words) = err else {
            panic!("a rollback answers unconfirmed: {err:?}");
        };
        assert!(
            words.contains("entry 972300003 still working, not cancelled"),
            "{words}"
        );
    }

    /// `mount_row` for the first `times` reads alone.
    async fn mount_row_first(server: &MockServer, order: Value, times: u64) {
        let id = order["OrderID"].as_str().expect("the row names an id");
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/accounts/{VENUE_ACCOUNT}/orders/{id}"
            )))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"Errors": [], "Orders": [order]})),
            )
            .up_to_n_times(times)
            .mount(server)
            .await;
    }

    async fn mount_deletes(server: &MockServer) {
        Mock::given(method("DELETE"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"Message": "Cancel request sent"})),
            )
            .mount(server)
            .await;
    }

    /// Every order id a DELETE named, in order.
    async fn deleted(server: &MockServer) -> Vec<String> {
        sent(server, wiremock::http::Method::DELETE)
            .await
            .into_iter()
            .map(|(p, _)| p.rsplit('/').next().unwrap_or_default().to_string())
            .collect()
    }

    /// A bracket whose entry is `entry`, its `exits` one per tranche.
    fn bracket(entry: Exec, exits: Vec<Tranche>) -> OrderIntent {
        let mut kind = equity(Side::Buy, entry, Tif::Gtc);
        if let OrderKind::Order { qty, exits: e, .. } = &mut kind {
            *qty = Decimal::from(exits.len());
            *e = exits;
        }
        intent(kind)
    }

    /// The place's error, unconfirmed: the venue acted.
    async fn unconfirmed(server: &MockServer, intent: &OrderIntent) -> String {
        match broker_at(server).place_order("token", intent).await {
            Err(BrokerageError::AckedUnconfirmed(words)) => words,
            other => panic!("{other:?}"),
        }
    }

    /// The target of a filled entry was refused: its stop is all that protects
    /// the shares, so it stays, and the error names it.
    #[tokio::test]
    async fn a_refused_target_leaves_the_stop_of_an_entry_that_executed() {
        let server = MockServer::start().await;
        mount_post(
            &server,
            "/v3/orderexecution/orders",
            json!({"Orders": [
                {"Error": "FAILED", "Message": "Order failed.", "OrderID": "972300001"},
                {"OrderID": "972300002"},
                {"OrderID": "972300003"}
            ]}),
        )
        .await;
        let [entry, _, stop] = bracket_rows("972300003", "972300001", "972300002");
        mount_row(&server, done(entry, "FLL", "Buy", "5")).await;
        mount_row(&server, stop).await;
        mount_deletes(&server).await;
        let words = unconfirmed(&server, &bracket(Exec::Market, vec![pair()])).await;
        assert_eq!(deleted(&server).await, Vec::<String>::new());
        assert!(
            words.contains("entry 972300003 executed 1 (Status FLL)"),
            "{words}"
        );
        assert!(words.contains("972300002 left in place"), "{words}");
    }

    /// The entry fills between its read and its cancel: the read after the
    /// refused cancel decides, not the one before.
    #[tokio::test]
    async fn an_entry_that_fills_before_its_cancel_keeps_its_stop() {
        let server = MockServer::start().await;
        mount_post(
            &server,
            "/v3/orderexecution/orders",
            json!({"Orders": [
                {"Error": "FAILED", "Message": "Order failed.", "OrderID": "972300001"},
                {"OrderID": "972300002"},
                {"OrderID": "972300003"}
            ]}),
        )
        .await;
        let [entry, _, stop] = bracket_rows("972300003", "972300001", "972300002");
        mount_row_first(&server, entry.clone(), 1).await;
        mount_row(&server, done(entry, "FLL", "Buy", "5")).await;
        mount_row(&server, stop).await;
        Mock::given(method("DELETE"))
            .respond_with(
                ResponseTemplate::new(400).set_body_json(json!({"Message": "Not an open order."})),
            )
            .mount(&server)
            .await;
        let words = unconfirmed(&server, &bracket(Exec::Limit(px("5")), vec![pair()])).await;
        assert_eq!(deleted(&server).await, ["972300003"]);
        assert!(words.contains("972300002 left in place"), "{words}");
    }

    /// An entry the answer leaves out is the parent its accepted exits name.
    #[tokio::test]
    async fn an_unnamed_entry_that_executed_keeps_its_exits() {
        let server = MockServer::start().await;
        mount_post(
            &server,
            "/v3/orderexecution/orders",
            json!({"Orders": [{"OrderID": "972300001"}, {"OrderID": "972300002"}]}),
        )
        .await;
        let [entry, take, stop] = bracket_rows("972300003", "972300001", "972300002");
        mount_row(&server, done(entry, "FLL", "Buy", "5")).await;
        mount_row(&server, take).await;
        mount_row(&server, stop).await;
        mount_deletes(&server).await;
        let words = unconfirmed(&server, &bracket(Exec::Market, vec![pair()])).await;
        assert_eq!(deleted(&server).await, Vec::<String>::new());
        assert!(
            words.contains("972300001, 972300002 left in place"),
            "{words}"
        );
    }

    /// A tranche refused after another's entry filled undoes nothing of the
    /// filled one: its exits stay and are named.
    #[tokio::test]
    async fn a_rollback_leaves_the_exits_of_a_member_that_executed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Orders": [
                {"OrderID": "972300001"}, {"OrderID": "972300002"}, {"OrderID": "972300003"}
            ]})))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(400).set_body_json(json!({"Message": "Insufficient funds"})),
            )
            .mount(&server)
            .await;
        let [entry, take, stop] = bracket_rows("972300003", "972300001", "972300002");
        mount_row(&server, done(entry, "FLL", "Buy", "5")).await;
        mount_row(&server, take).await;
        mount_row(&server, stop).await;
        mount_deletes(&server).await;
        let words = unconfirmed(&server, &bracket(Exec::Market, vec![pair(), pair()])).await;
        assert_eq!(deleted(&server).await, Vec::<String>::new());
        assert!(
            words.contains("972300001, 972300002 left in place"),
            "{words}"
        );
    }

    /// An entry whose row can't be read says nothing of its exits, so the error
    /// claims nothing of them either.
    #[tokio::test]
    async fn a_rollback_whose_entry_is_unread_claims_nothing_of_its_exits() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Orders": [
                {"OrderID": "972300001"}, {"OrderID": "972300002"}, {"OrderID": "972300003"}
            ]})))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(400).set_body_json(json!({"Message": "Insufficient funds"})),
            )
            .mount(&server)
            .await;
        mount_deletes(&server).await;
        let intent = bracket(Exec::Limit(px("5")), vec![pair(), pair()]);
        let words = unconfirmed(&server, &intent).await;
        assert_eq!(deleted(&server).await, ["972300003"]);
        assert!(words.contains("entry 972300003 unread"), "{words}");
        assert!(words.contains("its exits unread"), "{words}");
        assert!(!words.contains("no exit working"), "{words}");
    }

    /// A MultiBracket posts one bracket per tranche and acks one parent; the
    /// listing answers each member as its own bracket, which Stadium folds into
    /// that parent; cancel reaches every member's entry; a tranche's stop moves
    /// on its own member.
    #[tokio::test]
    async fn a_multibracket_is_one_bracket_per_tranche_under_one_parent() {
        let server = MockServer::start().await;
        for ids in [
            ["972300001", "972300002", "972300003"],
            ["980000011", "980000012", "980000013"],
        ] {
            Mock::given(method("POST"))
                .and(path("/v3/orderexecution/orders"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({"Orders": [
                    {"OrderID": ids[0]}, {"OrderID": ids[1]}, {"OrderID": ids[2]}
                ]})))
                .up_to_n_times(1)
                .mount(&server)
                .await;
        }
        let tranche = |take: &str, stop: &str| Tranche {
            qty: Decimal::ONE,
            take: Some(px(take)),
            stop: Stop {
                price: px(stop),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        let multibracket = intent(OrderKind::Order {
            instrument: Instrument::Equity { symbol: "F".into() },
            side: Side::Buy,
            qty: Decimal::TWO,
            entry: Some(Exec::Limit(px("5"))),
            exits: vec![tranche("20", "4"), tranche("21", "3")],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        let b = broker_at(&server);
        let ack = b
            .place_order("token", &multibracket)
            .await
            .expect("both members rest");
        assert_eq!(ack.order_id, "fan:972300003,980000013");
        let posted = sent(&server, wiremock::http::Method::POST).await;
        assert_eq!(posted.len(), 2);
        assert_eq!(
            posted[0].1["OrderConfirmID"],
            b.expected_ref(&multibracket).unwrap()
        );
        assert_ne!(posted[0].1["OrderConfirmID"], posted[1].1["OrderConfirmID"]);
        for ((_, body), (take, stop)) in posted.iter().zip([("20", "4"), ("21", "3")]) {
            assert_eq!(body["Quantity"], "1");
            let exits = &body["OSOs"][0]["Orders"];
            assert_eq!(exits[0]["LimitPrice"], take, "{body}");
            assert_eq!(exits[1]["StopPrice"], stop, "{body}");
        }

        let rows: Vec<Value> = bracket_rows("972300003", "972300001", "972300002")
            .into_iter()
            .chain(bracket_rows("980000013", "980000011", "980000012"))
            .collect();
        for (list, orders) in [("orders", json!(rows)), ("historicalorders", json!([]))] {
            Mock::given(method("GET"))
                .and(path(format!(
                    "/v3/brokerage/accounts/{VENUE_ACCOUNT}/{list}"
                )))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"Errors": [], "Orders": orders})),
                )
                .mount(&server)
                .await;
        }
        let listed = b
            .orders_since("token", LABEL, "2026-09-23T00:00:00Z".parse().unwrap())
            .await
            .expect("the list");
        let legs: Vec<_> = (listed.iter())
            .flat_map(|o| (o.legs.iter()).map(|l| (&*o.order_id, l.role, l.order_id.as_deref())))
            .collect();
        assert_eq!(
            legs,
            [
                ("972300003", Some(LegRole::Entry), None),
                ("972300003", Some(LegRole::Take), Some("972300001")),
                ("972300003", Some(LegRole::Stop), Some("972300002")),
                ("980000013", Some(LegRole::Entry), None),
                ("980000013", Some(LegRole::Take), Some("980000011")),
                ("980000013", Some(LegRole::Stop), Some("980000012")),
            ]
        );

        for order in rows {
            mount_row(&server, order).await;
        }
        Mock::given(method("DELETE"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"Message": "Cancel request sent"})),
            )
            .mount(&server)
            .await;
        b.cancel_order("token", &ack.order_id)
            .await
            .expect("the cancel");
        let deleted: Vec<String> = sent(&server, wiremock::http::Method::DELETE)
            .await
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        assert_eq!(
            deleted,
            [
                "/v3/orderexecution/orders/972300003",
                "/v3/orderexecution/orders/980000013"
            ]
        );

        Mock::given(method("PUT"))
            .and(path("/v3/orderexecution/orders/980000012"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"OrderID": "980000012"})))
            .mount(&server)
            .await;
        let mut req = ReplaceRequest::new(Some(Leg::Stop), None, Some(px("3.5"))).unwrap();
        req.tranche = Some(1);
        let moved = b
            .replace_order("token", &ack.order_id, &req)
            .await
            .expect("tranche 1's stop moves");
        assert_eq!(moved.replaced_order_id, "980000012");
        let whole = ReplaceRequest::new(None, Some(px("4.9")), None).unwrap();
        assert!(matches!(
            b.replace_order("token", &ack.order_id, &whole).await,
            Err(BrokerageError::Unsupported(_))
        ));
    }

    /// The preview posts the placement's body to `orderconfirm`, without the
    /// placement's key, and reads the measured estimate fields.
    #[tokio::test]
    async fn preview_reads_the_order_confirm_estimates() {
        let server = MockServer::start().await;
        mount_post(
            &server,
            "/v3/orderexecution/orderconfirm",
            json!({"Confirmations": [{
                "OrderAssetCategory": "EQUITY", "EstimatedPrice": "5", "EstimatedCost": "500",
                "DebitCreditEstimatedCost": "500", "EstimatedCommission": "1",
                "SummaryMessage": "Buy 100 F @ 5.00 Limit"
            }]}),
        )
        .await;
        let preview = broker_at(&server)
            .preview_order("token", &equity_intent(Side::Buy, Exec::Limit(px("5"))))
            .await
            .expect("the preview");
        assert_eq!(preview.estimated_price, Some(px("5")));
        assert_eq!(preview.estimated_cost, Some(px("500")));
        assert_eq!(preview.commission, Some(Decimal::ONE));
        assert_eq!(
            preview.raw["Confirmations"][0]["SummaryMessage"],
            "Buy 100 F @ 5.00 Limit"
        );
        let posted = sent(&server, wiremock::http::Method::POST).await;
        assert!(posted[0].1.get("OrderConfirmID").is_none());
    }

    /// The measured positions shape comes back as the neutral rows, and a
    /// failed read is `Err`, never `Ok(vec![])` -- the money-path contract.
    #[tokio::test]
    async fn positions_decode_and_fail_closed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/accounts/{VENUE_ACCOUNT}/positions"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "Errors": [],
                "Positions": [{"Symbol": "AAPL", "Quantity": "2", "LongShort": "Long"}]
            })))
            .mount(&server)
            .await;
        let rows = broker_at(&server)
            .positions("token", LABEL)
            .await
            .expect("the decode");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].instrument_id, "AAPL");
        assert_eq!(rows[0].side_quantity, Decimal::from(2));

        let down = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/accounts/{VENUE_ACCOUNT}/positions"
            )))
            .respond_with(ResponseTemplate::new(500).set_body_string("nope"))
            .mount(&down)
            .await;
        assert!(broker_at(&down).positions("token", LABEL).await.is_err());
    }

    /// The two names are not interchangeable: the URL carries the venue's id
    /// while the call names Taji's label, and naming the VENUE's id in the call
    /// is refused like any other foreign name.
    #[tokio::test]
    async fn the_url_carries_the_venue_id_while_the_call_names_the_label() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/accounts/{VENUE_ACCOUNT}/positions"
            )))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"Errors": [], "Positions": []})),
            )
            .mount(&server)
            .await;
        let b = broker_at(&server);
        b.positions("token", LABEL)
            .await
            .expect("the label is the name this broker answers for");
        assert!(
            b.positions("token", VENUE_ACCOUNT).await.is_err(),
            "the venue id is the routing word, not a name calls may address"
        );
    }

    #[tokio::test]
    async fn positions_and_orders_refuse_a_call_for_another_account() {
        let b = broker();
        assert!(b.positions("token", "SIM999999M").await.is_err());
        assert!(
            b.orders_since("token", "SIM999999M", jiff::Timestamp::UNIX_EPOCH)
                .await
                .is_err()
        );
    }

    #[test]
    fn the_adapter_declares_what_it_sends() {
        let b = broker();
        let caps = b.capabilities();
        assert!(caps.get(InstrumentClass::Equity).trade);
        assert!(caps.get(InstrumentClass::Option).trade);
        assert!(!caps.get(InstrumentClass::Future).trade);
        let equity = &caps.get(InstrumentClass::Equity).orders;
        for word in [
            OrderWord::Bracket,
            OrderWord::Oco,
            OrderWord::Moc,
            OrderWord::Moo,
            OrderWord::Loo,
            OrderWord::Loc,
        ] {
            assert!(equity.kinds.contains(&word), "{word:?}");
        }
        assert!(equity.tifs.contains(&TifWord::Ioc) && equity.tifs.contains(&TifWord::Fok));
        let option = &caps.get(InstrumentClass::Option).orders;
        assert!(
            option.kinds.contains(&OrderWord::Market) && option.kinds.contains(&OrderWord::Stop)
        );
        assert_eq!(option.short, Tri::Yes);
        let protection = *b.protection().get(InstrumentClass::Equity);
        assert_eq!(protection.native_bracket, NativeBracket::BracketNative);
        assert_eq!(protection.bracket_depth, Some(1));
        assert_eq!(b.supports_replace(InstrumentClass::Equity), Tri::Yes);
        assert_eq!(b.supports_replace(InstrumentClass::Option), Tri::Yes);
    }
}
