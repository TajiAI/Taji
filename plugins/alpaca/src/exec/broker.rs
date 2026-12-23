//! `impl ExecutionOps for AlpacaEquityBroker` -- the neutral Alpaca-equity
//! execution adapter stadium's execution core consumes as `Arc<dyn ExecutionOps>`.
//! Built from the harvested pieces: the authenticated
//! `AlpacaHttpClient` (`super::http`), the wire DTOs (`super::models`), the
//! `OrderIntent` -> Alpaca order-body translation (`super::orders`), and the
//! `client_order_id` derivation (`super::coid`). This is the real Alpaca broker
//! seam -- money-path, fail-closed (see the contract below). It
//! also places and reads `order_class=mleg` option orders, single-leg options and crypto.
//!
//! Two measured mleg limits this adapter lives inside (2026-09-03, paper):
//!
//! - Every mleg 422 carries the identical `code` `42210000` (15+ distinct causes
//!   measured), so a failure is discriminated by MESSAGE only -- `map_submit_error`
//!   and `super::http::classify_submit_failure` cannot key on the code.
//! - The per-option-order notional cap is `$50,000,000`
//!   (`options order notional is 89862880 must be <= 50000000`); a close above it
//!   must be chunked, and this adapter does no chunking.
//!
//! Inherent async `*_impl` helpers own the logic; the trait methods are thin boxed-future
//! dispatch; the pure normalization helpers (`snapshot_from_alpaca_order`,
//! `normalize_alpaca_status`, `position_from_alpaca`, `map_submit_error`) are
//! free functions, offline-unit-testable without a live endpoint.
//!
//! # Fail-closed venue query
//! `orders_since`/`positions` propagate `Err` from the underlying GET via `?`;
//! they NEVER coerce a failed fetch into `Ok(vec![])`. A fabricated flat venue is
//! a fabricated fill: `reconcile.rs::reconcile_pass` feeds
//! `positions()` into the pure `run()` fold, where a held leg against an empty
//! broker snapshot becomes a HumanFlatten candidate and synthesizes an
//! `OrderTerminated { state: Filled, terminal_source: HumanReported }` -- a
//! fabricated sell-fill. An `Err` instead propagates as `StadiumError::Brokerage`,
//! bounded by the reconcile `RetryBudget` (4 attempts) then a loud halt. The
//! reconciler fails closed by construction, so the place such a defect could enter is
//! this adapter's HTTP-error-to-`BrokerageError` mapping; `failed_get_is_never_flat_*`
//! pins it here.
//!
//! # Terminal-state mapping lives here (Alpaca -> stadium's neutral vocabulary)
//! `normalize_alpaca_status` maps Alpaca's order status vocabulary into the
//! lowercase neutral terminal words `stadium::reconcile::map_broker_terminal`
//! already recognizes (`filled`/`canceled`/`rejected`/`expired`), and
//! `terminal_partial_state` then refines a rejection that executed PART of the
//! order into `TERMINAL_PARTIAL_STATE` (the same word
//! `taji_tradestation::orders::TERMINAL_PARTIAL_STATE` reports). The
//! vocabulary is grounded in the captured `accepted` (OPG fixture) and `filled`
//! (WS fixture) frames plus the shipped `super::ws::map_alpaca_status` table; the
//! non-captured statuses (`canceled`/`rejected`/`expired`/`done_for_day`/
//! `partially_filled`) are Alpaca-documented, NOT fixture-verified -- documented,
//! unmeasured.
//!
//! # Since-anchor -- inherit the shipped fixed-full-history epoch pattern
//! `orders_since` honors the caller's FIXED full-history `since` (the reconcile window
//! is ALWAYS `[since, now)` = absolute history, `since` never rolls -- a rolling
//! `since` makes a local fold over `[since, now)` incoherent against an absolute
//! broker snapshot, spuriously halting). `http::list_orders` sends
//! `status=all&limit=500&direction=desc` (no `after`) and pages back on `until`
//! until a short page or one reaching past `since`, so `orders_since` applies
//! the `since` window CLIENT-SIDE (keep orders whose creation instant is
//! `>= since`).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;

use rust_decimal::Decimal;

use taji_plugin::vendor::brokerage::amend::{ReplaceAck, ReplaceRequest};
use taji_plugin::vendor::brokerage::execution::fan_out;
use taji_plugin::vendor::brokerage::intent::{Instrument, PositionIntentEffect};
use taji_plugin::vendor::brokerage::order::Leg as PlanLeg;
use taji_plugin::vendor::brokerage::preview::{ExerciseAction, ExerciseRequest};
use taji_plugin::vendor::brokerage::queue::Kind;
use taji_plugin::vendor::brokerage::{
    Asked, AssetCapability, BrokerageError, CapabilityMatrix, DirectionScope, Execution,
    ExecutionOps, InstrumentClass, InstrumentPosition, LegRole, LegState, NativeBracket,
    OrderCoverage, OrderIntent, OrderKind, OrderSnapshot, OrderWord, ProtectionCapability,
    ProtectionMatrix, ProtectiveScope, RestingProtective, SessionSet, Side, StructureScope, Tif,
    TifWord, Tri, VENUE_CALL_WAIT,
};

use super::coid::taji_client_order_id;
use super::http::SubmitError;
use super::models::{AlpacaFill, AlpacaOrder, AlpacaPosition};
use super::orders::{AlpacaReplaceRequest, build_alpaca_mleg_order, build_alpaca_order};
use super::{AlpacaEquityBroker, BROKER_ID};

/// How long one place, cancel or replace may run, every request inside it included: stadium
/// stops waiting on a venue call at [`VENUE_CALL_WAIT`] and books it unconfirmed, which this
/// answers sooner. A place's unanswered POST and its by-`coid` lookup fit inside it.
pub(crate) const CALL_BUDGET: std::time::Duration = std::time::Duration::from_secs(8);
const _: () = assert!(
    CALL_BUDGET.as_millis() < VENUE_CALL_WAIT.as_millis()
        && 2 * super::http::WRITE_TIMEOUT.as_millis() <= CALL_BUDGET.as_millis()
);

// ---- inherent async helpers: the money-path logic ----

impl AlpacaEquityBroker {
    /// `call`, or past its call budget an unconfirmed outcome for reconcile to settle.
    async fn within_call<T>(
        &self,
        what: &str,
        call: impl Future<Output = Result<T, BrokerageError>>,
    ) -> Result<T, BrokerageError> {
        tokio::time::timeout(self.call_budget, call)
            .await
            .unwrap_or_else(|_| {
                Err(BrokerageError::AckedUnconfirmed(format!(
                    "alpaca {what} did not finish in {} s; reconcile will settle it",
                    self.call_budget.as_secs()
                )))
            })
    }

    /// Place an order. All offline guards (validate, kind, exec, coid,
    /// order-shape) run BEFORE the single network call, so an invalid intent is
    /// refused without touching the wire.
    async fn place_impl(&self, intent: &OrderIntent) -> Result<OrderSnapshot, BrokerageError> {
        // Pre-brokerage validation (IntentError -> OrderRejected).
        intent
            .validate()
            .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;

        // *** coid derivation, single-sourced through `coid_of` (the SAME
        // function `expected_ref` calls) so the ref this adapter STAKES equals
        // the ref it later ECHOES by construction. session_date is
        // ref_price_asof's ET CALENDAR date, NEVER now().date(): a resubmit that
        // reuses the ORIGINAL intent re-derives a byte-identical coid --
        // restart-idempotency (coid.rs module doc). ***
        let coid = coid_of(intent)?;

        // Order-shape translation (re-validates exec/tif/extended_hours/qty).
        // An mleg combo has its own body struct: no top-level symbol/side, a
        // signed net limit, and the legs the venue derives both from.
        //
        // One POST; a single order's ambiguous or duplicate answer is settled
        // by its coid (`settle`, `adopt`), a group's is not.
        let order = match &intent.kind {
            OrderKind::Spread { .. } => {
                let req = build_alpaca_mleg_order(intent, coid.clone())?;
                self.http().submit_order(&req).await
            }
            OrderKind::Order { exits, .. } if exits.len() > 1 => {
                return self.fan_out(intent, &coid).await;
            }
            _ => {
                let req = build_alpaca_order(intent, coid.clone())?;
                match self.http().submit_order(&req).await {
                    Err(SubmitError::Ambiguous { detail }) if req.order_class.is_none() => {
                        Ok(self.settle(&req, &coid, &detail).await?)
                    }
                    Err(SubmitError::Duplicate { body }) if req.order_class.is_none() => Ok(self
                        .adopt(&coid, &format!("refused as a duplicate: {body}"))
                        .await?),
                    sent => sent,
                }
            }
        };
        let o = order.map_err(|e| map_submit_error(e, &coid))?;
        // The venue holds it: a read failing here must not answer as if it did not.
        let executions = self.executions(&[&o]).await.map_err(|e| {
            BrokerageError::AckedUnconfirmed(format!(
                "Alpaca took {coid} as {}; its fills would not read: {e}",
                o.id
            ))
        })?;
        snapshot_from_alpaca_order(&o, &executions)
    }

    /// A single order whose POST answered ambiguously, by its `coid`: Alpaca
    /// refuses a second order under one `client_order_id` (422 "must be
    /// unique", `taji-open/tests/lifecycle_drill.rs`), so a lookup that
    /// finds none sends the identical body once more, and a duplicate refusal
    /// of that is looked up again. Any other answer is `AckedUnconfirmed`.
    async fn settle(
        &self,
        req: &super::orders::AlpacaOrderRequest,
        coid: &str,
        detail: &str,
    ) -> Result<AlpacaOrder, BrokerageError> {
        let unconfirmed = |then: String| {
            map_submit_error(
                SubmitError::Ambiguous {
                    detail: format!("{detail}; {then}"),
                },
                coid,
            )
        };
        let http = self.http();
        match http.order_by_client_id(coid).await {
            Ok(Some(order)) => return Ok(order),
            Ok(None) => {}
            Err(e) => return Err(unconfirmed(format!("the lookup failed ({e})"))),
        }
        log::warn!("Alpaca: {coid} not found after an ambiguous POST ({detail}); sent once more");
        match http.submit_order(req).await {
            Ok(order) => Ok(order),
            Err(SubmitError::Duplicate { .. }) => {
                self.adopt(coid, &format!("{detail}; the resend was a duplicate"))
                    .await
            }
            Err(e) => Err(unconfirmed(format!(
                "the lookup found none, and the resend answered {e}"
            ))),
        }
    }

    /// A `coid` Alpaca refused as a duplicate, so holds: the lookup's order,
    /// else `AckedUnconfirmed`. Never resends.
    async fn adopt(&self, coid: &str, why: &str) -> Result<AlpacaOrder, BrokerageError> {
        let unconfirmed = |then: String| {
            map_submit_error(
                SubmitError::Ambiguous {
                    detail: format!("{why}; {then}"),
                },
                coid,
            )
        };
        match self.http().order_by_client_id(coid).await {
            Ok(Some(order)) => Ok(order),
            Ok(None) => Err(unconfirmed("the lookup found none".into())),
            Err(e) => Err(unconfirmed(format!("the lookup failed ({e})"))),
        }
    }

    /// A MultiBracket as one bracket per tranche, member `i` staking
    /// `{coid}-{i}` (`fan_out::member_ref`), acked as one parent. Every request
    /// is built before the first POST; a member refused after another rested
    /// undoes those ([`Self::undo`]) and answers unconfirmed, since the venue acted,
    /// naming what still works. A member whose answer leaves it possibly resting is
    /// looked up by its coid, never resent: found, it is undone with them, else named
    /// as maybe working.
    async fn fan_out(
        &self,
        intent: &OrderIntent,
        coid: &str,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let mut requests = Vec::new();
        for (i, tranche) in intent.kind.tranches().iter().enumerate() {
            let mut member = intent.clone();
            if let OrderKind::Order { qty, exits, .. } = &mut member.kind {
                *qty = tranche.qty;
                *exits = vec![tranche.clone()];
            }
            let member_coid = fan_out::member_ref(coid, i);
            requests.push((
                build_alpaca_order(&member, member_coid.clone())?,
                member_coid,
            ));
        }
        let mut placed: Vec<AlpacaOrder> = Vec::with_capacity(requests.len());
        for (req, member_coid) in &requests {
            match self.http().submit_order(req).await {
                Ok(order) => placed.push(order),
                Err(e) if placed.is_empty() => return Err(map_submit_error(e, member_coid)),
                Err(e) => {
                    let rested = placed.len();
                    let mut unknown = None;
                    if matches!(
                        e,
                        SubmitError::Ambiguous { .. } | SubmitError::Duplicate { .. }
                    ) {
                        match self.http().order_by_client_id(member_coid).await {
                            Ok(Some(order)) => placed.push(order),
                            Ok(None) => unknown = Some("the lookup found none".to_string()),
                            Err(e) => unknown = Some(format!("the lookup failed ({e})")),
                        }
                    }
                    let err = map_submit_error(e, member_coid);
                    let mut left = Vec::new();
                    for order in &placed {
                        left.extend(self.undo(&order.id).await.err());
                    }
                    if let Some(why) = unknown {
                        left.push(format!("{member_coid} may be working ({why})"));
                    }
                    let cancelled = if left.is_empty() {
                        "those were cancelled".to_string()
                    } else {
                        left.join("; ")
                    };
                    return Err(BrokerageError::AckedUnconfirmed(format!(
                        "Alpaca refused member {member_coid} ({err}) after {rested} rested; \
                         {cancelled}, reconcile reads the parent"
                    )));
                }
            }
        }
        let executions = self.executions(&placed.iter().collect::<Vec<_>>()).await?;
        fan_in(coid, &placed, &executions)
    }

    /// Cancels one placed member of a half-refused fan-out, or says what it left working. An
    /// entry that executed any shares keeps its exits, their only protection: Alpaca cancels
    /// a group whole ("If any one of the orders is canceled, any remaining open order in the
    /// group is canceled", docs.alpaca.markets/us/docs/orders-at-alpaca, fetched 2026-12-21),
    /// so a partly filled one is left whole too, as is a member that will not read.
    async fn undo(&self, order_id: &str) -> Result<(), String> {
        // Twice: a fill between the read and the DELETE refuses it with a 422.
        for _ in 0..2 {
            let unread = |e| format!("{order_id} may be working (it would not read: {e})");
            let order = self
                .http()
                .get_order(Kind::Write, order_id)
                .await
                .map_err(unread)?;
            let filled = parse_filled_qty(&order).map_err(unread)?;
            let ended = is_terminal(&normalize_alpaca_status(&order.status));
            // An OCO has no entry: its parent is the take over shares already held.
            if filled > Decimal::ZERO && order.order_class.as_deref() != Some("oco") {
                let children = order.legs.iter().flatten().filter(|c| child_working(c));
                let working: Vec<&str> = (!ended)
                    .then_some(order_id)
                    .into_iter()
                    .chain(children.map(|c| c.id.as_str()))
                    .collect();
                let executed = format!(
                    "{order_id} executed {} {}",
                    filled.normalize(),
                    order.symbol
                );
                return Err(if working.is_empty() {
                    format!("{executed} and none of its exits is working")
                } else {
                    format!("{executed}, so {} left working", working.join(", "))
                });
            }
            let cancelled = if ended {
                self.cancel_children(&order).await
            } else {
                self.http().cancel_order(order_id).await
            };
            match cancelled {
                Ok(()) => return Ok(()),
                Err(BrokerageError::Refused { status: 422, .. }) => {}
                Err(_) => break,
            }
        }
        Err(format!("{order_id} still working, not cancelled"))
    }

    /// Poll one order's current state. REST is the authoritative fill path (the WS
    /// accelerator in `super::ws` is a separate seam, not consulted here).
    async fn status_impl(&self, order_id: &str) -> Result<OrderSnapshot, BrokerageError> {
        if let Some(members) = fan_out::members(order_id) {
            let mut read = Vec::with_capacity(members.len());
            for member in members {
                read.push(self.http().get_order(Kind::Read, member).await?);
            }
            self.net_of_replaced(&mut read).await?;
            let coid = read
                .first()
                .and_then(|o| fan_out::member_of(&o.client_order_id))
                .map(|(base, _)| base.to_string())
                .unwrap_or_default();
            let executions = self.executions(&read.iter().collect::<Vec<_>>()).await?;
            return fan_in(&coid, &read, &executions);
        }
        let mut order = self.http().get_order(Kind::Read, order_id).await?;
        self.net_of_replaced(std::slice::from_mut(&mut order))
            .await?;
        snapshot_from_alpaca_order(&order, &self.executions(&[&order]).await?)
    }

    /// List this account's orders, mapped + windowed to the FIXED `since`. FAIL-
    /// CLOSED: `list_orders` propagates `Err` on any failed GET; this never
    /// returns `Ok(vec![])` on a failure.
    async fn orders_impl(
        &self,
        since: jiff::Timestamp,
    ) -> Result<Vec<OrderSnapshot>, BrokerageError> {
        // `list_orders` asks for `nested=true`, so a bracket/OCO/mleg group
        // arrives as ONE top-level entry with its venue-minted children under
        // `legs`. Only the top level is mapped: a child leg carries no
        // `client_order_id` this adapter staked, so surfacing it as an
        // independent order would make reconcile read it as FOREIGN — an
        // adoption question about an order stadium did place, phrased about one
        // it cannot recognize. The PARENT is the order (see
        // `snapshot_from_alpaca_order`); a bracket/OTO/OCO parent carries its
        // children's executions, an mleg parent reads them as its LEGS, and
        // neither surfaces a child as an order. Measured 2026-09-03 on this account's real list
        // -- all 33 mleg rows
        // are parents carrying their own legs, none is a flattened child.
        // Client-side `since` window: the last page reaches past it.
        // Loud-fail on an unparseable timestamp rather than silently dropping
        // a real order.
        let mut listed = self.http().list_orders("all", since).await?;
        self.net_of_replaced(&mut listed).await?;
        let mut orders = Vec::new();
        for o in listed {
            if order_created_at(&o)? >= since {
                orders.push(o);
            }
        }
        let executions = self.executions(&orders.iter().collect::<Vec<_>>()).await?;
        let mut out = Vec::with_capacity(orders.len());
        // A fan-out's members fold into their parent, in tranche order.
        let mut fanned: std::collections::BTreeMap<String, Vec<(u32, AlpacaOrder)>> =
            std::collections::BTreeMap::new();
        for o in &orders {
            // Only a coid Taji staked can be a member: a foreign `abc-1` is its own order.
            match fan_out::member_of(&o.client_order_id)
                .filter(|(base, _)| base.starts_with("taji-"))
            {
                Some((base, i)) => fanned
                    .entry(base.to_string())
                    .or_default()
                    .push((i, o.clone())),
                None => out.push(snapshot_from_alpaca_order(o, &executions)?),
            }
        }
        for (coid, mut members) in fanned {
            members.sort_by_key(|(i, _)| *i);
            let members: Vec<AlpacaOrder> = members.into_iter().map(|(_, o)| o).collect();
            out.push(fan_in(&coid, &members, &executions)?);
        }
        Ok(out)
    }

    /// The venue's executions for every crypto order among `orders` (and their
    /// `legs`) with `filled_qty > 0`, from its FILL activities. Rows on file whose
    /// quantities reach `filled_qty` answer without a request; otherwise one
    /// `order_fills` read replaces that order's rows.
    async fn executions(&self, orders: &[&AlpacaOrder]) -> Result<Executions, BrokerageError> {
        let mut out = Executions::new();
        let all = orders
            .iter()
            .flat_map(|o| std::iter::once(*o).chain(o.legs.iter().flatten()))
            .collect::<Vec<&AlpacaOrder>>();
        for order in all {
            if order.asset_class != "crypto" {
                continue;
            }
            let filled_qty = parse_filled_qty(order)?;
            if filled_qty <= Decimal::ZERO {
                continue;
            }
            let on_file = self.fills.lock().unwrap().get(&order.id).cloned();
            let rows = match on_file.filter(|rows| {
                rows.iter()
                    .map(|r| r.qty.parse::<Decimal>())
                    .sum::<Result<Decimal, _>>()
                    .is_ok_and(|sum| sum >= filled_qty)
            }) {
                Some(rows) => rows,
                None => {
                    let rows = self.http().order_fills(&order.id).await?;
                    self.fills
                        .lock()
                        .unwrap()
                        .insert(order.id.clone(), rows.clone());
                    rows
                }
            };
            out.insert(order.id.clone(), rows);
        }
        Ok(out)
    }

    /// Sets what every replacement among `orders` (and their `legs`) carries from the orders it
    /// replaced ([`carried`]), reading a replaced order the listing does not hold only when its
    /// replacement reports fills.
    async fn net_of_replaced(&self, orders: &mut [AlpacaOrder]) -> Result<(), BrokerageError> {
        let mut read: HashMap<String, AlpacaOrder> = orders
            .iter()
            .flat_map(|o| std::iter::once(o).chain(o.legs.iter().flatten()))
            .map(|o| (o.id.clone(), o.clone()))
            .collect();
        loop {
            let mut unread = Vec::new();
            for o in read.values() {
                if let Some(id) = &o.replaces
                    && !read.contains_key(id)
                    && o.asset_class != "crypto"
                    && parse_filled_qty(o)? > Decimal::ZERO
                {
                    unread.push(id.clone());
                }
            }
            if unread.is_empty() {
                break;
            }
            for id in unread {
                let replaced = self.http().get_order(Kind::Read, &id).await?;
                read.insert(id, replaced);
            }
        }
        for order in orders {
            order.carried = carried(order, &read)?;
            for leg in order.legs.iter_mut().flatten() {
                leg.carried = carried(leg, &read)?;
            }
        }
        Ok(())
    }

    /// Absolute per-instrument position snapshot. FAIL-CLOSED: `get_positions`
    /// propagates `Err` on any failed GET; never `Ok(vec![])` (a fabricated
    /// flat venue).
    async fn positions_impl(&self) -> Result<Vec<InstrumentPosition>, BrokerageError> {
        let positions = self.http().get_positions().await?;
        positions.iter().map(position_from_alpaca).collect()
    }

    /// Cancel a single order. `DELETE /v2/orders/{id}` (http::cancel_order handles
    /// 404-is-OK idempotency; it is sent once). The GETs are admitted as writes. IMPLEMENTED, not stubbed
    /// `Unsupported`: canceling a not-yet-filled `cls` before its auction submit
    /// cutoff is a legitimate use.
    ///
    /// A group parent the venue is done with has only its children left to
    /// cancel (a filled bracket's exits), so those are cancelled instead; the
    /// venue cancels an OCO sibling itself and a 404 is already OK. A failed
    /// GET falls back to the plain DELETE. A 422 is "the order status is not
    /// cancelable" (docs.alpaca.markets/us/reference/deleteorderbyorderid-1, fetched
    /// 2026-11-29): a fill between the GET and the DELETE, or a `pending_replace`
    /// order, which still works, so the order is read again to tell them apart.
    async fn cancel_impl(&self, order_id: &str) -> Result<(), BrokerageError> {
        match fan_out::members(order_id) {
            Some(members) => {
                let mut answers = Vec::with_capacity(members.len());
                for member in members {
                    answers.push(self.cancel_one(member).await);
                }
                fan_out::cancelled(answers)
            }
            None => self.cancel_one(order_id).await,
        }
    }

    async fn cancel_one(&self, order_id: &str) -> Result<(), BrokerageError> {
        if self.done_with(order_id).await? {
            return Ok(());
        }
        match self.http().cancel_order(order_id).await {
            Err(e @ BrokerageError::Refused { status: 422, .. }) => {
                if self.done_with(order_id).await? {
                    Ok(())
                } else {
                    Err(e)
                }
            }
            sent => sent,
        }
    }

    /// Whether the venue is done with `order_id`, its resting children then
    /// cancelled. A failed GET is `false`: the DELETE's answer decides.
    async fn done_with(&self, order_id: &str) -> Result<bool, BrokerageError> {
        let Ok(order) = self.http().get_order(Kind::Write, order_id).await else {
            return Ok(false);
        };
        if !is_terminal(&normalize_alpaca_status(&order.status)) {
            return Ok(false);
        }
        self.cancel_children(&order).await?;
        Ok(true)
    }

    async fn cancel_children(&self, order: &AlpacaOrder) -> Result<(), BrokerageError> {
        let mut answers = Vec::new();
        for child in order.legs.iter().flatten().filter(|c| child_working(c)) {
            answers.push(self.cancel_child(&child.id).await);
        }
        fan_out::cancelled(answers)
    }

    /// The venue takes a group's exits down together, so a child's DELETE may be refused (422)
    /// for the cancel its sibling's began: read again, one ended or `pending_cancel` is down.
    async fn cancel_child(&self, id: &str) -> Result<(), BrokerageError> {
        let refused = match self.http().cancel_order(id).await {
            Err(e @ BrokerageError::Refused { status: 422, .. }) => e,
            sent => return sent,
        };
        match self.http().get_order(Kind::Write, id).await {
            Ok(child)
                if child.status == "pending_cancel"
                    || is_terminal(&normalize_alpaca_status(&child.status)) =>
            {
                Ok(())
            }
            _ => Err(refused),
        }
    }

    /// Re-price a working order, or one protective child of its venue-minted
    /// group. `PATCH /v2/orders/{id}`; the response IS the new order.
    ///
    /// # Why the child resolution lives here
    ///
    /// A bracket/OCO child carries no `client_order_id` this adapter ever staked
    /// and is deliberately never surfaced as an independent order
    /// (`orders_impl`), so stadium cannot name one. It addresses the GROUP
    /// PARENT plus a neutral `Leg`, and the mapping from that to the venue's own
    /// child id is vendor sequencing -- exactly what belongs below this
    /// boundary. One extra GET buys it, and only when a leg was named.
    async fn replace_impl(
        &self,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Result<ReplaceAck, BrokerageError> {
        // A fan-out reprices one member's leg; its entries move together or
        // not at all, and no single PATCH moves them all.
        let order_id = match fan_out::members(order_id) {
            Some(members) => req
                .tranche
                .filter(|_| req.leg.is_some())
                .and_then(|i| members.get(i as usize).copied())
                .ok_or_else(|| {
                    BrokerageError::unsent(
                        BROKER_ID,
                        "a multi_bracket reprice without its tranche's leg",
                    )
                })?,
            None => order_id,
        };
        let target = match req.leg {
            None => order_id.to_string(),
            Some(leg) => self.resolve_child(order_id, leg).await?,
        };
        let body = AlpacaReplaceRequest {
            client_order_id: super::coid::replace_client_order_id(&target),
            limit_price: req.limit_price.map(|p| p.normalize().to_string()),
            stop_price: req.stop_price.map(|p| p.normalize().to_string()),
        };
        let order = self.http().replace_order(&target, &body).await?;
        Ok(ReplaceAck {
            replaced_order_id: target,
            new_order_id: order.id,
            // The echo of the key the PATCH staked: the ONLY authority for a
            // later forgery check on the new id, which is why stadium journals it.
            new_ref: Some(order.client_order_id),
            state: normalize_alpaca_status(&order.status).to_string(),
        })
    }

    /// `POST /v2/positions/{contract}/exercise` or `/do-not-exercise`
    /// (trading-api.json `optionExercise`, `optionDoNotExercise`). Both act on
    /// the whole held quantity and take no body, so a named `qty` is refused.
    async fn exercise_impl(&self, req: &ExerciseRequest) -> Result<(), BrokerageError> {
        if req.qty.is_some() {
            return Err(BrokerageError::unsent(BROKER_ID, "a partial exercise"));
        }
        if req.force {
            return Err(BrokerageError::unsent(BROKER_ID, "override"));
        }
        if req.contract.is_empty()
            || !req
                .contract
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            return Err(BrokerageError::OrderRejected(format!(
                "{:?} is not an OCC contract symbol",
                req.contract
            )));
        }
        let path = match req.action {
            ExerciseAction::Exercise => "exercise",
            ExerciseAction::DoNotExercise => "do-not-exercise",
        };
        self.http().position_instruction(&req.contract, path).await
    }

    /// The venue id of `leg` inside the group parented by `order_id`, read out
    /// of `nested=true`, the working one. Refuses loudly, naming what was asked
    /// and what the group actually holds -- and makes NO request beyond the GET
    /// when it does.
    async fn resolve_child(&self, order_id: &str, leg: PlanLeg) -> Result<String, BrokerageError> {
        let parent = self.http().get_order(Kind::Write, order_id).await?;
        // An OCO's parent IS its take-profit limit.
        if leg == PlanLeg::Take && parent.order_class.as_deref() == Some("oco") {
            return Ok(parent.id);
        }
        let legs = parent.legs.as_deref().unwrap_or_default();
        let wanted: &[&str] = match leg {
            PlanLeg::Stop => &["stop", "stop_limit"],
            PlanLeg::Take => &["limit"],
        };
        legs.iter()
            .find(|l| wanted.contains(&l.order_type.as_str()) && child_working(l))
            .map(|l| l.id.clone())
            .ok_or_else(|| {
                BrokerageError::Unsupported(format!(
                    "replace of the {leg:?} leg of Alpaca order {order_id}: the group holds no \
                     child of type {wanted:?}. Its class is {:?} and its children are {:?}",
                    parent.order_class,
                    legs.iter()
                        .map(|l| (l.id.as_str(), l.order_type.as_str()))
                        .collect::<Vec<_>>(),
                ))
            })
    }
}

// ---- pure normalization helpers (offline-testable; the money-path logic) ----

/// The coid this adapter stakes on `intent` at the venue: `taji-{intent_id}`
/// ([`taji_client_order_id`]) for every source and class. THE SINGLE SOURCE for
/// both the place-time `client_order_id` (`place_impl`) and the
/// reconcile/forgery-guard prediction (`ExecutionOps::expected_ref`), so
/// prediction == wire echo by construction.
///
/// A bracket/OTO/OCO group is a single venue POST whose child legs the VENUE
/// mints: the parent carries the coid, the legs are never given coids of their
/// own (`orders_impl` drops them from the flat list for the same reason).
///
/// Loud-fails (`Unsupported`) for a `Future` intent; `expected_ref` maps
/// that `Err` to `None`.
fn coid_of(intent: &OrderIntent) -> Result<String, BrokerageError> {
    if matches!(
        intent.kind.class(),
        InstrumentClass::Option | InstrumentClass::Crypto
    ) {
        return Ok(taji_client_order_id(intent));
    }
    match &intent.kind {
        OrderKind::Order {
            instrument: Instrument::Equity { .. },
            ..
        } => Ok(taji_client_order_id(intent)),
        other => {
            if let Some(refusal) = super::orders::unsent_kind(other) {
                return Err(refusal);
            }
            Err(BrokerageError::Unsupported(format!(
                "Alpaca equity adapter only places equity OrderKinds; got {other:?}"
            )))
        }
    }
}

/// The state string this adapter reports for an order the VENUE REJECTED after
/// it executed strictly more than nothing and strictly less than everything: a
/// cancel or an expiry over part of the order keeps its own word, which the
/// fold reads over the executions.
///
/// A duplicate of `taji_tradestation::orders::TERMINAL_PARTIAL_STATE` -- the two
/// adapters must hand stadium the SAME word for the same venue fact, and
/// `taji-alpaca` does not depend on `taji-tradestation` (neither adapter depends
/// on the other; both depend only on `taji-brokerage`). Duplicated rather than
/// shared, with the drift named: stadium pins both declarations by reading these
/// source files (`stadium::reconcile`'s
/// `the_venue_terminal_partial_string_is_still_what_the_adapter_reports`).
///
/// Recognized by `stadium::reconcile::map_broker_terminal` as
/// `TerminalState::PartiallyFilled`. It is NOT
/// Alpaca's own `"partially_filled"`, which is a still-WORKING status and stays
/// a non-terminal passthrough in [`normalize_alpaca_status`] -- see
/// [`terminal_partial_state`] for the derivation and why the spelling differs.
pub const TERMINAL_PARTIAL_STATE: &str = "terminal_partial";

/// True iff `neutral_state` is one of stadium's terminal words -- mirrors
/// `reconcile.rs::map_broker_terminal`'s recognized set (`filled`/`cancelled`/
/// `canceled`/`rejected`/`expired`, plus [`TERMINAL_PARTIAL_STATE`]). Drives the `OrderSnapshot.cancelable` derivation (a terminal
/// order is not cancelable, and a terminal PARTIAL is just as done as any other
/// terminal -- the unfilled remainder is gone, not resting).
fn is_terminal(neutral_state: &str) -> bool {
    matches!(
        neutral_state,
        "filled" | "cancelled" | "canceled" | "rejected" | "expired" | TERMINAL_PARTIAL_STATE
    )
}

/// A group's child still working at the venue. A drag leaves the old leg
/// listed `replaced` beside its successor, and the venue refuses its DELETE.
fn child_working(child: &AlpacaOrder) -> bool {
    child.replaced_by.is_none()
        && child.status != "replaced"
        && !is_terminal(&normalize_alpaca_status(&child.status))
}

/// Map an Alpaca order `status` into stadium's neutral lifecycle vocabulary. The
/// terminal words match `reconcile.rs::map_broker_terminal` exactly (Alpaca is
/// already lowercase), so reconcile terminalizes them without a code change; the
/// non-terminals lowercase-passthrough so reconcile keeps polling. See the module
/// doc for the fixture grounding + the flag on the non-captured statuses.
fn normalize_alpaca_status(status: &str) -> String {
    match status {
        // --- terminal (reconcile.rs::map_broker_terminal recognizes these) ---
        "filled" => "filled".to_string(),
        // Alpaca uses the American `canceled`; normalize the British spelling too.
        "canceled" | "cancelled" => "canceled".to_string(),
        "expired" => "expired".to_string(),
        "rejected" => "rejected".to_string(),
        // --- non-terminal: lowercase passthrough -> map_broker_terminal None
        // (keep polling). None of these collides with a terminal word. ---
        "new"
        | "accepted"
        | "pending_new"
        | "accepted_for_bidding"
        | "partially_filled"
        // "done executing for the day, and will not receive further updates until
        // the next trading day" (docs.alpaca.markets/docs/orders-at-alpaca, fetched
        // 2026-11-25): a GTC order may still work next session.
        | "done_for_day"
        | "pending_cancel"
        | "pending_replace"
        | "calculated"
        | "held"
        | "stopped"
        | "suspended"
        | "replaced"
        | "pending_review" => status.to_string(),
        // Unknown status: lowercase passthrough. reconcile sees a non-terminal
        // (keep polling), NEVER a wrong terminal. A brand-new Alpaca status that is
        // actually terminal surfaces as a stuck order at a live check, not a
        // silent mis-terminalization. `log::warn!` (mirrors
        // `super::ws::map_alpaca_status`'s unmapped-status handling) so real
        // Alpaca status-vocabulary drift is a loud operator signal, not a silent
        // passthrough -- stays NON-TERMINAL (never coerced to `Err` or a terminal
        // state): an `Err` here would over-halt the whole `orders_since` pass on
        // one benign unknown status, and a fabricated terminal risks a
        // fabricated fill or cancel.
        other => {
            log::warn!(
                "Alpaca REST order status: unrecognized status '{other}', possible Alpaca \
                 vocabulary drift -- passing through as non-terminal (lowercased)"
            );
            other.to_ascii_lowercase()
        }
    }
}

/// Neutral `Side` from an Alpaca `side` string. Loud-fail on any other value.
fn parse_side(side: &str, order_id: &str) -> Result<Side, BrokerageError> {
    match side {
        "buy" => Ok(Side::Buy),
        "sell" => Ok(Side::Sell),
        other => Err(BrokerageError::Provider(format!(
            "Alpaca order {order_id} has unrecognized side {other:?} (expected buy/sell)"
        ))),
    }
}

/// Normalize an Alpaca order object into the neutral `OrderSnapshot`.
/// `ref_id = Some(client_order_id)` VERBATIM -- for Alpaca the echoed
/// `client_order_id` (our deterministic coid) IS the reconcile Phase-A dedupe key,
/// the analog of RH's `ref_id`. `state` is `normalize_alpaca_status(order.status)`;
/// `cancelable` is derived from non-terminality (Alpaca carries no `cancel_url`).
fn snapshot_from_alpaca_order(
    order: &AlpacaOrder,
    executions: &Executions,
) -> Result<OrderSnapshot, BrokerageError> {
    if order.order_class.as_deref() == Some("mleg") {
        return snapshot_from_mleg_parent(order, executions);
    }
    let state = terminal_partial_state(order, normalize_alpaca_status(&order.status))?;
    let mut cancelable = !is_terminal(&state);
    let side = parse_side(&order.side, &order.id)?;
    let mut legs = build_equity_legs(order, side, executions)?;
    // A group's exits are the venue's children of this parent: each is a
    // named leg of it (execution id = the child's id), and the group still
    // rests while any child does.
    let parent_role = match order.order_class.as_deref() {
        Some("bracket" | "oto") => Some(LegRole::Entry),
        Some("oco") => Some(LegRole::Take),
        _ => None,
    };
    if parent_role.is_some() {
        for leg in &mut legs {
            leg.role = parent_role;
        }
        for child in order.legs.as_deref().unwrap_or_default() {
            let child_state = normalize_alpaca_status(&child.status);
            cancelable |= child_working(child);
            let role = match child.order_type.as_str() {
                "limit" => Some(LegRole::Take),
                "stop" | "stop_limit" => Some(LegRole::Stop),
                _ => None,
            };
            let price = child
                .stop_price
                .as_deref()
                .or(child.limit_price.as_deref())
                .map(|p| {
                    p.parse::<Decimal>().map_err(|e| {
                        BrokerageError::Provider(format!(
                            "Alpaca order {} price {p:?} is not a Decimal: {e}",
                            child.id
                        ))
                    })
                })
                .transpose()?;
            for leg in build_equity_legs(child, parse_side(&child.side, &child.id)?, executions)? {
                legs.push(LegState {
                    role,
                    order_id: Some(child.id.clone()),
                    state: Some(child_state.clone()),
                    price,
                    ..leg
                });
            }
        }
    }
    Ok(OrderSnapshot {
        order_id: order.id.clone(),
        native_id: Some(order.id.clone()),
        ref_id: Some(order.client_order_id.clone()),
        state,
        cancelable,
        legs,
        asked: asked_of(order, side)?,
        why: None,
    })
}

/// The parent over a fan-out's members, in tranche order, under the
/// composite's own `coid`.
fn fan_in(
    coid: &str,
    members: &[AlpacaOrder],
    executions: &Executions,
) -> Result<OrderSnapshot, BrokerageError> {
    let ids: Vec<String> = members.iter().map(|o| o.id.clone()).collect();
    let snaps = members
        .iter()
        .map(|o| snapshot_from_alpaca_order(o, executions))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(fan_out::fan_in(
        fan_out::parent_id(&ids),
        Some(coid.to_string()),
        snaps,
    ))
}

/// What the venue says was asked of it. `None` for a NOTIONAL order (`qty` is
/// null and the venue was asked for dollars, which `Asked` has no slot for).
/// A `qty`/`limit_price`/`stop_price` this adapter cannot read is a loud
/// `Provider` error, never a silent `None` -- same rule as `parse_filled_qty`.
fn asked_of(order: &AlpacaOrder, side: Side) -> Result<Option<Asked>, BrokerageError> {
    let Some(qty) = order.qty.as_deref() else {
        return Ok(None);
    };
    let decimal = |field: &str, raw: &str| -> Result<Decimal, BrokerageError> {
        raw.parse().map_err(|e| {
            BrokerageError::Provider(format!(
                "Alpaca order {} {field} {raw:?} is not a Decimal: {e}",
                order.id
            ))
        })
    };
    Ok(Some(Asked {
        symbol: order.symbol.clone(),
        side,
        qty: decimal("qty", qty)?,
        limit: order
            .limit_price
            .as_deref()
            .map(|p| decimal("limit_price", p))
            .transpose()?,
        stop: order
            .stop_price
            .as_deref()
            .map(|p| decimal("stop_price", p))
            .transpose()?,
        // The auction words (`opg`, `cls`) have no `Tif` spelling by design
        // (`intent.rs`'s Tif decision), so they read as `None` rather than as
        // some near neighbour.
        tif: match order.time_in_force.as_str() {
            "day" => Some(Tif::Day),
            "gtc" => Some(Tif::Gtc),
            "ioc" => Some(Tif::Ioc),
            "fok" => Some(Tif::Fok),
            _ => None,
        },
        group: Vec::new(),
        algo: None,
        volatility: None,
        effect: option_effect(order),
        legs: Vec::new(),
        net: None,
        fixed: None,
    }))
}

/// An option order's `position_intent` as open or close; an equity's or crypto's names none here.
fn option_effect(order: &AlpacaOrder) -> Option<PositionIntentEffect> {
    if order.asset_class != "us_option" {
        return None;
    }
    match order.position_intent.as_deref()? {
        "buy_to_open" | "sell_to_open" => Some(PositionIntentEffect::Open),
        "buy_to_close" | "sell_to_close" => Some(PositionIntentEffect::Close),
        _ => None,
    }
}

/// One snapshot per mleg PARENT. The parent's own `side`/`symbol` are `""` on the
/// wire and are never read -- which is also why its `asked` is `None`: it has no
/// instrument or direction to report; each child becomes one `LegState` keyed by its OCC
/// symbol -- the same key space `position_from_alpaca` uses. The parent's signed
/// `filled_avg_price` is a NET the neutral type has no slot for and is
/// deliberately not carried; the per-leg prices are the venue facts.
///
/// One snapshot per CHILD would put a venue-minted UUID in `ref_id` and break
/// reconcile Phase-A dedupe: a child carries no `client_order_id` this adapter
/// staked, so it would read as FOREIGN (see `orders_impl`).
fn snapshot_from_mleg_parent(
    order: &AlpacaOrder,
    executions: &Executions,
) -> Result<OrderSnapshot, BrokerageError> {
    // The parent carries `qty`/`filled_qty` in CONTRACTS of the combo, so the
    // partial-fill refusals apply unchanged.
    let state = terminal_partial_state(order, normalize_alpaca_status(&order.status))?;
    let cancelable = !is_terminal(&state);

    let children = order
        .legs
        .as_deref()
        .filter(|l| !l.is_empty())
        .ok_or_else(|| {
            BrokerageError::Provider(format!(
                "Alpaca mleg order {} carries no legs -- refusing to report a combo with no \
                 instruments",
                order.id
            ))
        })?;

    let mut legs = Vec::with_capacity(children.len());
    for child in children {
        if child.symbol.is_empty() {
            return Err(BrokerageError::Provider(format!(
                "Alpaca mleg order {} has a child {} with an empty symbol -- a leg with no \
                 instrument cannot be reconciled against a position",
                order.id, child.id
            )));
        }
        let side = parse_side(&child.side, &child.id)?;
        legs.extend(build_equity_legs(child, side, executions)?);
    }

    Ok(OrderSnapshot {
        order_id: order.id.clone(),
        native_id: Some(order.id.clone()),
        ref_id: Some(order.client_order_id.clone()),
        state,
        cancelable,
        legs,
        asked: None,
        why: None,
    })
}

/// The fills `order` reports that are the orders' it replaced, oldest first. Alpaca reports
/// a replacement of a partly filled order with the replaced order's fills as its own (paper,
/// 2026-11-25: the replacement of a 3-share buy after 2 filled read qty 3, filled_qty 2, a
/// filled_at before its own creation, and held no FILL activity). Each is reported under the
/// replaced order's id at its price, as that order's own read reports it, so the journal counts
/// it once whichever read it reaches first. `read` holds every replaced order in a chain that
/// carries fills. Crypto's executions are FILL activities and are not split here.
fn carried(
    order: &AlpacaOrder,
    read: &HashMap<String, AlpacaOrder>,
) -> Result<Vec<Execution>, BrokerageError> {
    let Some(id) = &order.replaces else {
        return Ok(Vec::new());
    };
    if order.asset_class == "crypto" || parse_filled_qty(order)? <= Decimal::ZERO {
        return Ok(Vec::new());
    }
    let replaced = &read[id];
    let mut out = carried(replaced, read)?;
    out.extend(own_execution(replaced, &out)?);
    let sum: Decimal = out.iter().map(|e| e.quantity).sum();
    if sum > parse_filled_qty(order)? {
        return Err(BrokerageError::Provider(format!(
            "Alpaca order {} reports filled_qty {}, under the {sum} of the orders it replaced",
            order.id, order.filled_qty
        )));
    }
    Ok(out)
}

/// `order`'s fills beyond `carried`, as one cumulative execution named for the order at their
/// average price; `None` when it has none of its own.
fn own_execution(
    order: &AlpacaOrder,
    carried: &[Execution],
) -> Result<Option<Execution>, BrokerageError> {
    let filled = parse_filled_qty(order)?;
    let own = filled - carried.iter().map(|e| e.quantity).sum::<Decimal>();
    if own <= Decimal::ZERO {
        return Ok(None);
    }
    let avg = order.filled_avg_price.as_deref().ok_or_else(|| {
        BrokerageError::Provider(format!(
            "Alpaca order {} reports filled_qty {filled} but no filled_avg_price -- \
             malformed fill frame (refusing to synthesize a zero-price execution)",
            order.id
        ))
    })?;
    let avg: Decimal = avg.parse().map_err(|e| {
        BrokerageError::Provider(format!(
            "Alpaca order {} filled_avg_price {avg:?} is not a Decimal: {e}",
            order.id
        ))
    })?;
    let paid = avg * filled
        - carried
            .iter()
            .map(|e| e.price * e.quantity)
            .sum::<Decimal>();
    // Prefer the fill instant; fall back to submitted_at, then created_at
    // (always present). Broker-opaque ISO string, passed through verbatim.
    let timestamp = order
        .filled_at
        .clone()
        .or_else(|| order.submitted_at.clone())
        .unwrap_or_else(|| order.created_at.clone());
    Ok(Some(Execution {
        price: (paid / own).normalize(),
        quantity: own,
        timestamp,
        execution_id: Some(order.id.clone()),
        fee: None,
        fee_in_kind: None,
        corrects: None,
    }))
}

/// `filled_qty` as a `Decimal`. Loud-fail rather than a `0` default: a
/// quantity this adapter cannot read is a quantity stadium must not journal.
fn parse_filled_qty(order: &AlpacaOrder) -> Result<Decimal, BrokerageError> {
    order.filled_qty.parse().map_err(|e| {
        BrokerageError::Provider(format!(
            "Alpaca order {} filled_qty {:?} is not a Decimal: {e}",
            order.id, order.filled_qty
        ))
    })
}

/// Refine a normalized rejection into [`TERMINAL_PARTIAL_STATE`] when the venue
/// finished with the order after executing only part of it, and REFUSE the two
/// row shapes that contradict themselves.
///
/// # Why a terminal can be partial
///
/// A closing cross can fill a `cls` MOC order in part and expire the remainder,
/// so Alpaca reports `status:"expired"` with `filled_qty` 20 of 25. It stays
/// `expired`: its execution rides on the snapshot, reconcile's fill loop
/// journals the executions of every terminal state, and the fold reads an
/// expiry over a fill as a terminal partial. A rejection cannot have executed,
/// so one over a fill says [`TERMINAL_PARTIAL_STATE`] instead.
///
/// # Why it lives inside `snapshot_from_alpaca_order`
///
/// Both read paths go through that one function -- `status_impl`
/// (`order_status`) and `orders_impl` (the refresh pass's `orders_since`).
/// Deriving the state in only one of them would make two writers racing
/// on the same order a DIFFERENT-state contradiction (a protocol-contradiction
/// halt) instead of the same-state dedupe collision the journal absorbs
/// silently. Unlike TradeStation, this adapter answers both questions
/// identically; there is no `SnapshotPurpose` split here and none is introduced.
///
/// # Prefer refusing to guessing
///
/// Two shapes are self-contradictory and are refused rather than interpreted --
/// the posture `taji_tradestation::orders::FillCompleteness::Contradiction`
/// takes for the analogous TradeStation shape:
///
/// - a non-`filled` terminal reporting `filled_qty >= qty` (the venue says it
///   cancelled/expired/rejected an order it also says filled completely);
/// - `"filled"` reporting `filled_qty < qty` (the venue says complete and
///   short in the same row).
///
/// A terminal with fills but no readable `qty` is refused for the same reason:
/// without the ordered quantity there is no way to tell a partial from a whole
/// fill, and guessing either way writes a venue fact nobody reported. A
/// notional order (`build_alpaca_order` sends `notional` in place of `qty`)
/// that ends cancelled or expired with fills is the exception: it is a
/// terminal partial.
///
/// `filled_qty == 0` terminals (tonight's DELL, BB, GH, MU, PANW) and every
/// non-terminal state, including Alpaca's raw still-working
/// `"partially_filled"`, pass through untouched.
fn terminal_partial_state(order: &AlpacaOrder, state: String) -> Result<String, BrokerageError> {
    let filled_qty = parse_filled_qty(order)?;
    let terminal_without_fills = matches!(state.as_str(), "canceled" | "expired" | "rejected");
    if !terminal_without_fills && state != "filled" {
        return Ok(state);
    }
    if filled_qty <= Decimal::ZERO {
        return Ok(state);
    }
    let Some(qty_str) = order.qty.as_deref() else {
        if state == "filled" {
            // A `filled` order with no `qty` is a notional order that completed;
            // there is no ordered share count to compare against and none is
            // needed -- `filled` already says "the venue is done and executed
            // everything it was asked to".
            return Ok(state);
        }
        if order.notional.is_some() {
            // A dollar-sized order ended before its dollars were spent: the
            // venue's own status word says the remainder will not execute.
            return Ok(partial_word(state));
        }
        return Err(BrokerageError::Provider(format!(
            "Alpaca order {} is terminal ({state}) with filled_qty {filled_qty} but carries no \
             qty -- refusing to guess whether the venue executed the whole order or part of it \
             (a terminal partial and a complete fill are DIFFERENT venue facts and the journal \
             records one of them)",
            order.id
        )));
    };
    let qty: Decimal = qty_str.parse().map_err(|e| {
        BrokerageError::Provider(format!(
            "Alpaca order {} is terminal ({state}) with filled_qty {filled_qty} but qty \
             {qty_str:?} is not a Decimal: {e} -- refusing to guess the ordered quantity",
            order.id
        ))
    })?;
    if state == "filled" {
        if filled_qty < qty {
            return Err(BrokerageError::Provider(format!(
                "Alpaca order {} reports status \"filled\" but filled_qty {filled_qty} < qty \
                 {qty} -- the row contradicts itself, and neither reading is safe to journal \
                 (\"filled\" would claim a position that does not exist, a terminal partial \
                 would overrule the venue's own status word)",
                order.id
            )));
        }
        return Ok(state);
    }
    if filled_qty >= qty {
        return Err(BrokerageError::Provider(format!(
            "Alpaca order {} reports terminal status {:?} but filled_qty {filled_qty} >= qty \
             {qty} -- a cancelled/expired/rejected order claiming a COMPLETE fill contradicts \
             itself, and journaling either reading would record a venue fact the venue did not \
             report",
            order.id, order.status
        )));
    }
    Ok(partial_word(state))
}

/// A terminal over part of the order, by its own word but a rejection's, which
/// cannot have executed.
fn partial_word(state: String) -> String {
    if state == "rejected" {
        TERMINAL_PARTIAL_STATE.to_string()
    } else {
        state
    }
}

/// Order id -> the venue's FILL activity rows for that order.
pub type Executions = HashMap<String, Vec<AlpacaFill>>;

/// A crypto order's executions, one per FILL row with `cum_qty <= filled_qty`.
/// The rows must sum to exactly `filled_qty`: activities lagging the order read
/// fail the read, and the next poll retries.
fn crypto_executions(
    order: &AlpacaOrder,
    filled_qty: Decimal,
    venue: &Executions,
) -> Result<Vec<Execution>, BrokerageError> {
    let decimal = |fill: &AlpacaFill, field: &str, raw: &str| -> Result<Decimal, BrokerageError> {
        raw.parse().map_err(|e| {
            BrokerageError::Provider(format!(
                "Alpaca order {} FILL {} {field} {raw:?} is not a Decimal: {e}",
                order.id, fill.id
            ))
        })
    };
    let mut rows = Vec::new();
    for fill in venue.get(&order.id).map(Vec::as_slice).unwrap_or_default() {
        let cum = decimal(fill, "cum_qty", &fill.cum_qty)?;
        if cum <= filled_qty {
            rows.push((cum, fill));
        }
    }
    rows.sort_by_key(|(cum, _)| *cum);
    let mut sum = Decimal::ZERO;
    let mut out = Vec::with_capacity(rows.len());
    for (_, fill) in rows {
        let quantity = decimal(fill, "qty", &fill.qty)?;
        sum += quantity;
        out.push(Execution {
            price: decimal(fill, "price", &fill.price)?,
            quantity,
            timestamp: fill.transaction_time.clone(),
            execution_id: Some(fill.id.clone()),
            fee: None,
            fee_in_kind: None,
            corrects: None,
        });
    }
    if sum != filled_qty {
        return Err(BrokerageError::Provider(format!(
            "Alpaca order {}: FILL activities cover {sum} of filled_qty {filled_qty}",
            order.id
        )));
    }
    Ok(out)
}

/// Build the single equity leg. `instrument_id = symbol` (the SAME key space as
/// `position_from_alpaca`, so reconcile Phase D/E compares leg-vs-position
/// like-for-like). On ANY fill (`filled_qty > 0`, whatever the status)
/// synthesizes ONE aggregate execution (`price = filled_avg_price`,
/// `quantity = filled_qty`, `execution_id = order.id`) -- the REST order
/// object carries no per-execution id, only the order-level cumulative
/// `filled_qty`/`filled_avg_price`, so for equities and options the aggregate
/// is the finest shape it reports. Two reads of one order
/// therefore carry the SAME id and a GROWING quantity; stadium journals each
/// growth as it reads it, working or terminal
/// (`stadium::halt::cumulative_increments`), so the cumulative shape costs no
/// fill. Crypto nets per execution at the venue (each execution's net
/// truncated on its own), so a crypto order's executions are the venue's own
/// FILL rows from `venue` ([`crypto_executions`]).
/// Loud-fails on `filled_qty > 0` with no `filled_avg_price` rather than
/// synthesizing a zero-price execution.
///
/// It synthesizes the execution for a partially-filled `expired` MOC order too:
/// an auction is not all-or-nothing at the cross. The aggregate stands on the
/// wire shape alone.
///
/// Per order OBJECT, not per top-level order: `snapshot_from_mleg_parent` reuses
/// it on each mleg CHILD, which is an order object carrying its own
/// symbol/filled_qty/filled_avg_price. The name stays `build_equity_legs`.
fn build_equity_legs(
    order: &AlpacaOrder,
    side: Side,
    venue: &Executions,
) -> Result<Vec<LegState>, BrokerageError> {
    let filled_qty = parse_filled_qty(order)?;

    let executions = if filled_qty <= Decimal::ZERO {
        Vec::new()
    } else if order.asset_class == "crypto" {
        crypto_executions(order, filled_qty, venue)?
    } else {
        let mut executions = order.carried.clone();
        executions.extend(own_execution(order, &order.carried)?);
        executions
    };

    Ok(vec![LegState {
        instrument_id: order.symbol.clone(),
        side,
        executions,
        role: None,
        order_id: None,
        state: None,
        tranche: None,
        price: None,
        // `filled_qty`, "Filled quantity", every class (docs.alpaca.markets/reference/getallorders-1, fetched 2026-12-01).
        filled: Some(filled_qty),
        limit: None,
    }])
}

/// Map an Alpaca position into the neutral signed `InstrumentPosition`.
/// `instrument_id = symbol`; the sign is derived from the `side` field
/// (`long` -> +, `short` -> -) applied to `|qty|`, robust regardless of whether
/// Alpaca signs the `qty` string itself. Verified 2026-09-03 against
/// the paper account: `qty` arrives already
/// SIGNED (`"-1"` alongside `side:"short"`), and the `abs()`-then-sign derivation
/// is correct for both `us_equity` and `us_option` rows.
fn position_from_alpaca(p: &AlpacaPosition) -> Result<InstrumentPosition, BrokerageError> {
    let magnitude: Decimal = p
        .qty
        .parse::<Decimal>()
        .map_err(|e| {
            BrokerageError::Provider(format!(
                "Alpaca position {} qty {:?} is not a Decimal: {e}",
                p.symbol, p.qty
            ))
        })?
        .abs();
    let side_quantity = match p.side.as_str() {
        "long" => magnitude,
        "short" => -magnitude,
        other => {
            return Err(BrokerageError::Provider(format!(
                "Alpaca position {} has unrecognized side {other:?} (expected long/short)",
                p.symbol
            )));
        }
    };
    let price = |field: &str, text: &str| {
        text.parse::<Decimal>().map_err(|e| {
            BrokerageError::Provider(format!(
                "Alpaca position {} {field} {text:?} is not a Decimal: {e}",
                p.symbol
            ))
        })
    };
    Ok(InstrumentPosition {
        instrument_id: if p.asset_class == "crypto" {
            crypto_pair(&p.symbol)
        } else {
            p.symbol.clone()
        },
        side_quantity,
        avg_entry_price: Some(price("avg_entry_price", &p.avg_entry_price)?),
        current_price: p
            .current_price
            .as_deref()
            .map(|t| price("current_price", t))
            .transpose()?,
    })
}

/// A crypto position's symbol (`BTCUSD`) in the pair spelling its orders and
/// fills carry (`BTC/USD`): the quote is the longest of Alpaca's quote
/// currencies the symbol ends with. One it does not end with passes through.
fn crypto_pair(symbol: &str) -> String {
    ["USDT", "USDC", "USD", "BTC"]
        .iter()
        .find_map(|quote| {
            symbol
                .strip_suffix(quote)
                .filter(|base| !base.is_empty())
                .map(|base| format!("{base}/{quote}"))
        })
        .unwrap_or_else(|| symbol.to_string())
}

/// Map a classified `POST /v2/orders` failure into a `BrokerageError`. THE money-
/// path decision: a `DefinitiveReject` is the ONLY variant safe to surface as a
/// local terminal reject (`OrderRejected`) -- nothing is live at the venue. A
/// `Duplicate` (the venue holds an order under our deterministic coid; a single order's
/// is looked up first, `adopt`) and an `Ambiguous` outcome (the order MAY be live)
/// must NOT become a local reject: emitting `OrderRejected` there desyncs local
/// state from venue truth (http::SubmitError doc). Both are surfaced as non-reject
/// errors so the caller RETAINS the order for reconciliation: stadium reconcile
/// Phase A re-adopts the retained order by matching the venue order's echoed
/// `client_order_id` (= this adapter's `OrderSnapshot.ref_id`) against
/// `ExecutionOps::expected_ref`, which for this adapter is the SAME deterministic
/// coid (`coid_of`) -- so a `Duplicate`-retained / crash-mid-POST order is
/// adoptable by construction. `Duplicate` and `Ambiguous` ->
/// `AckedUnconfirmed`, `NotSent` -> `NotSent` (the
/// connection failed before the POST was written), `NotAdmitted` ->
/// `RateLimited` (the key's budget refused it unsent).
fn map_submit_error(err: SubmitError, coid: &str) -> BrokerageError {
    match err {
        SubmitError::DefinitiveReject { body, .. } => {
            BrokerageError::OrderRejected(super::http::venue_words(&body))
        }
        SubmitError::Duplicate { body } => BrokerageError::AckedUnconfirmed(format!(
            "Alpaca duplicate client_order_id {coid}: venue holds an order under it, retained for \
             reconciliation (NOT rejected): {body}"
        )),
        SubmitError::Ambiguous { detail } => BrokerageError::AckedUnconfirmed(format!(
            "Alpaca POST /v2/orders ambiguous outcome for {coid} (order may be live -- retain for \
             reconciliation, do NOT reject): {detail}"
        )),
        SubmitError::NotSent { detail } => {
            BrokerageError::NotSent(format!("Alpaca POST /v2/orders for {coid}: {detail}"))
        }
        SubmitError::NotAdmitted { held } => held.into(),
    }
}

/// The order's business creation instant for the `since` window: `submitted_at`
/// when present (the submission instant), else `created_at` (always present).
/// Loud-fail on an unparseable timestamp rather than silently dropping the order.
pub(super) fn order_created_at(order: &AlpacaOrder) -> Result<jiff::Timestamp, BrokerageError> {
    let raw = order.submitted_at.as_deref().unwrap_or(&order.created_at);
    raw.parse::<jiff::Timestamp>().map_err(|e| {
        BrokerageError::Provider(format!(
            "Alpaca order {} has unparseable timestamp {raw:?}: {e}",
            order.id
        ))
    })
}

/// What this venue trades, per asset class. Free-standing so the coverage map
/// can read it without a credential, the way [`alpaca_protection`] is read.
pub fn alpaca_capabilities() -> CapabilityMatrix {
    CapabilityMatrix {
        equity: AssetCapability {
            trade: true,
            data: true,
            multi_leg: false,
            index_underlyings: false,
            orders: super::orders::equity_orders(),
        },
        // All three `true`s measured 2026-09-03: a 4-leg SPXW (index
        // underlying) combo was placed and filled through this adapter's
        // wire shape. `data`: the hub reads option bars, trades, quotes and
        // chains off this key (`source.rs` `READS`).
        option: AssetCapability {
            trade: true,
            data: true,
            multi_leg: true,
            index_underlyings: true,
            // `build_plain_order`'s single-leg shapes: limit, stop and
            // stop_limit day/gtc queued `accepted` on paper 2026-09-23 22:05 ET
            // (`plugins/alpaca/README.md`), market as `CreateOrderRequest` spells
            // it; the mleg path is `multi_leg`. A sell to open is Level 1's
            // covered call or cash-secured put
            // (docs.alpaca.markets/docs/options-trading-overview).
            orders: OrderCoverage {
                kinds: vec![
                    OrderWord::Market,
                    OrderWord::Limit,
                    OrderWord::Stop,
                    OrderWord::StopLimit,
                ],
                tifs: vec![TifWord::Day, TifWord::Gtc],
                sessions: SessionSet::regular_only(),
                short: Tri::Yes,
                ..OrderCoverage::default()
            },
        },
        // Measured 2026-09-23 00:40 ET on paper (`plugins/alpaca/README.md`
        // `## Order handling`): market gtc/ioc, limit gtc/ioc, stop_limit gtc,
        // notional market, fractional qty. Crypto has no session: 24/7 per
        // docs.alpaca.markets/docs/crypto-trading, measured overnight.
        crypto: AssetCapability {
            trade: true,
            data: true,
            multi_leg: false,
            index_underlyings: false,
            orders: OrderCoverage {
                kinds: vec![OrderWord::Market, OrderWord::Limit, OrderWord::StopLimit],
                tifs: vec![TifWord::Gtc, TifWord::Ioc],
                sessions: SessionSet::all(),
                notional: true,
                fractional: true,
                // "Cryptocurrencies can not be sold short" (…/crypto-trading).
                short: Tri::No,
                ..OrderCoverage::default()
            },
        },
        ..CapabilityMatrix::default()
    }
}

/// The venue's protection axis (declared, never
/// probed); the measured rows are `plugins/alpaca/README.md`.
///
/// - **equity** -- `BracketNative` at depth 1 with venue-side OCO, MEASURED
///   2026-09-01 (the venue read a parent back as `order_class: "bracket"` with
///   exactly two legs, and a parent cancel drove both legs to `canceled`). The
///   standalone cell is `Scoped` regular-only: a stop RESTS around the clock
///   (measured the same run at ~00:14 ET) but cannot be marked
///   extended-hours-eligible -- `extended_hours` only works with type `limit`
///   -- so it cannot EXECUTE off-hours. The session scope rests on vendor
///   text.
/// - **option** -- single-leg only; the venue holds no native option bracket.
/// - Futures and crypto are not declared here, so they read `Unverified`:
///   declaring nothing must never read as `No` (invariant 8).
///
/// A venue fact, not an adapter fact -- this adapter routes equities and
/// multi-leg options, and the option cell states what the VENUE would hold.
pub fn alpaca_protection() -> ProtectionMatrix {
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
            duplicate_protective_ok: Tri::No,
        },
        option: ProtectionCapability {
            native_bracket: NativeBracket::None,
            bracket_depth: None,
            oco: false,
            resting_protective: RestingProtective::Scoped(ProtectiveScope {
                direction: DirectionScope::Any,
                structure: StructureScope::SingleLegOnly,
                sessions: SessionSet::regular_only(),
                entry_window: None,
            }),
            duplicate_protective_ok: Tri::Unverified,
        },
        ..ProtectionMatrix::default()
    }
}

// ---- ExecutionOps: the neutral surface stadium consumes (thin dispatch) ----

impl ExecutionOps for AlpacaEquityBroker {
    fn broker_id(&self) -> &'static str {
        BROKER_ID
    }

    fn capabilities(&self) -> CapabilityMatrix {
        alpaca_capabilities()
    }

    fn protection(&self) -> ProtectionMatrix {
        alpaca_protection()
    }

    /// This adapter stakes its coid (`coid_of`) as the
    /// Alpaca `client_order_id`, and Alpaca echoes it back verbatim as the
    /// `OrderSnapshot.ref_id` (`snapshot_from_alpaca_order`). So `expected_ref`
    /// IS `coid_of` -- the same function the wire uses -- and prediction == echo
    /// by construction. An intent with no derivable coid (a `Future`
    /// `OrderKind`) stakes no ref -> `None` (guards
    /// skip, Phase A cannot adopt).
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        coid_of(intent).ok()
    }

    /// `orders_since` lists `status=all`, paged to `since` or refused short, each row
    /// carrying its `client_order_id` (`GET /v2/orders`, docs.alpaca.markets, 2026-11-24).
    fn lists_every_placed_ref(&self) -> bool {
        true
    }

    /// A PATCH stakes `taji-r-<replaced id>` (`replace_client_order_id`).
    fn replaced_order_of(&self, ref_id: &str) -> Option<String> {
        ref_id.strip_prefix("taji-r-").map(str::to_string)
    }

    fn place_order(
        &self,
        _token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        // `_token`: Alpaca rides the client's static auth headers, not a per-call
        // token. Copy the borrowed intent to owned data before Box::pin.
        let intent = intent.clone();
        Box::pin(async move {
            self.within_call("place_order", self.place_impl(&intent))
                .await
        })
    }

    fn order_status(
        &self,
        _token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        let order_id = order_id.to_string();
        Box::pin(async move { self.status_impl(&order_id).await })
    }

    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        // `_account`: Alpaca REST endpoints are scoped by the API key, not a path
        // account id (self.account_id() is advisory context, not a query key).
        Box::pin(async move { self.orders_impl(since).await })
    }

    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        Box::pin(async move { self.positions_impl().await })
    }

    fn cancel_order(
        &self,
        _token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let order_id = order_id.to_string();
        Box::pin(async move {
            self.within_call("cancel_order", self.cancel_impl(&order_id))
                .await
        })
    }

    /// Equity `Yes`, option `No`, future and crypto `Unverified`. Declare only
    /// what is established: `PATCH /v2/orders/{id}` is documented and the
    /// paper drill is its measurement.
    ///
    /// Option is `No` -- a true statement about THIS ADAPTER's routing, not a
    /// claim about the venue. The venue DOES support it: measured 2026-09-03 on
    /// paper, three `PATCH`es against a ROUTED mleg parent each
    /// returned HTTP 200 and left it `status: "replaced"`. `No` because this adapter builds NO mleg replace path;
    /// `Yes` would route a co-tenant amend to `AmendRoute::Native` and into a
    /// path that does not exist. The same measurement is a reason not to build
    /// one casually: Alpaca minted a NEW `order_id` AND a new `client_order_id`
    /// on every replace, so coid-keyed ownership under shared-account
    /// co-tenancy would lose the order. The ladder's practical path stays
    /// cancel-then-recreate, which needs a NEW `client_order_id` per rung --
    /// exactly what a new intent (`taji-{intent_id}`) gives through
    /// `cancel_order` + `place_order`. Saying `No` lets a caller route without
    /// probing; `Unverified` would leave it unable to. Future is not routed and
    /// no crypto replace is measured, and an undeclared class must never read as
    /// a silent `No`.
    fn supports_replace(&self, class: InstrumentClass) -> Tri {
        match class {
            InstrumentClass::Equity => Tri::Yes,
            InstrumentClass::Option => Tri::No,
            InstrumentClass::Future | InstrumentClass::Crypto | InstrumentClass::FutureOption => {
                Tri::Unverified
            }
            InstrumentClass::Index | InstrumentClass::Forex => Tri::No,
        }
    }

    fn replace_order(
        &self,
        _token: &str,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ReplaceAck, BrokerageError>> + Send + '_>> {
        let (order_id, req) = (order_id.to_string(), req.clone());
        Box::pin(async move {
            self.within_call("replace_order", self.replace_impl(&order_id, &req))
                .await
        })
    }

    fn exercise(
        &self,
        _token: &str,
        req: &ExerciseRequest,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let req = req.clone();
        Box::pin(async move { self.exercise_impl(&req).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};

    use taji_plugin::vendor::brokerage::intent::{
        Exec, Instrument, NetPrice, OcaMode, OptionRight, PositionIntentEffect, Tif, Tranche,
    };
    use taji_plugin::vendor::brokerage::{EquitySession, Fee, OrderSource, VenueReads};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use uuid::Uuid;

    use super::super::http::AlpacaHttpClient;
    use crate::ratelimit::{RateLimits, Scope};

    /// A MOO (`opg`) order response in `paper-api.alpaca.markets`'s shape, values
    /// generated (the frame `super::super::models`'s
    /// `alpaca_order_deserializes_real_opg_response` pins; re-inlined here as the
    /// `AlpacaOrder` for the mapping tests -- status `accepted`, unfilled).
    const OPG_FIXTURE: &str = r#"{"id":"00000000-0000-0000-0000-000000000293","client_order_id":"00000000-0000-0000-0000-000000000324","created_at":"2026-06-30T01:15:00.00000000Z","updated_at":"2026-06-30T01:15:00.00100000Z","submitted_at":"2026-06-30T01:15:00.00000000Z","filled_at":null,"expired_at":null,"canceled_at":null,"failed_at":null,"replaced_at":null,"replaced_by":null,"replaces":null,"asset_id":"00000000-0000-0000-0000-000000000301","symbol":"AAPL","asset_class":"us_equity","notional":null,"qty":"1","filled_qty":"0","filled_avg_price":null,"order_class":"","order_type":"market","type":"market","side":"buy","position_intent":"buy_to_open","time_in_force":"opg","limit_price":null,"stop_price":null,"status":"accepted","extended_hours":false,"legs":null,"trail_percent":null,"trail_price":null,"hwm":null,"subtag":null,"source":null,"expires_at":"2026-06-30T20:00:00Z"}"#;

    /// A paper order's shape with generated ids, times and prices: a `cls` MOC buy expired with `filled_qty` 30 of 40.
    const EXPIRED_PARTIAL_NTAP: &str = r#"{"id":"00000000-0000-0000-0000-000000000196","client_order_id":"taji-00000008-0000-4000-8000-000000000008","created_at":"2026-06-04T19:41:10.000000Z","updated_at":"2026-06-04T20:03:00.000000Z","submitted_at":"2026-06-04T19:41:10.000000Z","filled_at":"2026-06-04T19:59:50.000000Z","expired_at":"2026-06-04T20:03:00.000000Z","canceled_at":null,"failed_at":null,"replaced_at":null,"replaced_by":null,"replaces":null,"asset_id":"00000000-0000-0000-0000-000000000355","symbol":"NTAP","asset_class":"us_equity","notional":null,"qty":"40","filled_qty":"30","filled_avg_price":"100.25","order_class":"","order_type":"market","type":"market","side":"buy","position_intent":"buy_to_open","time_in_force":"cls","limit_price":null,"stop_price":null,"status":"expired","extended_hours":false,"legs":null,"trail_percent":null,"trail_price":null,"hwm":null,"subtag":null,"source":"access_key","expires_at":"2026-06-04T20:00:00Z"}"#;

    /// A paper order's shape with generated ids, times and prices: a `cls` MOC buy the cross filled whole, 12 of 12.
    const FILLED_COMPLETE_ILMN: &str = r#"{"id":"00000000-0000-0000-0000-000000000381","client_order_id":"taji-00000007-0000-4000-8000-000000000007","created_at":"2026-06-04T19:41:10.000000Z","updated_at":"2026-06-04T19:59:50.000000Z","submitted_at":"2026-06-04T19:41:10.000000Z","filled_at":"2026-06-04T19:59:50.000000Z","expired_at":null,"canceled_at":null,"failed_at":null,"replaced_at":null,"replaced_by":null,"replaces":null,"asset_id":"00000000-0000-0000-0000-000000000192","symbol":"ILMN","asset_class":"us_equity","notional":null,"qty":"12","filled_qty":"12","filled_avg_price":"120.50","order_class":"","order_type":"market","type":"market","side":"buy","position_intent":"buy_to_open","time_in_force":"cls","limit_price":null,"stop_price":null,"status":"filled","extended_hours":false,"legs":null,"trail_percent":null,"trail_price":null,"hwm":null,"subtag":null,"source":"access_key","expires_at":"2026-06-04T20:00:00Z"}"#;

    /// A paper order's shape with generated ids, times and prices: a `cls` MOC buy expired with nothing filled, so an
    /// ordinary expiry is never read as a partial.
    const EXPIRED_ZEROFILL_DELL: &str = r#"{"id":"00000000-0000-0000-0000-000000000332","client_order_id":"taji-00000006-0000-4000-8000-000000000006","created_at":"2026-06-04T19:41:11.000000Z","updated_at":"2026-06-04T20:03:00.000000Z","submitted_at":"2026-06-04T19:41:11.000000Z","filled_at":null,"expired_at":"2026-06-04T20:03:00.000000Z","canceled_at":null,"failed_at":null,"replaced_at":null,"replaced_by":null,"replaces":null,"asset_id":"00000000-0000-0000-0000-000000000253","symbol":"DELL","asset_class":"us_equity","notional":null,"qty":"9","filled_qty":"0","filled_avg_price":null,"order_class":"","order_type":"market","type":"market","side":"buy","position_intent":"buy_to_open","time_in_force":"cls","limit_price":null,"stop_price":null,"status":"expired","extended_hours":false,"legs":null,"trail_percent":null,"trail_price":null,"hwm":null,"subtag":null,"source":"access_key","expires_at":"2026-06-04T20:00:00Z"}"#;

    // ---------------- scripted localhost HTTP mock (fault injection) ----------------

    /// One scripted reply. Served one-per-connection (each carries
    /// `connection: close`, so reqwest opens a fresh connection per request and the
    /// accept loop handles each in FIFO order; when the queue has one element left
    /// it repeats -- the "always fault" case).
    #[derive(Clone)]
    enum Reply {
        Json {
            status: u16,
            body: String,
        },
        /// Accept + read the request, then drop the socket with no reply
        /// (connection reset mid-exchange).
        Drop,
        /// Accept + read the request, then hold the socket open and silent.
        Hang,
    }

    fn json(status: u16, body: &str) -> Reply {
        Reply::Json {
            status,
            body: body.to_string(),
        }
    }

    /// A scripted mock server. Captures each request's body (for POST coid
    /// assertions).
    struct MockServer {
        addr: SocketAddr,
        requests: Arc<Mutex<Vec<String>>>,
        /// The request LINE of each request served (`"PATCH /v2/orders/x HTTP/1.1"`),
        /// so a test can assert the METHOD and the URL and not only the body --
        /// the half of a PATCH's shape a body cannot carry.
        lines: Arc<Mutex<Vec<String>>>,
    }

    fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    /// Read a full HTTP request off the socket: headers, then `Content-Length`
    /// body bytes. Returns `(request line, body)`; the body is empty for
    /// GET/DELETE.
    async fn read_request(stream: &mut TcpStream) -> (String, String) {
        let mut data = Vec::new();
        let mut tmp = [0u8; 4096];
        let head_end = loop {
            let n = stream.read(&mut tmp).await.unwrap_or(0);
            if n == 0 {
                return (String::new(), String::new());
            }
            data.extend_from_slice(&tmp[..n]);
            if let Some(pos) = find_sub(&data, b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let raw_head = String::from_utf8_lossy(&data[..head_end]).to_string();
        let line = raw_head.lines().next().unwrap_or_default().to_string();
        let head = raw_head.to_ascii_lowercase();
        let want: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        while data.len() < head_end + want {
            let n = stream.read(&mut tmp).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            data.extend_from_slice(&tmp[..n]);
        }
        let end = (head_end + want).min(data.len());
        (
            line,
            String::from_utf8_lossy(&data[head_end..end]).to_string(),
        )
    }

    impl MockServer {
        async fn start(replies: Vec<Reply>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let lines = Arc::new(Mutex::new(Vec::new()));
            let reqs = requests.clone();
            let lns = lines.clone();
            let queue = Arc::new(Mutex::new(VecDeque::from(replies)));
            tokio::spawn(async move {
                loop {
                    let mut stream = match listener.accept().await {
                        Ok((s, _)) => s,
                        Err(_) => break,
                    };
                    let (line, body) = read_request(&mut stream).await;
                    reqs.lock().unwrap().push(body);
                    lns.lock().unwrap().push(line);
                    let reply = {
                        let mut q = queue.lock().unwrap();
                        if q.len() > 1 {
                            q.pop_front().unwrap()
                        } else {
                            q.front().cloned().unwrap()
                        }
                    };
                    match reply {
                        Reply::Drop => drop(stream),
                        Reply::Hang => {
                            tokio::spawn(async move {
                                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                                drop(stream);
                            });
                        }
                        Reply::Json { status, body } => {
                            let resp = format!(
                                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes()).await;
                            let _ = stream.flush().await;
                        }
                    }
                }
            });
            MockServer {
                addr,
                requests,
                lines,
            }
        }

        fn broker(&self) -> AlpacaEquityBroker {
            self.broker_on(Arc::new(RateLimits::new()))
        }

        fn broker_on(&self, limits: Arc<RateLimits>) -> AlpacaEquityBroker {
            let http = AlpacaHttpClient::new(
                format!("http://{}", self.addr),
                crate::test_login(),
                30,
                limits,
            )
            .unwrap();
            AlpacaEquityBroker::new(http, "acct-test")
        }

        fn request_bodies(&self) -> Vec<String> {
            self.requests.lock().unwrap().clone()
        }

        fn request_lines(&self) -> Vec<String> {
            self.lines.lock().unwrap().clone()
        }
    }

    /// A broker whose base_url points at a port nothing can bind. Every request gets connection-refused
    /// (`e.is_connect()`), driving the http.rs network-error retry arm.
    async fn broker_on_closed_port() -> AlpacaEquityBroker {
        let http = AlpacaHttpClient::new(
            taji_brokerage::egress::harness::REFUSED.to_string(),
            crate::test_login(),
            30,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        AlpacaEquityBroker::new(http, "acct-test")
    }

    /// A bracket PARENT read back with `nested=true`: an unfilled limit entry
    /// with the venue's two minted children under `legs`. Field-for-field the
    /// shape [`AlpacaOrder`] declares; ids are synthetic, the structure is not.
    const BRACKET_NESTED_FIXTURE: &str = r#"{"id":"parent-1","client_order_id":"taji-9d1f","created_at":"2026-09-01T14:00:00Z","submitted_at":"2026-09-01T14:00:00Z","filled_at":null,"expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"1","filled_qty":"0","filled_avg_price":null,"side":"buy","type":"limit","order_type":"limit","time_in_force":"day","status":"new","limit_price":"100","stop_price":null,"order_class":"bracket","legs":[{"id":"child-tp","client_order_id":"","created_at":"2026-09-01T14:00:00Z","submitted_at":null,"filled_at":null,"expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"1","filled_qty":"0","filled_avg_price":null,"side":"sell","type":"limit","order_type":"limit","time_in_force":"day","status":"held","limit_price":"200","stop_price":null,"order_class":"bracket","legs":null},{"id":"child-stop","client_order_id":"","created_at":"2026-09-01T14:00:00Z","submitted_at":null,"filled_at":null,"expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"1","filled_qty":"0","filled_avg_price":null,"side":"sell","type":"stop","order_type":"stop","time_in_force":"day","status":"held","limit_price":null,"stop_price":"90","legs":null}]}"#;

    /// The same parent with NO children -- a simple order somebody asked for a
    /// leg of.
    const SIMPLE_NO_LEGS_FIXTURE: &str = r#"{"id":"parent-1","client_order_id":"taji-9d1f","created_at":"2026-09-01T14:00:00Z","submitted_at":"2026-09-01T14:00:00Z","filled_at":null,"expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"1","filled_qty":"0","filled_avg_price":null,"side":"buy","type":"limit","order_type":"limit","time_in_force":"day","status":"new","limit_price":"100","stop_price":null,"order_class":"","legs":null}"#;

    /// A replacement, as `PATCH /v2/orders/{id}` answers: a NEW id, a
    /// VENUE-minted `client_order_id` (this adapter sends none), `replaces`
    /// naming the retired order.
    /// An OCO over held shares: the parent IS the take-profit limit, the stop its one child.
    const OCO_NESTED_FIXTURE: &str = r#"{"id":"parent-1","client_order_id":"taji-9d1f","created_at":"2026-09-01T14:00:00Z","submitted_at":"2026-09-01T14:00:00Z","filled_at":null,"expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"1","filled_qty":"0","filled_avg_price":null,"side":"sell","type":"limit","order_type":"limit","time_in_force":"gtc","status":"new","limit_price":"200","stop_price":null,"order_class":"oco","legs":[{"id":"child-stop","client_order_id":"","created_at":"2026-09-01T14:00:00Z","submitted_at":null,"filled_at":null,"expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"1","filled_qty":"0","filled_avg_price":null,"side":"sell","type":"stop","order_type":"stop","time_in_force":"gtc","status":"held","limit_price":null,"stop_price":"90","order_class":"oco","legs":null}]}"#;

    const REPLACEMENT_FIXTURE: &str = r#"{"id":"child-stop-2","client_order_id":"e79a3f00-venue-minted","created_at":"2026-09-01T14:05:00Z","submitted_at":"2026-09-01T14:05:00Z","filled_at":null,"expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"1","filled_qty":"0","filled_avg_price":null,"side":"sell","type":"stop","order_type":"stop","time_in_force":"day","status":"new","limit_price":null,"stop_price":"95","order_class":"bracket","replaces":"child-stop","legs":null}"#;

    /// The same group after its entry filled 10 and the take-profit child took
    /// 5, the stop child still `new`: the shape `nested=true` reads it in.
    const BRACKET_CHILD_FILLED_FIXTURE: &str = r#"{"id":"parent-1","client_order_id":"taji-9d1f","created_at":"2026-09-01T14:00:00Z","submitted_at":"2026-09-01T14:00:00Z","filled_at":"2026-09-01T14:01:00Z","expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"10","filled_qty":"10","filled_avg_price":"100","side":"buy","type":"limit","order_type":"limit","time_in_force":"day","status":"filled","limit_price":"100","stop_price":null,"order_class":"bracket","legs":[{"id":"child-tp","client_order_id":"","created_at":"2026-09-01T14:00:00Z","submitted_at":"2026-09-01T14:01:00Z","filled_at":"2026-09-01T14:30:00Z","expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"10","filled_qty":"5","filled_avg_price":"200","side":"sell","type":"limit","order_type":"limit","time_in_force":"day","status":"partially_filled","limit_price":"200","stop_price":null,"order_class":"bracket","legs":null},{"id":"child-stop","client_order_id":"","created_at":"2026-09-01T14:00:00Z","submitted_at":"2026-09-01T14:01:00Z","filled_at":null,"expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"10","filled_qty":"0","filled_avg_price":null,"side":"sell","type":"stop","order_type":"stop","time_in_force":"day","status":"new","limit_price":null,"stop_price":"90","legs":null}]}"#;

    /// The same group after its stop child filled 10 and the take-profit
    /// child was canceled with it.
    const BRACKET_STOP_FILLED_FIXTURE: &str = r#"{"id":"parent-1","client_order_id":"taji-9d1f","created_at":"2026-09-01T14:00:00Z","submitted_at":"2026-09-01T14:00:00Z","filled_at":"2026-09-01T14:01:00Z","expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"10","filled_qty":"10","filled_avg_price":"100","side":"buy","type":"limit","order_type":"limit","time_in_force":"day","status":"filled","limit_price":"100","stop_price":null,"order_class":"bracket","legs":[{"id":"child-tp","client_order_id":"","created_at":"2026-09-01T14:00:00Z","submitted_at":"2026-09-01T14:01:00Z","filled_at":null,"expired_at":null,"canceled_at":"2026-09-01T14:30:00Z","failed_at":null,"symbol":"AAPL","qty":"10","filled_qty":"0","filled_avg_price":null,"side":"sell","type":"limit","order_type":"limit","time_in_force":"day","status":"canceled","limit_price":"200","stop_price":null,"order_class":"bracket","legs":null},{"id":"child-stop","client_order_id":"","created_at":"2026-09-01T14:00:00Z","submitted_at":"2026-09-01T14:01:00Z","filled_at":"2026-09-01T14:30:00Z","expired_at":null,"canceled_at":null,"failed_at":null,"symbol":"AAPL","qty":"10","filled_qty":"10","filled_avg_price":"89.5","side":"sell","type":"stop","order_type":"stop","time_in_force":"day","status":"filled","limit_price":null,"stop_price":"90","legs":null}]}"#;

    // ---------------- offline unit tests (pure helpers) ----------------

    fn snap(order: &AlpacaOrder) -> Result<OrderSnapshot, BrokerageError> {
        snapshot_from_alpaca_order(order, &Executions::new())
    }

    /// A listed option order's `position_intent` reads as its asked effect; the same
    /// word on an equity order, and an unknown word on an option, read as none.
    #[test]
    fn a_listed_option_orders_position_intent_is_its_asked_effect() {
        let effect = |class: &str, intent: &str| {
            let fixture = OPG_FIXTURE
                .replace(
                    r#""asset_class":"us_equity""#,
                    &format!(r#""asset_class":"{class}""#),
                )
                .replace(
                    r#""position_intent":"buy_to_open""#,
                    &format!(r#""position_intent":"{intent}""#),
                );
            let order: AlpacaOrder = serde_json::from_str(&fixture).unwrap();
            snap(&order).unwrap().asked.unwrap().effect
        };
        assert_eq!(
            effect("us_option", "buy_to_open"),
            Some(PositionIntentEffect::Open)
        );
        assert_eq!(
            effect("us_option", "sell_to_open"),
            Some(PositionIntentEffect::Open)
        );
        assert_eq!(
            effect("us_option", "buy_to_close"),
            Some(PositionIntentEffect::Close)
        );
        assert_eq!(
            effect("us_option", "sell_to_close"),
            Some(PositionIntentEffect::Close)
        );
        assert_eq!(effect("us_option", "other"), None);
        assert_eq!(effect("us_equity", "buy_to_open"), None);
    }

    /// Every member of a bracket is a named leg of its parent: the entry, the
    /// canceled take with no executions, and the filled stop with its own.
    #[test]
    fn a_brackets_parent_names_its_entry_take_and_stop() {
        let order: AlpacaOrder = serde_json::from_str(BRACKET_STOP_FILLED_FIXTURE).unwrap();
        let snap = snap(&order).unwrap();
        assert!(!snap.cancelable);
        let [entry, take, stop] = snap.legs.as_slice() else {
            panic!("the entry and both children: {:?}", snap.legs)
        };
        assert_eq!(
            (entry.role, entry.order_id.as_deref()),
            (Some(LegRole::Entry), None)
        );
        assert_eq!(entry.executions.len(), 1);
        assert_eq!(take.role, Some(LegRole::Take));
        assert_eq!(take.order_id.as_deref(), Some("child-tp"));
        assert_eq!(take.state.as_deref(), Some("canceled"));
        assert!(take.executions.is_empty());
        assert_eq!(stop.role, Some(LegRole::Stop));
        assert_eq!(stop.order_id.as_deref(), Some("child-stop"));
        assert_eq!(stop.state.as_deref(), Some("filled"));
        assert_eq!(stop.side, Side::Sell);
        let [ex] = stop.executions.as_slice() else {
            panic!("one execution: {:?}", stop.executions)
        };
        assert_eq!(ex.execution_id.as_deref(), Some("child-stop"));
        assert_eq!(
            (ex.price, ex.quantity),
            (Decimal::new(895, 1), Decimal::from(10))
        );
    }

    /// A bracket parent carries its children's executions as its own legs, and
    /// reads cancelable while any child rests.
    #[test]
    fn a_filled_bracket_carries_its_childrens_executions() {
        let order: AlpacaOrder = serde_json::from_str(BRACKET_CHILD_FILLED_FIXTURE).unwrap();
        let snap = snap(&order).unwrap();
        assert_eq!(snap.state, "filled");
        assert!(snap.cancelable, "the stop child is still new");
        let [entry, exit, _stop] = snap.legs.as_slice() else {
            panic!("the entry and both children: {:?}", snap.legs)
        };
        assert_eq!(entry.side, Side::Buy);
        assert_eq!(exit.side, Side::Sell);
        assert_eq!(exit.instrument_id, "AAPL");
        let [ex] = exit.executions.as_slice() else {
            panic!("one execution: {:?}", exit.executions)
        };
        assert_eq!(ex.execution_id.as_deref(), Some("child-tp"));
        assert_eq!(ex.quantity, Decimal::from(5));
        assert_eq!(ex.price, Decimal::from(200));
    }

    /// Each child leg carries the price it rests at; the parent's own leg
    /// does not (its price is `asked`).
    #[test]
    fn a_brackets_child_legs_carry_their_prices() {
        let order: AlpacaOrder = serde_json::from_str(BRACKET_CHILD_FILLED_FIXTURE).unwrap();
        let snap = snap(&order).unwrap();
        let prices: Vec<_> = snap.legs.iter().map(|l| (l.role, l.price)).collect();
        assert_eq!(
            prices,
            [
                (Some(LegRole::Entry), None),
                (Some(LegRole::Take), Some(Decimal::from(200))),
                (Some(LegRole::Stop), Some(Decimal::from(90))),
            ]
        );
    }

    /// A terminal parent has nothing left to cancel, so its cancel goes to the
    /// children still resting.
    #[tokio::test]
    async fn cancel_of_a_filled_bracket_cancels_its_resting_children() {
        let server =
            MockServer::start(vec![json(200, BRACKET_CHILD_FILLED_FIXTURE), json(204, "")]).await;
        server
            .broker()
            .cancel_order("tok", "parent-1")
            .await
            .expect("the cancel");
        assert_eq!(
            server.request_lines(),
            vec![
                "GET /v2/orders/parent-1?nested=true HTTP/1.1",
                "DELETE /v2/orders/child-tp HTTP/1.1",
                "DELETE /v2/orders/child-stop HTTP/1.1",
            ]
        );
    }

    /// The venue takes a bracket's exits down together, so the second one's DELETE is refused
    /// (422) with its cancel already under way: both are down.
    #[tokio::test]
    async fn cancel_of_a_filled_bracket_is_done_when_the_venue_took_the_sibling_down() {
        let server = MockServer::start(vec![
            json(200, BRACKET_CHILD_FILLED_FIXTURE),
            json(204, ""),
            json(422, r#"{"code":42210000,"message":"order pending cancel"}"#),
            json(200, &child_stop("pending_cancel")),
        ])
        .await;
        server
            .broker()
            .cancel_order("tok", "parent-1")
            .await
            .expect("both exits are down");
    }

    /// An exit whose cancel is refused while it works is an error, after its sibling was tried.
    #[tokio::test]
    async fn cancel_of_a_filled_bracket_tries_every_exit_and_names_one_still_working() {
        let server = MockServer::start(vec![
            json(200, BRACKET_CHILD_FILLED_FIXTURE),
            json(
                422,
                r#"{"code":42210000,"message":"order pending replace"}"#,
            ),
            json(200, &child_stop("pending_replace")),
            json(204, ""),
        ])
        .await;
        let got = server.broker().cancel_order("tok", "parent-1").await;
        assert!(
            matches!(got, Err(BrokerageError::Refused { status: 422, .. })),
            "{got:?}"
        );
        let last = server.request_lines().pop();
        assert_eq!(
            last.as_deref(),
            Some("DELETE /v2/orders/child-stop HTTP/1.1")
        );
    }

    /// A bracket's child read by itself, `status`.
    fn child_stop(status: &str) -> String {
        member_fixture("child-stop", "").replacen(
            r#""status":"new""#,
            &format!(r#""status":"{status}""#),
            1,
        )
    }

    /// A replaced leg listed ahead of its successor is already done: cancelling
    /// the filled bracket DELETEs only the two live exits, never the replaced leg.
    #[tokio::test]
    async fn cancel_of_a_filled_bracket_with_a_replaced_stop_cancels_only_live_legs() {
        let stop = r#"{"id":"child-stop","#;
        let replaced = r#"{"id":"child-stop-old","replaced_by":"child-stop","#;
        let start = BRACKET_CHILD_FILLED_FIXTURE.find(stop).unwrap();
        let old_leg = BRACKET_CHILD_FILLED_FIXTURE[start..BRACKET_CHILD_FILLED_FIXTURE.len() - 2]
            .replacen(stop, replaced, 1)
            .replace(r#""status":"new""#, r#""status":"replaced""#);
        let fixture = BRACKET_CHILD_FILLED_FIXTURE.replacen(stop, &format!("{old_leg},{stop}"), 1);
        let server =
            MockServer::start(vec![json(200, &fixture), json(204, ""), json(204, "")]).await;
        server
            .broker()
            .cancel_order("tok", "parent-1")
            .await
            .expect("the cancel");
        assert_eq!(
            server.request_lines(),
            vec![
                "GET /v2/orders/parent-1?nested=true HTTP/1.1",
                "DELETE /v2/orders/child-tp HTTP/1.1",
                "DELETE /v2/orders/child-stop HTTP/1.1",
            ]
        );
    }

    /// Once a bracket's live exits are terminal, a replaced leg still in `legs`
    /// must not keep `cancelable` true.
    #[test]
    fn a_filled_bracket_with_a_replaced_leg_is_not_cancelable_once_live_legs_finish() {
        let stop = r#"{"id":"child-stop","#;
        let replaced = r#"{"id":"child-stop-old","replaced_by":"child-stop","#;
        let start = BRACKET_STOP_FILLED_FIXTURE.find(stop).unwrap();
        let old_leg = BRACKET_STOP_FILLED_FIXTURE[start..BRACKET_STOP_FILLED_FIXTURE.len() - 2]
            .replacen(stop, replaced, 1)
            .replace(r#""status":"filled""#, r#""status":"replaced""#);
        let fixture = BRACKET_STOP_FILLED_FIXTURE.replacen(stop, &format!("{old_leg},{stop}"), 1);
        let order: AlpacaOrder = serde_json::from_str(&fixture).unwrap();
        let snap = snap(&order).unwrap();
        assert!(!snap.cancelable);
    }

    // --- a MultiBracket fans out to one bracket per tranche ---

    /// Member `id` of a fan-out: the nested bracket fixture under its own ids.
    fn member_fixture(id: &str, coid: &str) -> String {
        BRACKET_NESTED_FIXTURE
            .replace("parent-1", id)
            .replace("taji-9d1f", coid)
            .replace("child-tp", &format!("{id}-tp"))
            .replace("child-stop", &format!("{id}-stop"))
    }

    /// A two-tranche buy of AAPL at a 100 limit: takes 200/210, stops 90/80.
    fn multibracket_intent() -> OrderIntent {
        let tranche = |take: i64, stop: i64| Tranche {
            qty: Decimal::ONE,
            take: Some(Decimal::new(take, 0)),
            stop: taji_plugin::vendor::brokerage::intent::Stop {
                price: Decimal::new(stop, 0),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        OrderIntent {
            hedge_ref: None,
            intent_id: "0198f6c1-3333-7abc-8def-0123456789ab".parse().unwrap(),
            account: "acct-1".to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(100, 0),
            ref_price_asof: "2026-09-01T14:00:00Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AAPL".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::new(2, 0),
                entry: Some(Exec::Limit(Decimal::new(100, 0))),
                exits: vec![tranche(200, 90), tranche(210, 80)],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    const FAN_COID: &str = "taji-0198f6c1-3333-7abc-8def-0123456789ab";

    #[tokio::test]
    async fn a_multibracket_posts_one_bracket_per_tranche_under_one_ack() {
        let server = MockServer::start(vec![
            json(200, &member_fixture("m0", &format!("{FAN_COID}-0"))),
            json(200, &member_fixture("m1", &format!("{FAN_COID}-1"))),
        ])
        .await;
        let ack = server
            .broker()
            .place_order("tok", &multibracket_intent())
            .await
            .expect("both members rest");

        assert_eq!(
            server.request_lines(),
            vec!["POST /v2/orders HTTP/1.1", "POST /v2/orders HTTP/1.1"]
        );
        let bodies = server.request_bodies();
        for (i, (take, stop)) in [("200", "90"), ("210", "80")].iter().enumerate() {
            let body: serde_json::Value = serde_json::from_str(&bodies[i]).unwrap();
            assert_eq!(body["client_order_id"], format!("{FAN_COID}-{i}"));
            assert_eq!(body["qty"], "1", "member {i} carries its tranche's qty");
            assert_eq!(body["order_class"], "bracket");
            assert_eq!(body["take_profit"]["limit_price"], *take);
            assert_eq!(body["stop_loss"]["stop_price"], *stop);
        }
        assert_eq!(ack.order_id, "fan:m0,m1");
        assert_eq!(ack.ref_id.as_deref(), Some(FAN_COID));
        let tranches: Vec<_> = ack.legs.iter().map(|l| l.tranche).collect();
        assert_eq!(
            tranches,
            vec![Some(0); 3]
                .into_iter()
                .chain(vec![Some(1); 3])
                .collect::<Vec<_>>()
        );
        assert!(ack.legs.iter().all(|l| l.order_id.is_some()));
    }

    #[tokio::test]
    async fn a_listing_folds_a_fan_outs_members_into_one_parent() {
        let foreign = SIMPLE_NO_LEGS_FIXTURE
            .replace("parent-1", "f-1")
            .replace("taji-9d1f", "abc-1");
        let body = format!(
            "[{},{},{foreign}]",
            member_fixture("m1", &format!("{FAN_COID}-1")),
            member_fixture("m0", &format!("{FAN_COID}-0")),
        );
        let server = MockServer::start(vec![json(200, &body)]).await;
        let since: jiff::Timestamp = "2026-08-01T00:00:00Z".parse().unwrap();
        let out = server
            .broker()
            .orders_since("tok", "acct-test", since)
            .await
            .unwrap();
        let ids: Vec<_> = out.iter().map(|o| o.order_id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["f-1", "fan:m0,m1"],
            "a foreign `-1` coid is its own order"
        );
        let parent = &out[1];
        assert_eq!(parent.ref_id.as_deref(), Some(FAN_COID));
        assert_eq!(parent.state, "new");
        assert_eq!(parent.legs.len(), 6);
    }

    /// A paper shape with generated values: a 5-share PFE buy filled 4, then was repriced. Alpaca listed
    /// the replacement with qty 5, filled_qty 4 and a filled_at before its own creation, and
    /// recorded no FILL activity for it: the 4 shares are the replaced order's.
    const REPLACED_PARTIAL: &str = r#"{"id":"00000000-0000-4000-8000-000000000001","client_order_id":"taji-00000010","created_at":"2026-06-04T14:05:00.000000Z","submitted_at":"2026-06-04T14:05:00.000000Z","filled_at":"2026-06-04T14:05:20.000000000Z","expired_at":null,"canceled_at":null,"failed_at":null,"replaced_by":"00000000-0000-4000-8000-000000000002","replaces":null,"symbol":"PFE","asset_class":"us_equity","notional":null,"qty":"5","filled_qty":"4","filled_avg_price":"30.00","order_class":"","order_type":"limit","type":"limit","side":"buy","time_in_force":"day","limit_price":"30.10","stop_price":null,"status":"replaced","legs":null}"#;
    const REPLACEMENT_WORKING: &str = r#"{"id":"00000000-0000-4000-8000-000000000002","client_order_id":"taji-r-00000000-0000-4000-8000-000000000001","created_at":"2026-06-04T14:06:00.000000Z","submitted_at":"2026-06-04T14:06:00.000000Z","filled_at":"2026-06-04T14:05:20.000000Z","expired_at":null,"canceled_at":null,"failed_at":null,"replaced_by":null,"replaces":"00000000-0000-4000-8000-000000000001","symbol":"PFE","asset_class":"us_equity","notional":null,"qty":"5","filled_qty":"4","filled_avg_price":"30.00","order_class":"","order_type":"limit","type":"limit","side":"buy","time_in_force":"day","limit_price":"31.50","stop_price":null,"status":"partially_filled","legs":null}"#;
    const OLD: &str = "00000000-0000-4000-8000-000000000001";
    const NEW: &str = "00000000-0000-4000-8000-000000000002";

    fn executed(snap: &OrderSnapshot) -> Vec<(String, Decimal, Decimal)> {
        snap.legs
            .iter()
            .flat_map(|l| &l.executions)
            .map(|e| (e.execution_id.clone().unwrap(), e.quantity, e.price))
            .collect()
    }

    /// The replaced order's 4 are reported under its own id, whichever order is read, so the
    /// journal's execution-id dedupe counts them once: before the reprice a pass may have read
    /// them off the replaced order, or no pass did and only the replacement shows them.
    #[tokio::test]
    async fn a_replacement_reports_its_carried_fills_as_the_replaced_orders() {
        let body = format!("[{REPLACEMENT_WORKING},{REPLACED_PARTIAL}]");
        let server = MockServer::start(vec![json(200, &body)]).await;
        let out = server
            .broker()
            .orders_since("tok", "acct-test", jiff::Timestamp::UNIX_EPOCH)
            .await
            .unwrap();
        let [replacement, replaced] = out.as_slice() else {
            panic!("{out:?}")
        };
        let carried = (OLD.to_string(), Decimal::new(4, 0), Decimal::new(3000, 2));
        assert_eq!(executed(replacement), vec![carried.clone()]);
        assert_eq!(replacement.asked.as_ref().unwrap().qty, Decimal::new(5, 0));
        assert_eq!(executed(replaced), vec![carried.clone()]);

        // Its own fifth share at 31.50: the venue's average over all five is 30.30.
        let filled = REPLACEMENT_WORKING
            .replace(
                r#""filled_qty":"4","filled_avg_price":"30.00""#,
                r#""filled_qty":"5","filled_avg_price":"30.30""#,
            )
            .replace("partially_filled", "filled");
        let server = MockServer::start(vec![json(200, &filled), json(200, REPLACED_PARTIAL)]).await;
        let snap = server.broker().order_status("tok", NEW).await.unwrap();
        assert_eq!(snap.state, "filled");
        assert_eq!(
            executed(&snap),
            vec![
                carried,
                (NEW.to_string(), Decimal::ONE, Decimal::new(3150, 2))
            ]
        );
    }

    /// Repriced twice: each order in the chain reports its own part under its own id.
    #[tokio::test]
    async fn a_replacement_chain_reports_each_orders_own_part() {
        let first = REPLACED_PARTIAL.replace(
            r#""filled_qty":"4","filled_avg_price":"30.00""#,
            r#""filled_qty":"3","filled_avg_price":"10""#,
        );
        let second = REPLACEMENT_WORKING
            .replace(NEW, "b2")
            .replace(
                r#""filled_qty":"4","filled_avg_price":"30.00""#,
                r#""filled_qty":"4","filled_avg_price":"10.25""#,
            )
            .replace("partially_filled", "replaced");
        let third = REPLACEMENT_WORKING
            .replace(OLD, "b2")
            .replace(
                r#""filled_qty":"4","filled_avg_price":"30.00""#,
                r#""filled_qty":"5","filled_avg_price":"10.6""#,
            )
            .replace("partially_filled", "filled");
        let body = format!("[{third},{second}]");
        let server = MockServer::start(vec![json(200, &body), json(200, &first)]).await;
        let out = server
            .broker()
            .orders_since("tok", "acct-test", jiff::Timestamp::UNIX_EPOCH)
            .await
            .unwrap();
        assert_eq!(
            executed(&out[0]),
            vec![
                (OLD.to_string(), Decimal::new(3, 0), Decimal::new(10, 0)),
                ("b2".to_string(), Decimal::ONE, Decimal::new(11, 0)),
                (NEW.to_string(), Decimal::ONE, Decimal::new(12, 0)),
            ]
        );
        assert_eq!(
            server.request_lines().len(),
            2,
            "the listing, then the unlisted first order"
        );
    }

    /// A replacement that carries nothing needs no read of the order it replaced.
    #[tokio::test]
    async fn a_replacement_with_no_fills_reads_nothing_more() {
        let unfilled = REPLACEMENT_WORKING
            .replace(
                r#""filled_qty":"4","filled_avg_price":"30.00""#,
                r#""filled_qty":"0","filled_avg_price":null"#,
            )
            .replace(
                r#""filled_at":"2026-06-04T14:05:20.000000Z""#,
                r#""filled_at":null"#,
            )
            .replace("partially_filled", "new");
        let server = MockServer::start(vec![json(200, &format!("[{unfilled}]"))]).await;
        let out = server
            .broker()
            .orders_since("tok", "acct-test", jiff::Timestamp::UNIX_EPOCH)
            .await
            .unwrap();
        assert_eq!(executed(&out[0]), vec![]);
        assert_eq!(server.request_lines().len(), 1);
    }

    #[tokio::test]
    async fn a_fan_outs_cancel_cancels_every_member() {
        let server = MockServer::start(vec![
            json(200, &member_fixture("m0", &format!("{FAN_COID}-0"))),
            json(204, ""),
            json(200, &member_fixture("m1", &format!("{FAN_COID}-1"))),
            json(204, ""),
        ])
        .await;
        server
            .broker()
            .cancel_order("tok", "fan:m0,m1")
            .await
            .expect("the cancel");
        assert_eq!(
            server.request_lines(),
            vec![
                "GET /v2/orders/m0?nested=true HTTP/1.1",
                "DELETE /v2/orders/m0 HTTP/1.1",
                "GET /v2/orders/m1?nested=true HTTP/1.1",
                "DELETE /v2/orders/m1 HTTP/1.1",
            ]
        );
    }

    /// One member's error leaves none of the later members without its DELETE.
    #[tokio::test]
    async fn a_fan_outs_cancel_reaches_every_member_past_an_error() {
        let server = MockServer::start(vec![
            json(200, &member_fixture("m0", &format!("{FAN_COID}-0"))),
            json(500, "boom"),
            json(200, &member_fixture("m1", &format!("{FAN_COID}-1"))),
            json(204, ""),
        ])
        .await;
        let got = server.broker().cancel_order("tok", "fan:m0,m1").await;
        assert!(got.is_err(), "the first member may still work");
        let last = server.request_lines().pop();
        assert_eq!(last.as_deref(), Some("DELETE /v2/orders/m1 HTTP/1.1"));
    }

    /// A member refused after another rested rolls back: a member that will not
    /// cancel is named, not reported as cancelled.
    #[tokio::test]
    async fn a_rollback_names_the_member_it_could_not_cancel() {
        let server = MockServer::start(vec![
            json(200, &member_fixture("m0", &format!("{FAN_COID}-0"))),
            json(403, r#"{"message":"insufficient buying power"}"#),
            json(200, &member_fixture("m0", &format!("{FAN_COID}-0"))),
            json(500, "boom"),
        ])
        .await;
        let err = server
            .broker()
            .place_order("tok", &multibracket_intent())
            .await
            .expect_err("the second member is refused");
        let BrokerageError::AckedUnconfirmed(words) = err else {
            panic!("a rollback answers unconfirmed: {err:?}");
        };
        assert!(words.contains("m0 still working, not cancelled"), "{words}");
        assert!(!words.contains("were cancelled"), "{words}");
    }

    /// Member `m0` read back with its entry `status`, `filled` of its 2 shares executed, and
    /// both exits held.
    fn executed_member(status: &str, filled: &str) -> String {
        member_fixture("m0", &format!("{FAN_COID}-0"))
            .replacen(r#""qty":"1""#, r#""qty":"2""#, 1)
            .replacen(
                r#""filled_qty":"0","filled_avg_price":null"#,
                &format!(r#""filled_qty":"{filled}","filled_avg_price":"100""#),
                1,
            )
            .replacen(r#""status":"new""#, &format!(r#""status":"{status}""#), 1)
    }

    /// A fan-out whose second member is refused, `undo` answering what its rollback asks: the
    /// error's words, and the requests after the two POSTs.
    async fn rolled_back(undo: Vec<Reply>) -> (String, Vec<String>) {
        let mut replies = vec![
            json(200, &member_fixture("m0", &format!("{FAN_COID}-0"))),
            json(403, r#"{"message":"insufficient buying power"}"#),
        ];
        replies.extend(undo);
        let server = MockServer::start(replies).await;
        let err = server
            .broker()
            .place_order("tok", &multibracket_intent())
            .await
            .expect_err("the second member is refused");
        let BrokerageError::AckedUnconfirmed(words) = err else {
            panic!("a rollback answers unconfirmed: {err:?}");
        };
        (words, server.request_lines().split_off(2))
    }

    const READ_M0: &str = "GET /v2/orders/m0?nested=true HTTP/1.1";
    const DELETE_M0: &str = "DELETE /v2/orders/m0 HTTP/1.1";

    /// The exits of an entry that filled are its shares' only protection: the rollback leaves
    /// them working and names them.
    #[tokio::test]
    async fn a_rollback_keeps_the_exits_of_a_filled_entry() {
        let (words, asked) = rolled_back(vec![
            json(200, &executed_member("filled", "2")),
            json(204, ""),
        ])
        .await;
        assert_eq!(asked, [READ_M0]);
        assert!(
            words.contains("m0 executed 2 AAPL, so m0-tp, m0-stop left working"),
            "{words}"
        );
        assert!(!words.contains("were cancelled"), "{words}");
    }

    /// A DELETE of a partly filled entry cancels its group, exits included, so it is left whole.
    #[tokio::test]
    async fn a_rollback_keeps_a_partly_filled_entry_and_its_exits() {
        let (words, asked) = rolled_back(vec![
            json(200, &executed_member("partially_filled", "1")),
            json(204, ""),
        ])
        .await;
        assert_eq!(asked, [READ_M0]);
        assert!(
            words.contains("m0 executed 1 AAPL, so m0, m0-tp, m0-stop left working"),
            "{words}"
        );
    }

    /// An entry that fills between the read and the DELETE refuses it: read again, its exits stay.
    #[tokio::test]
    async fn a_rollback_that_loses_the_race_to_a_fill_keeps_the_exits() {
        let (words, asked) = rolled_back(vec![
            json(200, &member_fixture("m0", &format!("{FAN_COID}-0"))),
            json(422, r#"{"message":"order is already in \"filled\" state"}"#),
            json(200, &executed_member("filled", "2")),
            json(204, ""),
        ])
        .await;
        assert_eq!(asked, [READ_M0, DELETE_M0, READ_M0]);
        assert!(words.contains("m0-tp, m0-stop left working"), "{words}");
    }

    /// An entry that ended after part of it executed, its exits gone with it: its shares are bare,
    /// and the error says so.
    #[tokio::test]
    async fn a_rollback_says_when_executed_shares_have_no_exit() {
        let ended = executed_member("canceled", "1").replace("held", "canceled");
        let (words, asked) = rolled_back(vec![json(200, &ended)]).await;
        assert_eq!(asked, [READ_M0]);
        assert!(
            words.contains("m0 executed 1 AAPL and none of its exits is working"),
            "{words}"
        );
    }

    /// Whether a member that will not read has executed is unknown, so nothing of it is cancelled.
    #[tokio::test]
    async fn a_rollback_leaves_a_member_that_will_not_read() {
        let (words, asked) =
            rolled_back(vec![json(403, r#"{"message":"forbidden"}"#), json(204, "")]).await;
        assert_eq!(asked, [READ_M0]);
        assert!(words.contains("m0 may be working"), "{words}");
        assert!(!words.contains("were cancelled"), "{words}");
    }

    /// A later member whose POST answered ambiguously is looked up by its coid,
    /// never resent: found resting, it is cancelled with the members before it.
    #[tokio::test]
    async fn a_fan_out_rolls_back_an_ambiguous_member_found_resting() {
        let m0 = member_fixture("m0", &format!("{FAN_COID}-0"));
        let m1 = member_fixture("m1", &format!("{FAN_COID}-1"));
        let server = MockServer::start(vec![
            json(200, &m0),
            json(500, "upstream timeout"),
            json(200, &m1),
            json(200, &m0),
            json(204, ""),
            json(200, &m1),
            json(204, ""),
        ])
        .await;
        let err = server
            .broker()
            .place_order("tok", &multibracket_intent())
            .await
            .expect_err("the second member was ambiguous");
        let BrokerageError::AckedUnconfirmed(words) = err else {
            panic!("a rollback answers unconfirmed: {err:?}");
        };
        assert!(words.contains("those were cancelled"), "{words}");
        assert_eq!(
            server.request_lines(),
            vec![
                "POST /v2/orders HTTP/1.1",
                "POST /v2/orders HTTP/1.1",
                &format!("GET /v2/orders:by_client_order_id?client_order_id={FAN_COID}-1 HTTP/1.1"),
                "GET /v2/orders/m0?nested=true HTTP/1.1",
                "DELETE /v2/orders/m0 HTTP/1.1",
                "GET /v2/orders/m1?nested=true HTTP/1.1",
                "DELETE /v2/orders/m1 HTTP/1.1",
            ]
        );
    }

    /// An ambiguous member the lookup does not find may still land: the answer
    /// names it as maybe working instead of calling the group cancelled.
    #[tokio::test]
    async fn a_fan_out_names_an_ambiguous_member_the_lookup_did_not_find() {
        let server = MockServer::start(vec![
            json(200, &member_fixture("m0", &format!("{FAN_COID}-0"))),
            json(500, "upstream timeout"),
            json(404, r#"{"message":"order not found"}"#),
            json(200, &member_fixture("m0", &format!("{FAN_COID}-0"))),
            json(204, ""),
        ])
        .await;
        let err = server
            .broker()
            .place_order("tok", &multibracket_intent())
            .await
            .expect_err("the second member was ambiguous");
        let BrokerageError::AckedUnconfirmed(words) = err else {
            panic!("a rollback answers unconfirmed: {err:?}");
        };
        assert!(
            words.contains(&format!("{FAN_COID}-1 may be working")),
            "{words}"
        );
        assert!(!words.contains("were cancelled"), "{words}");
        assert_eq!(server.request_lines().len(), 5);
    }

    #[tokio::test]
    async fn a_fan_outs_reprice_routes_to_its_tranches_member() {
        let server = MockServer::start(vec![
            json(200, &member_fixture("m1", &format!("{FAN_COID}-1"))),
            json(200, REPLACEMENT_FIXTURE),
        ])
        .await;
        let mut req =
            ReplaceRequest::new(Some(PlanLeg::Stop), None, Some(Decimal::new(85, 0))).unwrap();
        req.tranche = Some(1);
        server
            .broker()
            .replace_order("tok", "fan:m0,m1", &req)
            .await
            .expect("tranche 1's stop moves");
        assert_eq!(
            server.request_lines(),
            vec![
                "GET /v2/orders/m1?nested=true HTTP/1.1",
                "PATCH /v2/orders/m1-stop HTTP/1.1",
            ]
        );

        let whole = ReplaceRequest::new(None, Some(Decimal::new(99, 0)), None).unwrap();
        let err = server
            .broker()
            .replace_order("tok", "fan:m0,m1", &whole)
            .await
            .expect_err("no PATCH moves every member's entry");
        assert!(matches!(err, BrokerageError::Unsupported(_)), "{err:?}");
        assert_eq!(server.request_lines().len(), 2, "the refusal sent nothing");
    }

    #[test]
    fn broker_id_is_alpaca() {
        let http = AlpacaHttpClient::new(
            "https://paper-api.alpaca.markets".to_string(),
            crate::test_login(),
            30,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        let broker = AlpacaEquityBroker::new(http, "acct-1");
        assert_eq!(broker.broker_id(), "alpaca");
    }

    /// The declaration is the venue's, and the residency compiler is what
    /// reads it: equity compiles NATIVE-PAIR at depth 1, option RESTING-ONLY.
    /// Overriding IS the declaration, so this asserts the compiled consequence
    /// rather than restating the literal.
    #[test]
    fn protection_declares_native_pair_equity_and_resting_only_option() {
        use taji_plugin::vendor::brokerage::residency::tier;
        use taji_plugin::vendor::brokerage::{InstrumentClass, SupervisedCause, Tier};

        let declared = alpaca_protection();
        assert_eq!(
            tier(declared.get(InstrumentClass::Equity)),
            Tier::NativePair
        );
        assert_eq!(
            tier(declared.get(InstrumentClass::Option)),
            Tier::RestingOnly
        );
        for class in [InstrumentClass::Future, InstrumentClass::Crypto] {
            assert_eq!(
                tier(declared.get(class)),
                Tier::SupervisedOnly {
                    cause: SupervisedCause::Unverified
                },
                "an undeclared class reads Unverified, never No: {class:?}"
            );
        }
    }

    #[test]
    fn capabilities_report_equity_trade_and_data_plus_multi_leg_index_options() {
        let http = AlpacaHttpClient::new(
            "https://paper-api.alpaca.markets".to_string(),
            crate::test_login(),
            30,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        let cap = AlpacaEquityBroker::new(http, "acct-1").capabilities();
        assert!(cap.equity.trade);
        assert!(cap.equity.data);
        assert!(!cap.equity.multi_leg);
        assert!(!cap.equity.index_underlyings);
        // Measured 2026-09-03: a 4-leg SPXW combo placed and filled.
        assert!(cap.option.trade);
        assert!(cap.option.data);
        assert!(cap.option.multi_leg);
        assert!(cap.option.index_underlyings);
        assert!(!cap.future.trade);
        // Measured 2026-09-23 on paper (`plugins/alpaca/README.md`).
        assert!(cap.crypto.trade);
        assert!(cap.crypto.data);
        assert_eq!(
            cap.crypto.orders.kinds,
            vec![OrderWord::Market, OrderWord::Limit, OrderWord::StopLimit]
        );
        assert_eq!(cap.crypto.orders.tifs, vec![TifWord::Gtc, TifWord::Ioc]);
        assert!(cap.crypto.orders.notional && cap.crypto.orders.fractional);
    }

    /// A place whose connection is refused never left: `NotSent`, the one
    /// transport failure a caller may treat as "no order exists".
    #[tokio::test]
    async fn a_refused_connection_on_place_is_not_sent() {
        let err = broker_on_closed_port()
            .await
            .place_order("tok", &human_intent(taji_plugin::ids::mint("intent")))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
    }

    /// A 2xx ack is an order at the venue, whatever the read after it says: a
    /// filled crypto ack whose fills are throttled must not read as a 429 that
    /// created nothing.
    #[tokio::test]
    async fn a_crypto_ack_whose_fills_are_throttled_is_unconfirmed() {
        let server = MockServer::start(vec![json(200, CRYPTO_BUY), json(429, "slow down")]).await;
        let intent = OrderIntent {
            kind: OrderKind::Order {
                instrument: Instrument::Crypto {
                    pair: "BTC/USD".into(),
                },
                side: Side::Buy,
                qty: Decimal::new(3, 3),
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
            ..human_intent(taji_plugin::ids::mint("intent"))
        };
        let err = server
            .broker_on(Arc::new(RateLimits::new()))
            .place_order("tok", &intent)
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
    }

    /// A place the venue took the bytes of and never answered: the POST may
    /// have landed, so `AckedUnconfirmed`.
    #[tokio::test]
    async fn a_read_timeout_on_place_is_acked_unconfirmed() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let silent = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            while socket.read(&mut buf).await.unwrap_or(0) > 0 {}
        });
        let http = AlpacaHttpClient::new(
            format!("http://{addr}"),
            crate::test_login(),
            1,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        let err = AlpacaEquityBroker::new(http, "acct-test")
            .place_order("tok", &human_intent(taji_plugin::ids::mint("intent")))
            .await
            .unwrap_err();
        silent.abort();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
    }

    /// A Human-sourced equity market order on DELL. Two of these differ ONLY
    /// in `intent_id`.
    fn human_intent(intent_id: Uuid) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id,
            account: "acct-1".to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(15000, 2),
            ref_price_asof: "2026-08-20T17:35:00Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "DELL".to_string(),
                },
                side: Side::Sell,
                qty: Decimal::new(10, 0),
                entry: Some(Exec::Market),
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

    /// The coid is a pure function of the INTENT: one id per intent, so two
    /// market orders on one symbol in one session never collide at the venue.
    ///
    /// Expectations are hardcoded literals, never recomputed through
    /// the function under test.
    #[test]
    fn coid_intent_scoped() {
        // (a) Two intents differing only in their ids.
        let first = human_intent(taji_plugin::ids::mint("intent"));
        let second = human_intent(taji_plugin::ids::mint("intent"));
        assert_ne!(
            coid_of(&first).unwrap(),
            coid_of(&second).unwrap(),
            "two human orders on one symbol in one session must not stake one coid"
        );

        // (b) The value is `taji-{intent_id}`, and `expected_ref` stakes the
        // SAME value the wire gets.
        let pinned: Uuid = "0198f6c1-1111-7abc-8def-0123456789ab".parse().unwrap();
        let intent = human_intent(pinned);
        assert_eq!(
            coid_of(&intent).unwrap(),
            "taji-0198f6c1-1111-7abc-8def-0123456789ab"
        );
        let http = AlpacaHttpClient::new(
            "https://paper-api.alpaca.markets".to_string(),
            crate::test_login(),
            30,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        let broker = AlpacaEquityBroker::new(http, "acct-1");
        assert_eq!(
            broker.expected_ref(&intent),
            Some("taji-0198f6c1-1111-7abc-8def-0123456789ab".to_string()),
            "expected_ref is coid_of"
        );
        assert!(
            coid_of(&intent).unwrap().len() <= 128,
            "`taji-` + 36 UUID chars must stay inside Alpaca's client_order_id cap"
        );
    }

    /// One intent, one coid, one POST -- for all three equity kinds. A
    /// bracket/OCO parent stakes exactly what a simple equity order stakes; the
    /// venue-minted legs are never given coids of their own, so `expected_ref`
    /// stakes the parent alone and reconcile Phase A adopts by parent.
    #[test]
    fn protective_group_kinds_stake_the_parent_coid() {
        let pinned: Uuid = "0198f6c1-2222-7abc-8def-0123456789ab".parse().unwrap();
        let pair = Tranche {
            qty: Decimal::ONE,
            take: Some(Decimal::new(12000, 2)),
            stop: taji_plugin::vendor::brokerage::intent::Stop {
                price: Decimal::new(9000, 2),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        let kinds = [
            OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "DELL".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(Decimal::new(10000, 2))),
                exits: vec![pair.clone()],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
            OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "DELL".to_string(),
                },
                side: Side::Sell,
                qty: Decimal::ONE,
                entry: None,
                exits: vec![pair],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        ];
        for kind in kinds {
            let label = format!("{kind:?}");
            let mut intent = human_intent(pinned);
            intent.kind = kind;
            assert_eq!(
                coid_of(&intent).unwrap(),
                "taji-0198f6c1-2222-7abc-8def-0123456789ab",
                "{label}"
            );
        }
    }

    /// A futures intent derives no coid and stakes no ref: the forgery guard
    /// skips it and reconcile Phase A cannot adopt on it.
    #[test]
    fn a_non_equity_intent_stakes_no_ref_whatever_its_source() {
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "acct-1".to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(2000000, 2),
            ref_price_asof: "2026-08-20T17:35:00Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 12,
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        assert!(
            matches!(coid_of(&intent), Err(BrokerageError::Unsupported(_))),
            "the equity guard still loud-fails first"
        );
        let http = AlpacaHttpClient::new(
            "https://paper-api.alpaca.markets".to_string(),
            crate::test_login(),
            30,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        let broker = AlpacaEquityBroker::new(http, "acct-1");
        assert_eq!(broker.expected_ref(&intent), None);
    }

    #[test]
    fn terminal_mapping_covers_the_alpaca_vocabulary() {
        // Fixture-grounded statuses (captured frames): `accepted` (OPG_FIXTURE,
        // non-terminal) and `filled` (WS fill fixture, terminal).
        assert_eq!(normalize_alpaca_status("accepted"), "accepted");
        assert!(!is_terminal(&normalize_alpaca_status("accepted")));
        assert_eq!(normalize_alpaca_status("filled"), "filled");
        assert!(is_terminal(&normalize_alpaca_status("filled")));

        // Terminal set reconcile.rs::map_broker_terminal recognizes (Alpaca-doc
        // grounded; not fixture-verified).
        for (raw, want) in [
            ("canceled", "canceled"),
            ("cancelled", "canceled"),
            ("expired", "expired"),
            ("rejected", "rejected"),
        ] {
            let got = normalize_alpaca_status(raw);
            assert_eq!(got, want, "status={raw}");
            assert!(is_terminal(&got), "status={raw} must be terminal");
        }

        // Non-terminals: must NOT terminalize (else a live order becomes a zombie
        // or a wrong terminal).
        for raw in [
            "new",
            "pending_new",
            "accepted_for_bidding",
            "partially_filled",
            "pending_cancel",
            "pending_replace",
            "calculated",
            "held",
            "done_for_day",
        ] {
            assert!(
                !is_terminal(&normalize_alpaca_status(raw)),
                "status={raw} must stay non-terminal (keep polling)"
            );
        }

        // Unknown status: lowercase passthrough, never a wrong terminal.
        assert_eq!(
            normalize_alpaca_status("SomeBrandNewStatus"),
            "somebrandnewstatus"
        );
        assert!(!is_terminal(&normalize_alpaca_status("SomeBrandNewStatus")));
    }

    #[test]
    fn snapshot_maps_the_real_opg_fixture() {
        let order: AlpacaOrder = serde_json::from_str(OPG_FIXTURE).unwrap();
        let snap = snap(&order).unwrap();
        assert_eq!(snap.order_id, "00000000-0000-0000-0000-000000000293");
        // ref_id = the echoed client_order_id (reconcile Phase-A dedupe key).
        assert_eq!(
            snap.ref_id.as_deref(),
            Some("00000000-0000-0000-0000-000000000324")
        );
        assert_eq!(snap.state, "accepted");
        assert!(
            snap.cancelable,
            "an accepted (non-terminal) order is cancelable"
        );
        assert_eq!(snap.legs.len(), 1);
        assert_eq!(snap.legs[0].instrument_id, "AAPL");
        assert_eq!(snap.legs[0].side, Side::Buy);
        assert!(
            snap.legs[0].executions.is_empty(),
            "unfilled order carries no executions"
        );
    }

    /// A CONSTRUCTED filled `AlpacaOrder` (all-pub-field struct literal) -- NOT a
    /// captured frame. A real filled-auction REST frame is still to be captured; this
    /// unit-tests the fill-synthesis logic only, while the WIRE shape stays pinned
    /// by `models`'s `alpaca_order_deserializes_real_opg_response`.
    fn constructed_order(status: &str, filled_qty: &str, avg: Option<&str>) -> AlpacaOrder {
        AlpacaOrder {
            id: "srv-ord-1".to_string(),
            client_order_id: "taji-00000002-0000-4000-8000-000000000002".to_string(),
            symbol: "DELL".to_string(),
            asset_class: "us_equity".to_string(),
            qty: Some("10".to_string()),
            notional: None,
            filled_qty: filled_qty.to_string(),
            filled_avg_price: avg.map(str::to_string),
            side: "buy".to_string(),
            order_type: "market".to_string(),
            time_in_force: "cls".to_string(),
            status: status.to_string(),
            limit_price: None,
            order_class: Some(String::new()),
            stop_price: None,
            position_intent: None,
            legs: None,
            created_at: "2026-06-29T20:58:00Z".to_string(),
            submitted_at: Some("2026-06-29T20:58:00Z".to_string()),
            filled_at: Some("2026-06-30T13:30:00Z".to_string()),
            canceled_at: None,
            expired_at: None,
            failed_at: None,
            replaced_by: None,
            replaces: None,
            carried: Vec::new(),
        }
    }

    #[test]
    fn snapshot_synthesizes_one_aggregate_execution_on_fill() {
        let order = constructed_order("filled", "10", Some("150.25"));
        let snap = snap(&order).unwrap();
        assert_eq!(snap.state, "filled");
        assert!(!snap.cancelable, "a filled order is not cancelable");
        assert_eq!(snap.legs.len(), 1);
        let execs = &snap.legs[0].executions;
        assert_eq!(execs.len(), 1);
        assert_eq!(execs[0].price, Decimal::new(15025, 2));
        assert_eq!(execs[0].quantity, Decimal::new(10, 0));
        assert_eq!(execs[0].execution_id.as_deref(), Some("srv-ord-1"));
        assert_eq!(execs[0].timestamp, "2026-06-30T13:30:00Z");
    }

    /// Every leg states its cumulative `filled_qty`, at 0 too, a crypto leg that
    /// lists each execution as well.
    #[test]
    fn every_leg_states_its_cumulative() {
        let leg = |status: &str, filled_qty: &str, avg| {
            snap(&constructed_order(status, filled_qty, avg))
                .unwrap()
                .legs[0]
                .clone()
        };
        let none = leg("canceled", "0", None);
        assert_eq!(none.filled, Some(Decimal::ZERO));
        assert!(none.executions.is_empty());
        let three = leg("partially_filled", "3", Some("150.25"));
        assert_eq!(three.filled, Some(Decimal::new(3, 0)));
        assert_eq!(three.executions.len(), 1);
        let crypto = mapped(CRYPTO_BUY, CRYPTO_BUY_FILLS, "0.003").unwrap();
        assert_eq!(crypto.legs[0].filled, Some(Decimal::new(3, 3)));
    }

    /// Paper shape, generated values: a 0.003 BTC/USD buy the venue filled in two
    /// executions and held all 0.003.
    const CRYPTO_BUY: &str = r#"{"id":"00000000-0000-0000-0000-000000000374","client_order_id":"taji-00000009-0000-4000-8000-000000000009","created_at":"2026-06-08T22:14:30.000000000Z","updated_at":"2026-06-08T22:14:31.000000000Z","submitted_at":"2026-06-08T22:14:30.000000000Z","filled_at":"2026-06-08T22:14:30.000000000Z","expired_at":null,"canceled_at":null,"failed_at":null,"replaced_at":null,"replaced_by":null,"replaces":null,"asset_id":"00000000-0000-0000-0000-000000000048","symbol":"BTC/USD","asset_class":"crypto","notional":null,"qty":"0.003","filled_qty":"0.003","filled_avg_price":"50007.1","order_class":"","order_type":"market","type":"market","side":"buy","position_intent":"buy_to_open","time_in_force":"gtc","limit_price":null,"stop_price":null,"status":"filled","extended_hours":false,"legs":null,"trail_percent":null,"trail_price":null,"hwm":null,"subtag":null,"source":null,"expires_at":"2027-01-04T21:00:00Z"}"#;

    /// `CRYPTO_BUY`'s FILL activities, in the venue's order.
    const CRYPTO_BUY_FILLS: &str = r#"[{"id":"20260608181430000::00000000-0000-0000-0000-000000000378","activity_type":"FILL","transaction_time":"2026-06-08T22:14:30.000000Z","type":"fill","price":"50010.4","qty":"0.002","side":"buy","symbol":"BTC/USD","leaves_qty":"0","order_id":"00000000-0000-0000-0000-000000000374","cum_qty":"0.003","order_status":"filled","swap_rate":"1"},{"id":"20260608181430000::00000000-0000-0000-0000-000000000143","activity_type":"FILL","transaction_time":"2026-06-08T22:14:30.000000Z","type":"partial_fill","price":"50000.5","qty":"0.001","side":"buy","symbol":"BTC/USD","leaves_qty":"0.002","order_id":"00000000-0000-0000-0000-000000000374","cum_qty":"0.001","order_status":"partially_filled","swap_rate":"1"}]"#;

    /// The same day's close of that position, by hand at the venue, in four
    /// executions.
    const CRYPTO_SELL: &str = r#"{"id":"00000000-0000-0000-0000-000000000409","client_order_id":"00000000-0000-0000-0000-000000000217","created_at":"2026-06-08T22:41:15.000000000Z","updated_at":"2026-06-08T22:41:15.000000000Z","submitted_at":"2026-06-08T22:41:15.000000000Z","filled_at":"2026-06-08T22:41:15.000000000Z","expired_at":null,"canceled_at":null,"failed_at":null,"replaced_at":null,"replaced_by":null,"replaces":null,"asset_id":"00000000-0000-0000-0000-000000000048","symbol":"BTC/USD","asset_class":"crypto","notional":null,"qty":"0.003","filled_qty":"0.003","filled_avg_price":"50003.07","order_class":"","order_type":"market","type":"market","side":"sell","position_intent":"sell_to_close","time_in_force":"gtc","limit_price":null,"stop_price":null,"status":"filled","extended_hours":false,"legs":null,"trail_percent":null,"trail_price":null,"hwm":null,"subtag":null,"source":null,"expires_at":"2027-01-04T21:00:00Z"}"#;

    const CRYPTO_SELL_FILLS: &str = r#"[{"id":"20260608184115000::00000000-0000-0000-0000-000000000290","activity_type":"FILL","transaction_time":"2026-06-08T22:41:15.000000Z","type":"partial_fill","price":"50003.7","qty":"0.0005","side":"sell","symbol":"BTC/USD","leaves_qty":"0.0015","order_id":"00000000-0000-0000-0000-000000000409","cum_qty":"0.0015","order_status":"partially_filled","swap_rate":"1"},{"id":"20260608184115000::00000000-0000-0000-0000-000000000282","activity_type":"FILL","transaction_time":"2026-06-08T22:41:15.000000Z","type":"partial_fill","price":"50004.1","qty":"0.001","side":"sell","symbol":"BTC/USD","leaves_qty":"0.002","order_id":"00000000-0000-0000-0000-000000000409","cum_qty":"0.001","order_status":"partially_filled","swap_rate":"1"},{"id":"20260608184115000::00000000-0000-0000-0000-000000000267","activity_type":"FILL","transaction_time":"2026-06-08T22:41:15.000000Z","type":"fill","price":"50001.9","qty":"0.0012","side":"sell","symbol":"BTC/USD","leaves_qty":"0","order_id":"00000000-0000-0000-0000-000000000409","cum_qty":"0.003","order_status":"filled","swap_rate":"1"},{"id":"20260608184115000::00000000-0000-0000-0000-000000000053","activity_type":"FILL","transaction_time":"2026-06-08T22:41:15.000000Z","type":"partial_fill","price":"50003.3","qty":"0.0003","side":"sell","symbol":"BTC/USD","leaves_qty":"0.0012","order_id":"00000000-0000-0000-0000-000000000409","cum_qty":"0.0018","order_status":"partially_filled","swap_rate":"1"}]"#;

    fn mapped(order: &str, fills: &str, filled_qty: &str) -> Result<OrderSnapshot, BrokerageError> {
        let mut order: AlpacaOrder = serde_json::from_str(order).unwrap();
        if order.qty.as_deref() != Some(filled_qty) {
            order.status = "partially_filled".into();
        }
        order.filled_qty = filled_qty.into();
        let rows: Vec<AlpacaFill> = serde_json::from_str(fills).unwrap();
        snapshot_from_alpaca_order(&order, &Executions::from([(order.id.clone(), rows)]))
    }

    /// The crypto buy read back: its executions are the venue's two FILL
    /// rows, gross, and a second read answers from the memo.
    #[tokio::test]
    async fn order_status_carries_the_venues_executions() {
        let id = "00000000-0000-0000-0000-000000000374";
        let server =
            MockServer::start(vec![json(200, CRYPTO_BUY), json(200, CRYPTO_BUY_FILLS)]).await;
        let broker = server.broker();
        let snap = broker.order_status("", id).await.unwrap();
        let rows = |snap: &OrderSnapshot| {
            snap.legs[0]
                .executions
                .iter()
                .map(|e| {
                    (
                        e.execution_id.clone().unwrap(),
                        e.quantity,
                        e.price,
                        e.fee_in_kind,
                    )
                })
                .collect::<Vec<_>>()
        };
        let want = vec![
            (
                "20260608181430000::00000000-0000-0000-0000-000000000143".to_string(),
                Decimal::new(1, 3),
                Decimal::new(500_005, 1),
                None,
            ),
            (
                "20260608181430000::00000000-0000-0000-0000-000000000378".to_string(),
                Decimal::new(2, 3),
                Decimal::new(500_104, 1),
                None,
            ),
        ];
        assert_eq!(rows(&snap), want);
        let lines = server.request_lines();
        assert!(
            lines[1].starts_with(&format!("GET /v2/account/activities/FILL?order_id={id}")),
            "{lines:?}"
        );

        // The broker keeps its memo on a server that knows only the order: an
        // activities request would be answered with the order JSON and fail.
        let only_order = MockServer::start(vec![json(200, CRYPTO_BUY)]).await;
        let again = AlpacaEquityBroker {
            http: only_order.broker().http,
            ..broker.clone()
        };
        assert_eq!(rows(&again.order_status("", id).await.unwrap()), want);
        assert_eq!(only_order.request_lines().len(), 1);
    }

    #[test]
    fn crypto_rows_short_of_filled_qty_refuse_the_read() {
        let one = &CRYPTO_BUY_FILLS[..CRYPTO_BUY_FILLS.find("},{").unwrap() + 1];
        let err = mapped(CRYPTO_BUY, &format!("{one}]"), "0.003").unwrap_err();
        assert!(
            matches!(&err, BrokerageError::Provider(m) if m.contains("cover 0.002 of filled_qty 0.003")),
            "{err}"
        );
    }

    #[test]
    fn crypto_rows_beyond_filled_qty_are_excluded() {
        let snap = mapped(CRYPTO_BUY, CRYPTO_BUY_FILLS, "0.001").unwrap();
        let [e] = snap.legs[0].executions.as_slice() else {
            panic!("one execution: {:?}", snap.legs[0].executions)
        };
        assert_eq!(e.quantity, Decimal::new(1, 3));
    }

    #[test]
    fn a_crypto_sell_carries_its_four_executions_and_no_fee() {
        let snap = mapped(CRYPTO_SELL, CRYPTO_SELL_FILLS, "0.003").unwrap();
        let execs = &snap.legs[0].executions;
        assert_eq!(
            execs.iter().map(|e| e.quantity).collect::<Vec<_>>(),
            [
                Decimal::new(1, 3),
                Decimal::new(5, 4),
                Decimal::new(3, 4),
                Decimal::new(12, 4)
            ]
        );
        assert!(
            execs
                .iter()
                .all(|e| e.fee.is_none() && e.fee_in_kind.is_none())
        );
    }

    /// Docs-shaped non-trade activities (fields per
    /// docs.alpaca.markets/reference/getaccountactivities, 2026-10-07; none
    /// recorded): a TAF, a CFEE paid in USD, a CFEE paid in the asset.
    const TAF: &str = r#"{"id":"20260608160512123::taf","account_id":"acct","activity_type":"FEE","activity_sub_type":"TAF","date":"2026-06-08","created_at":"2026-06-08T20:05:12.000000Z","net_amount":"-0.02","currency":"USD","description":"TAF fee","status":"executed","symbol":"AAPL","qty":"0","per_share_amount":null}"#;
    const CFEE_USD: &str = r#"{"id":"20260608184115000::cfee-usd","account_id":"acct","activity_type":"CFEE","date":"2026-06-08","created_at":"2026-06-08T23:59:00Z","net_amount":"-0.21","currency":"USD","description":"Coinbase Transaction Fee","status":"executed","symbol":"BTCUSD","qty":"0"}"#;
    const CFEE_IN_KIND: &str = r#"{"id":"20260608181430000::cfee-btc","account_id":"acct","activity_type":"CFEE","date":"2026-06-08","net_amount":"0","description":"Coinbase Transaction Fee","status":"executed","symbol":"BTCUSD","qty":"-0.0000075","price":"50007.1"}"#;

    /// A full first page (the TAF, the USD CFEE, 98 more TAFs) is followed by
    /// its `page_token`; the second holds the in-kind CFEE and a row from before
    /// `since`, which is dropped.
    #[tokio::test]
    async fn the_days_fee_activities_map_to_fee_rows_across_pages() {
        let filler = (0..98)
            .map(|i| TAF.replace("::taf", &format!("::taf{i}")))
            .collect::<Vec<_>>()
            .join(",");
        let last = r#"20260608160512123::taf97"#;
        let page1 = format!("[{TAF},{CFEE_USD},{filler}]");
        let stale = TAF
            .replace("::taf", "::stale")
            .replace("2026-06-08T20:05:12.000000Z", "2026-06-08T03:59:59Z");
        let page2 = format!("[{CFEE_IN_KIND},{stale}]");
        let server = MockServer::start(vec![json(200, &page1), json(200, &page2)]).await;
        let since = "2026-06-08T04:00:00Z"
            .parse::<jiff::Timestamp>()
            .unwrap()
            .as_second();

        let fees = VenueReads::fees(&server.broker().http, "acct", since)
            .await
            .unwrap()
            .expect("alpaca states its fees");

        assert_eq!(fees.len(), 101, "{fees:?}");
        let by_id = |id: &str| fees.iter().find(|f| f.id.ends_with(id)).unwrap().clone();
        assert_eq!(
            by_id("::taf"),
            Fee {
                id: "20260608160512123::taf".into(),
                at_utc: "2026-06-08T20:05:12Z"
                    .parse::<jiff::Timestamp>()
                    .unwrap()
                    .as_second(),
                kind: "TAF".into(),
                symbol: Some("AAPL".into()),
                amount: Decimal::new(-2, 2),
                description: Some("TAF fee".into()),
            }
        );
        let usd = by_id("::cfee-usd");
        assert_eq!(
            (usd.kind.as_str(), usd.amount),
            ("CFEE", Decimal::new(-21, 2))
        );
        let in_kind = by_id("::cfee-btc");
        assert_eq!(
            (in_kind.kind.as_str(), in_kind.amount, in_kind.at_utc),
            ("CFEE", Decimal::ZERO, since),
            "paid in BTC: already in the position; dated at the date's ET midnight"
        );
        assert!(!fees.iter().any(|f| f.id.ends_with("::stale")));

        let lines = server.request_lines();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            lines[0].starts_with(
                "GET /v2/account/activities?activity_types=FEE,CFEE&after=2026-06-08T04:00:00Z&direction=asc&page_size=100 "
            ),
            "{lines:?}"
        );
        assert!(
            lines[1].contains(&format!("&page_token={last} ")),
            "{lines:?}"
        );
    }

    /// The day's FILL activities, a hand close at the venue among them, map to
    /// venue fills under the instrument the symbol spells.
    #[tokio::test]
    async fn the_days_fill_activities_map_to_venue_fills() {
        let server = MockServer::start(vec![json(200, CRYPTO_SELL_FILLS)]).await;
        let since = "2026-06-08T04:00:00Z"
            .parse::<jiff::Timestamp>()
            .unwrap()
            .as_second();

        let fills = VenueReads::fills(&server.broker().http, "acct", since)
            .await
            .unwrap()
            .expect("alpaca states its fills");

        assert_eq!(fills.len(), 4, "{fills:?}");
        assert_eq!(
            fills[0],
            taji_plugin::vendor::brokerage::VenueFill {
                instrument: Instrument::Crypto {
                    pair: "BTC/USD".into(),
                },
                side: Side::Sell,
                qty: Decimal::new(5, 4),
                price: Decimal::new(500_037, 1),
                at: "2026-06-08T22:41:15Z"
                    .parse::<jiff::Timestamp>()
                    .unwrap()
                    .as_second(),
                order_id: "00000000-0000-0000-0000-000000000409".into(),
                execution_id: "20260608184115000::00000000-0000-0000-0000-000000000290".into(),
            }
        );
        let lines = server.request_lines();
        assert!(
            lines[0].starts_with(
                "GET /v2/account/activities?activity_types=FILL&after=2026-06-08T04:00:00Z&direction=asc&page_size=100 "
            ),
            "{lines:?}"
        );
    }

    #[tokio::test]
    async fn an_equity_order_keeps_its_aggregate_and_reads_no_activities() {
        let server = MockServer::start(vec![json(200, FILLED_COMPLETE_ILMN)]).await;
        let snap = server
            .broker()
            .order_status("", "00000000-0000-0000-0000-000000000381")
            .await
            .unwrap();
        let [e] = snap.legs[0].executions.as_slice() else {
            panic!("one execution: {:?}", snap.legs[0].executions)
        };
        assert_eq!(
            (e.execution_id.as_deref(), e.quantity),
            (
                Some("00000000-0000-0000-0000-000000000381"),
                Decimal::new(12, 0)
            )
        );
        assert_eq!(server.request_lines().len(), 1);
    }

    #[test]
    fn snapshot_loud_fails_on_filled_qty_without_avg_price() {
        // filled_qty > 0 but no filled_avg_price -> refuse (no zero-price fabrication).
        let order = constructed_order("filled", "10", None);
        assert!(matches!(snap(&order), Err(BrokerageError::Provider(_))));
    }

    // ---- terminal partials ----

    /// `status:"expired"` with `filled_qty` 30 of `qty` 40 is a venue-terminal
    /// order that executed part of itself: it says expired, and its execution
    /// rides on it or the fill is dropped downstream: one aggregate execution
    /// keyed on the order id.
    #[test]
    fn an_expired_partial_reports_expired_with_its_execution() {
        let order: AlpacaOrder = serde_json::from_str(EXPIRED_PARTIAL_NTAP).unwrap();
        assert_eq!(order.status, "expired", "the RAW venue status is unchanged");
        assert_eq!(order.qty.as_deref(), Some("40"));
        assert_eq!(order.filled_qty, "30");

        let snap = snap(&order).unwrap();
        assert_eq!(snap.state, "expired");
        assert!(
            !snap.cancelable,
            "the venue is DONE with it -- the unfilled 10 shares are gone, not resting"
        );
        assert_eq!(
            snap.ref_id.as_deref(),
            Some("taji-00000008-0000-4000-8000-000000000008"),
            "the echoed coid is still the dedupe key"
        );
        assert_eq!(snap.legs.len(), 1);
        assert_eq!(snap.legs[0].instrument_id, "NTAP");
        assert_eq!(snap.legs[0].side, Side::Buy);
        let execs = &snap.legs[0].executions;
        assert_eq!(
            execs.len(),
            1,
            "one aggregate execution, per the wire shape"
        );
        assert_eq!(execs[0].quantity, Decimal::new(30, 0));
        assert_eq!(execs[0].price, Decimal::new(10025, 2));
        assert_eq!(
            execs[0].execution_id.as_deref(),
            Some("00000000-0000-0000-0000-000000000196"),
            "= order.id; Alpaca reports no per-execution id"
        );
        assert_eq!(execs[0].timestamp, "2026-06-04T19:59:50.000000Z");
    }

    /// The complete control from the same cross: a
    /// `filled` row with `filled_qty == qty` must be untouched by the new
    /// derivation. If this drifts, the fix has started re-labelling ordinary
    /// fills.
    #[test]
    fn a_complete_fill_is_unchanged_by_the_partial_derivation() {
        let order: AlpacaOrder = serde_json::from_str(FILLED_COMPLETE_ILMN).unwrap();
        let snap = snap(&order).unwrap();
        assert_eq!(snap.state, "filled");
        assert!(!snap.cancelable);
        assert_eq!(snap.legs[0].executions.len(), 1);
        assert_eq!(snap.legs[0].executions[0].quantity, Decimal::new(12, 0));
        assert_eq!(snap.legs[0].executions[0].price, Decimal::new(12050, 2));
    }

    /// The zero-fill control. An expiry that never traded stays `expired` with
    /// no executions -- the shape the fix must not disturb.
    #[test]
    fn a_zero_fill_expiry_stays_expired_with_no_executions() {
        let order: AlpacaOrder = serde_json::from_str(EXPIRED_ZEROFILL_DELL).unwrap();
        let snap = snap(&order).unwrap();
        assert_eq!(snap.state, "expired");
        assert!(!snap.cancelable);
        assert_eq!(snap.legs.len(), 1);
        assert!(
            snap.legs[0].executions.is_empty(),
            "nothing executed -- synthesizing here would fabricate a fill"
        );
    }

    /// The guard was never Alpaca-specific and is not expired-specific either:
    /// a CANCELLED order can carry fills (it is what a cancel racing a partial
    /// fill looks like, and it is the shape the CLS after-hours sweep's own
    /// cancel leg will produce). Each keeps its word; a rejection, which cannot
    /// have executed, is a terminal partial.
    #[test]
    fn every_terminal_status_with_a_short_fill_carries_its_execution() {
        for (raw, word) in [
            ("canceled", "canceled"),
            ("cancelled", "canceled"),
            ("expired", "expired"),
            ("rejected", TERMINAL_PARTIAL_STATE),
        ] {
            let order = constructed_order(raw, "4", Some("150.25"));
            let snap = snap(&order).unwrap();
            assert_eq!(snap.state, word, "status={raw}");
            assert!(!snap.cancelable, "status={raw}");
            assert_eq!(snap.legs[0].executions.len(), 1, "status={raw}");
            assert_eq!(snap.legs[0].executions[0].quantity, Decimal::new(4, 0));
        }
    }

    /// Alpaca's RAW `"partially_filled"` is a still-WORKING order and must stay
    /// non-terminal. This is the whole reason stadium's terminal word is spelled
    /// `"terminal_partial"` instead: terminalizing this spelling would kill a
    /// live order that is still resting on the book.
    #[test]
    fn a_working_partially_filled_order_is_still_non_terminal() {
        let order = constructed_order("partially_filled", "4", Some("150.25"));
        let snap = snap(&order).unwrap();
        assert_eq!(snap.state, "partially_filled");
        assert_ne!(snap.state, TERMINAL_PARTIAL_STATE);
        assert!(snap.cancelable, "a working order is still cancelable");
        assert_eq!(
            snap.legs[0].executions.len(),
            1,
            "the executions it has so far are still reported -- the reconciler \
             dedupes them by (broker, execution_id)"
        );
    }

    /// Prefer refusing to guessing, direction 1: a non-`filled` terminal that
    /// also claims a COMPLETE fill contradicts itself. `expired` says the
    /// remainder was cancelled; `filled_qty == qty` says there was no remainder.
    /// Journaling either reading records a venue fact the venue did not report.
    #[test]
    fn a_terminal_claiming_a_complete_fill_is_refused_not_guessed() {
        for raw in ["canceled", "expired", "rejected"] {
            let order = constructed_order(raw, "10", Some("150.25")); // qty is "10"
            let err = snap(&order).unwrap_err();
            assert!(
                matches!(err, BrokerageError::Provider(_)),
                "status={raw}: {err}"
            );
            assert!(format!("{err}").contains("contradicts itself"), "{err}");
        }
        // And an over-fill takes the same arm -- `>=`, not `==`.
        let over = constructed_order("expired", "11", Some("150.25"));
        assert!(matches!(snap(&over), Err(BrokerageError::Provider(_))));
    }

    /// Prefer refusing to guessing, direction 2: `"filled"` with a SHORT fill.
    /// The status word says complete, the quantities say partial. Same
    /// contradiction class, opposite sign.
    #[test]
    fn a_filled_status_with_a_short_fill_is_refused_not_guessed() {
        let order = constructed_order("filled", "7", Some("150.25")); // qty is "10"
        let err = snap(&order).unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)), "{err}");
        assert!(format!("{err}").contains("contradicts itself"), "{err}");
    }

    /// A terminal with fills whose ordered quantity cannot be read is refused:
    /// without `qty` there is no way to tell a partial from a whole fill, and
    /// the journal records one of them. Reachable for any notional order.
    #[test]
    fn a_terminal_with_fills_and_no_readable_qty_is_refused() {
        let mut absent = constructed_order("expired", "4", Some("150.25"));
        absent.qty = None;
        let err = snap(&absent).unwrap_err();
        assert!(format!("{err}").contains("carries no qty"), "{err}");

        let mut unparseable = constructed_order("expired", "4", Some("150.25"));
        unparseable.qty = Some("not-a-number".to_string());
        let err = snap(&unparseable).unwrap_err();
        assert!(format!("{err}").contains("is not a Decimal"), "{err}");

        // A ZERO-fill terminal with no qty is NOT refused: nothing executed, so
        // there is nothing to misattribute.
        let mut zero = constructed_order("expired", "0", None);
        zero.qty = None;
        assert_eq!(snap(&zero).unwrap().state, "expired");
    }

    /// A notional order has no share count to compare, so a cancelled or
    /// expired one that executed anything ended short of its dollars, by its
    /// own word.
    #[test]
    fn a_notional_order_cancelled_with_fills_keeps_its_word() {
        for raw in ["canceled", "expired"] {
            let mut order = constructed_order(raw, "0.5", Some("150.25"));
            order.qty = None;
            order.notional = Some("100".to_string());
            let snap = snap(&order).unwrap();
            assert_eq!(snap.state, raw, "status={raw}");
            assert_eq!(snap.legs[0].executions[0].quantity, Decimal::new(5, 1));
        }
    }

    #[test]
    fn position_signs_by_side() {
        let long = AlpacaPosition {
            symbol: "DELL".to_string(),
            asset_class: "us_equity".to_string(),
            asset_id: "a".to_string(),
            qty: "10".to_string(),
            side: "long".to_string(),
            avg_entry_price: "150.00".to_string(),
            current_price: None,
            market_value: Some("1500.00".to_string()),
        };
        assert_eq!(
            position_from_alpaca(&long).unwrap().side_quantity,
            Decimal::new(10, 0)
        );
        // Short: negative regardless of whether Alpaca signs `qty` (uses |qty|).
        let short = AlpacaPosition {
            symbol: "MSFT".to_string(),
            asset_class: "us_equity".to_string(),
            asset_id: "b".to_string(),
            qty: "-4".to_string(),
            side: "short".to_string(),
            avg_entry_price: "400.00".to_string(),
            current_price: None,
            market_value: Some("-1600.00".to_string()),
        };
        assert_eq!(
            position_from_alpaca(&short).unwrap().side_quantity,
            Decimal::new(-4, 0)
        );
    }

    #[test]
    fn position_refuses_unknown_side() {
        let bad = AlpacaPosition {
            symbol: "DELL".to_string(),
            asset_class: "us_equity".to_string(),
            asset_id: "a".to_string(),
            qty: "10".to_string(),
            side: "sideways".to_string(),
            avg_entry_price: "150.00".to_string(),
            current_price: None,
            market_value: None,
        };
        assert!(matches!(
            position_from_alpaca(&bad),
            Err(BrokerageError::Provider(_))
        ));
    }

    /// The refusal a person reads is the venue's `message`, never the request line, the raw JSON or an Alpaca order id
    /// (2026-11-24 trial: a limit sell behind a queued market sell).
    #[test]
    fn a_definitive_reject_reads_as_the_venues_message() {
        let body = r#"{"available":"0","code":40310000,"existing_qty":"1","held_for_orders":"1","message":"insufficient qty available for order (requested: 1, available: 0)","related_orders":["d5fc8380-1111-2222-3333-444455556666"],"symbol":"NIO"}"#;
        let BrokerageError::OrderRejected(words) = map_submit_error(
            SubmitError::DefinitiveReject {
                status: 403,
                body: body.into(),
            },
            "taji-x",
        ) else {
            panic!("a definitive reject is a local reject");
        };
        assert_eq!(
            words,
            "insufficient qty available for order (requested: 1, available: 0)"
        );
        assert_eq!(super::super::http::venue_words("not json"), "not json");
    }

    #[test]
    fn map_submit_error_only_definitive_reject_is_a_local_reject() {
        assert!(matches!(
            map_submit_error(
                SubmitError::DefinitiveReject {
                    status: 403,
                    body: "insufficient buying power".into()
                },
                "taji-00000002-0000-4000-8000-000000000002"
            ),
            BrokerageError::OrderRejected(_)
        ));
        // Duplicate: the venue holds an order under the coid -> AckedUnconfirmed, not OrderRejected.
        assert!(matches!(
            map_submit_error(
                SubmitError::Duplicate {
                    body: "client_order_id must be unique".into()
                },
                "taji-00000002-0000-4000-8000-000000000002"
            ),
            BrokerageError::AckedUnconfirmed(_)
        ));
        // Ambiguous: outcome unknown -> AckedUnconfirmed, NOT OrderRejected.
        assert!(matches!(
            map_submit_error(
                SubmitError::Ambiguous {
                    detail: "timeout".into()
                },
                "taji-00000002-0000-4000-8000-000000000002"
            ),
            BrokerageError::AckedUnconfirmed(_)
        ));
        assert!(matches!(
            map_submit_error(
                SubmitError::NotSent {
                    detail: "connection refused".into()
                },
                "taji-00000002-0000-4000-8000-000000000002"
            ),
            BrokerageError::NotSent(_)
        ));
    }

    /// `expected_ref` for a Seat equity intent is `taji-{intent_id}` (RHS a
    /// literal, not recomputed through `coid_of`).
    #[test]
    fn expected_ref_for_a_seat_equity_intent_is_its_taji_coid() {
        let http = AlpacaHttpClient::new(
            "https://paper-api.alpaca.markets".to_string(),
            crate::test_login(),
            30,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        let broker = AlpacaEquityBroker::new(http, "acct-1");
        let mut intent = equity_intent("2026-06-30T01:15:00Z");
        intent.intent_id = "0198f6c1-3333-7abc-8def-0123456789ab".parse().unwrap();
        assert_eq!(
            broker.expected_ref(&intent),
            Some("taji-0198f6c1-3333-7abc-8def-0123456789ab".to_string())
        );
    }

    // ---------------- server-backed async tests (fault injection) ----------------

    fn equity_intent(ref_price_asof: &str) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "acct-test".to_string(),
            source: OrderSource::Seat("strategy".to_string()),
            ref_price: Decimal::new(15000, 2),
            ref_price_asof: ref_price_asof.parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "DELL".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::new(10, 0),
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

    // --- a failed GET is NEVER a flat/empty Ok(vec![]) ---

    #[tokio::test]
    async fn failed_get_is_never_flat_positions() {
        // Two fault modes: a mid-exchange
        // connection reset, and malformed JSON on a 200 (decode error retried to
        // exhaustion, then Err). NEITHER may yield Ok(vec![]). (The 5xx fail-closed
        // arm shares the identical exhaustion->Err path, untested here for its
        // ~62s of real backoff.)
        for reply in [Reply::Drop, json(200, "{ this is not json")] {
            let server = MockServer::start(vec![reply]).await;
            let res = server.broker().positions("tok", "acct-test").await;
            assert!(
                res.is_err(),
                "a failed GET /v2/positions must Err, never Ok(vec![]) -- got {res:?}"
            );
        }
    }

    #[tokio::test]
    async fn failed_get_is_never_flat_orders_since() {
        for reply in [Reply::Drop, json(200, "{ this is not json")] {
            let server = MockServer::start(vec![reply]).await;
            let since: jiff::Timestamp = "1970-01-01T00:00:00Z".parse().unwrap();
            let res = server
                .broker()
                .orders_since("tok", "acct-test", since)
                .await;
            assert!(
                res.is_err(),
                "a failed GET /v2/orders must Err, never Ok(vec![]) -- got {res:?}"
            );
        }
    }

    /// A resubmit of one intent stakes the same coid: byte-identical POSTs.
    #[tokio::test]
    async fn place_order_resubmit_stakes_the_same_coid() {
        let expected_coid = "taji-0198f6c1-4444-7abc-8def-0123456789ab";
        let ok_body = format!(
            r#"{{"id":"srv-ord-1","client_order_id":"{expected_coid}","symbol":"DELL","qty":"10","filled_qty":"0","filled_avg_price":null,"side":"buy","type":"market","time_in_force":"cls","status":"accepted","limit_price":null,"created_at":"2026-06-29T20:58:00Z","submitted_at":"2026-06-29T20:58:00Z","filled_at":null,"canceled_at":null,"expired_at":null,"failed_at":null}}"#
        );
        let server = MockServer::start(vec![json(200, &ok_body)]).await;
        let broker = server.broker();

        let mut intent = equity_intent("2026-06-30T01:15:00Z");
        intent.intent_id = "0198f6c1-4444-7abc-8def-0123456789ab".parse().unwrap();
        let snap1 = broker.place_order("tok", &intent).await.unwrap();
        let snap2 = broker.place_order("tok", &intent).await.unwrap();

        // The returned snapshot's ref_id is the echoed coid; its native id the venue's.
        assert_eq!(snap1.ref_id.as_deref(), Some(expected_coid));
        assert_eq!(snap1.native_id.as_deref(), Some("srv-ord-1"));
        assert_eq!(snap2.ref_id.as_deref(), Some(expected_coid));

        let bodies = server.request_bodies();
        assert_eq!(bodies.len(), 2, "two POSTs captured");
        assert!(
            bodies[0].contains(&format!("\"client_order_id\":\"{expected_coid}\"")),
            "{}",
            bodies[0]
        );
        assert_eq!(bodies[0], bodies[1], "resubmit POST body is byte-identical");
    }

    /// A seat's market buy then market sell of one symbol on one day:
    /// two POSTs, two coids, each `taji-{intent_id}` (measured: the second
    /// was refused `client_order_id must be unique`).
    #[tokio::test]
    async fn a_seats_round_trip_stakes_one_coid_per_intent() {
        let ok_body = r#"{"id":"srv-ord-1","client_order_id":"x","symbol":"AAPL","qty":"1","filled_qty":"0","filled_avg_price":null,"side":"buy","type":"market","time_in_force":"day","status":"accepted","limit_price":null,"created_at":"2026-10-07T14:00:00Z","submitted_at":"2026-10-07T14:00:00Z","filled_at":null,"canceled_at":null,"expired_at":null,"failed_at":null}"#;
        let server = MockServer::start(vec![json(200, ok_body)]).await;
        let broker = server.broker();
        let leg = |side, asof: &str| OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "acct-test".to_string(),
            source: OrderSource::Seat("orb".to_string()),
            ref_price: Decimal::new(25000, 2),
            ref_price_asof: asof.parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AAPL".to_string(),
                },
                side,
                qty: Decimal::ONE,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let buy = leg(Side::Buy, "2026-10-07T14:00:00Z");
        let sell = leg(Side::Sell, "2026-10-07T14:05:00Z");
        broker.place_order("tok", &buy).await.unwrap();
        broker.place_order("tok", &sell).await.unwrap();
        let bodies = server.request_bodies();
        assert_eq!(bodies.len(), 2, "two POSTs captured");
        for (body, intent) in bodies.iter().zip([&buy, &sell]) {
            let want = format!("\"client_order_id\":\"taji-{}\"", intent.intent_id);
            assert!(body.contains(&want), "want {want} in {body}");
        }
    }

    // --- place_order end-to-end error mapping through submit_order ---

    #[tokio::test]
    async fn place_order_definitive_reject_maps_to_order_rejected() {
        let server = MockServer::start(vec![json(
            403,
            r#"{"code":40310000,"message":"insufficient buying power"}"#,
        )])
        .await;
        let res = server
            .broker()
            .place_order("tok", &equity_intent("2026-06-30T01:15:00Z"))
            .await;
        assert!(
            matches!(res, Err(BrokerageError::OrderRejected(_))),
            "got {res:?}"
        );
    }

    #[tokio::test]
    async fn place_order_duplicate_is_retained_not_rejected() {
        // A duplicate coid means the venue holds an order under it -> must NOT map to
        // OrderRejected (would desync). A lookup that cannot find it leaves it
        // AckedUnconfirmed (retained for reconciliation).
        let server = MockServer::start(vec![json(
            422,
            r#"{"code":40010001,"message":"client_order_id must be unique"}"#,
        )])
        .await;
        let res = server
            .broker()
            .place_order("tok", &equity_intent("2026-06-30T01:15:00Z"))
            .await;
        match res {
            Err(BrokerageError::AckedUnconfirmed(_)) => {}
            other => panic!("duplicate must be AckedUnconfirmed, never a reject: {other:?}"),
        }
    }

    // --- GET retry and write single-shot fault injection ---

    #[tokio::test]
    async fn get_retries_then_succeeds_on_5xx() {
        // 503 once, then a valid empty positions array -> Ok (the 5xx retry arm).
        let server = MockServer::start(vec![json(503, "boom"), json(200, "[]")]).await;
        let res = server.broker().positions("tok", "acct-test").await;
        assert_eq!(res.unwrap().len(), 0);
    }

    /// A 200 whose body does not match the DTO will not match on a retry:
    /// `Provider` after one request.
    #[tokio::test]
    async fn a_get_that_does_not_decode_is_provider_without_a_retry() {
        let server = MockServer::start(vec![json(200, "{ not json"), json(200, "[]")]).await;
        let res = server.broker().positions("tok", "acct-test").await;
        assert!(matches!(res, Err(BrokerageError::Provider(_))), "{res:?}");
        assert_eq!(server.request_lines().len(), 1);
    }

    /// A 429 on a read is the venue's answer: `RateLimited` at once, never
    /// resent, and never `Ok(vec![])`.
    #[tokio::test]
    async fn a_get_429_is_rate_limited_and_never_resent() {
        let server = MockServer::start(vec![json(429, "slow down")]).await;
        let res = server.broker().positions("tok", "acct-test").await;
        assert!(
            matches!(res, Err(BrokerageError::RateLimited { .. })),
            "{res:?}"
        );
        assert_eq!(server.request_lines().len(), 1);
    }

    #[tokio::test]
    async fn cancel_order_404_is_ok_idempotent() {
        // A 404 = already gone (filled/canceled/expired) -> success, not an error.
        let server = MockServer::start(vec![json(404, "order not found")]).await;
        let res = server.broker().cancel_order("tok", "srv-ord-1").await;
        assert!(res.is_ok(), "cancel 404 must be Ok (idempotent): {res:?}");
    }

    /// A place whose POST never answers ends at the write bound and is settled by its
    /// lookup by `coid`, inside the call's budget.
    #[tokio::test]
    async fn a_place_the_venue_never_answers_is_looked_up_by_its_coid() {
        let server = MockServer::start(vec![Reply::Hang, json(404, "order not found")]).await;
        let mut broker = server.broker();
        broker.http.write_timeout = std::time::Duration::from_millis(100);
        let _ = broker
            .place_order("tok", &equity_intent("2026-06-30T01:02:24Z"))
            .await;
        assert!(
            server
                .request_lines()
                .iter()
                .any(|l| l.contains("by_client_order_id")),
            "the coid lookup must run: {:?}",
            server.request_lines()
        );
    }

    /// An acked place whose fills read never answers: the whole call, not the POST alone,
    /// ends at the call's budget.
    #[tokio::test]
    async fn a_place_whose_fills_read_never_answers_ends_at_the_call_budget() {
        let ok_body = r#"{"id":"srv-ord-1","client_order_id":"taji-0198f6c1-4444-7abc-8def-0123456789ab","symbol":"BTC/USD","asset_class":"crypto","qty":"1","filled_qty":"1","filled_avg_price":"100","side":"buy","type":"market","time_in_force":"gtc","status":"filled","limit_price":null,"created_at":"2026-06-29T20:58:00Z","submitted_at":"2026-06-29T20:58:00Z","filled_at":"2026-06-29T20:58:01Z","canceled_at":null,"expired_at":null,"failed_at":null}"#;
        let server = MockServer::start(vec![json(200, ok_body), Reply::Hang]).await;
        let mut broker = server.broker();
        broker.call_budget = std::time::Duration::from_millis(200);
        let err = broker
            .place_order("tok", &equity_intent("2026-06-30T01:02:24Z"))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains("place_order did not finish")),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn a_cancel_the_venue_never_answers_ends_at_the_call_budget() {
        let server = MockServer::start(vec![Reply::Hang]).await;
        let mut broker = server.broker();
        broker.call_budget = std::time::Duration::from_millis(200);
        let err = broker.cancel_order("tok", "srv-ord-1").await.unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains("cancel_order did not finish")),
            "{err:?}"
        );
    }

    /// `FILLED_COMPLETE_ILMN` in another status.
    fn ilmn_in(status: &str) -> String {
        FILLED_COMPLETE_ILMN.replace(r#""status":"filled""#, &format!(r#""status":"{status}""#))
    }

    const ILMN_DELETE: &str = "DELETE /v2/orders/00000000-0000-0000-0000-000000000381 HTTP/1.1";
    const ILMN_GET: &str =
        "GET /v2/orders/00000000-0000-0000-0000-000000000381?nested=true HTTP/1.1";

    /// `done_for_day` pauses an order until the next session; its cancel is sent.
    #[tokio::test]
    async fn a_done_for_day_order_is_cancelled_at_the_venue() {
        let server =
            MockServer::start(vec![json(200, &ilmn_in("done_for_day")), json(204, "")]).await;
        server
            .broker()
            .cancel_order("tok", "00000000-0000-0000-0000-000000000381")
            .await
            .expect("the cancel");
        assert_eq!(server.request_lines(), vec![ILMN_GET, ILMN_DELETE]);
    }

    /// A fill between the read and the DELETE draws a 422: the order is done.
    #[tokio::test]
    async fn a_cancel_that_loses_the_race_to_a_fill_is_done() {
        let not_cancelable = r#"{"code":42210000,"message":"order is not cancelable"}"#;
        let server = MockServer::start(vec![
            json(200, &ilmn_in("new")),
            json(422, not_cancelable),
            json(200, FILLED_COMPLETE_ILMN),
        ])
        .await;
        server
            .broker()
            .cancel_order("tok", "00000000-0000-0000-0000-000000000381")
            .await
            .expect("a filled order has nothing left to cancel");
        assert_eq!(
            server.request_lines(),
            vec![ILMN_GET, ILMN_DELETE, ILMN_GET]
        );
    }

    /// Alpaca refuses a cancel of a `pending_replace` order, which still works.
    #[tokio::test]
    async fn a_cancel_refused_on_a_working_order_is_an_error() {
        let server = MockServer::start(vec![
            json(200, &ilmn_in("pending_replace")),
            json(
                422,
                r#"{"code":42210000,"message":"order is not cancelable"}"#,
            ),
        ])
        .await;
        let res = server
            .broker()
            .cancel_order("tok", "00000000-0000-0000-0000-000000000381")
            .await;
        assert!(
            matches!(res, Err(BrokerageError::Refused { status: 422, .. })),
            "{res:?}"
        );
    }

    /// A cancel is sent once: a 5xx is `Provider`, the pass resolves it.
    #[tokio::test]
    async fn a_cancel_is_sent_once() {
        let server = MockServer::start(vec![json(503, "boom"), json(204, "")]).await;
        let res = server.broker().http().cancel_order("srv-ord-1").await;
        assert!(matches!(res, Err(BrokerageError::Provider(_))), "{res:?}");
        assert_eq!(
            server.request_lines(),
            vec!["DELETE /v2/orders/srv-ord-1 HTTP/1.1".to_string()]
        );
    }

    /// A cancel answered 429 may not have been acted on or may have:
    /// `RateLimited`, which the actor answers `Unresolved`, never `Refused`.
    #[tokio::test]
    async fn a_cancel_429_is_rate_limited_not_refused() {
        let server = MockServer::start(vec![json(429, "slow down"), json(204, "")]).await;
        let limits = Arc::new(RateLimits::new());
        let res = server
            .broker_on(limits.clone())
            .http()
            .cancel_order("srv-ord-1")
            .await;
        assert!(
            matches!(res, Err(BrokerageError::RateLimited { .. })),
            "{res:?}"
        );
        assert_eq!(server.request_lines().len(), 1, "never resent");
        assert!(limits.budget(Scope::Trading).spend().held_until.is_some());
    }

    /// The same for a replace: a 429 is not the venue refusing the PATCH.
    #[tokio::test]
    async fn a_replace_429_is_rate_limited_not_refused() {
        let server = MockServer::start(vec![json(429, "slow down")]).await;
        let req = ReplaceRequest::new(None, None, Some(Decimal::new(9500, 2))).unwrap();
        let err = server
            .broker()
            .replace_order("tok", "child-stop", &req)
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::RateLimited { .. }), "{err:?}");
        assert_eq!(server.request_lines().len(), 1, "never resent");
    }

    /// A trading budget in debt still admits a cancel: its GET and its DELETE
    /// are both writes, which only a hold refuses.
    #[tokio::test]
    async fn the_cancel_get_is_admitted_as_a_write() {
        let server =
            MockServer::start(vec![json(200, SIMPLE_NO_LEGS_FIXTURE), json(204, "")]).await;
        let limits = Arc::new(RateLimits::new());
        for _ in 0..201 {
            limits
                .admit(
                    taji_plugin::vendor::brokerage::queue::Kind::Write,
                    Scope::Trading,
                )
                .unwrap();
        }
        assert!(
            limits
                .admit(
                    taji_plugin::vendor::brokerage::queue::Kind::Read,
                    Scope::Trading
                )
                .is_err(),
            "the budget is in debt"
        );
        server
            .broker_on(limits)
            .cancel_order("tok", "parent-1")
            .await
            .unwrap();
        let lines = server.request_lines();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].starts_with("GET /v2/orders/parent-1"), "{lines:?}");
        assert!(
            lines[1].starts_with("DELETE /v2/orders/parent-1"),
            "{lines:?}"
        );
    }

    /// A place the key's budget holds never leaves: `NotAdmitted` at the
    /// client, `RateLimited` to the caller, zero requests.
    #[tokio::test]
    async fn a_place_refused_by_a_hold_is_not_sent() {
        let server = MockServer::start(vec![json(200, OPG_FIXTURE)]).await;
        let limits = Arc::new(RateLimits::new());
        limits
            .budget(Scope::Trading)
            .hold(tokio::time::Instant::now() + std::time::Duration::from_secs(60));
        let broker = server.broker_on(limits);
        let sent = broker.http().submit_order(&serde_json::json!({})).await;
        assert!(
            matches!(
                sent,
                Err(super::super::http::SubmitError::NotAdmitted { .. })
            ),
            "{sent:?}"
        );
        let err = broker
            .place_order("tok", &equity_intent("2026-06-30T01:15:00Z"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::RateLimited { .. }), "{err:?}");
        assert!(server.request_lines().is_empty());
    }

    /// A 429 after the POST: whether the order landed is unknown, so
    /// `AckedUnconfirmed` (the pass reads it back), and the trading budget is
    /// held.
    #[tokio::test]
    async fn a_429_on_the_post_is_ambiguous_and_holds_the_trading_budget() {
        let server = MockServer::start(vec![json(429, "slow down")]).await;
        let limits = Arc::new(RateLimits::new());
        let err = server
            .broker_on(limits.clone())
            .place_order("tok", &equity_intent("2026-06-30T01:15:00Z"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
        assert_eq!(server.request_lines().len(), 1, "never resent");
        assert!(limits.budget(Scope::Trading).spend().held_until.is_some());
    }

    // --- orders_since mapping + since window ---

    #[tokio::test]
    async fn orders_since_maps_and_windows_by_since() {
        // Two orders: one created before `since`, one after. Only the after-since
        // one is returned, mapped to a neutral snapshot.
        let before = r#"{"id":"old","client_order_id":"taji-00000001-0000-4000-8000-000000000001","symbol":"DELL","qty":"10","filled_qty":"0","filled_avg_price":null,"side":"buy","type":"market","time_in_force":"cls","status":"canceled","limit_price":null,"created_at":"2026-01-01T15:00:00Z","submitted_at":"2026-01-01T15:00:00Z","filled_at":null,"canceled_at":"2026-01-01T21:00:00Z","expired_at":null,"failed_at":null}"#;
        let after = r#"{"id":"new","client_order_id":"taji-00000002-0000-4000-8000-000000000002","symbol":"DELL","qty":"10","filled_qty":"0","filled_avg_price":null,"side":"buy","type":"market","time_in_force":"cls","status":"accepted","limit_price":null,"created_at":"2026-06-29T20:58:00Z","submitted_at":"2026-06-29T20:58:00Z","filled_at":null,"canceled_at":null,"expired_at":null,"failed_at":null}"#;
        let body = format!("[{before},{after}]");
        let server = MockServer::start(vec![json(200, &body)]).await;
        let since: jiff::Timestamp = "2026-06-01T00:00:00Z".parse().unwrap();
        let out = server
            .broker()
            .orders_since("tok", "acct-test", since)
            .await
            .unwrap();
        assert_eq!(out.len(), 1, "only the after-since order is in-window");
        assert_eq!(out[0].order_id, "new");
        assert_eq!(
            out[0].ref_id.as_deref(),
            Some("taji-00000002-0000-4000-8000-000000000002")
        );
        assert_eq!(out[0].state, "accepted");
    }

    /// Why `lists_every_placed_ref` is declared: the listing asks every status,
    /// so an ended order is listed, under the ref `expected_ref` staked.
    #[tokio::test]
    async fn an_ended_order_is_listed_under_its_staked_ref() {
        let intent = equity_intent("2026-06-29T20:57:00Z");
        let coid = coid_of(&intent).unwrap();
        let row = format!(
            r#"[{{"id":"gone","client_order_id":"{coid}","symbol":"DELL","qty":"10","filled_qty":"0","filled_avg_price":null,"side":"buy","type":"market","time_in_force":"day","status":"canceled","limit_price":null,"created_at":"2026-06-29T20:58:00Z","submitted_at":"2026-06-29T20:58:00Z","filled_at":null,"canceled_at":"2026-06-29T20:58:01Z","expired_at":null,"failed_at":null}}]"#
        );
        let server = MockServer::start(vec![json(200, &row)]).await;
        let broker = server.broker();
        let since: jiff::Timestamp = "2026-06-29T20:57:00Z".parse().unwrap();
        let out = broker
            .orders_since("tok", "acct-test", since)
            .await
            .unwrap();
        assert!(broker.lists_every_placed_ref());
        assert!(
            server.request_lines()[0].contains("status=all"),
            "{:?}",
            server.request_lines()
        );
        assert_eq!(out[0].ref_id, broker.expected_ref(&intent));
    }

    /// An auction word (`opg`, `cls`) has no `Tif` spelling by design, so it
    /// reads as `None` -- with every other asked field still filled.
    #[tokio::test]
    async fn an_auction_tif_reads_as_none() {
        let server = MockServer::start(vec![json(200, OPG_FIXTURE)]).await;
        let snap = server
            .broker()
            .order_status("tok", "00000000-0000-0000-0000-000000000293")
            .await
            .unwrap();
        assert_eq!(
            snap.asked,
            Some(Asked {
                symbol: "AAPL".into(),
                side: Side::Buy,
                qty: Decimal::ONE,
                limit: None,
                stop: None,
                tif: None,
                group: Vec::new(),
                algo: None,
                volatility: None,
                effect: None,
                legs: Vec::new(),
                net: None,
                fixed: None,
            })
        );
    }

    /// RACE DISCIPLINE. `order_status` and `orders_since` must derive the SAME state from the SAME row. If only
    /// one path applied the terminal-partial derivation, the two writers racing
    /// on one order would journal two DIFFERENT terminals -- a
    /// protocol-contradiction halt -- instead of the same-state dedupe collision
    /// the journal absorbs silently. Both go through
    /// `snapshot_from_alpaca_order`; this drives BOTH endpoints over the wire
    /// with the NTAP frame and asserts they agree.
    #[tokio::test]
    async fn order_status_and_orders_since_read_the_same_terminal_partial() {
        let status_server = MockServer::start(vec![json(200, EXPIRED_PARTIAL_NTAP)]).await;
        let tracked = status_server
            .broker()
            .order_status("tok", "00000000-0000-0000-0000-000000000196")
            .await
            .unwrap();

        let list_body = format!("[{EXPIRED_PARTIAL_NTAP}]");
        let list_server = MockServer::start(vec![json(200, &list_body)]).await;
        let since: jiff::Timestamp = "2026-06-04T00:00:00Z".parse().unwrap();
        let reconciled = list_server
            .broker()
            .orders_since("tok", "acct-test", since)
            .await
            .unwrap();

        assert_eq!(reconciled.len(), 1);
        assert_eq!(tracked.state, "expired");
        assert_eq!(reconciled[0].state, tracked.state);
        assert_eq!(reconciled[0].cancelable, tracked.cancelable);
        assert_eq!(
            reconciled[0].legs[0].executions, tracked.legs[0].executions,
            "one execution, identical on both paths -- the journal's \
             (broker, execution_id) dedupe is what makes the race benign"
        );
    }

    // --- order_status mapping ---

    #[tokio::test]
    async fn order_status_maps_the_fetched_order() {
        let server = MockServer::start(vec![json(200, OPG_FIXTURE)]).await;
        let snap = server
            .broker()
            .order_status("tok", "00000000-0000-0000-0000-000000000293")
            .await
            .unwrap();
        assert_eq!(snap.order_id, "00000000-0000-0000-0000-000000000293");
        assert_eq!(snap.state, "accepted");
        assert_eq!(snap.legs[0].instrument_id, "AAPL");
    }

    // --- replace_order (the 2026-09-01 amend verb) ---

    /// A declaration rather than a probe: the equity `Yes` is what
    /// `PATCH /v2/orders/{id}` documents and a paper drill measures. Option is `No` --
    /// this adapter routes mleg orders but will not REPLACE one; the ladder's
    /// path is cancel-then-recreate under a new intent, and `No` is what lets a
    /// caller route without probing. Future and crypto are not routed at all, so
    /// they may read nothing but `Unverified` -- never a silent `No`.
    #[test]
    fn supports_replace_declares_equity_yes_option_no_and_the_rest_unverified() {
        let http = AlpacaHttpClient::new(
            "https://paper-api.alpaca.markets".to_string(),
            crate::test_login(),
            30,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        let broker = AlpacaEquityBroker::new(http, "acct-1");
        assert_eq!(broker.supports_replace(InstrumentClass::Equity), Tri::Yes);
        assert_eq!(broker.supports_replace(InstrumentClass::Option), Tri::No);
        for class in [InstrumentClass::Future, InstrumentClass::Crypto] {
            assert_eq!(broker.supports_replace(class), Tri::Unverified, "{class:?}");
        }
    }

    /// Exercise and do-not-exercise are one bodiless POST each on the held
    /// contract; a named quantity is refused before the wire, and a 403 is the
    /// venue's own words, determinate.
    #[tokio::test]
    async fn exercise_posts_the_contracts_instruction() {
        let server = MockServer::start(vec![
            json(200, ""),
            json(200, ""),
            json(
                403,
                r#"{"code":40310000,"message":"no available position for the specified contract"}"#,
            ),
        ])
        .await;
        let broker = server.broker();
        let ask = |action, qty| ExerciseRequest {
            account: "acct-test".to_string(),
            contract: "F261016C00025000".to_string(),
            qty,
            action,
            force: false,
        };
        broker
            .exercise("tok", &ask(ExerciseAction::Exercise, None))
            .await
            .expect("exercise");
        broker
            .exercise("tok", &ask(ExerciseAction::DoNotExercise, None))
            .await
            .expect("dne");
        let refused = broker
            .exercise("tok", &ask(ExerciseAction::Exercise, None))
            .await
            .expect_err("403");
        assert!(
            matches!(&refused, BrokerageError::Refused { status: 403, body } if body == "no available position for the specified contract"),
            "{refused:?}"
        );
        let partial = broker
            .exercise("tok", &ask(ExerciseAction::Exercise, Some(Decimal::ONE)))
            .await
            .expect_err("partial");
        assert_eq!(
            partial.to_string(),
            BrokerageError::unsent(BROKER_ID, "a partial exercise").to_string()
        );
        let forced = broker
            .exercise(
                "tok",
                &ExerciseRequest {
                    force: true,
                    ..ask(ExerciseAction::Exercise, None)
                },
            )
            .await
            .expect_err("override");
        assert_eq!(
            forced.to_string(),
            BrokerageError::unsent(BROKER_ID, "override").to_string()
        );
        assert_eq!(
            server.request_lines(),
            vec![
                "POST /v2/positions/F261016C00025000/exercise HTTP/1.1",
                "POST /v2/positions/F261016C00025000/do-not-exercise HTTP/1.1",
                "POST /v2/positions/F261016C00025000/exercise HTTP/1.1",
            ]
        );
    }

    /// `leg: None` -> ONE `PATCH /v2/orders/{id}`, body carrying the price
    /// asked for under a key derived from the replaced id. `qty`,
    /// `time_in_force` and `trail` are absent by construction: a body that
    /// could carry a quantity would be a resize the neutral vocabulary cannot
    /// authorize.
    #[tokio::test]
    async fn replace_order_patches_the_addressed_order_with_prices_only() {
        let server = MockServer::start(vec![json(200, REPLACEMENT_FIXTURE)]).await;
        let req = ReplaceRequest::new(None, None, Some(Decimal::new(9500, 2))).unwrap();
        let ack = server
            .broker()
            .replace_order("tok", "child-stop", &req)
            .await
            .expect("the venue acked the replacement");

        assert_eq!(
            server.request_lines(),
            vec!["PATCH /v2/orders/child-stop HTTP/1.1"],
            "one request, and it is the PATCH"
        );
        let body: serde_json::Value = serde_json::from_str(&server.request_bodies()[0]).unwrap();
        assert_eq!(
            body,
            serde_json::json!({ "stop_price": "95", "client_order_id": "taji-r-child-stop" })
        );

        assert_eq!(ack.replaced_order_id, "child-stop");
        assert_eq!(ack.new_order_id, "child-stop-2");
        assert_eq!(
            ack.new_ref.as_deref(),
            Some("e79a3f00-venue-minted"),
            "the ref on the replacement is the venue's echo, which is why it is journaled"
        );
        assert_eq!(
            ack.state, "new",
            "the venue's own word, normalized through the one status map"
        );
    }

    /// `leg: Some(Stop)` -> GET the parent nested, pick the STOP child, PATCH
    /// THAT id. The caller named the group parent and never had to know the
    /// child id -- vendor sequencing, below the boundary.
    #[tokio::test]
    async fn replace_order_resolves_the_named_child_of_a_group() {
        let server = MockServer::start(vec![
            json(200, BRACKET_NESTED_FIXTURE),
            json(200, REPLACEMENT_FIXTURE),
        ])
        .await;
        let req =
            ReplaceRequest::new(Some(PlanLeg::Stop), None, Some(Decimal::new(9500, 2))).unwrap();
        let ack = server
            .broker()
            .replace_order("tok", "parent-1", &req)
            .await
            .expect("the stop child was resolved and patched");

        assert_eq!(
            server.request_lines(),
            vec![
                "GET /v2/orders/parent-1?nested=true HTTP/1.1",
                "PATCH /v2/orders/child-stop HTTP/1.1",
            ],
            "the stop child, not the take-profit child and not the parent"
        );
        assert_eq!(ack.replaced_order_id, "child-stop");
        assert_eq!(ack.new_order_id, "child-stop-2");
    }

    /// A second drag addresses the leg the first drag minted: the group still
    /// lists the replaced stop (`replaced_by` set) ahead of its successor.
    #[tokio::test]
    async fn replace_order_resolves_the_working_successor_of_a_replaced_stop() {
        let stop = r#"{"id":"child-stop","#;
        let replaced = r#"{"id":"child-stop-old","replaced_by":"child-stop","#;
        let start = BRACKET_NESTED_FIXTURE.find(stop).unwrap();
        let old_leg_end = BRACKET_NESTED_FIXTURE[start..]
            .find(r#""legs":null}"#)
            .unwrap();
        let old_leg = BRACKET_NESTED_FIXTURE[start..start + old_leg_end + r#""legs":null}"#.len()]
            .replacen(stop, replaced, 1)
            .replace(r#""status":"held""#, r#""status":"replaced""#);
        let fixture = BRACKET_NESTED_FIXTURE.replacen(stop, &format!("{old_leg},{stop}"), 1);
        let server =
            MockServer::start(vec![json(200, &fixture), json(200, REPLACEMENT_FIXTURE)]).await;
        let req =
            ReplaceRequest::new(Some(PlanLeg::Stop), None, Some(Decimal::new(9500, 2))).unwrap();
        let ack = server
            .broker()
            .replace_order("tok", "parent-1", &req)
            .await
            .expect("the successor was resolved and patched");
        assert_eq!(
            server.request_lines(),
            vec![
                "GET /v2/orders/parent-1?nested=true HTTP/1.1",
                "PATCH /v2/orders/child-stop HTTP/1.1",
            ],
        );
        assert_eq!(ack.replaced_order_id, "child-stop");
    }

    /// An OCO's take-profit is its parent, so `leg: Some(Target)` PATCHes the
    /// parent's own `limit_price`.
    #[tokio::test]
    async fn replace_order_moves_an_ocos_target_on_its_parent() {
        let server = MockServer::start(vec![
            json(200, OCO_NESTED_FIXTURE),
            json(200, REPLACEMENT_FIXTURE),
        ])
        .await;
        let req =
            ReplaceRequest::new(Some(PlanLeg::Take), Some(Decimal::new(21000, 2)), None).unwrap();
        let ack = server
            .broker()
            .replace_order("tok", "parent-1", &req)
            .await
            .expect("the OCO parent is the target");

        assert_eq!(
            server.request_lines(),
            vec![
                "GET /v2/orders/parent-1?nested=true HTTP/1.1",
                "PATCH /v2/orders/parent-1 HTTP/1.1",
            ],
        );
        assert_eq!(ack.replaced_order_id, "parent-1");
    }

    /// A leg the group does not hold is refused, and the refusal makes NO
    /// request beyond the GET: a PATCH against a guessed id is exactly the wire
    /// action this arm exists to not take.
    #[tokio::test]
    async fn replace_order_refuses_a_missing_child_without_patching_anything() {
        let server = MockServer::start(vec![json(200, SIMPLE_NO_LEGS_FIXTURE)]).await;
        let req =
            ReplaceRequest::new(Some(PlanLeg::Stop), None, Some(Decimal::new(9500, 2))).unwrap();
        let err = server
            .broker()
            .replace_order("tok", "parent-1", &req)
            .await
            .expect_err("a group with no stop child cannot serve a stop replace");
        assert!(
            matches!(err, BrokerageError::Unsupported(ref m) if m.contains("Stop") && m.contains("parent-1")),
            "the refusal names what was asked and what the group holds: {err:?}"
        );
        assert_eq!(
            server.request_lines(),
            vec!["GET /v2/orders/parent-1?nested=true HTTP/1.1"],
            "zero requests beyond the GET"
        );
    }

    /// A venue refusal is an `Err`, never a fabricated ack, and a 4xx is
    /// DETERMINATE: it arrives as `Refused`, not as a flattened `Provider`
    /// string. Alpaca refuses a PATCH whose order is
    /// `accepted`/`pending_new`/`pending_cancel`/`pending_replace` (doc fetched
    /// 2026-09-01) among other reasons; whatever the reason, the body reaches
    /// the caller and no order id is invented.
    #[tokio::test]
    async fn replace_order_surfaces_a_venue_refusal_and_never_fabricates_an_ack() {
        let server = MockServer::start(vec![json(
            422,
            r#"{"code":42210000,"message":"order is not open"}"#,
        )])
        .await;
        let req = ReplaceRequest::new(None, None, Some(Decimal::new(9500, 2))).unwrap();
        let err = server
            .broker()
            .replace_order("tok", "child-stop", &req)
            .await
            .expect_err("a 422 is a refusal");
        assert!(
            matches!(err, BrokerageError::Refused { status: 422, ref body } if body == "order is not open"),
            "a determinate refusal, carrying the venue's own words: {err:?}"
        );
        assert_eq!(
            server.request_lines().len(),
            1,
            "single-shot: a PATCH creates an order, so it is never retried"
        );
    }

    /// A refusal of the order's status, not its terms: the venue cannot move
    /// it in place, so a caller may cancel and place it (paper, 2026-11-24).
    #[tokio::test]
    async fn replace_order_refused_for_its_status_is_not_in_place() {
        let server = MockServer::start(vec![json(
            422,
            r#"{"code":42210000,"message":"cannot replace order in accepted status"}"#,
        )])
        .await;
        let req = ReplaceRequest::new(None, Some(Decimal::new(960, 2)), None).unwrap();
        let err = server
            .broker()
            .replace_order("tok", "o-1", &req)
            .await
            .expect_err("a 422 is a refusal");
        assert!(
            matches!(err, BrokerageError::NotInPlace(ref body) if body == "cannot replace order in accepted status"),
            "{err:?}"
        );
    }

    /// An order already being cancelled or replaced is not moved by a cancel and a
    /// place: that would undo the person's own cancel. It stays a refusal.
    #[tokio::test]
    async fn replace_order_refused_mid_cancel_or_replace_stays_refused() {
        for status in ["pending_cancel", "pending_replace"] {
            let server = MockServer::start(vec![json(
                422,
                &format!(
                    r#"{{"code":42210000,"message":"cannot replace order in {status} status"}}"#
                ),
            )])
            .await;
            let req = ReplaceRequest::new(None, Some(Decimal::new(960, 2)), None).unwrap();
            let err = server
                .broker()
                .replace_order("tok", "o-1", &req)
                .await
                .expect_err("a 422 is a refusal");
            assert!(
                matches!(err, BrokerageError::Refused { status: 422, .. }),
                "{status}: {err:?}"
            );
        }
    }

    /// The other half of that split: a 5xx or a 408 is NOT determinate -- the venue
    /// may have acted -- so it stays `Provider` and no caller can read it as a
    /// licence to route around.
    #[tokio::test]
    async fn replace_order_keeps_a_server_error_or_a_timeout_ambiguous() {
        for status in [500, 408] {
            let server = MockServer::start(vec![json(status, r#"{"message":"internal"}"#)]).await;
            let req = ReplaceRequest::new(None, None, Some(Decimal::new(9500, 2))).unwrap();
            let err = server
                .broker()
                .replace_order("tok", "child-stop", &req)
                .await
                .expect_err("neither is an ack");
            assert!(
                matches!(err, BrokerageError::Provider(ref m) if m.contains(&status.to_string())),
                "ambiguous, not determinate: {err:?}"
            );
        }
    }

    // --- place_order refuses non-equity + non-auction shapes offline (no server) ---

    #[tokio::test]
    async fn place_order_refuses_non_equity_kind() {
        let http = AlpacaHttpClient::new(
            "http://127.0.0.1:1".to_string(),
            crate::test_login(),
            30,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        let broker = AlpacaEquityBroker::new(http, "acct-1");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "acct-1".to_string(),
            source: OrderSource::Seat("strategy".to_string()),
            ref_price: Decimal::new(2100000, 2),
            ref_price_asof: "2026-06-30T01:15:00Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 6,
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(taji_plugin::vendor::brokerage::intent::Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        // Refused BEFORE any network call (the base_url points at a dead port).
        assert!(matches!(
            broker.place_order("tok", &intent).await,
            Err(BrokerageError::Unsupported(_))
        ));
    }

    /// An extended-hours limit passes EVERY offline guard (coid, order shape,
    /// `extended_hours` legality) and fails only at the wire: the client points at
    /// a dead port, so `NotSent` proves no `Unsupported` refused it early.
    #[tokio::test]
    async fn place_order_no_longer_refuses_an_extended_hours_limit_offline() {
        let http = AlpacaHttpClient::new(
            "http://127.0.0.1:1".to_string(),
            crate::test_login(),
            30,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        let broker = AlpacaEquityBroker::new(http, "acct-1");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "acct-1".to_string(),
            source: OrderSource::Seat("strategy".to_string()),
            ref_price: Decimal::new(15000, 2),
            ref_price_asof: "2026-08-28T20:05:00Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "DELL".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::new(10, 0),
                entry: Some(Exec::Limit(Decimal::new(10000, 2))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Extended,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let err = broker.place_order("tok", &intent).await.unwrap_err();
        assert!(
            matches!(err, BrokerageError::NotSent(_)),
            "the limit must reach the wire and fail there, not be refused offline: {err:?}"
        );
    }

    // ---------------- order_class=mleg option orders ----------------

    fn spxw_leg(
        strike: i64,
        right: OptionRight,
        side: Side,
    ) -> taji_plugin::vendor::brokerage::intent::Leg {
        taji_plugin::vendor::brokerage::intent::Leg {
            instrument: Instrument::Option {
                root: "SPXW".to_string(),
                expiry: jiff::civil::date(2026, 12, 18),
                strike: Decimal::from(strike),
                right,
            },
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        }
    }

    /// The condor as an intent.
    fn spxw_condor_intent() -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "PA0000000001".to_string(),
            source: OrderSource::Seat("demo".to_string()),
            ref_price: Decimal::new(710000, 2),
            ref_price_asof: "2026-12-14T13:45:00Z".parse().unwrap(),
            kind: OrderKind::Spread {
                legs: vec![
                    spxw_leg(7000, OptionRight::Put, Side::Sell),
                    spxw_leg(6975, OptionRight::Put, Side::Buy),
                    spxw_leg(7150, OptionRight::Call, Side::Sell),
                    spxw_leg(7175, OptionRight::Call, Side::Buy),
                ],
                qty: Decimal::ONE,
                net: NetPrice::Credit(Decimal::from_str_exact("0.25").unwrap()),
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    /// One simple order `id`, submitted `secs` seconds before 2026-09-01 14:00Z.
    fn listed_order(id: &str, secs: i64) -> String {
        let at = "2026-09-01T14:00:00Z".parse::<jiff::Timestamp>().unwrap()
            - jiff::SignedDuration::from_secs(secs);
        SIMPLE_NO_LEGS_FIXTURE
            .replace("\"parent-1\"", &format!("\"{id}\""))
            .replace("\"taji-9d1f\"", &format!("\"taji-{id}\""))
            .replace("2026-09-01T14:00:00Z", &at.to_string())
    }

    fn page(rows: &[(String, i64)]) -> String {
        let rows: Vec<String> = rows.iter().map(|(id, s)| listed_order(id, *s)).collect();
        format!("[{}]", rows.join(","))
    }

    /// `GET /v2/orders` caps a page at 500 newest-first; the list pages back on
    /// `until = oldest + 1µs` (exclusive, per docs.alpaca.markets/reference/getallorders-1)
    /// until a short page, and a row seen twice across a boundary counts once.
    #[tokio::test]
    async fn orders_since_pages_past_500_by_until() {
        let p1: Vec<(String, i64)> = (0..500).map(|i| (format!("o{i}"), i)).collect();
        let mut p2 = vec![p1[499].clone()];
        p2.extend((500..999).map(|i| (format!("o{i}"), i)));
        let p3: Vec<(String, i64)> = (999..1002).map(|i| (format!("o{i}"), i)).collect();
        let replies = || {
            vec![
                json(200, &page(&p1)),
                json(200, &page(&p2)),
                json(200, &page(&p3)),
            ]
        };

        let server = MockServer::start(replies()).await;
        let since: jiff::Timestamp = "2026-08-01T00:00:00Z".parse().unwrap();
        let out = server
            .broker()
            .orders_since("tok", "acct-test", since)
            .await
            .unwrap();
        assert_eq!(out.len(), 1002);
        let lines = server.request_lines();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(!lines[0].contains("until="), "{}", lines[0]);
        assert!(
            lines[1].contains("until=2026-09-01T13:51:41.000001Z"),
            "{}",
            lines[1]
        );
        assert!(
            lines[2].contains("until=2026-09-01T13:43:22.000001Z"),
            "{}",
            lines[2]
        );

        // A page reaching back past `since` is the last one asked.
        let server = MockServer::start(replies()).await;
        let since: jiff::Timestamp = "2026-09-01T13:55:00Z".parse().unwrap();
        let out = server
            .broker()
            .orders_since("tok", "acct-test", since)
            .await
            .unwrap();
        assert_eq!(out.len(), 301);
        assert_eq!(server.request_lines().len(), 1);
    }

    /// One intent = one rung = one coid, whatever the source: the venue does not
    /// reuse coids and a repriced rung is a NEW intent by construction.
    #[test]
    fn expected_ref_for_a_multi_leg_intent_is_taji_intent_id() {
        let http = AlpacaHttpClient::new(
            "https://paper-api.alpaca.markets".to_string(),
            crate::test_login(),
            30,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        let broker = AlpacaEquityBroker::new(http, "acct-1");
        let intent = spxw_condor_intent();
        assert_eq!(
            broker.expected_ref(&intent),
            Some(format!("taji-{}", intent.intent_id)),
            "a Seat-sourced mleg stakes taji-{{intent_id}}"
        );
    }

    /// Every offline guard passes and the shape reaches the wire: against a dead
    /// port the failure is `NotSent`, not a stale `Unsupported`.
    #[tokio::test]
    async fn place_order_mleg_passes_every_offline_guard_and_fails_at_the_wire() {
        let broker = broker_on_closed_port().await;
        let err = broker
            .place_order("tok", &spxw_condor_intent())
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::NotSent(_)),
            "the combo must reach the wire and fail there: {err:?}"
        );
    }

    /// An ambiguous place answer on a single order is settled by
    /// `client_order_id`: Alpaca refuses a second order under one id.
    mod lookup {
        use super::*;
        use wiremock::matchers::{method, path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        const BY_ID: &str = "/v2/orders:by_client_order_id";
        const DUPLICATE: &str = r#"{"code":40010001,"message":"client_order_id must be unique"}"#;

        fn broker(server: &MockServer) -> AlpacaEquityBroker {
            let http = AlpacaHttpClient::new(
                server.uri(),
                crate::test_login(),
                30,
                Arc::new(RateLimits::new()),
            )
            .unwrap();
            AlpacaEquityBroker::new(http, "acct-test")
        }

        fn order() -> ResponseTemplate {
            ResponseTemplate::new(200).set_body_raw(SIMPLE_NO_LEGS_FIXTURE, "application/json")
        }

        /// `answers` to the POSTs in turn, the last expected `posts` times
        /// in all; the lookup answers `lookups` in turn.
        async fn place(
            posts: Vec<ResponseTemplate>,
            lookups: Vec<ResponseTemplate>,
            intent: &OrderIntent,
        ) -> (MockServer, Result<OrderSnapshot, BrokerageError>) {
            let server = MockServer::start().await;
            for answers in [(posts, "POST"), (lookups, "GET")] {
                let (answers, verb) = answers;
                let last = answers.len().saturating_sub(1);
                for (i, answer) in answers.into_iter().enumerate() {
                    let at = if verb == "POST" { "/v2/orders" } else { BY_ID };
                    let mock = Mock::given(method(verb)).and(path(at));
                    let mock = if verb == "GET" {
                        mock.and(query_param("client_order_id", coid_of(intent).unwrap()))
                    } else {
                        mock
                    }
                    .respond_with(answer);
                    let mock = if i == last {
                        mock
                    } else {
                        mock.up_to_n_times(1)
                    };
                    mock.mount(&server).await;
                }
            }
            let placed = broker(&server).place_order("tok", intent).await;
            (server, placed)
        }

        async fn count(server: &MockServer, verb: &str) -> usize {
            server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .filter(|r| r.method.as_str() == verb)
                .count()
        }

        #[tokio::test]
        async fn a_lookup_that_finds_the_order_adopts_it() {
            let intent = human_intent(taji_plugin::ids::mint("intent"));
            let (server, placed) =
                place(vec![ResponseTemplate::new(500)], vec![order()], &intent).await;
            assert_eq!(placed.expect("adopted").order_id, "parent-1");
            assert_eq!(
                (count(&server, "POST").await, count(&server, "GET").await),
                (1, 1)
            );
        }

        #[tokio::test]
        async fn a_lookup_that_finds_none_resends_the_body_once() {
            let intent = human_intent(taji_plugin::ids::mint("intent"));
            let (server, placed) = place(
                vec![ResponseTemplate::new(500), order()],
                vec![ResponseTemplate::new(404)],
                &intent,
            )
            .await;
            assert_eq!(placed.expect("the resend's ack").order_id, "parent-1");
            let bodies: Vec<_> = server
                .received_requests()
                .await
                .unwrap()
                .into_iter()
                .filter(|r| r.method.as_str() == "POST")
                .map(|r| r.body)
                .collect();
            assert_eq!(bodies.len(), 2);
            assert_eq!(bodies[0], bodies[1], "the identical body");
        }

        #[tokio::test]
        async fn a_resend_refused_as_a_duplicate_looks_up_again_and_adopts() {
            let intent = human_intent(taji_plugin::ids::mint("intent"));
            let (server, placed) = place(
                vec![
                    ResponseTemplate::new(500),
                    ResponseTemplate::new(422).set_body_raw(DUPLICATE, "application/json"),
                ],
                vec![ResponseTemplate::new(404), order()],
                &intent,
            )
            .await;
            assert_eq!(placed.expect("adopted").order_id, "parent-1");
            assert_eq!(
                (count(&server, "POST").await, count(&server, "GET").await),
                (2, 2)
            );
        }

        /// A first POST refused as a duplicate proves the coid is held: it is
        /// looked up and adopted, else unconfirmed, never resent.
        #[tokio::test]
        async fn a_first_post_refused_as_a_duplicate_is_looked_up_and_never_resent() {
            let duplicate =
                || ResponseTemplate::new(422).set_body_raw(DUPLICATE, "application/json");
            let intent = human_intent(taji_plugin::ids::mint("intent"));
            let (server, placed) = place(vec![duplicate()], vec![order()], &intent).await;
            assert_eq!(placed.expect("adopted").order_id, "parent-1");
            assert_eq!(
                (count(&server, "POST").await, count(&server, "GET").await),
                (1, 1)
            );

            for lookup in [ResponseTemplate::new(404), ResponseTemplate::new(503)] {
                let intent = human_intent(taji_plugin::ids::mint("intent"));
                let (server, placed) = place(vec![duplicate()], vec![lookup], &intent).await;
                assert!(
                    matches!(placed, Err(BrokerageError::AckedUnconfirmed(_))),
                    "{placed:?}"
                );
                assert_eq!(
                    (count(&server, "POST").await, count(&server, "GET").await),
                    (1, 1)
                );
            }
        }

        #[tokio::test]
        async fn an_unreachable_lookup_is_unconfirmed_and_never_resends() {
            let intent = human_intent(taji_plugin::ids::mint("intent"));
            let (server, placed) = place(
                vec![ResponseTemplate::new(500)],
                vec![ResponseTemplate::new(503)],
                &intent,
            )
            .await;
            assert!(
                matches!(placed, Err(BrokerageError::AckedUnconfirmed(_))),
                "{placed:?}"
            );
            assert_eq!(
                (count(&server, "POST").await, count(&server, "GET").await),
                (1, 1)
            );
        }

        /// A bracket is one POST with venue-minted legs: never looked up or
        /// resent here.
        #[tokio::test]
        async fn a_group_is_unconfirmed_and_never_resends() {
            let mut intent = human_intent(taji_plugin::ids::mint("intent"));
            intent.kind = OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "DELL".to_string(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(Decimal::new(10000, 2))),
                exits: vec![Tranche {
                    qty: Decimal::ONE,
                    take: Some(Decimal::new(12000, 2)),
                    stop: taji_plugin::vendor::brokerage::intent::Stop {
                        price: Decimal::new(9000, 2),
                        limit: None,
                        adjust: None,
                    },
                    oca: OcaMode::default(),
                }],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            };
            let (server, placed) =
                place(vec![ResponseTemplate::new(500)], vec![order()], &intent).await;
            assert!(
                matches!(placed, Err(BrokerageError::AckedUnconfirmed(_))),
                "{placed:?}"
            );
            assert_eq!(
                (count(&server, "POST").await, count(&server, "GET").await),
                (1, 0)
            );
        }
    }
}
